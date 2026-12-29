//! What each app's file makes: read, and placed in a store as it stands. The files are written by hand
//! in the shape each app documents, or its published examples show.

use std::collections::BTreeMap;

use lumenna_core::Snapshot;
use lumenna_core::model::{Label, Priority, Project};
use lumenna_core::order::OrderKey;

use super::*;
use crate::values::tests::clock;

fn found(name: &str, bytes: &[u8]) -> Found {
    match read(name, bytes, &clock()).unwrap() {
        Read::Found(found) => *found,
        other => panic!("{name}: {other:?}"),
    }
}

fn empty() -> Snapshot {
    let mut snapshot = Snapshot::default();
    let inbox = Project::inbox();
    snapshot.projects.insert(inbox.id, inbox);
    snapshot
}

fn placed(found: &Found, snapshot: &Snapshot) -> Placed {
    place(found, snapshot, &|_| false, clock().now.timestamp())
}

/// `snapshot` with what `placed` makes in it.
fn with(mut snapshot: Snapshot, placed: &Placed) -> Snapshot {
    snapshot.projects.extend(placed.projects.iter().map(|x| (x.id, x.clone())));
    snapshot.sections.extend(placed.sections.iter().map(|x| (x.id, x.clone())));
    snapshot.labels.extend(placed.labels.iter().map(|x| (x.id, x.clone())));
    snapshot.tasks.extend(placed.tasks.iter().map(|x| (x.id, x.clone())));
    snapshot.completions.extend(placed.completions.iter().map(|x| (x.id, x.clone())));
    snapshot
}

/// Every task as a line: where it is, its title, then what it says, for comparing whole files.
fn lines(snapshot: &Snapshot) -> Vec<String> {
    let mut tasks: Vec<_> = snapshot.tasks.values().filter(|task| !task.is_deleted()).collect();
    tasks.sort_by(|a, b| a.order.cmp(&b.order));
    let facts = snapshot.facts();
    tasks
        .into_iter()
        .map(|task| {
            let mut within = vec![snapshot.projects[&task.project_id].name.clone()];
            let mut parent = snapshot.projects[&task.project_id].parent_id;
            while let Some(id) = parent {
                within.insert(0, snapshot.projects[&id].name.clone());
                parent = snapshot.projects[&id].parent_id;
            }
            within.extend(snapshot.section_of(task).map(|section| section.name.clone()));
            within.extend(task.parent_id.map(|parent| snapshot.tasks[&parent].title.clone()));
            let mut said = vec![format!("{}: {}", within.join("/"), task.title)];
            said.extend((task.priority != Priority::P4).then(|| format!("p{}", task.priority.as_u8())));
            said.extend(snapshot.labels_of(task).iter().map(|label| format!("@{}", label.name)));
            said.extend(task.start.map(|start| format!("from {start}")));
            said.extend(task.due.as_ref().map(|due| {
                let time = due.time.map(|time| format!(" {}", lumenna_core::time::time_text(time))).unwrap_or_default();
                let rule = due.recurrence.as_ref().map(|r| format!(" {}{}", r.rrule, if r.from_completion { "!" } else { "" })).unwrap_or_default();
                format!("due {}{time}{rule}", due.date)
            }));
            said.extend(task.deadline.map(|day| format!("by {day}")));
            said.extend(task.estimate_mins.map(|minutes| format!("{minutes}m")));
            said.extend(task.custom.iter().map(|field| format!("{}={}", field.name, field.text)));
            said.extend((!task.notes.is_empty()).then(|| format!("notes {:?}", task.notes)));
            said.extend(facts.is_completed(task).then(|| "done".to_owned()));
            said.join(" | ")
        })
        .collect()
}

fn imported(name: &str, bytes: &[u8]) -> Vec<String> {
    lines(&with(empty(), &placed(&found(name, bytes), &empty())))
}

