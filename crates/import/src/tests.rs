//! What each app's file makes: read, and placed in a store as it stands. The files are written by hand
//! in the shape each app documents, or its published examples show.

use std::collections::BTreeMap;

use lumenna_core::Snapshot;
use lumenna_core::model::{Label, Priority, Project};
use lumenna_core::order::OrderKey;

use super::*;
use crate::values::tests::clock;

fn found(name: &str, bytes: &[u8]) -> Found {
    match read(name, bytes, &clock(), &[]).unwrap() {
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
    assert_eq!(found.projects[0].id.as_deref(), Some("2203306141"));
    // The file's zone is the person's own here, and another where they have gone.
    let zones = |found: &Found| found.tasks.iter().map(|task| task.due.as_ref().and_then(|due| due.timezone.clone())).collect::<Vec<_>>();
    assert_eq!(zones(&found), [None, None, None, None, None]);
    let away = Clock { now: clock().now.in_tz("Asia/Tokyo").unwrap(), ..clock() };
    let Ok(Read::Found(away)) = read("Work.csv", TODOIST.as_bytes(), &away, &[]) else { panic!() };
    assert_eq!(zones(&away)[0].as_ref().map(ToString::to_string).as_deref(), Some("US/Eastern"));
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
    assert!(matches!(read("a.csv", b"\x89PNG\0\0\0\x0d", &clock(), &[]), Ok(Read::Unknown)));
    assert!(matches!(read("a.zip", &zip::tests::zipped(&[("a.html", b"x")]), &clock(), &[]), Ok(Read::Unknown)));
    let mut big = TODOIST.as_bytes().to_vec();
    big.resize(LARGEST + 1, b' ');
    assert_eq!(read("a.csv", &big, &clock(), &[]).unwrap_err(), too_big());
    let many = format!("TYPE,CONTENT,INDENT\n{}", "task,x,1\n".repeat(MOST_TASKS + 1));
    assert!(read("a.csv", many.as_bytes(), &clock(), &[]).unwrap_err().to_string().contains("20001 tasks"));
}

#[test]
fn an_import_of_the_most_tasks_there_can_be_does_not_take_long() {
    let many = format!("TYPE,CONTENT,INDENT\n{}", (0..MOST_TASKS).map(|n| format!("task,Task {n} @one,1\n")).collect::<String>());
    let at = std::time::Instant::now();
    assert_eq!(placed(&found("a.csv", many.as_bytes()), &empty()).tasks.len(), MOST_TASKS);
    assert!(at.elapsed().as_secs() < 20, "{:?}", at.elapsed());
}

/// As TickTick's backups begin.
const TICKTICK: &str = "\u{feff}\"Date: 2026-12-29+0000\"\n\"Version: 7.1\"\n\"Status: \n0 Normal\n1 Completed\n2 Archived\"\n\
\"Folder Name\",\"List Name\",\"Title\",\"Kind\",\"Tags\",\"Content\",\"Is Check list\",\"Start Date\",\"Due Date\",\"Reminder\",\"Repeat\",\"Priority\",\"Status\",\"Created Time\",\"Completed Time\",\"Order\",\"Timezone\",\"Is All Day\",\"Is Floating\",\"Column Name\",\"Column Order\",\"View Mode\",\"taskId\",\"parentId\"\n\
\"\",\"Inbox\",\"Second\",\"TEXT\",\"\",\"\",\"N\",\"\",\"\",\"\",\"\",\"0\",\"0\",\"2026-12-01T10:00:00+0000\",\"\",\"2\",\"America/New_York\",,\"false\",,,\"list\",\"1\",\"\"\n\
\"\",\"Inbox\",\"First\",\"TEXT\",\"home, Deep Work\",\"Line\nanother\",\"N\",\"2027-01-14T05:00:00+0000\",\"2027-01-14T05:00:00+0000\",\"-PT15M\",\"RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=TH\",\"5\",\"0\",\"2026-12-01T10:00:01+0000\",\"\",\"-1099511627776\",\"America/New_York\",\"true\",\"false\",,,\"list\",\"2\",\"\"\n\
\"Areas\",\"House\",\"Pack\",\"CHECKLIST\",\"\",\"For the trip\n\u{25ab}Passport\n\u{25aa}Tickets\",\"Y\",\"2027-01-14T19:00:00+0000\",\"2027-01-14T20:30:00+0000\",\"\",\"\",\"3\",\"0\",\"2026-12-01T10:00:02+0000\",\"\",\"3\",\"America/New_York\",\"false\",\"false\",\"Doing\",\"0\",\"kanban\",\"3\",\"\"\n\
\"Areas\",\"House\",\"Child\",\"TEXT\",\"\",\"\",\"N\",\"2027-01-01T05:00:00+0000\",\"2027-01-04T05:00:00+0000\",\"\",\"ERULE:NAME=CUSTOM;BYDATE=20270101\",\"1\",\"0\",\"2026-12-01T10:00:03+0000\",\"\",\"4\",\"America/New_York\",\"true\",\"false\",\"Doing\",\"0\",\"kanban\",\"4\",\"3\"\n\
\"\",\"Work\",\"Old\",\"TEXT\",\"\",\"\",\"N\",\"\",\"\",\"\",\"\",\"0\",\"-1\",\"2026-12-01T10:00:04+0000\",\"2026-12-02T10:00:00+0000\",\"5\",\"America/New_York\",,\"false\",,,\"list\",\"5\",\"\"\n\
\"\",\"Work\",\"Ideas\",\"NOTE\",\"\",\"\",\"N\",\"\",\"\",\"\",\"\",\"0\",\"0\",\"2026-12-01T10:00:05+0000\",\"\",\"6\",\"America/New_York\",,\"false\",,,\"list\",\"6\",\"\"\n";

#[test]
fn ticktick_s_backup_has_its_lists_folders_checklists_and_repeats() {
    let found = found("TickTick-backup.csv", TICKTICK.as_bytes());
    assert_eq!(found.system, System::TickTick);
    assert_eq!(
        lines(&with(empty(), &placed(&found, &empty()))),
        [
            "Inbox: First | p1 | @home | @Deep Work | due 2027-01-14 FREQ=WEEKLY;BYDAY=TH | notes \"Line\\nanother\"",
            "Inbox: Second",
            "Areas/House/Doing: Pack | p2 | due 2027-01-14 14:00 | 90m | notes \"For the trip\"",
            "Areas/House/Pack: Passport",
            "Areas/House/Pack: Tickets | done",
            "Areas/House/Pack: Child | p3 | from 2027-01-01 | due 2027-01-03 | notes \"Repeats: ERULE:NAME=CUSTOM;BYDATE=20270101\"",
            "Work: Old | Status=Won't Do | done",
            "Work: Ideas | from someday",
        ]
    );
    assert_eq!(found.odd, BTreeMap::from([(Odd::Repeat, 1), (Odd::Reminder, 1), (Odd::Note, 1)]));
}

const OMNIFOCUS: &str = "Task ID,Type,Name,Status,Project,Context,Start Date,Due Date,Completion Date,Duration,Flagged,Notes,Tags\r\n\
1,Inbox,Call the bank,active,,,,2027-01-14 22:00:00 +0000,,30m,1,Ask about fees,\r\n\
2,Folder,Home,active,,,,,,,,,\r\n\
2.1,Project,Paint,active,,,2027-01-01 05:00:00 +0000,,,,0,Blue or green,\r\n\
2.1.1,Action,Buy paint,active,Paint,Errands,2027-01-02 13:00:00 +0000,,,,0,,\"Shop, Car\"\r\n\
2.1.1.1,Action,Measure,completed,Paint,,,,2026-12-20 15:00:00 +0000,,0,,\r\n\
2.2,Project,Old plan,dropped,,,,,,,0,,\r\n";

#[test]
fn omnifocus_folders_projects_and_actions_are_nested_by_their_numbers() {
    let wide: Vec<u8> = [0xfeff_u16].into_iter().chain(OMNIFOCUS.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    let found = found("OmniFocus.csv", &wide);
    assert_eq!(found.system, System::OmniFocus);
    let store = with(empty(), &placed(&found, &empty()));
    assert_eq!(
        lines(&store),
        [
            "Inbox: Call the bank | p1 | due 2027-01-14 17:00 | 30m | notes \"Ask about fees\"",
            "Home/Paint: Buy paint | @Errands | @Shop | @Car | from 2027-01-02",
            "Home/Paint/Buy paint: Measure | done",
        ]
    );
    let old = store.projects.values().find(|project| project.name == "Old plan").unwrap();
    assert!(old.archived);
    let paint = store.projects.values().find(|project| project.name == "Paint").unwrap();
    assert_eq!(paint.custom.iter().map(|field| (field.name.as_str(), field.text.as_str())).collect::<Vec<_>>(), [("Notes", "Blue or green"), ("Start Date", "2027-01-01")]);
    assert_eq!(found.odd, BTreeMap::from([(Odd::StartTime, 1)]));
}

fn asks(name: &str, csv: &str, answers: &[&str]) -> Asks {
    match read(name, csv.as_bytes(), &clock(), &answers.iter().map(|&answer| answer.to_owned()).collect::<Vec<_>>()).unwrap() {
        Read::Asks(asks) => asks,
        other => panic!("{other:?}"),
    }
}

fn answered(name: &str, csv: &str, answers: &[&str]) -> Vec<String> {
    match read(name, csv.as_bytes(), &clock(), &answers.iter().map(|&answer| answer.to_owned()).collect::<Vec<_>>()).unwrap() {
        Read::Found(found) => lines(&with(empty(), &placed(&found, &empty()))),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_csv_whose_columns_have_the_usual_names_asks_nothing() {
    let csv = "ID;Title;Details;Project;Priority;Status;Due Date;Due Time;Estimate;Repeats;Parent;Tags\n\
        2;Call;;Work;High;In Progress;14/01/2027;9:00;1:30;weekly;1;phone\n\
        1;Plan;Notes here;Work;Urgent;To Do;05/01/2027;;;;;\n\
        3;Read;;Home;Low;Done;;;;;;\n\
        4;Think;;;Purple;;soon;;;;Nobody;\n";
    assert_eq!(
        answered("tasks.csv", csv, &[]),
        [
            "Work: Plan | p1 | due 2027-01-05 | notes \"Notes here\"",
            "Work/Plan: Call | p2 | @phone | due 2027-01-14 09:00 FREQ=WEEKLY | 90m | Status=In Progress",
            "Home: Read | done",
            "Inbox: Think | Parent=Nobody | Priority=Purple | notes \"Due: soon\"",
        ]
    );
}

#[test]
fn a_csv_with_no_projects_is_one_named_as_the_file() {
    assert_eq!(answered("/x/Garden plan (2).csv", "Task,Done\nDig,yes\nSow,no\n", &[]), ["Garden plan: Dig | done", "Garden plan: Sow"]);
}

#[test]
fn a_column_of_an_unknown_name_is_asked_about_the_likeliest_answer_first() {
    let csv = "Task,Client,When,Empty,Weight\nCall,Acme,2027-01-14,,high\nWrite,,2027-02-01,,low\n";
    let first = asks("a.csv", csv, &[]);
    let Asks::Column { name, example, fields, rest } = first else { panic!("{first:?}") };
    assert_eq!((name.as_str(), example.as_str(), fields[0]), ("Client", "Acme", Field::Own));
    assert_eq!(rest, [("When".to_owned(), "2027-01-14".to_owned()), ("Weight".to_owned(), "high".to_owned())]);
    assert_eq!(fields.last(), Some(&Field::Leave));
    assert!(!fields.contains(&Field::Title));
    let Asks::Column { name, fields, .. } = asks("a.csv", csv, &["Client=own"]) else { panic!() };
    assert_eq!((name.as_str(), fields[0], fields[1]), ("When", Field::Due, Field::Own));
    let Asks::Column { name, fields, rest, .. } = asks("a.csv", csv, &["Client=own", "When=due"]) else { panic!() };
    assert_eq!((name.as_str(), fields[0], rest.len()), ("Weight", Field::Priority, 0));
    assert!(!fields.contains(&Field::Due), "one column is that already");
    let all = ["a: Call | p1 | due 2027-01-14 | Client=Acme", "a: Write | p3 | due 2027-02-01"];
    assert_eq!(answered("a.csv", csv, &["Client=own", "when=due", "Weight=priority"]), all);
    assert_eq!(answered("a.csv", csv, &["*=leave"]), ["a: Call", "a: Write"]);
}

#[test]
fn a_csv_that_does_not_say_what_a_task_is_asks_which_column_does() {
    let csv = "Number,What\n7,Call the bank\n8,Buy some milk\n";
    assert_eq!(asks("a.csv", csv, &[]), Asks::Title(vec![("What".to_owned(), "Call the bank".to_owned()), ("Number".to_owned(), "7".to_owned())]));
    assert_eq!(answered("a.csv", csv, &["What=title", "Number=leave"]), ["a: Call the bank", "a: Buy some milk"]);
    assert_eq!(answered("a.csv", "Description,Project\nDig,Garden\n", &[]), ["Garden: Dig"]);
}

#[test]
fn a_date_that_could_be_two_is_asked_about_only_where_no_other_says() {
    let csv = |other: &str| format!("Task,Due\nCall,3/4/2027\nWrite,{other}\n");
    assert_eq!(asks("a.csv", &csv("5/6/2027"), &[]), Asks::Order { example: "3/4/2027".to_owned(), day_first: jiff::civil::date(2027, 4, 3), month_first: jiff::civil::date(2027, 3, 4) });
    assert_eq!(answered("a.csv", &csv("5/6/2027"), &[DAY_FIRST]), ["a: Call | due 2027-04-03", "a: Write | due 2027-06-05"]);
    assert_eq!(answered("a.csv", &csv("5/6/2027"), &[MONTH_FIRST]), ["a: Call | due 2027-03-04", "a: Write | due 2027-05-06"]);
    assert_eq!(answered("a.csv", &csv("31/6/2027"), &[]), ["a: Call | due 2027-04-03", "a: Write | notes \"Due: 31/6/2027\""]);
    assert_eq!(answered("a.csv", &csv("6/30/2027"), &[]), ["a: Call | due 2027-03-04", "a: Write | due 2027-06-30"]);
}

#[test]
fn an_answer_naming_no_column_or_nothing_a_column_can_be_is_refused() {
    let refused = |answer: &str| read("a.csv", b"Task,Client\nCall,Acme\n", &clock(), &[answer.to_owned()]).unwrap_err().to_string();
    assert_eq!(refused("Customer=own"), "it has no column called 'Customer': it has Task, Client");
    assert!(refused("Client=colour").contains("one of title, notes, project"));
    assert!(refused("Client").contains("does not say"));
}

#[test]
fn a_file_no_app_is_known_to_write_is_no_table_unless_it_is_called_one() {
    for (name, text) in [("notes.md", "Some, text \"here"), ("a.json", "{\"Title\": 1, \"Due\": 2}"), ("a", "x")] {
        assert!(matches!(read(name, text.as_bytes(), &clock(), &[]), Ok(Read::Unknown)), "{name}");
    }
    assert!(matches!(read("download", b"Title,Due Date\nCall,\n", &clock(), &[]), Ok(Read::Found(_))));
}

/// As Takeout writes it, a list's `kind` said twice among it.
const GOOGLE: &str = r#"{
  "kind": "tasks#taskLists",
  "items": [
    { "kind": "tasks#taskList", "id": "L1", "title": "My Tasks", "kind": "tasks#tasks", "items": [
      { "kind": "tasks#task", "id": "T3", "title": "Book", "position": "00000000000000000002", "parent": "T1", "status": "completed",
        "completed": "2026-12-20T15:00:00.000Z", "created": "2026-12-01T10:00:00Z" },
      { "kind": "tasks#task", "id": "T2", "title": "Second", "position": "00000000000000000002", "status": "needsAction", "due": "2027-01-15T05:00:00Z", "starred": true,
        "links": [{ "type": "email", "description": "A mail", "link": "https://mail.google.com/x" }] },
      { "kind": "tasks#task", "id": "T1", "title": "Trip", "position": "00000000000000000001", "notes": "By train", "status": "needsAction", "due": "2027-01-14T00:00:00Z" },
      { "kind": "tasks#task", "id": "T4", "title": "Gone", "status": "needsAction", "deleted": true },
      { "kind": "tasks#task", "id": "T5", "title": "", "status": "needsAction" }
    ] },
    { "kind": "tasks#taskList", "id": "L2", "title": "Work", "items": [
      { "kind": "tasks#task", "id": "T6", "title": "Meet", "status": "needsAction", "due": "2027-01-15T00:00:00Z",
        "scheduled_time": [{ "current": true, "start": "2027-01-15T19:30:00Z" }] }
    ] },
    { "kind": "tasks#taskList", "id": "L3", "title": "Empty" }
  ]
}"#;

#[test]
fn google_takeout_s_lists_are_projects_with_their_tasks_in_order() {
    let found = found("Tasks.json", GOOGLE.as_bytes());
    let placed = placed(&found, &empty());
    assert_eq!(
        lines(&with(empty(), &placed)),
        [
            "My Tasks: Trip | due 2027-01-14 | notes \"By train\"",
            "My Tasks/Trip: Book | done",
            "My Tasks: Second | @Starred | due 2027-01-15 | notes \"A mail https://mail.google.com/x\"",
            "Work: Meet | due 2027-01-15 14:30",
        ]
    );
    assert_eq!(placed.projects.iter().map(|project| project.name.as_str()).collect::<Vec<_>>(), ["My Tasks", "Work", "Empty"]);
    assert_eq!((placed.blank, &found.odd), (1, &BTreeMap::from([(Odd::Deleted, 1), (Odd::RepeatUnsaid, 1)])));
}

#[test]
fn a_task_renamed_or_moved_in_google_is_the_one_imported_before() {
    let store = with(empty(), &placed(&found("Tasks.json", GOOGLE.as_bytes()), &empty()));
    let changed = GOOGLE.replace("\"Trip\"", "\"The trip\"").replace("\"My Tasks\"", "\"Mine\"");
    let again = placed(&found("Tasks (1).json", changed.as_bytes()), &store);
    assert_eq!((again.projects.len(), again.tasks.len(), again.here), (0, 0, 4));
}

#[test]
fn takeout_s_zip_is_read_for_its_tasks_whatever_else_it_holds() {
    let zip = zip::tests::zipped(&[("Takeout/archive_browser.html", b"<html>"), ("Takeout/Tasks/Tasks.json", GOOGLE.as_bytes()), ("Takeout/Keep/a.csv", b"\"")]);
    assert_eq!(found("takeout.zip", &zip).tasks.len(), 5);
    // And any file packed by itself is that file.
    let zip = zip::tests::zipped(&[("__MACOSX/._Garden.csv", b"\0"), ("Garden.csv", b"Task,Done\nDig,no\n")]);
    assert_eq!(imported("x.zip", &zip), ["Garden: Dig"]);
    // One of the person's own of the same name is passed over.
    let zip = zip::tests::zipped(&[("Takeout/Drive/Tasks.json", b"{\"mine\": 1}"), ("Takeout/Tasks/Tasks.json", GOOGLE.as_bytes())]);
    assert_eq!(found("takeout.zip", &zip).tasks.len(), 5);
}

#[test]
fn what_google_says_of_a_time_is_kept_or_said() {
    let task = |rest: &str| format!(r#"{{"kind":"tasks#tasks","title":"Work","items":[{{"id":"T1","title":"Call","status":"completed",{rest}}}]}}"#);
    for (rest, line) in [
        // Seven in the evening, midnight in UTC.
        (r#""due":"2027-01-15T00:00:00Z","scheduled_time":[{"current":true,"start":"2027-01-16T00:00:00Z"}]"#, "due 2027-01-15 19:00 | done"),
        (r#""due":"2027-01-15T00:00:00Z","scheduled_time":[{"current":true,"start":"2027-01-15T00:00:00Z"}]"#, "due 2027-01-15 | done"),
        (r#""created":"yesterday","completed":"soon""#, "notes \"Created: yesterday\\n\\nCompleted: soon\" | done"),
    ] {
        assert_eq!(imported("Tasks.json", task(rest).as_bytes()), [format!("Work: Call | {line}")]);
    }
}

/// A list of Google's, its `recurrences` and `items` as given.
fn google_list(recurrences: &str, items: &str) -> String {
    format!(r#"{{"kind":"tasks#taskLists","items":[{{"kind":"tasks#tasks","id":"L1","title":"Work","recurrences":[{recurrences}],"items":[{items}]}}]}}"#)
}

/// One task of it, standing in the calendar at `start`.
fn google_task(id: &str, start: &str, more: &str) -> String {
    format!(r#"{{"kind":"tasks#task","id":"{id}","title":"{id}","status":"needsAction","scheduled_time":[{{"current":true,"start":"{start}"}}]{more}}}"#)
}

#[test]
fn a_day_in_google_s_calendar_is_midnight_where_the_person_is_or_in_older_files_in_utc() {
    let of = |starts: &[&str]| {
        let items: Vec<String> = starts.iter().enumerate().map(|(at, start)| google_task(&format!("T{at}"), start, "")).collect();
        imported("Tasks.json", google_list("", &items.join(",")).as_bytes())
    };
    // Seven in the evening is midnight in UTC.
    assert_eq!(of(&["2027-01-15T05:00:00Z", "2027-01-16T05:00:00Z", "2027-01-16T00:00:00Z"]), ["Work: T0 | due 2027-01-15", "Work: T1 | due 2027-01-16", "Work: T2 | due 2027-01-15 19:00"]);
    assert_eq!(of(&["2027-01-15T00:00:00Z", "2027-01-15T14:00:00Z"]), ["Work: T0 | due 2027-01-15", "Work: T1 | due 2027-01-15 09:00"]);
}

#[test]
fn a_repeating_task_of_google_s_is_one_task_and_the_times_it_was_done_are_its_completions() {
    let of = |id: &str| format!(r#","task_recurrence_id":"{id}""#);
    let done = |id: &str, on: &str| format!(r#"{},"status":"completed","completed":"{on}T20:00:00Z""#, of(id));
    let every = |id: &str, interval: &str, more: &str| format!(r#"{{"id":"{id}","title":"{id}","schedule":{{"first_instance_date":"2026-12-01T00:00:00Z","interval":{interval}}}{more}}}"#);
    let recurrences = [
        every("two", r#"{"interval_multiplier":2,"weekly":{"day_of_week":["MONDAY","FRIDAY"]}}"#, ""),
        every("ahead", r#"{"interval_multiplier":1,"monthly":{"monthly_day_of_week":{"week_number":1,"day_of_week":"SATURDAY"}}}"#, ""),
        every("stopped", r#"{"interval_multiplier":1,"daily":{}}"#, r#","stopped":true"#),
        every("strange", r#"{"interval_multiplier":1,"hourly":{}}"#, ""),
        every("undated", r#"{"interval_multiplier":"1","monthly":{"day_of_month":9}}"#, ""),
    ];
    let items = [
        google_task("A2", "2027-01-04T05:00:00Z", &of("two")),
        google_task("A1", "2026-12-25T05:00:00Z", &done("two", "2026-12-25")),
        google_task("A0", "2026-12-21T05:00:00Z", &format!(r#"{},"visibility":"PAST_HIDDEN""#, of("two"))),
        google_task("Child", "2027-01-04T05:00:00Z", r#","parent":"A2""#),
        google_task("B1", "2026-12-05T05:00:00Z", &done("ahead", "2026-12-05")),
        google_task("C1", "2026-12-05T05:00:00Z", &done("stopped", "2026-12-05")),
        google_task("D1", "2027-01-05T05:00:00Z", &of("strange")),
        format!(r#"{{"id":"E1","title":"E1","status":"needsAction"{}}}"#, of("undated")),
    ];
    let found = found("Tasks.json", google_list(&recurrences.join(","), &items.join(",")).as_bytes());
    let placed = placed(&found, &empty());
    assert_eq!(
        lines(&with(empty(), &placed)),
        [
            "Work: A2 | due 2027-01-04 FREQ=WEEKLY;BYDAY=MO,FR;INTERVAL=2 | notes \"2026-12-21: A0\\n\\n2026-12-25: A1\"",
            "Work/A2: Child | due 2027-01-04",
            "Work: B1 | due 2027-01-02 FREQ=MONTHLY;BYDAY=1SA",
            "Work: C1 | due 2026-12-05 | done",
            "Work: D1 | due 2027-01-05 | Repeats={\"first_instance_date\":\"2026-12-01T00:00:00Z\",\"interval\":{\"hourly\":{},\"interval_multiplier\":1}}",
            "Work: E1 | due 2027-01-09 FREQ=MONTHLY;BYMONTHDAY=9",
        ]
    );
    let rounds: Vec<_> = placed.completions.iter().map(|done| done.occurrence_date.map(|day| day.to_string())).collect();
    assert_eq!(rounds, [Some("2026-12-25".to_owned()), Some("2026-12-05".to_owned()), None]);
    assert_eq!(found.odd, BTreeMap::from([(Odd::Repeat, 1)]));
    // The next time it falls is the same task still.
    let later = google_list(&recurrences.join(","), &google_task("A3", "2027-01-08T05:00:00Z", &of("two")));
    let store = with(empty(), &placed);
    assert!(super::tests::placed(&super::tests::found("Tasks.json", later.as_bytes()), &store).tasks.is_empty());
}

#[test]
fn what_only_one_time_a_google_task_fell_says_is_kept_and_one_missed_is_not_done() {
    let recurrences = r#"{"id":"R","schedule":{"interval":{"weekly":{}}},"stopped":true},{"id":"S","schedule":{"interval":{"daily":{}}},"stopped":true}"#;
    let of = |id: &str, more: &str| format!(r#","task_recurrence_id":"{id}"{more}"#);
    let items = [
        google_task("Call", "2026-12-10T05:00:00Z", &of("R", r#","status":"completed","completed":"2026-12-11T20:00:00Z""#)),
        google_task("Call Sam", "2026-12-03T05:00:00Z", &of("R", r#","status":"completed","completed":"2026-12-03T20:00:00Z","notes":"Busy","links":[{"link":"https://example.com/a"}]"#)),
        google_task("Call", "2026-12-17T05:00:00Z", &of("R", r#","visibility":"PAST_HIDDEN""#)),
        google_task("Never", "2026-12-10T05:00:00Z", &of("S", r#","visibility":"PAST_HIDDEN""#)),
    ];
    let placed = placed(&found("Tasks.json", google_list(recurrences, &items.join(",")).as_bytes()), &empty());
    assert_eq!(
        lines(&with(empty(), &placed)),
        ["Work: Call | due 2026-12-10 | notes \"2026-12-03: Call Sam\\n\\n2026-12-03: Busy\\n\\nhttps://example.com/a\" | done", "Work: Never | due 2026-12-10"]
    );
    assert_eq!(placed.completions.len(), 2);
}

#[test]
fn an_omnifocus_planned_date_is_when_a_task_is_due_and_its_due_date_the_deadline() {
    let csv = "Task ID,Type,Name,Status,Project,Context,Start Date,Planned Date,Due Date,Completion Date,Duration,Flagged,Notes,Tags\r\n\
        1,Project,Move,inactive,,,,2027-01-10 05:00:00 +0000,,,,0,,\r\n\
        1.1,Action,Pack,,Move,,,2027-01-11 14:00:00 +0000,2027-01-14 22:00:00 +0000,,,0,,\r\n\
        1.2,Action,Label,,Move,,,2027-01-11 05:00:00 +0000,,,,0,,\r\n\
        1.3,Action,Drive,,Move,,,,2027-01-15 05:00:00 +0000,,,0,,\r\n";
    let found = found("OmniFocus.csv", csv.as_bytes());
    assert_eq!(
        lines(&with(empty(), &placed(&found, &empty()))),
        ["Move: Pack | due 2027-01-11 09:00 | by 2027-01-14", "Move: Label | due 2027-01-11", "Move: Drive | due 2027-01-15"]
    );
    assert_eq!(found.projects[0].custom, [("Planned Date".to_owned(), "2027-01-10".to_owned()), ("Status".to_owned(), "On Hold".to_owned())]);
    assert_eq!(found.odd, BTreeMap::from([(Odd::DeadlineTime, 1)]));
}

#[test]
fn a_vantagepm_csv_asks_nothing_and_takes_no_count_for_what_is_counted() {
    let csv = "\"ID\",\"Name\",\"Project\",\"Assignee\",\"Priority\",\"Status\",\"Due\",\"Progress\",\"Recurring\",\"Color\",\"Hours\",\"Comments\",\"Dependencies\"\r\n\
        \"1\",\"Fix contrast\",\"Website\",\"Sam Hill\",\"high\",\"In Progress\",\"2027-01-03\",\"60\",\"none\",\"#E53935\",\"2.5\",\"3\",\"1\"\r\n\
        \"2\",\"Check\",\"\",\"\",\"low\",\"To Do\",\"2027-01-05\",\"0\",\"weekly\",\"\",\"0\",\"0\",\"0\"\r\n\
        \"3\",\"Skip link\",\"Website\",\"\",\"medium\",\"Done\",\"2026-12-20\",\"100\",\"none\",\"\",\"0\",\"0\",\"0\"";
    assert_eq!(found("accesspm-2026-12-29.csv", csv.as_bytes()).system, System::VantagePm);
    assert_eq!(
        imported("accesspm-2026-12-29.csv", csv.as_bytes()),
        [
            "Website: Fix contrast | p1 | due 2027-01-03 | Assignee=Sam Hill | Color=#E53935 | Hours Worked=2.5 | Progress=60% | Status=In Progress",
            "Inbox: Check | p3 | due 2027-01-05 FREQ=WEEKLY",
            "Website: Skip link | p2 | due 2026-12-20 | done",
        ]
    );
}

#[test]
fn a_reminder_of_todoist_s_backup_is_said_and_a_priority_ticktick_does_not_have_is_kept() {
    let todoist = "TYPE,CONTENT,DESCRIPTION,PRIORITY,INDENT,DATE,DATE_LANG,REMINDER_TYPE,REMINDER_OFFSET,REMINDER_DATE\ntask,Call,,4,1,2027-01-14 15:00,en,relative,30,\ntask,Write,,4,1,,,,,\n";
    assert_eq!(found("Work.csv", todoist.as_bytes()).odd, BTreeMap::from([(Odd::Reminder, 1)]));
    let ticktick = "List Name,Title,Is Check list,Priority,Status\nWork,Call,N,4,0\nWork,Write,N,5,0\n";
    assert_eq!(imported("TickTick.csv", ticktick.as_bytes()), ["Work: Call | Priority=4", "Work: Write | p1"]);
}

const TASKWARRIOR: &str = r#"[
{"id":1,"description":"Plan the garden","due":"20270114T050000Z","entry":"20261201T100000Z","modified":"20261201T100000Z","priority":"H","project":"Home.Garden","status":"pending","tags":["outside","spring"],"uuid":"11111111-1111-4111-8111-111111111111","annotations":[{"entry":"20261220T150000Z","description":"Ask Sam"}],"depends":["22222222-2222-4222-8222-222222222222"],"estimate":3.000000,"reviewed":"20261221T050000Z","urgency":9.1},
{"id":2,"description":"Buy soil","entry":"20261201T100001Z","project":"Home.Garden","status":"waiting","wait":"20270101T050000Z","scheduled":"20270103T140000Z","uuid":"22222222-2222-4222-8222-222222222222"},
{"id":0,"description":"Old","end":"20261202T100000Z","entry":"20261201T100002Z","status":"completed","uuid":"33333333-3333-4333-8333-333333333333"},
{"id":0,"description":"Thrown away","end":"20261202T100000Z","entry":"20261201T100002Z","status":"deleted","uuid":"44444444-4444-4444-8444-444444444444"},
{"id":3,"description":"Water plants","due":"20261207T050000Z","entry":"20261201T100003Z","mask":"+-","recur":"weekly","status":"recurring","uuid":"55555555-5555-4555-8555-555555555555"},
{"id":0,"description":"Water plants","due":"20261207T050000Z","end":"20261207T170000Z","entry":"20261201T100004Z","imask":0,"parent":"55555555-5555-4555-8555-555555555555","recur":"weekly","status":"completed","uuid":"66666666-6666-4666-8666-666666666666"},
{"id":4,"description":"Water all the plants","due":"20261214T045959Z","entry":"20261201T100005Z","imask":1,"parent":"55555555-5555-4555-8555-555555555555","recur":"weekly","status":"pending","uuid":"77777777-7777-4777-8777-777777777777"},
{"id":5,"description":"Stretch","due":"20261229T150000Z","entry":"20261201T100006Z","recur":"PT4H","status":"recurring","uuid":"88888888-8888-4888-8888-888888888888"},
{"id":6,"description":"Learn to sail","entry":"20261201T100007Z","status":"waiting","wait":"99991230T000000Z","uuid":"99999999-9999-4999-8999-999999999999"}
]"#;

#[test]
fn taskwarrior_s_export_keeps_what_each_task_says_and_a_repeating_one_is_one_task() {
    let found = found("tasks.json", TASKWARRIOR.as_bytes());
    let placed = placed(&found, &empty());
    assert_eq!(
        lines(&with(empty(), &placed)),
        [
            "Home/Garden: Plan the garden | p1 | @outside | @spring | due 2027-01-14 | estimate=3 | reviewed=2026-12-21 | notes \"2026-12-20: Ask Sam\"",
            "Home/Garden: Buy soil | from 2027-01-03 | Wait=2027-01-01",
            "Inbox: Old | done",
            "Inbox: Water all the plants | due 2026-12-13 FREQ=WEEKLY",
            "Inbox: Stretch | due 2026-12-29 10:00 | Repeats=PT4H",
            "Inbox: Learn to sail | from someday",
        ]
    );
    let titled = |title: &str| placed.tasks.iter().find(|task| task.title == title).unwrap();
    assert!(titled("Plan the garden").depends.contains(&titled("Buy soil").id));
    let watered: Vec<_> = placed.completions.iter().filter(|done| done.task_id == titled("Water all the plants").id).map(|done| done.occurrence_date).collect();
    assert_eq!(watered, [Some(jiff::civil::date(2026, 12, 7))]);
    assert_eq!(found.odd, BTreeMap::from([(Odd::Deleted, 1), (Odd::Repeat, 1), (Odd::StartTime, 1)]));
    // Done since, the next time it falls is the same task still.
    let later = TASKWARRIOR.replace("77777777-7777-4777-8777-777777777777", "aaaaaaaa-7777-4777-8777-777777777777");
    let store = with(empty(), &placed);
    assert!(super::tests::placed(&super::tests::found("t.json", later.as_bytes()), &store).tasks.is_empty());
}

#[test]
fn taskwarrior_s_export_is_read_a_task_a_line_too() {
    let lines = TASKWARRIOR.trim_start_matches("[\n").trim_end_matches("\n]");
    assert_eq!(found("export", lines.as_bytes()).tasks.len(), 6);
}

#[test]
fn the_times_a_taskwarrior_task_fell_are_one_task_whatever_waits_for_them_or_is_said_of_one() {
    let fell = |id: &str, status: &str, more: &str| {
        format!(r#"{{"description":"Water","due":"20261207T050000Z","entry":"20261201T100004Z","parent":"P","recur":"weekly","status":"{status}","uuid":"{id}"{more}}}"#)
    };
    let file = [
        r#"{"description":"Water","due":"20261207T050000Z","entry":"20261201T100003Z","recur":"weekly","status":"recurring","uuid":"P"}"#.to_owned(),
        fell("A", "completed", r#","end":"20261207T170000Z","litres":"9","annotations":[{"entry":"20261207T150000Z","description":"The hose leaks"}]"#),
        r#"{"description":"Other","entry":"20261201T100003Z","status":"pending","uuid":"O","wait":"when I can"}"#.to_owned(),
        fell("B", "pending", "").replace("20261207T05", "20261214T05"),
        r#"{"description":"Photograph","entry":"20261201T100003Z","status":"pending","uuid":"Q","depends":["A","missing"],"scheduled":"20400115T120000Z"}"#.to_owned(),
        fell("D", "deleted", "").replace("\"P\"", "\"gone\""),
    ];
    let found = found("t.json", format!("[{}]", file.join(",")).as_bytes());
    let placed = placed(&found, &empty());
    assert_eq!(
        lines(&with(empty(), &placed)),
        [
            "Inbox: Water | due 2026-12-14 FREQ=WEEKLY | notes \"2026-12-07, litres: 9\\n\\n2026-12-07: The hose leaks\"",
            "Inbox: Other | notes \"Wait: when I can\"",
            "Inbox: Photograph | from 2040-01-15",
        ]
    );
    assert_eq!(placed.tasks[2].depends.iter().copied().collect::<Vec<_>>(), [placed.tasks[0].id]);
    assert_eq!(found.odd, BTreeMap::from([(Odd::Date, 1), (Odd::Deleted, 1), (Odd::StartTime, 1), (Odd::Waits, 1)]));
}

#[test]
fn a_todo_txt_of_any_tool_s_is_read_with_what_its_tools_share() {
    let list = "(A) 2026-12-01 Call Mum +Family @phone due:2027-01-14\r\n\
        x (B) 2026-12-20 2026-12-02 Pay rent +Home +Money rec:1m\n\
        x 2026-12-21 Old one pri:C\n\
        \n\
        (E) Water +Home_Office rec:+2w due:2027-01-01 t:2026-12-30 effort:low\n\
        See https://example.com at 10:30 note: this\n\
        xylophone lesson (B) rec:5h id:7\n\
        Trip id:1\n\
        Pack p:1 due:soon\n";
    let mut store = empty();
    let home = Project::new("Home Office", OrderKey::middle());
    store.projects.insert(home.id, home);
    let found = found("todo.txt", list.as_bytes());
    assert_eq!(
        lines(&with(store.clone(), &placed(&found, &store))),
        [
            "Family: Call Mum | p1 | @phone | due 2027-01-14",
            "Home: Pay rent | p2 | @Money | due 2026-12-29 | done",
            "Inbox: Old one | p3 | done",
            "Home Office: Water | from 2026-12-30 | due 2027-01-01 FREQ=WEEKLY;INTERVAL=2 | effort=low | Priority=E",
            "Inbox: See https://example.com at 10:30 note: this",
            "Inbox: xylophone lesson (B) | id=7 | notes \"Repeats: 5h\"",
            "Inbox: Trip",
            "Inbox/Trip: Pack | notes \"Due: soon\"",
        ]
    );
    assert_eq!(found.odd, BTreeMap::from([(Odd::Date, 1), (Odd::Repeat, 1)]));
    assert!(matches!(read("todo", b"Dig", &clock(), &[]), Ok(Read::Found(_))));
    assert!(matches!(read("notes.md", list.as_bytes(), &clock(), &[]), Ok(Read::Unknown)));
}

#[test]
fn a_todo_txt_may_begin_as_json_does_and_one_task_is_known_by_an_identifier_that_is_its_own() {
    assert_eq!(imported("todo.txt", b"[Work] Call Alex\n{urgent} Pay"), ["Inbox: [Work] Call Alex", "Inbox: {urgent} Pay"]);
    let store = with(empty(), &placed(&found("todo.txt", b"Buy milk id:a1b2c3d4e5\nCall id:1"), &empty()));
    let again = placed(&found("todo.txt", b"Buy oat milk id:a1b2c3d4e5\nWrite id:1"), &store);
    assert_eq!((again.here, again.tasks.len()), (1, 1));
}

#[test]
fn a_subtask_added_under_the_first_of_two_tasks_of_one_name_goes_there() {
    let csv = |more: &str| format!("TYPE,CONTENT,DESCRIPTION,PRIORITY,INDENT\ntask,Review,,4,1\ntask,Check,,4,2\n{more}task,Review,,4,1\ntask,Check,,4,2\n");
    let first = placed(&found("Work.csv", csv("").as_bytes()), &empty());
    let again = placed(&found("Work.csv", csv("task,Check,,4,2\n").as_bytes()), &with(empty(), &first));
    assert_eq!((again.here, again.tasks.len()), (4, 1));
    assert_eq!(again.tasks[0].parent_id, Some(first.tasks[0].id));
}

#[test]
fn two_projects_of_one_name_in_todoist_are_two_whatever_order_they_are_in() {
    let csv = b"TYPE,CONTENT,DESCRIPTION,PRIORITY,INDENT\ntask,Call,,4,1\n";
    let store = with(empty(), &placed(&found("Work [2203306141].csv", csv), &empty()));
    let other = found("Work [2203306142].csv", csv);
    assert_eq!(placed(&other, &store).tasks.len(), 1);
    let zip = zip::tests::zipped(&[("Work [2203306141].csv", csv), ("Notes.csv", b"a,b\n")]);
    assert_eq!(found("backup.zip", &zip).odd, BTreeMap::from([(Odd::File, 1)]));
}

#[test]
fn a_task_with_no_title_but_a_deadline_is_kept() {
    let csv = b"TYPE,CONTENT,DESCRIPTION,PRIORITY,INDENT,DEADLINE\ntask,,,4,1,2027-01-20\ntask,,,4,1,\n";
    assert_eq!(imported("Work.csv", csv), ["Work: Untitled task | by 2027-01-20"]);
}

#[test]
fn a_csv_s_first_row_is_its_header_and_each_of_its_columns_can_be_answered_for() {
    let csv = "Work,Extra\nBuy milk,Home\nTask,Project\nCall Sam,Office\n";
    assert_eq!(answered("a.csv", csv, &["Work=title", "Extra=project"]), ["Home: Buy milk", "Project: Task", "Office: Call Sam"]);
    let csv = "Title,Cost,cost\nBuy milk,1,2\n";
    assert!(matches!(asks("a.csv", csv, &["Cost=own"]), Asks::Column { name, .. } if name == "cost 3"));
    assert_eq!(answered("a.csv", csv, &["Cost=own", "cost 3=own"]), ["a: Buy milk | Cost=1 | cost 3=2"]);
    let refused = read("a.csv", b"Title,X,Y\nBuy,1,2\n", &clock(), &["*=due".to_owned()]).unwrap_err();
    assert!(refused.to_string().contains("only one"), "{refused}");
}

#[test]
fn files_unlike_each_other_whose_tasks_have_the_same_numbers_are_different_tasks() {
    let file = |name: &str, title: &str| found(name, format!("Id,Title\n10000001,{title}\n").as_bytes());
    let store = with(empty(), &placed(&file("Work.csv", "Call"), &empty()));
    assert_eq!(placed(&file("Home.csv", "Dig"), &store).tasks.len(), 1);
}

#[test]
fn a_task_moved_to_done_txt_is_the_one_imported_from_todo_txt() {
    let store = with(empty(), &placed(&found("todo.txt", b"(A) 2026-12-01 Call Mum +Family"), &empty()));
    let done = placed(&found("done.txt", b"x 2026-12-20 2026-12-01 Call Mum +Family\nx 2026-12-20 2026-12-03 Call Mum +Family"), &store);
    assert_eq!((done.here, done.tasks.len()), (1, 1));
}

#[test]
fn ten_thousand_repeating_tasks_whose_rules_do_not_read_do_not_take_long() {
    let one = |at: usize| format!(r#"{{"description":"Stretch {at}","entry":"20261201T100006Z","recur":"PT4H","status":"recurring","uuid":"{at:08}-8888-4888-8888-888888888888"}}"#);
    let text = format!("[{}]", (0..10_000).map(one).collect::<Vec<_>>().join(","));
    let at = std::time::Instant::now();
    assert_eq!(found("tasks.json", text.as_bytes()).tasks.len(), 10_000);
    assert!(at.elapsed().as_secs() < 5, "{:?}", at.elapsed());
}
