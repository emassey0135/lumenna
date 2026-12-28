//! The filter language's meaning and its readback.

use jiff::civil::{date, time};
use jiff::ZonedDateTime;
use lumenna_core::filter::{Context, DueFilter, Expr, NameKind, Predicate};
use lumenna_core::id::{ProjectId, TaskId};
use lumenna_core::model::{
    BlockAssignment, BlockKind, BlockRef, BlockSeries, Due, Label, Priority, Project, Task,
    TaskCompletion,
};
use lumenna_core::order::OrderKey;
use lumenna_core::snapshot::Snapshot;
use lumenna_core::state::State;

/// Wednesday 2026-05-06, mid-afternoon.
fn now() -> ZonedDateTime {
    date(2026, 5, 6).at(14, 30, 0, 0).in_tz("America/New_York").unwrap()
}

struct World {
    snapshot: Snapshot,
    inbox: ProjectId,
    work: ProjectId,
    backend: ProjectId,
}

impl World {
    fn new() -> Self {
        let mut snapshot = Snapshot::default();
        let inbox = Project::inbox();
        let work = Project::new("Work", OrderKey::middle());
        let mut backend = Project::new("Backend", OrderKey::middle());
        backend.parent_id = Some(work.id);
        let (inbox_id, work_id, backend_id) = (inbox.id, work.id, backend.id);
        for p in [inbox, work, backend] {
            snapshot.projects.insert(p.id, p);
        }
        for name in ["laptop", "waiting"] {
            let label = Label::new(name, OrderKey::middle());
            snapshot.labels.insert(label.id, label);
        }
        Self { snapshot, inbox: inbox_id, work: work_id, backend: backend_id }
    }

    fn add(&mut self, project: ProjectId, title: &str) -> TaskId {
        let task = Task::new(project, title, OrderKey::middle());
        let id = task.id;
        self.snapshot.tasks.insert(id, task);
        id
    }

    fn label(&mut self, task: TaskId, name: &str) {
        let id = self.snapshot.label_by_name(name).unwrap().id;
        self.snapshot.tasks.get_mut(&task).unwrap().labels.insert(id);
    }

    fn titles(&self, expr: &Expr) -> Vec<String> {
        let now = now();
        let cx = Context::new(&self.snapshot, &now);
        expr.select(&cx).into_iter().map(|t| t.title.clone()).collect()
    }
}

/// Expected titles, so assertions read as the list they are.
fn expect(titles: &[&str]) -> Vec<String> {
    titles.iter().map(|s| (*s).to_owned()).collect()
}

fn project(name: &str) -> Expr {
    Expr::Predicate(Predicate::Project { name: name.to_owned(), include_descendants: false })
}

fn under(name: &str) -> Expr {
    Expr::Predicate(Predicate::Project { name: name.to_owned(), include_descendants: true })
}

fn label(name: &str) -> Expr {
    Expr::Predicate(Predicate::Label(name.to_owned()))
}

fn state(s: State) -> Expr {
    Expr::Predicate(Predicate::State(s))
}

// ---------------------------------------------------------------------------------------
// Predicates
// ---------------------------------------------------------------------------------------

#[test]
fn an_empty_query_matches_everything() {
    let mut world = World::new();
    world.add(world.inbox, "a");
    world.add(world.work, "b");
    assert_eq!(world.titles(&Expr::All).len(), 2);
}

#[test]
fn a_single_hash_matches_exactly_that_project() {
    let mut world = World::new();
    world.add(world.work, "in work");
    world.add(world.backend, "in backend");
    assert_eq!(world.titles(&project("Work")), expect(&["in work"]));
}

#[test]
fn a_double_hash_matches_the_whole_subtree_to_any_depth() {
    let mut world = World::new();
    let deep = Project::new("Deep", OrderKey::middle());
    let deep_id = deep.id;
    world.snapshot.projects.insert(deep.id, deep);
    world.snapshot.projects.get_mut(&deep_id).unwrap().parent_id = Some(world.backend);

    world.add(world.work, "in work");
    world.add(world.backend, "in backend");
    world.add(deep_id, "three levels down");
    world.add(world.inbox, "elsewhere");

    let mut found = world.titles(&under("Work"));
    found.sort_unstable();
    assert_eq!(found, expect(&["in backend", "in work", "three levels down"]));
}