const TODOIST: &str = "\u{feff}TYPE,CONTENT,DESCRIPTION,PRIORITY,INDENT,AUTHOR,RESPONSIBLE,DATE,DATE_LANG,TIMEZONE,DURATION,DURATION_UNIT,DEADLINE,DEADLINE_LANG,meta\r\n\
,,,,,,,,,,,,,,view_style=list\r\n\
note,For the whole project,,,,Evan (14781400),,,,,,,,,\r\n\
task,Write report @desk @urgent,\"First line\r\nsecond, line\",1,1,Evan (14781400),Sam Hill (99),2027-01-14 15:00,en,US/Eastern,90,minute,2027-01-20,en,\r\n\
task,Find the figures,,4,2,Evan (14781400),,,en,US/Eastern,None,None,,,\r\n\
note,They are in the shared folder,,,,Evan (14781400),,,,,,,,,\r\n\
task,Email john@example.com about it,,2,1,Evan (14781400),,every weekday at 9am,en,US/Eastern,,,,,\r\n\
,,,,,,,,,,,,,,\r\n\
section,Later,,,,,,,,,,,,,\r\n\
task,Water plants,,4,1,Evan (14781400),,jeden Tag,de,Europe/Berlin,,,,,\r\n\
task,Pay rent,,3,1,Evan (14781400),,Jan 1,en,,,,,,\r\n";

#[test]
fn a_todoist_csv_is_a_project_with_its_sections_subtasks_and_comments() {
    let found = found("Work [2203306141].csv", TODOIST.as_bytes());
    assert_eq!(
        lines(&with(empty(), &placed(&found, &empty()))),
        [
            "Work: Write report | p1 | @desk | @urgent | due 2027-01-14 15:00 | by 2027-01-20 | 90m | Responsible=Sam Hill | notes \"First line\\r\\nsecond, line\"",
            "Work/Write report: Find the figures | notes \"They are in the shared folder\"",
            "Work: Email john@example.com about it | p2 | due 2026-12-29 09:00 FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
            "Work/Later: Water plants | notes \"Due: jeden Tag\"",
            "Work/Later: Pay rent | p3 | due 2027-01-01",
        ]
    );
    assert_eq!(found.odd, BTreeMap::from([(Odd::Date, 1), (Odd::NoYear, 1), (Odd::AboutProject, 1)]));
}

#[test]
fn a_todoist_backup_is_every_project_in_its_zip_and_its_inbox_is_the_inbox() {
    let csv = |title: &str| format!("TYPE,CONTENT,DESCRIPTION,PRIORITY,INDENT\ntask,{title},,4,1\n");
    let (one, two, three) = (csv("One"), csv("Two"), csv("Three"));
    let zip = zip::tests::zipped(&[("Inbox [220474322].csv", one.as_bytes()), ("Home.csv", two.as_bytes()), ("__MACOSX/._Home.csv", b"\0\x05"), ("Home/Garden.csv", three.as_bytes())]);
    assert_eq!(imported("backup.zip", &zip), ["Inbox: One", "Home: Two", "Garden: Three"]);
}

#[test]
fn a_file_read_again_makes_nothing_twice_and_leaves_what_the_person_did() {
    let found = found("Work.csv", TODOIST.as_bytes());
    let first = placed(&found, &empty());
    let mut store = with(empty(), &first);
    // Renamed, moved and deleted since.
    let project = first.projects[0].id;
    store.projects.get_mut(&project).unwrap().name = "Day job".to_owned();
    let task = |title: &str| first.tasks.iter().find(|task| task.title == title).unwrap().id;
    store.tasks.get_mut(&task("Write report")).unwrap().title = "Write the report".to_owned();
    store.tasks.get_mut(&task("Water plants")).unwrap().deleted_at = Some(clock().now.timestamp());
    let again = placed(&found, &store);
    assert_eq!((again.projects.len(), again.sections.len(), again.labels.len(), again.tasks.len(), again.completions.len()), (0, 0, 0, 0, 0));
    assert_eq!((again.here, again.trashed), (4, 1));

    // One added there since comes in where the rest are, whatever that is called now.
    let more = TODOIST.replace("task,Pay rent", "task,Book train,,4,1,,,,,,,,,,\r\ntask,Pay rent");
    let more = placed(&super::tests::found("Work.csv", more.as_bytes()), &store);
    assert_eq!(more.tasks.iter().map(|task| (task.title.as_str(), task.project_id)).collect::<Vec<_>>(), [("Book train", project)]);
    assert!(more.projects.is_empty());
}

