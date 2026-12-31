//! Duplicating a task, a project and a block: what a copy has, and what it leaves behind.

use std::collections::BTreeSet;

use jiff::ZonedDateTime;
use jiff::civil::{date, time};
use lumenna_core::copy::{duplicate_block, duplicate_day, duplicate_project, duplicate_task};
use lumenna_core::edit::{Change, Edit, EditError};
use lumenna_core::model::{
    BlockAssignment, BlockException, BlockKind, BlockRef, BlockSeries, DayChange, Due, ExceptionAction, ExternalProvider,
    ExternalRef, Project, Reminder, ReminderAnchor, ReminderTarget, Section, Task, TaskCompletion, Trigger,
};
use lumenna_core::snapshot::Snapshot;
use lumenna_core::{OrderKey, ProjectId, TaskId};

fn now() -> ZonedDateTime {
    date(2026, 5, 6).at(14, 30, 0, 0).in_tz("America/New_York").unwrap()
}

fn store() -> (Snapshot, ProjectId) {
    let mut snapshot = Snapshot::default();
    let work = Project::new("Work", OrderKey::middle());
    let id = work.id;
    snapshot.projects.insert(ProjectId::INBOX, Project::inbox());
    snapshot.projects.insert(id, work);
    (snapshot, id)
}

fn add(snapshot: &mut Snapshot, task: Task) -> TaskId {
    let id = task.id;
    snapshot.tasks.insert(id, task);
    id
}

fn tasks(edit: &Edit) -> Vec<Task> {
    edit.changes.iter().filter_map(|c| match c { Change::Task(t) => t.after.clone(), _ => None }).collect()
}

fn blocks(edit: &Edit) -> Vec<BlockSeries> {
    edit.changes.iter().filter_map(|c| match c { Change::Series(t) => t.after.clone(), _ => None }).collect()
}

fn reminders(edit: &Edit) -> Vec<Reminder> {
    edit.changes.iter().filter_map(|c| match c { Change::Reminder(t) => t.after.clone(), _ => None }).collect()
}

fn from_elsewhere() -> Option<ExternalRef> {
    Some(ExternalRef {
        provider: ExternalProvider::IcsUrl,
        source: "main".to_owned(),
        also: std::collections::BTreeSet::new(),
        external_id: "41".to_owned(),
        read_only: true,
        said: std::collections::BTreeMap::new(),
        gone: false,
        last_synced: now().timestamp(),
    })
}