#[test]
fn project_names_match_without_regard_to_case() {
    let mut world = World::new();
    world.add(world.work, "t");
    assert_eq!(world.titles(&project("work")).len(), 1);
    assert_eq!(world.titles(&project("WORK")).len(), 1);
}

#[test]
fn an_unknown_project_matches_nothing_rather_than_everything() {
    let mut world = World::new();
    world.add(world.work, "t");
    assert!(world.titles(&project("Nonexistent")).is_empty());
}

#[test]
fn a_project_cycle_does_not_hang_the_closure_walk() {
    // Cycle repair should have run, but a filter that hangs takes the UI with it.
    let mut world = World::new();
    world.snapshot.projects.get_mut(&world.work).unwrap().parent_id = Some(world.backend);
    world.add(world.backend, "t");
    assert!(world.titles(&under("Work")).len() <= 1);
}

#[test]
fn labels_and_priorities_select() {
    let mut world = World::new();
    let a = world.add(world.work, "labelled");
    world.add(world.work, "bare");
    world.label(a, "laptop");
    world.snapshot.tasks.get_mut(&a).unwrap().priority = Priority::P1;

    assert_eq!(world.titles(&label("laptop")), expect(&["labelled"]));
    assert_eq!(world.titles(&Expr::Predicate(Predicate::Priority(Priority::P1))), expect(&["labelled"]));
    assert_eq!(world.titles(&Expr::Predicate(Predicate::Priority(Priority::P4))), expect(&["bare"]));
}

#[test]
fn free_text_searches_titles_and_notes() {
    let mut world = World::new();
    let a = world.add(world.work, "Pay the INVOICE");
    let b = world.add(world.work, "Something else");
    world.snapshot.tasks.get_mut(&b).unwrap().notes = "mentions invoice in the body".to_owned();
    world.add(world.work, "unrelated");

    let mut found = world.titles(&Expr::Predicate(Predicate::Search("invoice".to_owned())));
    found.sort_unstable();
    assert_eq!(found, expect(&["Pay the INVOICE", "Something else"]));
    assert!(world.snapshot.tasks.contains_key(&a));
}

#[test]
fn due_filters_cover_the_shapes_people_ask_for() {
    let mut world = World::new();
    let cases = [
        ("yesterday", date(2026, 5, 5)),
        ("today", date(2026, 5, 6)),
        ("in three days", date(2026, 5, 9)),
        ("next month", date(2026, 6, 20)),
    ];
    for (title, on) in cases {
        let id = world.add(world.work, title);
        world.snapshot.tasks.get_mut(&id).unwrap().due = Some(Due::on(on));
    }

    let due = |f| Expr::Predicate(Predicate::Due(f));
    assert_eq!(world.titles(&due(DueFilter::Today)), expect(&["today"]));

    let mut within = world.titles(&due(DueFilter::Within { days: 7 }));
    within.sort_unstable();
    assert_eq!(within, expect(&["in three days", "today"]));

    let mut before = world.titles(&due(DueFilter::Before(lumenna_core::time::DateSpec::Today)));
    before.sort_unstable();
    assert_eq!(before, expect(&["yesterday"]));

    let after = world.titles(&due(DueFilter::After(lumenna_core::time::DateSpec::Today)));
    let mut after = after;
    after.sort_unstable();
    assert_eq!(after, expect(&["in three days", "next month"]));
}

#[test]
fn a_task_with_no_due_date_satisfies_no_due_condition() {
    let mut world = World::new();
    world.add(world.work, "undated");
    let due = |f| Expr::Predicate(Predicate::Due(f));
    assert!(world.titles(&due(DueFilter::Today)).is_empty());
    assert!(world.titles(&due(DueFilter::Within { days: 30 })).is_empty());
    // Selecting for the absence is a state, not a date condition.
    assert_eq!(world.titles(&state(State::NoDate)), expect(&["undated"]));
}