#[test]
fn a_project_put_in_the_trash_is_made_again_only_for_a_task_that_is_new() {
    let found = found("Work.csv", TODOIST.as_bytes());
    let first = placed(&found, &empty());
    let mut store = with(empty(), &first);
    store.projects.get_mut(&first.projects[0].id).unwrap().deleted_at = Some(clock().now.timestamp());
    assert!(placed(&found, &store).projects.is_empty());
    store.tasks.clear();
    let again = placed(&found, &store);
    assert_eq!(again.projects.len(), 1);
    assert_ne!(again.projects[0].id, first.projects[0].id);
    assert!(again.tasks.iter().all(|task| task.project_id == again.projects[0].id));
}

#[test]
fn a_project_and_a_label_of_a_name_already_here_are_those() {
    let mut store = empty();
    let (work, desk) = (Project::new("work", OrderKey::middle()), Label::new("Desk", OrderKey::middle()));
    store.projects.insert(work.id, work.clone());
    store.labels.insert(desk.id, desk.clone());
    let placed = placed(&found("Work.csv", TODOIST.as_bytes()), &store);
    assert!(placed.projects.is_empty());
    assert_eq!(placed.labels.iter().map(|label| label.name.as_str()).collect::<Vec<_>>(), ["urgent"]);
    assert!(placed.tasks[0].project_id == work.id && placed.tasks[0].labels.contains(&desk.id));
}

#[test]
fn what_was_erased_for_good_is_not_brought_back() {
    let found = found("Work.csv", TODOIST.as_bytes());
    let gone = format!("tasks/{}", placed(&found, &empty()).tasks[0].id);
    let placed = place(&found, &empty(), &|name| name == gone, clock().now.timestamp());
    assert_eq!((placed.erased, placed.tasks.len()), (1, 4));
    assert_eq!(placed.tasks[0].parent_id, None, "its subtask stands by itself");
}

#[test]
fn two_tasks_of_one_name_are_two() {
    let csv = "TYPE,CONTENT,DESCRIPTION,PRIORITY,INDENT\ntask,Call,,4,1\ntask,Call,,4,1\ntask,Call,,4,2\n";
    let placed = placed(&found("Work.csv", csv.as_bytes()), &empty());
    assert_eq!(placed.tasks.iter().map(|task| task.id).collect::<std::collections::BTreeSet<_>>().len(), 3);
}

#[test]
fn a_file_of_nothing_known_or_far_too_big_is_not_read() {
    assert!(matches!(read("a.csv", b"\x89PNG\0\0\0\x0d", &clock()), Ok(Read::Unknown)));
    assert!(matches!(read("a.zip", &zip::tests::zipped(&[("a.txt", b"x")]), &clock()), Ok(Read::Unknown)));
    let mut big = TODOIST.as_bytes().to_vec();
    big.resize(LARGEST + 1, b' ');
    assert_eq!(read("a.csv", &big, &clock()).unwrap_err(), too_big());
    let many = format!("TYPE,CONTENT,INDENT\n{}", "task,x,1\n".repeat(MOST_TASKS + 1));
    assert!(read("a.csv", many.as_bytes(), &clock()).unwrap_err().to_string().contains("20001 tasks"));
}

#[test]
fn an_import_of_the_most_tasks_there_can_be_does_not_take_long() {
    let many = format!("TYPE,CONTENT,INDENT\n{}", (0..MOST_TASKS).map(|n| format!("task,Task {n} @one,1\n")).collect::<String>());
    let at = std::time::Instant::now();
    assert_eq!(placed(&found("a.csv", many.as_bytes()), &empty()).tasks.len(), MOST_TASKS);
    assert!(at.elapsed().as_secs() < 20, "{:?}", at.elapsed());
}
