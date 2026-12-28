//! The whole-day plan: each work block still to come given its best tasks until full.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::{date, time};
use lumenna_core::SeriesId;
use lumenna_core::dayplan::{UNESTIMATED_MINS, propose_day};
use lumenna_core::id::{ProjectId, TaskId};
use lumenna_core::model::{AssignmentStatus, BlockAssignment, BlockKind, BlockRef, BlockSeries, Priority, Project, Task};
use lumenna_core::order::OrderKey;
use lumenna_core::snapshot::Snapshot;

struct World {
    snapshot: Snapshot,
    project: ProjectId,
}

impl World {
    fn new() -> Self {
        let mut snapshot = Snapshot::default();
        let inbox = Project::inbox();
        let project = inbox.id;
        snapshot.projects.insert(inbox.id, inbox);
        Self { snapshot, project }
    }

    fn block(&mut self, title: &str, kind: BlockKind, h: i8, minutes: u32) -> SeriesId {
        let series = BlockSeries::one_off(title, kind, date(2026, 5, 6), time(h, 0, 0, 0), minutes).unwrap();
        let id = series.id;
        self.snapshot.series.insert(id, series);
        id
    }

    fn task(&mut self, title: &str, priority: u8, estimate: Option<u32>) -> TaskId {
        let mut task = Task::new(self.project, title, OrderKey::middle());
        task.priority = Priority::from_u8(priority);
        task.estimate_mins = estimate;
        let id = task.id;
        self.snapshot.tasks.insert(id, task);
        id
    }

    fn plan(&self, now: &str) -> lumenna_core::dayplan::DayProposal {
        let now = now.parse::<jiff::civil::DateTime>().unwrap().to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap();
        propose_day(&self.snapshot, date(2026, 5, 6), &now, &BTreeMap::new(), &BTreeSet::new(), &BTreeSet::new()).unwrap()
    }

    fn titles(&self, proposal: &lumenna_core::dayplan::DayProposal, block: SeriesId) -> Vec<String> {
        proposal
            .sittings
            .iter()
            .filter(|s| s.block == BlockRef::OneOff(block))
            .map(|s| self.snapshot.tasks[&s.task].title.clone())
            .collect()
    }
}

#[test]
fn each_block_takes_the_most_urgent_tasks_that_fit_and_a_task_goes_in_one_block() {
    let mut world = World::new();
    let morning = world.block("Morning", BlockKind::Work, 9, 60);
    let afternoon = world.block("Afternoon", BlockKind::Work, 14, 60);
    world.block("Lunch", BlockKind::Break, 12, 60);
    world.task("Report", 1, Some(45));
    world.task("Email", 2, Some(15));
    world.task("Filing", 4, Some(30));
    world.task("Big project", 1, Some(120));
    let proposal = world.plan("2026-05-06T08:00");
    assert_eq!(world.titles(&proposal, morning), ["Report", "Email"]);
    // Too long for any block, Big project takes the whole of the afternoon, not the quarter
    // hour the morning has left after Report.
    assert_eq!(world.titles(&proposal, afternoon), ["Big project"]);
    let part = proposal.sittings.iter().find(|s| s.block == BlockRef::OneOff(afternoon)).unwrap();
    assert_eq!((part.minutes, part.rest), (60, 120));
}

#[test]
fn a_task_without_an_estimate_is_planned_at_the_assumed_length_and_says_so() {
    let mut world = World::new();
    world.block("Morning", BlockKind::Work, 9, 60);
    world.task("Call", 1, None);
    let proposal = world.plan("2026-05-06T08:00");
    assert_eq!(proposal.sittings.len(), 1);
    assert!(proposal.sittings[0].assumed);
    assert_eq!(proposal.sittings[0].minutes, UNESTIMATED_MINS);
}

#[test]
fn only_the_time_still_to_come_is_planned() {
    let mut world = World::new();
    let morning = world.block("Morning", BlockKind::Work, 9, 60);
    world.task("Report", 1, Some(45));
    world.task("Email", 2, Some(15));
    // At 9:40, twenty minutes are left of Morning: Report gets them, as the part that fits.
    let proposal = world.plan("2026-05-06T09:40");
    assert_eq!(world.titles(&proposal, morning), ["Report"]);
    assert_eq!((proposal.sittings[0].minutes, proposal.sittings[0].rest), (20, 45));
}