#[test]
fn assignment_matches_a_recurring_occurrence_and_a_one_off_alike() {
    let mut world = World::new();
    let recurring_task = world.add(world.work, "in a recurring block");
    let one_off_task = world.add(world.work, "in a one-off block");
    world.add(world.work, "unassigned");

    let series = BlockSeries {
        rrule: Some("FREQ=DAILY".to_owned()),
        end_date: None,
        ..BlockSeries::one_off("Focus", BlockKind::Work, date(2026, 5, 1), time(9, 0, 0, 0), 60)
            .unwrap()
    };
    let one_off = BlockSeries::one_off(
        "Dentist",
        BlockKind::Event,
        date(2026, 5, 6),
        time(11, 0, 0, 0),
        60,
    )
    .unwrap();

    let a = BlockAssignment::new(
        BlockRef::Occurrence(series.id, date(2026, 5, 6)),
        recurring_task,
        OrderKey::middle(),
    );
    let b = BlockAssignment::new(BlockRef::OneOff(one_off.id), one_off_task, OrderKey::middle());
    world.snapshot.series.insert(series.id, series);
    world.snapshot.series.insert(one_off.id, one_off);
    world.snapshot.assignments.insert(a.id, a);
    world.snapshot.assignments.insert(b.id, b);

    let assigned_today =
        Expr::Predicate(Predicate::Assigned(lumenna_core::time::DateSpec::Today));
    let mut found = world.titles(&assigned_today);
    found.sort_unstable();
    assert_eq!(found, expect(&["in a one-off block", "in a recurring block"]));
    assert_eq!(world.titles(&state(State::Unassigned)), expect(&["unassigned"]));
}

// ---------------------------------------------------------------------------------------
// Booleans and list defaults
// ---------------------------------------------------------------------------------------

#[test]
fn the_canonical_query_composes_correctly() {
    // #work & (p1 | overdue) & !@waiting
    let mut world = World::new();
    let keep = world.add(world.work, "p1 in work");
    world.snapshot.tasks.get_mut(&keep).unwrap().priority = Priority::P1;

    let overdue = world.add(world.work, "overdue in work");
    world.snapshot.tasks.get_mut(&overdue).unwrap().due = Some(Due::on(date(2026, 1, 1)));

    let waiting = world.add(world.work, "p1 but waiting");
    world.snapshot.tasks.get_mut(&waiting).unwrap().priority = Priority::P1;
    world.label(waiting, "waiting");

    world.add(world.work, "ordinary work task");
    let elsewhere = world.add(world.inbox, "p1 elsewhere");
    world.snapshot.tasks.get_mut(&elsewhere).unwrap().priority = Priority::P1;

    let query = Expr::And(vec![
        project("Work"),
        Expr::Or(vec![
            Expr::Predicate(Predicate::Priority(Priority::P1)),
            state(State::Overdue),
        ]),
        Expr::Not(Box::new(label("waiting"))),
    ]);

    let mut found = world.titles(&query);
    found.sort_unstable();
    assert_eq!(found, expect(&["overdue in work", "p1 in work"]));
}

#[test]
fn completed_and_trashed_tasks_stay_out_unless_asked_for() {
    let mut world = World::new();
    let done = world.add(world.work, "finished");
    let gone = world.add(world.work, "trashed");
    world.add(world.work, "live");

    let completion = TaskCompletion::new(done, None);
    world.snapshot.completions.insert(completion.id, completion);
    world.snapshot.tasks.get_mut(&gone).unwrap().deleted_at = Some(lumenna_core::time::now());

    assert_eq!(world.titles(&Expr::All), expect(&["live"]));
    assert_eq!(world.titles(&state(State::Completed)), expect(&["finished"]));
    assert_eq!(world.titles(&state(State::Deleted)), expect(&["trashed"]));
}

#[test]
fn mentioning_a_state_under_a_negation_still_opts_in() {
    // `!completed` is a review query, and it has to reach the completed tasks to exclude
    // them — otherwise the default filter would silently do the work and the negation would
    // look like it had no effect.
    let mut world = World::new();
    let done = world.add(world.work, "finished");
    world.add(world.work, "live");
    let completion = TaskCompletion::new(done, None);
    world.snapshot.completions.insert(completion.id, completion);

    let query = Expr::Not(Box::new(state(State::Completed)));
    assert!(query.mentions(State::Completed));
    assert_eq!(world.titles(&query), expect(&["live"]));
}