#[test]
fn a_task_is_copied_with_its_subtasks_right_after_it_and_nothing_in_the_copy_is_done() {
    let (mut snapshot, work) = store();
    let first = OrderKey::middle();
    let next = OrderKey::after(&first);
    let mut trip = Task::new(work, "Pack for a trip", first.clone());
    (trip.external, trip.kept_at, trip.kept_put_off) = (from_elsewhere(), Some(now().timestamp()), Some(3));
    trip.due = Some(Due::on(date(2026, 5, 9)));
    trip.notes = "Two nights".to_owned();
    let trip = add(&mut snapshot, trip);
    add(&mut snapshot, Task::new(work, "Next", next.clone()));
    let mut under = |title: &str, parent: TaskId| {
        let mut task = Task::new(work, title, OrderKey::middle());
        task.parent_id = Some(parent);
        add(&mut snapshot, task)
    };
    let clothes = under("Clothes", trip);
    let coat = under("Coat", clothes);
    let binned = under("Umbrella", trip);
    snapshot.tasks.get_mut(&binned).unwrap().deleted_at = Some(now().timestamp());
    let done = TaskCompletion::new(clothes, None);
    snapshot.completions.insert(done.id, done);
    let sitting = BlockAssignment::new(BlockRef::OneOff(lumenna_core::SeriesId::new()), trip, OrderKey::middle());
    snapshot.assignments.insert(sitting.id, sitting);

    let edit = duplicate_task(&snapshot, trip, &now()).unwrap();
    assert_eq!(edit.description, "Duplicated Pack for a trip with 2 subtasks");
    let made = tasks(&edit);
    assert_eq!(edit.changes.len(), made.len(), "neither its completion nor its sitting");
    assert_eq!(made.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Pack for a trip", "Clothes", "Coat"]);
    let copy = &made[0];
    assert!(first < copy.order && copy.order < next, "right after the original");
    assert_eq!((copy.due.clone(), copy.notes.as_str()), (Some(Due::on(date(2026, 5, 9))), "Two nights"));
    assert_eq!((&copy.external, copy.kept_at, copy.kept_put_off), (&None, None, None));
    assert_eq!((made[1].parent_id, made[2].parent_id), (Some(copy.id), Some(made[1].id)), "under the copies");
    assert!(made.iter().all(|t| ![trip, clothes, coat].contains(&t.id)));
}

#[test]
fn what_waits_for_what_in_a_copy_is_the_copies_and_what_waits_for_another_still_does() {
    let (mut snapshot, work) = store();
    let other = add(&mut snapshot, Task::new(work, "Other", OrderKey::middle()));
    let root = add(&mut snapshot, Task::new(work, "Release", OrderKey::middle()));
    let mut build = Task::new(work, "Build", OrderKey::middle());
    build.parent_id = Some(root);
    let build = add(&mut snapshot, build);
    let mut ship = Task::new(work, "Ship", OrderKey::middle());
    ship.parent_id = Some(root);
    ship.depends = [build, other].into();
    add(&mut snapshot, ship);

    let made = tasks(&duplicate_task(&snapshot, root, &now()).unwrap());
    let of = |title: &str| made.iter().find(|t| t.title == title).unwrap();
    assert_eq!(of("Ship").depends, BTreeSet::from([of("Build").id, other]));
}

#[test]
fn a_copy_has_the_reminders_that_are_part_of_how_it_is_set_up_and_not_one_whose_moment_has_gone() {
    let (mut snapshot, work) = store();
    let task = add(&mut snapshot, Task::new(work, "Call", OrderKey::middle()));
    let mut remind = |anchor| {
        let reminder = Reminder::new(ReminderTarget::Task(task), Trigger::before(anchor, 10)).unwrap();
        snapshot.reminders.insert(reminder.id, reminder.clone());
        reminder
    };
    let due = remind(ReminderAnchor::Due);
    remind(ReminderAnchor::Absolute(date(2026, 5, 1).at(9, 0, 0, 0).in_tz("UTC").unwrap()));
    let gone = remind(ReminderAnchor::Due);
    snapshot.reminders.get_mut(&gone.id).unwrap().deleted_at = Some(now().timestamp());

    let edit = duplicate_task(&snapshot, task, &now()).unwrap();
    let made = reminders(&edit);
    assert_eq!(made.len(), 1);
    assert_eq!((made[0].target, &made[0].trigger), (ReminderTarget::Task(tasks(&edit)[0].id), &due.trigger));
    assert_ne!(made[0].id, due.id);
}

#[test]
fn a_task_in_the_trash_and_the_inbox_are_not_copied() {
    let (mut snapshot, work) = store();
    let mut task = Task::new(work, "Gone", OrderKey::middle());
    task.deleted_at = Some(now().timestamp());
    let task = add(&mut snapshot, task);
    assert_eq!(duplicate_task(&snapshot, task, &now()), Err(EditError::Trashed));
    assert_eq!(duplicate_project(&snapshot, ProjectId::INBOX, &now()), Err(EditError::OneInbox));
}

#[test]
fn a_project_is_copied_with_its_sections_its_tasks_and_the_projects_inside_it() {
    let (mut snapshot, work) = store();
    {
        let work = snapshot.projects.get_mut(&work).unwrap();
        (work.archived, work.reviewed_at, work.color) = (true, Some(now().timestamp()), Some("teal".to_owned()));
    }
    let mut inside = Project::new("Reports", OrderKey::middle());
    inside.parent_id = Some(work);
    let reports = inside.id;
    snapshot.projects.insert(reports, inside);
    let admin = Section::new(work, "Admin", OrderKey::middle());
    let mut filed = Task::new(work, "File it", OrderKey::middle());
    filed.section_id = Some(admin.id);
    snapshot.sections.insert(admin.id, admin.clone());
    add(&mut snapshot, filed);
    add(&mut snapshot, Task::new(reports, "Write it", OrderKey::middle()));
    add(&mut snapshot, Task::new(ProjectId::INBOX, "Elsewhere", OrderKey::middle()));

    let edit = duplicate_project(&snapshot, work, &now()).unwrap();
    assert_eq!(edit.description, "Duplicated project Work with 1 project and 2 tasks");
    let projects: Vec<Project> =
        edit.changes.iter().filter_map(|c| match c { Change::Project(t) => t.after.clone(), _ => None }).collect();
    let copy = &projects[0];
    assert_eq!((copy.name.as_str(), copy.archived, copy.reviewed_at, copy.color.as_deref()), ("Work", false, None, Some("teal")));
    assert!(copy.order > snapshot.projects[&work].order);
    assert_eq!((projects[1].name.as_str(), projects[1].parent_id), ("Reports", Some(copy.id)));
    let sections: Vec<Section> =
        edit.changes.iter().filter_map(|c| match c { Change::Section(t) => t.after.clone(), _ => None }).collect();
    assert_eq!((sections.len(), sections[0].project_id), (1, copy.id));
    let made = tasks(&edit);
    let of = |title: &str| made.iter().find(|t| t.title == title).unwrap();
    assert_eq!((of("File it").project_id, of("File it").section_id), (copy.id, Some(sections[0].id)));
    assert_eq!(of("Write it").project_id, projects[1].id);
}

fn focus(snapshot: &mut Snapshot, rrule: Option<&str>) -> BlockSeries {
    let mut series = BlockSeries::one_off("Focus", BlockKind::Work, date(2026, 5, 1), time(9, 0, 0, 0), 90).unwrap();
    if let Some(rule) = rrule {
        (series.rrule, series.end_date) = (Some(rule.to_owned()), None);
    }
    series.external = from_elsewhere();
    snapshot.series.insert(series.id, series.clone());
    series
}

#[test]
fn a_day_of_a_block_is_copied_as_a_block_that_happens_once_after_it_that_day() {
    let (mut snapshot, _) = store();
    let series = focus(&mut snapshot, Some("FREQ=DAILY"));
    let day = date(2026, 5, 6);
    let change = DayChange { title: Some("Focus on tax".to_owned()), duration_mins: Some(30), ..DayChange::default() };
    snapshot.exceptions.insert((series.id, day), BlockException { series_id: series.id, original_date: day, action: ExceptionAction::Modified(change) });

    let edit = duplicate_day(&snapshot, BlockRef::Occurrence(series.id, day), &now()).unwrap();
    assert_eq!(edit.description, "Duplicated block Focus on tax");
    let made = &blocks(&edit)[0];
    assert_eq!((made.start_date, made.end_date, &made.rrule), (day, Some(day), &None));
    assert_eq!((made.start_time, made.duration_mins, made.title.as_str()), (time(9, 30, 0, 0), 30, "Focus on tax"));
    assert!(made.external.is_none() && made.id != series.id);
}

#[test]
fn a_copy_of_a_day_has_the_way_there_that_day_had_and_may_be_moved() {
    let (mut snapshot, _) = store();
    let mut series = focus(&mut snapshot, Some("FREQ=DAILY"));
    series.travel_mins = Some(20);
    series.external.as_mut().unwrap().said.insert("start_time".to_owned(), Default::default());
    snapshot.series.insert(series.id, series.clone());
    assert!(series.is_anchored() && !series.flags.anchored);
    let day = date(2026, 5, 6);
    let of = BlockRef::Occurrence(series.id, day);
    assert_eq!(blocks(&duplicate_day(&snapshot, of, &now()).unwrap())[0].travel_mins, Some(20));

    let change = DayChange { travel_mins: Some(0), ..DayChange::default() };
    snapshot.exceptions.insert((series.id, day), BlockException { series_id: series.id, original_date: day, action: ExceptionAction::Modified(change) });
    let made = &blocks(&duplicate_day(&snapshot, of, &now()).unwrap())[0];
    assert_eq!(made.travel_mins, None, "none that day");
    assert!(!made.is_anchored(), "its source held it there, and the copy has none");
}

#[test]
fn a_repeating_block_is_copied_with_the_days_it_still_has_to_come_and_one_without_a_time_keeps_its_day() {
    let (mut snapshot, _) = store();
    let series = focus(&mut snapshot, Some("FREQ=WEEKLY"));
    let made = &blocks(&duplicate_block(&snapshot, series.id, &now()).unwrap())[0];
    assert_eq!((made.start_date, made.rrule.as_deref()), (date(2026, 5, 8), Some("FREQ=WEEKLY")), "the next Friday");
    assert_eq!(made.start_time, time(10, 30, 0, 0));

    // Counted days are a set number of them, so they are copied from the first.
    let counted = focus(&mut snapshot, Some("FREQ=WEEKLY;COUNT=5"));
    assert_eq!(blocks(&duplicate_block(&snapshot, counted.id, &now()).unwrap())[0].start_date, date(2026, 5, 1));

    // One that would end tomorrow stays where it is, as does one with no time of day.
    let mut late = focus(&mut snapshot, None);
    late.start_time = time(23, 0, 0, 0);
    snapshot.series.insert(late.id, late.clone());
    assert_eq!(blocks(&duplicate_block(&snapshot, late.id, &now()).unwrap())[0].start_time, late.start_time);
    let mut trip = focus(&mut snapshot, None);
    trip.days = Some(3);
    snapshot.series.insert(trip.id, trip.clone());
    let made = &blocks(&duplicate_day(&snapshot, BlockRef::OneOff(trip.id), &now()).unwrap())[0];
    assert_eq!((made.start_date, made.start_time, made.days), (trip.start_date, trip.start_time, Some(3)));
}