#[test]
fn what_is_due_and_fits_in_part_is_named_with_what_is_short() {
    let mut world = World::new();
    world.block("Morning", BlockKind::Work, 9, 30);
    let due = world.task("Tax return", 1, Some(90));
    world.snapshot.tasks.get_mut(&due).unwrap().due = Some(lumenna_core::model::Due::on(date(2026, 5, 6)));
    let proposal = world.plan("2026-05-06T08:00");
    assert_eq!(proposal.sittings[0].minutes, 30);
    assert!(proposal.unfit.is_empty());
    assert_eq!(proposal.short, [(due, 60)]);
}

#[test]
fn what_is_due_and_fits_nowhere_is_named() {
    let mut world = World::new();
    world.block("Morning", BlockKind::Work, 9, 30);
    let first = world.task("Report", 1, Some(30));
    world.snapshot.tasks.get_mut(&first).unwrap().due = Some(lumenna_core::model::Due::on(date(2026, 5, 6)));
    let due = world.task("Tax return", 2, Some(90));
    world.snapshot.tasks.get_mut(&due).unwrap().due = Some(lumenna_core::model::Due::on(date(2026, 5, 6)));
    let proposal = world.plan("2026-05-06T08:00");
    assert_eq!(proposal.unfit, [due]);
}

#[test]
fn a_task_in_sittings_gets_one_sitting_a_day_of_its_length_even_where_more_would_fit() {
    let mut world = World::new();
    let morning = world.block("Morning", BlockKind::Work, 9, 120);
    let afternoon = world.block("Afternoon", BlockKind::Work, 14, 120);
    let essay = world.task("Essay", 1, Some(180));
    world.snapshot.tasks.get_mut(&essay).unwrap().sitting_mins = Some(45);
    let proposal = world.plan("2026-05-06T08:00");
    assert_eq!(world.titles(&proposal, morning), ["Essay"]);
    assert!(world.titles(&proposal, afternoon).is_empty());
    assert_eq!((proposal.sittings[0].minutes, proposal.sittings[0].rest), (45, 180));
}

#[test]
fn a_task_in_sittings_due_too_soon_for_one_a_day_gets_more_today() {
    let mut world = World::new();
    world.block("Morning", BlockKind::Work, 9, 60);
    world.block("Afternoon", BlockKind::Work, 14, 60);
    world.block("Evening", BlockKind::Work, 19, 60);
    let essay = world.task("Essay", 1, Some(180));
    world.snapshot.tasks.get_mut(&essay).unwrap().sitting_mins = Some(45);
    // Four sittings to go and due tomorrow: three today, one tomorrow.
    world.snapshot.tasks.get_mut(&essay).unwrap().due = Some(lumenna_core::model::Due::on(date(2026, 5, 7)));
    let proposal = world.plan("2026-05-06T08:00");
    let lengths: Vec<(u32, u32)> = proposal.sittings.iter().map(|s| (s.minutes, s.sitting)).collect();
    assert_eq!(lengths, [(45, 1), (45, 2), (45, 3)]);
}

impl World {
    /// A sitting of `task` in the one-off `block`, as it stands: `status`, `worked` minutes in.
    fn sitting(&mut self, task: TaskId, block: SeriesId, status: AssignmentStatus, worked: u32) {
        let mut sitting = BlockAssignment::new(BlockRef::OneOff(block), task, OrderKey::middle());
        sitting.status = status;
        sitting.accumulated_mins = worked;
        self.snapshot.assignments.insert(sitting.id, sitting);
    }
}

#[test]
fn a_task_worked_earlier_today_and_still_open_is_planned_again_for_what_is_left_of_its_estimate() {
    let mut world = World::new();
    let morning = world.block("Morning", BlockKind::Work, 9, 60);
    let afternoon = world.block("Afternoon", BlockKind::Work, 14, 60);
    let essay = world.task("Essay", 1, Some(90));
    world.sitting(essay, morning, AssignmentStatus::Worked, 50);
    let proposal = world.plan("2026-05-06T12:00");
    assert_eq!(world.titles(&proposal, afternoon), ["Essay"]);
    let sitting = &proposal.sittings[0];
    assert_eq!((sitting.minutes, sitting.spent, sitting.assumed), (40, 50, false));
}

#[test]
fn a_task_with_a_sitting_still_to_come_that_day_is_not_planned_twice() {
    let mut world = World::new();
    world.block("Morning", BlockKind::Work, 9, 60);
    let afternoon = world.block("Afternoon", BlockKind::Work, 14, 60);
    let essay = world.task("Essay", 1, Some(30));
    world.sitting(essay, afternoon, AssignmentStatus::Planned, 0);
    assert!(world.plan("2026-05-06T08:00").sittings.is_empty());
}