#[test]
fn results_come_out_in_a_stable_order() {
    let mut world = World::new();
    let mut order = OrderKey::middle();
    for title in ["first", "second", "third"] {
        let mut task = Task::new(world.work, title, order.clone());
        order = OrderKey::after(&order);
        task.priority = Priority::P1;
        world.snapshot.tasks.insert(task.id, task);
    }
    assert_eq!(world.titles(&Expr::All), expect(&["first", "second", "third"]));
}

// ---------------------------------------------------------------------------------------
// Resolution and readback
// ---------------------------------------------------------------------------------------

#[test]
fn unknown_names_are_reported_with_the_nearest_match() {
    let world = World::new();
    let query = Expr::And(vec![project("Wrok"), label("lapto"), label("laptop")]);
    let found = query.unresolved(&world.snapshot);

    assert_eq!(found.len(), 2, "the real label is not reported");
    assert_eq!(found[0].kind, NameKind::Project);
    assert_eq!(found[0].name, "Wrok");
    assert_eq!(found[0].suggestion.as_deref(), Some("Work"));
    assert_eq!(found[1].kind, NameKind::Label);
    assert_eq!(found[1].suggestion.as_deref(), Some("laptop"));
    assert_eq!(found[0].kind.noun(), "project");
    assert_eq!(found[1].kind.noun(), "label");
}

#[test]
fn a_query_reads_back_as_a_sentence() {
    // A mis-parsed filter shows wrong results silently, and wrong results are invisible. The
    // readback is the only way to notice.
    let query = Expr::And(vec![
        project("Work"),
        Expr::Or(vec![
            Expr::Predicate(Predicate::Priority(Priority::P1)),
            state(State::Overdue),
        ]),
        Expr::Not(Box::new(label("waiting"))),
    ]);
    assert_eq!(
        query.describe(),
        "tasks in Work, and either priority 1 or overdue, and not labelled waiting"
    );
}

#[test]
fn every_predicate_shape_reads_back() {
    assert_eq!(Expr::All.describe(), "all tasks");
    assert_eq!(under("Work").describe(), "tasks in Work or anything under it");
    assert_eq!(
        Expr::Predicate(Predicate::Due(DueFilter::Within { days: 7 })).describe(),
        "tasks due within 7 days"
    );
    assert_eq!(
        Expr::Predicate(Predicate::Due(DueFilter::Within { days: 1 })).describe(),
        "tasks due within 1 day"
    );
    assert_eq!(
        Expr::Predicate(Predicate::Due(DueFilter::Before(lumenna_core::time::DateSpec::Weekday {
            day: jiff::civil::Weekday::Friday,
            which: lumenna_core::time::Which::Next,
        })))
        .describe(),
        "tasks due before next Friday"
    );
    assert_eq!(
        Expr::Predicate(Predicate::Search("invoice".to_owned())).describe(),
        "tasks matching \"invoice\""
    );
    assert_eq!(state(State::NoEstimate).describe(), "tasks no estimate");
}

#[test]
fn energy_selects_what_the_person_rated_and_an_unrated_task_only_by_having_none() {
    use lumenna_core::energy::Energy;
    let mut world = World::new();
    for (title, energy) in [("Report", Some(Energy::High)), ("Email", Some(Energy::Medium)), ("Filing", Some(Energy::Low)), ("Call", None)] {
        let id = world.add(world.work, title);
        world.snapshot.tasks.get_mut(&id).unwrap().energy = energy;
    }
    let energy = |level| Expr::Predicate(Predicate::Energy(level));
    assert_eq!(world.titles(&energy(Some(Energy::High))), expect(&["Report"]));
    assert_eq!(world.titles(&energy(Some(Energy::Medium))), expect(&["Email"]), "unrated is no rating of medium");
    assert_eq!(world.titles(&energy(None)), expect(&["Call"]));
}

#[test]
fn every_state_is_selectable_and_describable() {
    // The rule: adding a computed state means adding a State variant, and anything a
    // filter can select on is something a screen reader can announce. This fails loudly if
    // the two lists ever drift.
    let world = World::new();
    let now = now();
    let cx = Context::new(&world.snapshot, &now);
    for s in State::ALL {
        let expr = state(*s);
        assert_eq!(State::from_keyword(s.keyword()), Some(*s));
        assert!(!expr.describe().is_empty());
        let _ = expr.select(&cx);
    }
}

