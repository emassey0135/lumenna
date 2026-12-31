//! Looking ahead: when each task would be done with the blocks as they are, and how full the weeks are.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::{Date, date, time};
use lumenna_core::dayplan::propose_day;
use lumenna_core::filter::{Expr, Predicate};
use lumenna_core::forecast::{Forecast, Hold, forecast, load};
use lumenna_core::id::{ProjectId, SeriesId, TaskId};
use lumenna_core::model::{BlockAssignment, BlockKind, BlockSeries, Due, Priority, Project, Recurrence, Start, Task, TaskCompletion};
use lumenna_core::order::OrderKey;
use lumenna_core::snapshot::Snapshot;

/// A Wednesday.
const TODAY: Date = date(2026, 5, 6);

struct World {
    snapshot: Snapshot,
    project: ProjectId,
}

impl World {
    /// With an hour of work every day at nine.
    fn new() -> Self {
        let mut snapshot = Snapshot::default();
        let inbox = Project::inbox();
        let project = inbox.id;
        snapshot.projects.insert(inbox.id, inbox);
        let mut world = Self { snapshot, project };
        world.daily("Work", BlockKind::Work, 9, 60);
        world
    }

    fn daily(&mut self, title: &str, kind: BlockKind, hour: i8, minutes: u32) -> SeriesId {
        let mut series = BlockSeries::one_off(title, kind, TODAY, time(hour, 0, 0, 0), minutes).unwrap();
        (series.rrule, series.end_date) = (Some("FREQ=DAILY".to_owned()), None);
        let id = series.id;
        self.snapshot.series.insert(id, series);
        id
    }

    fn task(&mut self, title: &str, estimate: Option<u32>) -> TaskId {
        let mut task = Task::new(self.project, title, OrderKey::middle());
        task.estimate_mins = estimate;
        let id = task.id;
        self.snapshot.tasks.insert(id, task);
        id
    }

    fn change(&mut self, id: TaskId, change: impl FnOnce(&mut Task)) {
        change(self.snapshot.tasks.get_mut(&id).unwrap());
    }