#[test]
fn a_task_past_its_estimate_is_planned_at_the_assumed_length_and_says_so() {
    let mut world = World::new();
    let morning = world.block("Morning", BlockKind::Work, 9, 60);
    world.block("Afternoon", BlockKind::Work, 14, 60);
    let essay = world.task("Essay", 1, Some(30));
    world.sitting(essay, morning, AssignmentStatus::Worked, 45);
    let proposal = world.plan("2026-05-06T12:00");
    assert_eq!(proposal.sittings.len(), 1);
    assert!(proposal.sittings[0].assumed);
    assert_eq!(proposal.sittings[0].minutes, UNESTIMATED_MINS);
}

#[test]
fn a_task_starting_later_or_someday_is_not_planned_and_one_starting_today_is() {
    let mut world = World::new();
    let morning = world.block("Morning", BlockKind::Work, 9, 120);
    let later = world.task("Later", 1, Some(30));
    let someday = world.task("Someday", 1, Some(30));
    let today = world.task("Today", 2, Some(30));
    world.snapshot.tasks.get_mut(&later).unwrap().start = Some(lumenna_core::model::Start::On(date(2026, 5, 7)));
    world.snapshot.tasks.get_mut(&someday).unwrap().start = Some(lumenna_core::model::Start::Someday);
    world.snapshot.tasks.get_mut(&today).unwrap().start = Some(lumenna_core::model::Start::On(date(2026, 5, 6)));
    let proposal = world.plan("2026-05-06T08:00");
    assert_eq!(world.titles(&proposal, morning), ["Today"]);
}

#[test]
fn a_deadline_today_is_named_when_nothing_has_room_for_it() {
    let mut world = World::new();
    world.block("Morning", BlockKind::Work, 9, 30);
    world.task("Filler", 1, Some(30));
    let report = world.task("Report", 4, Some(60));
    world.snapshot.tasks.get_mut(&report).unwrap().deadline = Some(date(2026, 5, 6));
    let proposal = world.plan("2026-05-06T08:00");
    assert!(proposal.unfit.contains(&report) || proposal.short.iter().any(|(id, _)| *id == report), "{proposal:?}");
}

#[test]
fn a_task_whose_sitting_earlier_today_was_missed_is_planned_again() {
    let mut world = World::new();
    let morning = world.block("Morning", BlockKind::Work, 9, 60);
    let afternoon = world.block("Afternoon", BlockKind::Work, 15, 60);
    let tax = world.task("Tax return", 1, Some(30));
    world.sitting(tax, morning, AssignmentStatus::Planned, 0);
    assert!(world.plan("2026-05-06T09:30").sittings.is_empty(), "its block is still going");
    let proposal = world.plan("2026-05-06T14:00");
    assert_eq!(world.titles(&proposal, afternoon), ["Tax return"]);
}