#[test]
fn a_task_whose_parent_was_filtered_out_nests_under_its_grandparent() {
    let mut world = World::new();
    let release = world.add(world.work, "Ship release");
    let notes = world.add(world.work, "Write notes");
    let proofread = world.add(world.work, "Proofread");
    world.snapshot.tasks.get_mut(&notes).unwrap().parent_id = Some(release);
    world.snapshot.tasks.get_mut(&proofread).unwrap().parent_id = Some(notes);
    for id in [release, proofread] {
        world.snapshot.tasks.get_mut(&id).unwrap().priority = Priority::P1;
    }

    let now = now();
    let cx = Context::new(&world.snapshot, &now);
    let rows = world.snapshot.task_rows(&Expr::Predicate(Predicate::Priority(Priority::P1)), &cx);
    let shape: Vec<(&str, u32)> = rows.iter().map(|r| (r.title.as_str(), r.depth)).collect();
    assert_eq!(shape, vec![("Ship release", 0), ("Proofread", 1)]);
}

#[test]
fn a_negation_of_several_conditions_reads_back_apart_from_one_of_one() {
    let p1 = || Expr::Predicate(Predicate::Priority(Priority::P1));
    let whole = Expr::Not(Box::new(Expr::And(vec![p1(), state(State::Overdue)])));
    let first = Expr::And(vec![Expr::Not(Box::new(p1())), state(State::Overdue)]);
    assert_eq!(whole.describe(), "tasks not both priority 1 and overdue");
    assert_eq!(first.describe(), "tasks not priority 1, and overdue");
    assert_eq!(Expr::Not(Box::new(Expr::Or(vec![p1(), state(State::Overdue)]))).describe(), "tasks neither priority 1 nor overdue");
}

#[test]
fn assigned_next_week_follows_the_week_start_setting() {
    let mut world = World::new();
    let task = world.add(world.work, "planned for Sunday");
    // Wednesday 6 May: next week starts Sunday 10 May, or Monday 11 May.
    let sunday = BlockSeries::one_off("Plan", BlockKind::Work, date(2026, 5, 10), time(9, 0, 0, 0), 60).unwrap();
    let sitting = BlockAssignment::new(BlockRef::OneOff(sunday.id), task, OrderKey::middle());
    world.snapshot.series.insert(sunday.id, sunday);
    world.snapshot.assignments.insert(sitting.id, sitting);
    let next_week = Expr::Predicate(Predicate::Assigned(lumenna_core::time::DateSpec::WeekStart { weeks: 1 }));
    assert!(world.titles(&next_week).is_empty());
    world.snapshot.settings.week_start = jiff::civil::Weekday::Sunday;
    assert_eq!(world.titles(&next_week), expect(&["planned for Sunday"]));
}

#[test]
fn a_window_further_than_any_date_matches_nothing_rather_than_panicking() {
    let mut world = World::new();
    let task = world.add(world.work, "due");
    world.snapshot.tasks.get_mut(&task).unwrap().due = Some(Due::on(date(2026, 5, 7)));
    for days in [i64::MAX, i64::MIN, 99_999_999] {
        assert!(world.titles(&Expr::Predicate(Predicate::Due(DueFilter::Within { days }))).is_empty());
    }
}

#[test]
fn a_name_is_found_whatever_its_case_beyond_ascii() {
    let mut world = World::new();
    let ecole = Project::new("École", OrderKey::middle());
    world.snapshot.projects.insert(ecole.id, ecole);
    assert!(world.snapshot.project_by_name("école").is_some());
    assert!(world.snapshot.label_by_name("LAPTOP").is_some());
}

