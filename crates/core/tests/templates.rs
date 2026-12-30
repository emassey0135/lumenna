//! Templates: what one keeps, and where what is made from it falls.

use jiff::ZonedDateTime;
use jiff::civil::{Date, date, time};
use lumenna_core::copy::Contents;
use lumenna_core::edit::{Change, Edit};
use lumenna_core::model::{
    BlockKind, BlockSeries, Due, Label, Project, Recurrence, Reminder, ReminderAnchor, ReminderTarget, Section, Start, Task,
    Template, TemplateKind, Trigger,
};
use lumenna_core::snapshot::Snapshot;
use lumenna_core::{OrderKey, ProjectId, TaskId, TemplateId, template};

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

fn on(project: ProjectId, title: &str, day: Date) -> Task {
    let mut task = Task::new(project, title, OrderKey::middle());
    task.due = Some(Due::on(day));
    task
}

#[test]
fn a_project_planned_over_two_weeks_lands_over_two_weeks_from_the_day_chosen() {
    let (mut snapshot, work) = store();
    let trip = Project { parent_id: Some(work), ..Project::new("Trip", OrderKey::middle()) };
    let section = Section::new(trip.id, "Before", OrderKey::middle());
    let mut book = on(trip.id, "Book", date(2026, 3, 9));
    book.start = Some(Start::On(date(2026, 3, 2)));
    book.section_id = Some(section.id);
    let mut leave = on(trip.id, "Leave", date(2026, 3, 16));
    leave.deadline = Some(date(2026, 3, 17));
    leave.depends = [book.id].into();
    let loose = Task::new(trip.id, "Enjoy it", OrderKey::middle());
    let call = Reminder::new(ReminderTarget::Task(leave.id), Trigger::before(ReminderAnchor::Absolute(date(2026, 3, 15).at(9, 0, 0, 0).in_tz("America/New_York").unwrap()), 0)).unwrap();
    snapshot.reminders.insert(call.id, call);
    let id = trip.id;
    snapshot.sections.insert(section.id, section);
    for task in [book, leave, loose] {
        add(&mut snapshot, task);
    }
    snapshot.projects.insert(id, trip);

    let saved = Contents::of_project(&snapshot, id).unwrap().for_template();
    let about = saved.about().unwrap();
    assert_eq!((about.kind, about.first_day), (TemplateKind::Project, Some(date(2026, 3, 2))));

    let edit = template::make(&snapshot, "Going away", saved, Some(date(2026, 6, 1)), None, &now()).unwrap();
    assert_eq!(edit.description, "Added project Trip with 3 tasks from the template Going away, starting Monday 1 June");
    let made = tasks(&edit);
    let of = |title: &str| made.iter().find(|t| t.title == title).unwrap();
    assert_eq!(of("Book").start, Some(Start::On(date(2026, 6, 1))));
    assert_eq!(of("Book").due, Some(Due::on(date(2026, 6, 8))));
    assert_eq!(of("Leave").due, Some(Due::on(date(2026, 6, 15))));
    assert_eq!(of("Leave").deadline, Some(date(2026, 6, 16)));
    assert_eq!(of("Leave").depends, [of("Book").id].into());
    assert_eq!(of("Enjoy it").due, None);
    let project = edit.changes.iter().find_map(|c| match c { Change::Project(t) => t.after.clone(), _ => None }).unwrap();
    assert_eq!(project.parent_id, Some(work), "where it was");
    let section = edit.changes.iter().find_map(|c| match c { Change::Section(t) => t.after.clone(), _ => None }).unwrap();
    assert_eq!((section.project_id, of("Book").section_id), (project.id, Some(section.id)));
    let reminder = edit.changes.iter().find_map(|c| match c { Change::Reminder(t) => t.after.clone(), _ => None }).unwrap();
    let ReminderAnchor::Absolute(at) = reminder.trigger.anchor else { panic!() };
    assert_eq!(at.datetime(), date(2026, 6, 14).at(9, 0, 0, 0), "nine o'clock still, whatever the clocks did");
}