    fn now() -> jiff::ZonedDateTime {
        TODAY.at(8, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap()
    }

    fn forecast(&self) -> Forecast {
        forecast(&self.snapshot, &Self::now(), &BTreeMap::new())
    }

    fn done(&self, id: TaskId) -> Option<Date> {
        self.forecast().tasks[&id].done
    }
}

#[test]
fn a_task_bigger_than_a_day_is_done_on_the_day_its_last_sitting_would_be() {
    let mut world = World::new();
    let report = world.task("Report", Some(150));
    assert_eq!(world.done(report), Some(date(2026, 5, 8)));
}

#[test]
fn the_first_day_is_what_plan_the_day_proposes() {
    let mut world = World::new();
    for (title, estimate) in [("Report", 40), ("Email", 20), ("Filing", 30), ("Tidy", 15)] {
        world.task(title, Some(estimate));
    }
    let planned: BTreeSet<TaskId> = propose_day(&world.snapshot, TODAY, &World::now(), &BTreeMap::new(), &BTreeSet::new(), &BTreeSet::new())
        .sittings
        .into_iter()
        .map(|sitting| sitting.task)
        .collect();
    let first: BTreeSet<TaskId> = world.forecast().tasks.into_iter().filter(|(_, foreseen)| foreseen.done == Some(TODAY)).map(|(id, _)| id).collect();
    assert_eq!(first, planned);
}

#[test]
fn a_wait_is_begun_the_same_day_or_so_many_days_after_and_says_from_when() {
    let mut world = World::new();
    let order = world.task("Order part", Some(20));
    let fit = world.task("Fit it", Some(20));
    let test = world.task("Test it", Some(20));
    world.change(fit, |task| task.depends = [order].into());
    world.change(test, |task| task.depends = [fit].into());
    let found = world.forecast();
    assert_eq!([order, fit, test].map(|id| found.tasks[&id].done), [Some(TODAY); 3], "one after another in the one block");

    world.change(fit, |task| task.gaps = [(order, 5)].into());
    let found = world.forecast();
    assert_eq!(found.tasks[&fit].from, Some((date(2026, 5, 11), order)));
    assert_eq!(found.tasks[&test].done, Some(date(2026, 5, 11)));
    assert_eq!(
        found.holds(&world.snapshot, [order, fit, test].into_iter()),
        [Hold { task: test, after: Some((fit, 0)) }, Hold { task: fit, after: Some((order, 5)) }, Hold { task: order, after: None }]
    );
}

#[test]
fn a_gap_counts_from_the_day_what_it_waits_for_was_done() {
    let mut world = World::new();
    let order = world.task("Order part", Some(20));
    let fit = world.task("Fit it", Some(20));
    world.change(fit, |task| (task.depends, task.gaps) = ([order].into(), [(order, 5)].into()));
    let mut done = TaskCompletion::new(order, None);
    done.completed_at = date(2026, 5, 4).at(12, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap().timestamp();
    world.snapshot.completions.insert(done.id, done);
    assert!(world.snapshot.is_blocked(&world.snapshot.tasks[&fit], &World::now()));
    let ninth = date(2026, 5, 9).at(0, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap();
    assert!(!world.snapshot.is_blocked(&world.snapshot.tasks[&fit], &ninth));
    let found = world.forecast();
    assert_eq!((found.tasks[&fit].from, found.tasks[&fit].done), (Some((date(2026, 5, 9), order)), Some(date(2026, 5, 9))));
}

#[test]
fn a_task_is_done_once_all_beneath_it_are_and_what_waits_for_it_waits_for_them() {
    let mut world = World::new();
    let shed = world.task("Shed", Some(15));
    let roof = world.task("Roof", Some(60));
    let paint = world.task("Paint", Some(15));
    world.change(roof, |task| (task.parent_id, task.start) = (Some(shed), Some(Start::On(date(2026, 5, 12)))));
    world.change(paint, |task| task.depends = [shed].into());
    let found = world.forecast();
    assert_eq!((found.tasks[&shed].own, found.tasks[&shed].done), (Some(TODAY), Some(date(2026, 5, 12))));
    assert_eq!(found.tasks[&paint].done, Some(date(2026, 5, 13)));
    assert_eq!(found.all_done([shed, roof].into_iter()), Some(Some(date(2026, 5, 12))));
}

#[test]
fn what_repeats_takes_its_time_each_time_round_and_has_no_end() {
    let mut world = World::new();
    let report = world.task("Report", Some(90));
    let habit = world.task("Stretch", Some(30));
    world.change(habit, |task| {
        task.priority = Priority::P1;
        task.due = Some(Due { recurrence: Some(Recurrence { rrule: "FREQ=DAILY".to_owned(), from_completion: false }), ..Due::on(TODAY) });
    });
    let found = world.forecast();
    assert!(!found.tasks.contains_key(&habit));
    assert_eq!(found.tasks[&report].done, Some(date(2026, 5, 8)), "half an hour a day is the habit's");
}

#[test]
fn what_repeats_so_many_times_or_until_a_day_leaves_its_time_and_what_waits_for_it_once_it_is_over() {
    for (rule, over) in [("FREQ=DAILY;COUNT=2", 2), ("FREQ=DAILY;UNTIL=20260508T000000Z", 3)] {
        let mut world = World::new();
        let report = world.task("Report", Some(60));
        let course = world.task("Course", Some(60));
        let after = world.task("Write it up", Some(60));
        world.change(course, |task| {
            task.priority = Priority::P1;
            task.due = Some(Due { recurrence: Some(Recurrence { rrule: rule.to_owned(), from_completion: false }), ..Due::on(TODAY) });
        });
        world.change(after, |task| task.depends = [course].into());
        let on = |days: i64| TODAY.checked_add(jiff::Span::new().days(days)).unwrap();
        let found = world.forecast();
        assert_eq!(found.tasks[&report].done, Some(on(over)), "{rule}");
        assert_eq!(found.tasks[&after].done, Some(on(over + 1)), "{rule}");
    }
}

#[test]
fn a_block_that_takes_what_its_filter_finds_in_the_notes_takes_it_ahead_too() {
    let mut world = World::new();
    let id = *world.snapshot.series.keys().next().unwrap();
    let pay = world.task("Pay the plumber", Some(30));
    world.change(pay, |task| task.notes = "invoice 12".to_owned());
    let filters = [(id, Expr::Predicate(Predicate::Search("invoice".to_owned())))].into();
    assert_eq!(forecast(&world.snapshot, &World::now(), &filters).tasks[&pay].done, Some(TODAY));
}

#[test]
fn a_task_no_block_has_room_for_whole_beside_a_daily_one_is_done_in_parts_after_a_week() {
    let mut world = World::new();
    let report = world.task("Report", Some(60));
    let habit = world.task("Stretch", Some(30));
    world.change(habit, |task| {
        task.priority = Priority::P1;
        task.due = Some(Due { recurrence: Some(Recurrence { rrule: "FREQ=DAILY".to_owned(), from_completion: false }), ..Due::on(TODAY) });
    });
    assert_eq!(world.done(report), Some(date(2026, 5, 14)));
}

#[test]
fn what_no_block_has_room_for_or_waits_for_someday_is_never_foreseen() {
    let mut world = World::new();
    let someday = world.task("Learn to sail", Some(30));
    let boat = world.task("Buy a boat", Some(30));
    world.change(someday, |task| task.start = Some(Start::Someday));
    world.change(boat, |task| task.depends = [someday].into());
    let found = world.forecast();
    assert_eq!((found.tasks[&boat].done, found.tasks[&boat].from), (None, None));
    assert_eq!(found.holds(&world.snapshot, [boat].into_iter()), [Hold { task: boat, after: Some((someday, 0)) }, Hold { task: someday, after: None }]);
    assert_eq!(found.all_done([boat].into_iter()), Some(None));

    world.snapshot.series.clear();
    let report = world.task("Report", Some(30));
    assert_eq!(world.done(report), None);
}

#[test]
fn a_sitting_planned_already_is_worked_where_it_is() {
    let mut world = World::new();
    let work = world.snapshot.series.keys().copied().next().unwrap();
    let report = world.task("Report", Some(30));
    let block = world.snapshot.series[&work].reference(date(2026, 5, 6));
    let mut sitting = BlockAssignment::new(block, report, OrderKey::middle());
    sitting.planned_mins = Some(30);
    world.snapshot.assignments.insert(sitting.id, sitting);
    let email = world.task("Email", Some(40));
    let found = world.forecast();
    assert_eq!((found.tasks[&report].done, found.tasks[&email].done), (Some(TODAY), Some(date(2026, 5, 7))));
}

#[test]
fn an_hour_two_blocks_take_tasks_in_is_one_hour_for_tasks() {
    let mut world = World::new();
    world.daily("More work", BlockKind::Work, 9, 90);
    world.daily("Lunch", BlockKind::Break, 12, 60);
    let weeks = load(&world.snapshot, &World::now());
    assert_eq!((weeks[1].booked, weeks[1].for_tasks), (150 * 7, 90 * 7));
}

#[test]
fn a_weeks_load_is_what_is_booked_free_and_due_from_now_on() {
    let mut world = World::new();
    world.daily("Lunch", BlockKind::Break, 12, 60);
    let report = world.task("Report", Some(90));
    world.change(report, |task| task.due = Some(Due::on(date(2026, 5, 1))));
    let later = world.task("Later", None);
    world.change(later, |task| task.due = Some(Due::on(date(2026, 5, 12))));
    let weeks = load(&world.snapshot, &World::now());
    assert_eq!(weeks.len(), 4);
    let days = 5;
    assert_eq!((weeks[0].first, weeks[0].last), (TODAY, date(2026, 5, 10)));
    assert_eq!((weeks[0].booked, weeks[0].for_tasks, weeks[0].due), (120 * days, 60 * days, 90));
    assert_eq!((weeks[1].booked, weeks[1].due), (120 * 7, 30));
    let window = world.snapshot.settings.day_window;
    let day = u32::try_from((window.1 - window.0).total(jiff::Unit::Minute).unwrap() as i64).unwrap();
    assert_eq!(weeks[1].free, (day - 120) * 7);
}

/// How long it takes with a great deal to do, said rather than held to: `cargo test --release -- --ignored`.
#[test]
#[ignore = "a measurement"]
fn how_long_a_large_store_takes() {
    for tasks in [100, 500, 2000] {
        let mut world = World::new();
        world.daily("Afternoon", BlockKind::Work, 14, 120);
        world.daily("Evening", BlockKind::Work, 18, 60);
        for n in 0..300 {
            let mut series = BlockSeries::one_off(format!("Meeting {n}"), BlockKind::Event, TODAY, time(11, 0, 0, 0), 30).unwrap();
            (series.rrule, series.end_date) = (Some("FREQ=WEEKLY".to_owned()), None);
            world.snapshot.series.insert(series.id, series);
        }
        for n in 0..tasks {
            world.task(&format!("Task {n}"), Some(60));
        }
        let begun = std::time::Instant::now();
        let found = world.forecast();
        println!("{tasks} tasks: {:?}, {} left at the end", begun.elapsed(), found.tasks.values().filter(|f| f.done.is_none()).count());
    }
}