#[test]
fn a_task_not_yet_started_or_someday_is_listed_only_when_the_query_asks_for_it() {
    let mut world = World::new();
    let later = world.add(world.inbox, "later");
    let someday = world.add(world.inbox, "someday");
    let started = world.add(world.inbox, "started");
    world.add(world.inbox, "plain");
    world.snapshot.tasks.get_mut(&later).unwrap().start = Some(lumenna_core::model::Start::On(date(2026, 5, 11)));
    world.snapshot.tasks.get_mut(&someday).unwrap().start = Some(lumenna_core::model::Start::Someday);
    world.snapshot.tasks.get_mut(&started).unwrap().start = Some(lumenna_core::model::Start::On(date(2026, 5, 6)));
    let mut all = world.titles(&Expr::All);
    all.sort();
    assert_eq!(all, expect(&["plain", "started"]), "a start come is started");
    assert_eq!(world.titles(&Expr::Predicate(Predicate::State(State::Someday))), expect(&["someday"]));
    assert_eq!(world.titles(&Expr::Predicate(Predicate::State(State::Later))), expect(&["later"]));
    let starts = Expr::Predicate(Predicate::Starts(DueFilter::After(lumenna_core::time::DateSpec::Today)));
    assert_eq!(world.titles(&starts), expect(&["later"]), "asking about the start asks for what starts later");
    let now = now();
    let cx = Context::new(&world.snapshot, &now);
    assert_eq!(Expr::All.select_shown(&cx, true).len(), 4, "a project's own listing keeps them");
}

#[test]
fn a_deadline_passed_is_overdue_and_counts_toward_urgency() {
    let mut world = World::new();
    let id = world.add(world.inbox, "report");
    let plain = world.add(world.inbox, "plain");
    world.snapshot.tasks.get_mut(&id).unwrap().deadline = Some(date(2026, 5, 5));
    assert_eq!(world.titles(&Expr::Predicate(Predicate::State(State::Overdue))), expect(&["report"]));
    let now = now();
    let facts = world.snapshot.facts();
    let score = |id| lumenna_core::urgency::urgency(&world.snapshot, &facts, &world.snapshot.tasks[&id], &now, &world.snapshot.settings.urgency).score;
    assert!(score(id) > score(plain));
}

#[test]
fn a_name_two_devices_each_made_matches_what_either_holds() {
    let mut world = World::new();
    let mut tasks = Vec::new();
    for title in ["one", "two"] {
        let label = lumenna_core::model::Label::new("shopping", OrderKey::middle());
        let project = Project::new("House", OrderKey::middle());
        let task = world.add(project.id, title);
        world.snapshot.tasks.get_mut(&task).unwrap().labels.insert(label.id);
        world.snapshot.labels.insert(label.id, label);
        world.snapshot.projects.insert(project.id, project);
        tasks.push(task);
    }
    for expr in [label("Shopping"), project("house"), under("House")] {
        assert_eq!(world.titles(&expr), expect(&["one", "two"]), "{expr:?}");
    }
    let worn = *world.snapshot.tasks[&tasks[1]].labels.first().unwrap();
    world.snapshot.labels.get_mut(&worn).unwrap().deleted_at = Some(now().timestamp());
    assert_eq!(world.titles(&label("shopping")), expect(&["one"]), "a deleted one is no label");
}

#[test]
fn a_project_a_label_and_a_section_not_found_each_suggest_the_nearest_live_name() {
    use lumenna_core::filter::NameKind;
    let mut world = World::new();
    let section = |name: &str| lumenna_core::model::Section::new(world.work, name, OrderKey::middle());
    let (kept, gone) = (section("Later"), section("Latex"));
    let section_name = |name: &str| Expr::Predicate(Predicate::Section(name.to_owned()));
    let deleted = Some(now().timestamp());
    world.snapshot.sections.insert(kept.id, kept);
    world.snapshot.sections.insert(gone.id, lumenna_core::model::Section { deleted_at: deleted, ..gone });
    let tag = lumenna_core::model::Label::new("kitchen", OrderKey::middle());
    world.snapshot.labels.insert(tag.id, tag);
    let asked = [project("Wrok"), label("kitchn"), section_name("latex"), project("work"), section_name("LATER")];
    let missing = Expr::And(asked.to_vec()).unresolved(&world.snapshot);
    let found: Vec<_> = missing.iter().map(|u| (u.kind, u.name.as_str(), u.suggestion.as_deref())).collect();
    assert_eq!(
        found,
        [
            (NameKind::Project, "Wrok", Some("Work")),
            (NameKind::Label, "kitchn", Some("kitchen")),
            (NameKind::Section, "latex", Some("Later")),
        ]
    );
}