#[test]
fn a_task_goes_to_the_project_meant_else_where_it_was_and_waits_for_nothing_outside_itself() {
    let (mut snapshot, work) = store();
    let home = Project::new("Home", OrderKey::middle());
    let home_id = home.id;
    snapshot.projects.insert(home.id, home);
    let other = add(&mut snapshot, Task::new(work, "Other", OrderKey::middle()));
    let over = add(&mut snapshot, Task::new(work, "Over", OrderKey::middle()));
    let mut label = Label::new("errand", OrderKey::middle());
    let mut pack = Task::new(work, "Pack", OrderKey::middle());
    (pack.parent_id, pack.depends, pack.labels) = (Some(over), [other].into(), [label.id].into());
    let id = add(&mut snapshot, pack.clone());
    snapshot.labels.insert(label.id, label.clone());
    let saved = Contents::of_task(&snapshot, id).unwrap().for_template();
    assert_eq!(saved.about().unwrap().first_day, None);

    let made = |snapshot: &Snapshot, into| tasks(&template::make(snapshot, "Pack", saved.clone(), None, into, &now()).unwrap()).remove(0);
    let copy = made(&snapshot, Some(home_id));
    assert_eq!((copy.project_id, copy.parent_id, copy.depends.len()), (home_id, None, 0));
    assert_eq!(copy.labels, pack.labels);
    assert_eq!(made(&snapshot, None).project_id, work);

    // The project gone, and the label with another made since of its name.
    snapshot.projects.get_mut(&work).unwrap().deleted_at = Some(now().timestamp());
    snapshot.labels.get_mut(&label.id).unwrap().deleted_at = Some(now().timestamp());
    let gone = made(&snapshot, None);
    assert_eq!((gone.project_id, gone.labels.len()), (ProjectId::INBOX, 0));
    label = Label::new("Errand", OrderKey::middle());
    snapshot.labels.insert(label.id, label.clone());
    assert_eq!(made(&snapshot, None).labels, [label.id].into());
}

#[test]
fn what_repeats_begins_on_its_first_day_from_the_one_chosen_and_happens_as_often() {
    let (mut snapshot, work) = store();
    let mut class = BlockSeries::one_off("Yoga", BlockKind::Event, date(2026, 9, 1), time(18, 0, 0, 0), 60).unwrap();
    class.rrule = Some("FREQ=WEEKLY;UNTIL=20261215T000000Z;BYDAY=TU".to_owned());
    let id = class.id;
    snapshot.series.insert(id, class.clone());
    let saved = Contents::of_block(&snapshot, id).unwrap().for_template();
    // A Thursday.
    let made = blocks(&template::make(&snapshot, "Yoga", saved, Some(date(2027, 1, 7)), None, &now()).unwrap()).remove(0);
    assert_eq!(made.start_date, date(2027, 1, 12), "the Tuesday after");
    assert_eq!(made.rrule.as_deref(), Some("FREQ=WEEKLY;UNTIL=20270427T000000Z;BYDAY=TU"), "sixteen Tuesdays still");

    // One that ends sooner than the days between where it goes and its first there.
    class.rrule = Some("FREQ=WEEKLY;UNTIL=20260902T000000Z;BYDAY=TU".to_owned());
    snapshot.series.insert(id, class.clone());
    let saved = Contents::of_block(&snapshot, id).unwrap().for_template();
    let made = blocks(&template::make(&snapshot, "Yoga", saved, Some(date(2027, 1, 7)), None, &now()).unwrap()).remove(0);
    assert_eq!((made.start_date, made.rrule.as_deref()), (date(2027, 1, 12), Some("FREQ=WEEKLY;UNTIL=20270113T000000Z;BYDAY=TU")));

    class.rrule = Some("FREQ=WEEKLY;BYDAY=TU".to_owned());
    class.end_date = Some(date(2026, 12, 15));
    snapshot.series.insert(id, class);
    let saved = Contents::of_block(&snapshot, id).unwrap().for_template();
    let made = blocks(&template::make(&snapshot, "Yoga", saved, Some(date(2027, 1, 7)), None, &now()).unwrap()).remove(0);
    assert_eq!((made.start_date, made.end_date), (date(2027, 1, 12), Some(date(2027, 4, 27))));

    let mut rent = on(work, "Pay the rent", date(2026, 3, 1));
    rent.due.as_mut().unwrap().recurrence = Some(Recurrence { rrule: "FREQ=MONTHLY;BYMONTHDAY=1".to_owned(), from_completion: false });
    let rent = add(&mut snapshot, rent);
    let saved = Contents::of_task(&snapshot, rent).unwrap().for_template();
    let made = tasks(&template::make(&snapshot, "Rent", saved, Some(date(2026, 5, 6)), None, &now()).unwrap()).remove(0);
    assert_eq!(made.due.unwrap().date, date(2026, 6, 1));
}