#[test]
fn a_task_in_a_block_deleted_or_cancelled_today_is_planned_elsewhere() {
    use lumenna_core::model::{BlockException, ExceptionAction};
    let day = date(2026, 5, 6);
    let mut world = World::new();
    let gone = world.block("Gone", BlockKind::Work, 13, 60);
    let off = world.block("Off", BlockKind::Work, 14, 60);
    let afternoon = world.block("Afternoon", BlockKind::Work, 15, 60);
    world.snapshot.series.get_mut(&off).unwrap().rrule = Some("FREQ=DAILY".to_owned());
    let (report, email) = (world.task("Report", 1, Some(30)), world.task("Email", 2, Some(30)));
    world.sitting(report, gone, AssignmentStatus::Planned, 0);
    let sitting = BlockAssignment::new(BlockRef::Occurrence(off, day), email, OrderKey::middle());
    world.snapshot.assignments.insert(sitting.id, sitting);
    let now = day.at(8, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap();
    let unassigned = |world: &World, task| {
        let facts = world.snapshot.facts();
        !facts.has_sitting_ahead(task, &now) && !facts.is_assigned_on(task, day)
    };
    assert!(world.plan("2026-05-06T08:00").sittings.is_empty());
    assert!(!unassigned(&world, report) && !unassigned(&world, email));

    world.snapshot.series.get_mut(&gone).unwrap().deleted_at = Some(now.timestamp());
    let cancelled = BlockException { series_id: off, original_date: day, action: ExceptionAction::Cancelled };
    world.snapshot.exceptions.insert((off, day), cancelled);
    let proposal = world.plan("2026-05-06T08:00");
    assert_eq!(world.titles(&proposal, afternoon), ["Report", "Email"]);
    assert!(unassigned(&world, report) && unassigned(&world, email));
}

#[test]
fn the_time_a_blocks_sittings_take_is_counted_once_when_saying_whether_a_task_fits() {
    use lumenna_core::suggestions::Reason;
    let mut world = World::new();
    let morning = world.block("Morning", BlockKind::Work, 9, 120);
    let email = world.task("Email", 1, Some(60));
    world.sitting(email, morning, AssignmentStatus::Planned, 0);
    world.task("Report", 2, Some(45));
    let proposal = world.plan("2026-05-06T08:00");
    let reasons = &proposal.sittings[0].reasons;
    assert!(reasons.contains(&Reason::Fits { estimate: 45, remaining: 60 }), "{reasons:?}");
}

#[test]
fn a_task_waiting_for_another_is_not_planned_even_where_waiting_weighs_nothing() {
    let mut world = World::new();
    let morning = world.block("Morning", BlockKind::Work, 9, 120);
    let first = world.task("First", 1, Some(30));
    let second = world.task("Second", 1, Some(30));
    world.snapshot.tasks.get_mut(&second).unwrap().depends.insert(first);
    world.snapshot.settings.urgency.blocked = 0.0;
    let proposal = world.plan("2026-05-06T08:00");
    assert_eq!(world.titles(&proposal, morning), ["First"]);
}

#[test]
fn a_bigger_block_that_does_not_take_a_task_does_not_keep_it_out_of_the_one_that_does() {
    use lumenna_core::filter::{Expr, Predicate};
    let mut world = World::new();
    let morning = world.block("Morning", BlockKind::Work, 9, 30);
    let calls = world.block("Calls", BlockKind::Work, 14, 60);
    let essay = world.task("Essay", 1, Some(90));
    let day = date(2026, 5, 6);
    world.snapshot.tasks.get_mut(&essay).unwrap().due = Some(lumenna_core::model::Due::on(day));
    let now = day.at(8, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap();
    let filters = BTreeMap::from([(calls, Expr::Predicate(Predicate::Search("call".to_owned())))]);
    let none = BTreeSet::new();
    let proposal = propose_day(&world.snapshot, day, &now, &filters, &BTreeSet::new(), &none).unwrap();
    assert_eq!(world.titles(&proposal, morning), ["Essay"]);
    assert_eq!(proposal.short, [(essay, 60)]);
    // One turned down in the bigger block is out of it the same way.
    let declined = BTreeSet::from([(essay, calls)]);
    let proposal = propose_day(&world.snapshot, day, &now, &BTreeMap::new(), &BTreeSet::new(), &declined).unwrap();
    assert_eq!(world.titles(&proposal, morning), ["Essay"]);
}

#[test]
fn a_block_the_clocks_change_in_has_the_time_left_that_its_end_reminder_says() {
    let mut world = World::new();
    let zone = jiff::tz::TimeZone::get("America/New_York").unwrap();
    let mut left = |day: jiff::civil::Date, start: jiff::civil::Time, now: &str| {
        let night = world.block("Night", BlockKind::Work, 2, 60);
        let block = world.snapshot.series.get_mut(&night).unwrap();
        (block.start_date, block.end_date, block.start_time) = (day, Some(day), start);
        let task = world.task("Long", 1, Some(300));
        let now = now.parse::<jiff::Timestamp>().unwrap().to_zoned_datetime(zone.clone());
        let none = BTreeSet::new();
        let proposal = propose_day(&world.snapshot, day, &now, &BTreeMap::new(), &none, &BTreeSet::new()).unwrap();
        world.snapshot.series.remove(&night);
        world.snapshot.tasks.remove(&task);
        proposal.sittings.first().map(|s| s.minutes)
    };
    // 2:30 is skipped on 8 March, so the block runs 3:30 to 4:30: at 3:45, 45 minutes are left.
    assert_eq!(left(date(2026, 3, 8), time(2, 30, 0, 0), "2026-03-08T07:45:00Z"), Some(45));
    // 1:30 comes twice on 1 November, the first being the block's: at the second 1:45, it is over.
    assert_eq!(left(date(2026, 11, 1), time(1, 30, 0, 0), "2026-11-01T06:45:00Z"), None);
}

#[test]
fn a_timer_running_in_the_block_leaves_as_much_of_it_free_as_its_sitting_has_still_to_run() {
    let mut world = World::new();
    let morning = world.block("Morning", BlockKind::Work, 9, 120);
    let essay = world.task("Essay", 1, Some(60));
    let mut sitting = BlockAssignment::new(BlockRef::OneOff(morning), essay, OrderKey::middle());
    sitting.start("2026-05-06T09:30:00Z".parse().unwrap());
    world.snapshot.assignments.insert(sitting.id, sitting);
    world.task("Email", 2, Some(30));
    // At 10:15 the block has 45 minutes left and the essay 15.
    assert_eq!(world.titles(&world.plan("2026-05-06T10:15"), morning), ["Email"]);
}