#[test]
fn what_would_end_past_the_last_day_there_is_is_refused_and_never_ends_before_it_begins() {
    let (mut snapshot, _) = store();
    let mut class = BlockSeries::one_off("Yoga", BlockKind::Event, date(2026, 9, 1), time(18, 0, 0, 0), 60).unwrap();
    class.rrule = Some("FREQ=WEEKLY;UNTIL=20271215T000000Z;BYDAY=TU".to_owned());
    snapshot.series.insert(class.id, class.clone());
    let saved = Contents::of_block(&snapshot, class.id).unwrap().for_template();
    assert!(template::make(&snapshot, "Yoga", saved, Some(date(9999, 6, 1)), None, &now()).is_err());
}

fn saved(name: &str) -> Template {
    Template { id: TemplateId::new(), name: name.to_owned(), contents: format!("{name}'s"), about: None, deleted_at: None }
}

fn put(snapshot: &mut Snapshot, edit: &Edit) {
    for change in &edit.changes {
        if let Change::Template(t) = change {
            let after = t.after.clone().unwrap();
            snapshot.templates.insert(after.id, after);
        }
    }
}

#[test]
fn saving_under_a_name_in_use_replaces_every_template_of_it_and_keeps_the_first() {
    let (mut snapshot, _) = store();
    let [first, second] = [saved("Trip"), saved("trip")];
    for template in [&first, &second] {
        snapshot.templates.insert(template.id, template.clone());
    }
    let edit = template::save(&snapshot, Template { contents: "new".to_owned(), ..saved("Trip") }, "project Trip");
    assert_eq!(edit.description, "Replaced the template Trip with project Trip");
    put(&mut snapshot, &edit);
    let live: Vec<_> = snapshot.templates.values().filter(|t| t.deleted_at.is_none()).collect();
    assert_eq!(live.len(), 1);
    assert_eq!((live[0].id, live[0].contents.as_str()), (first.id, "new"));

    let edit = template::save(&snapshot, saved("Class"), "block Yoga");
    assert_eq!(edit.description, "Saved block Yoga as the template Class");
}

#[test]
fn a_template_is_renamed_and_deleted_and_one_deleted_keeps_nothing_of_what_it_held() {
    let (mut snapshot, _) = store();
    let trip = saved("Trip");
    snapshot.templates.insert(trip.id, trip.clone());
    let edit = template::rename(&snapshot, trip.id, "Holiday").unwrap();
    assert_eq!(edit.description, "Renamed the template Trip to Holiday");
    put(&mut snapshot, &edit);
    assert_eq!(snapshot.templates[&trip.id].contents, trip.contents);
    let edit = template::trash(&snapshot, trip.id).unwrap();
    assert_eq!(edit.description, "Deleted the template Holiday");
    put(&mut snapshot, &edit);
    assert_eq!(snapshot.templates[&trip.id].contents, "");
    assert!(template::trash(&snapshot, trip.id).is_err());
    assert!(template::named(&snapshot, "Holiday").is_none());
}
