//! Todoist's whole account, as its API answers it: what the one request of its Sync endpoint gives
//! (<https://developer.todoist.com/api/v1/#tag/Sync>), asked for everything ([`RESOURCES`]).
//!
//! A task's priority there is 4 for the highest, unlike its CSV's. Projects and tasks are known by
//! Todoist's own identifiers, so an import made again adds only what is new there.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::DateTime;
use lumenna_core::model::{Due, Priority};
use serde_json::Value;

use crate::found::{Found, FoundProject, FoundTask, Known, Odd, System, nested};
use crate::values::{Clock, timestamp, to_the_minute};
use crate::{Refusal, few_enough};

/// What is asked for, as the request's `resource_types` says it.
pub const RESOURCES: &str = r#"["user","projects","sections","items","notes","project_notes","reminders","collaborators"]"#;

/// An account, read.
#[derive(Debug, Clone)]
pub struct Account {
    /// The address it is signed in to by, to tell two apart; empty where it says none.
    pub name: String,
    /// What is in it.
    pub found: Found,
}

/// `key` of `value` as text: an identifier is one, or was a number once.
fn text(value: &Value, key: &str) -> String {
    match &value[key] {
        Value::String(text) => text.trim().to_owned(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

fn yes(value: &Value, key: &str) -> bool {
    value[key].as_bool().unwrap_or(false)
}

fn number(value: &Value, key: &str) -> i64 {
    value[key].as_i64().unwrap_or(0)
}

/// The records under `key` that are not deleted.
fn records<'a>(answer: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> + use<'a> {
    answer[key].as_array().into_iter().flatten().filter(|record| !yes(record, "is_deleted"))
}

/// The records of `all`, each after the one its `parent_id` names, those under one thing by `order`;
/// and which each is under.
fn in_order<O: Ord>(mut all: Vec<&Value>, order: impl Fn(&Value) -> O) -> Vec<(&Value, Option<String>)> {
    all.sort_by_key(|record| order(record));
    let places: BTreeMap<String, usize> = all.iter().enumerate().map(|(at, record)| (text(record, "id"), at)).filter(|(id, _)| !id.is_empty()).collect();
    let mut parents: Vec<Option<usize>> = all.iter().map(|record| places.get(&text(record, "parent_id")).copied()).collect();
    let order = nested(&mut parents);
    order.into_iter().map(|at| (all[at], parents[at].map(|parent| text(all[parent], "id")))).collect()
}

/// Reads `answer`, everything an account holds.
///
/// # Errors
///
/// If it is no such answer, or holds more than is taken in at once.
pub fn read_todoist(answer: &[u8], clock: &Clock) -> Result<Account, Refusal> {
    let answer: Value = serde_json::from_slice(answer).ok().filter(|answer: &Value| answer["items"].is_array() && answer["projects"].is_array()).ok_or_else(|| Refusal::new("what it answered could not be read"))?;
    let mut found = Found::new(System::Todoist);
    let items: Vec<&Value> = records(&answer, "items").collect();
    few_enough(items.len())?;

    let inbox = text(&answer["user"], "inbox_project_id");
    let mut projects: BTreeMap<String, Option<usize>> = BTreeMap::new();
    for (project, parent) in in_order(records(&answer, "projects").collect(), |project| number(project, "child_order")) {
        let id = text(project, "id");
        if yes(project, "inbox_project") || (!inbox.is_empty() && id == inbox) {
            projects.insert(id, None);
            continue;
        }
        let mut made = FoundProject {
            id: Some(id.clone()),
            name: text(project, "name"),
            parent: parent.and_then(|parent| projects.get(&parent).copied().flatten()),
            archived: yes(project, "is_archived"),
            custom: Vec::new(),
        };
        if !made.keep("Description", &text(project, "description")) {
            found.odd(Odd::AboutProject);
        }
        projects.insert(id, Some(found.projects.len()));
        found.projects.push(made);
    }
    for _ in records(&answer, "project_notes") {
        found.odd(Odd::AboutProject);
    }

    let mut sections: BTreeMap<String, (i64, usize)> = BTreeMap::new();
    let mut headings: Vec<&Value> = records(&answer, "sections").collect();
    headings.sort_by_key(|section| number(section, "section_order"));
    for section in headings {
        let Some(project) = projects.get(&text(section, "project_id")).copied() else { continue };
        sections.insert(text(section, "id"), (number(section, "section_order"), found.section(&text(section, "name"), project)));
    }

    let mut comments: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    for comment in records(&answer, "notes") {
        comments.entry(text(comment, "item_id")).or_default().push(comment);
    }
    let reminded: BTreeSet<String> = records(&answer, "reminders").map(|reminder| text(reminder, "item_id")).collect();
    let people: BTreeMap<String, String> = records(&answer, "collaborators").map(|person| (text(person, "id"), text(person, "full_name"))).collect();
    let me = text(&answer["user"], "id");

    let mut places: BTreeMap<String, usize> = BTreeMap::new();
    let standing = |item: &Value| {
        let project = projects.get(&text(item, "project_id")).copied().flatten();
        (project, sections.get(&text(item, "section_id")).map(|(order, _)| *order), number(item, "child_order"))
    };
    for (item, parent) in in_order(items, standing) {
        let id = text(item, "id");
        let parent = parent.and_then(|parent| places.get(&parent).copied());
        let mut task = FoundTask {
            known: Known::Theirs(id.clone()),
            title: text(item, "content"),
            notes: text(item, "description"),
            project: projects.get(&text(item, "project_id")).copied().flatten(),
            section: sections.get(&text(item, "section_id")).map(|(_, at)| *at).filter(|_| parent.is_none()),
            parent,
            labels: item["labels"].as_array().into_iter().flatten().filter_map(|label| label.as_str().map(str::to_owned)).collect(),
            priority: u8::try_from(5 - number(item, "priority").clamp(1, 4)).map_or(Priority::P4, Priority::from_u8),
            created: timestamp(&text(item, "added_at")),
            done: yes(item, "checked"),
            done_at: timestamp(&text(item, "completed_at")),
            ..FoundTask::default()
        };
        dates(&mut found, &mut task, item, clock);
        let responsible = text(item, "responsible_uid");
        if responsible != me {
            task.keep("Responsible", people.get(&responsible).map_or("", String::as_str));
        }
        let mut said = comments.remove(&id).unwrap_or_default();
        said.sort_by_key(|comment| text(comment, "posted_at"));
        for comment in said {
            task.note(&text(comment, "content"));
            let file = &comment["file_attachment"];
            let (name, address) = (text(file, "file_name"), text(file, "file_url"));
            task.note(&[name, address].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(": "));
        }
        if reminded.contains(&id) {
            found.odd(Odd::Reminder);
        }
        places.insert(id, found.tasks.len());
        found.tasks.push(task);
    }
    Ok(Account { name: text(&answer["user"], "email"), found })
}

/// The day and time `due` says, held to its zone where it names one.
fn due_of(due: &Value, clock: &Clock) -> Option<Due> {
    let said = text(due, "date");
    if let Some(moment) = timestamp(&said) {
        // A moment of one place's, said on the clock there.
        let named = text(due, "timezone");
        let zone = jiff::tz::TimeZone::get(&named).unwrap_or_else(|_| clock.now.time_zone().clone());
        let there = moment.to_zoned_datetime(zone);
        let time = to_the_minute(there.time());
        return Some(Due { date: there.date(), time: Some(time), timezone: clock.elsewhere(&named, there.date(), time), recurrence: None });
    }
    if said.contains('T') {
        let at: DateTime = said.parse().ok()?;
        return Some(Due { date: at.date(), time: Some(to_the_minute(at.time())), timezone: None, recurrence: None });
    }
    Some(Due::on(said.parse().ok()?))
}

/// Its due date, deadline and length.
fn dates(found: &mut Found, task: &mut FoundTask, item: &Value, clock: &Clock) {
    let due = &item["due"];
    if due.is_object() {
        let phrase = text(due, "string");
        match due_of(due, clock) {
            Some(mut when) => {
                if yes(due, "is_recurring") {
                    // A phrase in another language could say another repeat in English.
                    let lang = text(due, "lang");
                    let read = clock.due(&phrase).filter(|_| lang.is_empty() || lang.starts_with("en"));
                    when.recurrence = read.and_then(|(read, _)| read.recurrence);
                    if when.recurrence.is_none() {
                        task.keep("Repeats", &phrase);
                        found.odd(Odd::Repeat);
                    }
                }
                task.due = Some(when);
            }
            None => {
                task.note(&format!("Due: {phrase}"));
                found.odd(Odd::Date);
            }
        }
    }
    let deadline = text(&item["deadline"], "date");
    if !deadline.is_empty() {
        match clock.day(&deadline) {
            Some((date, _)) => task.deadline = Some(date),
            None => {
                task.note(&format!("Deadline: {deadline}"));
                found.odd(Odd::Date);
            }
        }
    }
    let length = &item["duration"];
    if let Some(amount) = length["amount"].as_u64().filter(|amount| *amount > 0) {
        match (text(length, "unit").as_str(), u32::try_from(amount)) {
            ("minute", Ok(minutes)) => task.estimate_mins = Some(minutes),
            (unit, _) => task.keep("Duration", &format!("{amount} {unit}{}", if amount == 1 { "" } else { "s" })),
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::{Time, Weekday, date, time};
    use serde_json::json;

    use super::*;

    fn read(answer: &Value) -> Account {
        let now = "2026-12-29T10:00:00[America/New_York]".parse().unwrap();
        read_todoist(answer.to_string().as_bytes(), &Clock { now, week_start: Weekday::Monday, day_first: None }).unwrap()
    }

    #[test]
    fn an_account_is_its_projects_sections_and_tasks_in_their_order() {
        let read = read(&json!({
            "user": {"id": "1", "email": "kim@example.com", "inbox_project_id": "p0"},
            "projects": [
                {"id": "p2", "name": "Reports", "parent_id": "p1", "child_order": 1, "description": "For the team"},
                {"id": "p0", "name": "Inbox", "inbox_project": true, "child_order": 0},
                {"id": "p1", "name": "Work", "parent_id": null, "child_order": 1},
                {"id": "p3", "name": "Gone", "is_deleted": true},
            ],
            "sections": [{"id": "s1", "name": "Later", "project_id": "p1", "section_order": 2}],
            "items": [
                {"id": "t3", "content": "Figures", "project_id": "p1", "section_id": "s1", "parent_id": "t2", "child_order": 1, "priority": 1},
                {"id": "t2", "content": "Review", "project_id": "p1", "section_id": "s1", "child_order": 1, "priority": 4, "labels": ["desk"],
                 "description": "Bring notes", "responsible_uid": "2", "duration": {"amount": 45, "unit": "minute"}, "added_at": "2026-12-01T09:00:00.123456Z"},
                {"id": "t1", "content": "Buy milk", "project_id": "p0", "child_order": 9, "priority": 1, "duration": {"amount": 2, "unit": "day"}},
                {"id": "t4", "content": "Old", "project_id": "p1", "is_deleted": true},
            ],
            "notes": [
                {"item_id": "t2", "content": "Second", "posted_at": "2026-12-03T00:00:00Z", "file_attachment": {"file_name": "a.pdf", "file_url": "https://example.com/a.pdf"}},
                {"item_id": "t2", "content": "First", "posted_at": "2026-12-02T00:00:00Z"},
            ],
            "project_notes": [{"project_id": "p1", "content": "About it"}],
            "reminders": [{"item_id": "t2", "type": "relative"}, {"item_id": "t2", "type": "absolute"}],
            "collaborators": [{"id": "2", "full_name": "Alex"}],
        }));
        assert_eq!(read.name, "kim@example.com");
        let found = read.found;
        let projects: Vec<_> = found.projects.iter().map(|project| (project.name.as_str(), project.parent)).collect();
        assert_eq!(projects, [("Work", None), ("Reports", Some(0))]);
        assert_eq!(found.projects[1].custom, [("Description".to_owned(), "For the team".to_owned())]);
        let tasks: Vec<_> = found.tasks.iter().map(|task| (task.title.as_str(), task.project, task.section, task.parent, task.priority)).collect();
        assert_eq!(tasks, [("Buy milk", None, None, None, Priority::P4), ("Review", Some(0), Some(0), None, Priority::P1), ("Figures", Some(0), None, Some(1), Priority::P4)]);
        let review = &found.tasks[1];
        assert_eq!(review.known, Known::Theirs("t2".to_owned()));
        assert_eq!(review.notes, "Bring notes\n\nFirst\n\nSecond\n\na.pdf: https://example.com/a.pdf");
        assert_eq!((review.estimate_mins, review.labels.as_slice(), review.created.is_some()), (Some(45), ["desk".to_owned()].as_slice(), true));
        assert_eq!(review.custom, [("Responsible".to_owned(), "Alex".to_owned())]);
        assert_eq!(found.tasks[0].custom, [("Duration".to_owned(), "2 days".to_owned())]);
        assert_eq!(found.odd, BTreeMap::from([(Odd::AboutProject, 1), (Odd::Reminder, 1)]));
    }

    #[test]
    fn one_with_no_identifier_is_above_nothing() {
        let read = read(&json!({
            "projects": [{"name": "Nameless"}, {"id": "p1", "name": "Work"}],
            "items": [{"content": "Nameless"}, {"id": "t1", "content": "Review", "project_id": "p1"}],
        }));
        assert!(read.found.projects.iter().all(|project| project.parent.is_none()), "{:?}", read.found.projects);
        assert!(read.found.tasks.iter().all(|task| task.parent.is_none()), "{:?}", read.found.tasks);
    }

    #[test]
    fn a_due_date_is_a_day_a_time_anywhere_or_a_moment_in_one_place() {
        let due = |due: Value| read(&json!({"projects": [], "items": [{"id": "t1", "content": "Call", "due": due}]})).found;
        let of = |found: &Found| found.tasks[0].due.clone().unwrap();
        assert_eq!(of(&due(json!({"date": "2027-01-04"}))), Due::on(date(2027, 1, 4)));
        let midnight = of(&due(json!({"date": "2027-01-04T00:00:00"})));
        assert_eq!((midnight.time, midnight.timezone), (Some(Time::midnight()), None), "midnight is a time where one is said");
        let held = of(&due(json!({"date": "2027-01-04T08:00:00.000000Z", "timezone": "Europe/Madrid"})));
        assert_eq!((held.date, held.time, held.timezone.map(|zone| zone.to_string())), (date(2027, 1, 4), Some(time(9, 0, 0, 0)), Some("Europe/Madrid".to_owned())));
        let here = of(&due(json!({"date": "2027-01-04T14:00:00Z", "timezone": "America/New_York"})));
        assert_eq!((here.time, here.timezone), (Some(time(9, 0, 0, 0)), None));
        let weekly = of(&due(json!({"date": "2027-01-04", "string": "every monday", "lang": "en", "is_recurring": true})));
        assert_eq!((weekly.date, weekly.recurrence.unwrap().rrule.as_str()), (date(2027, 1, 4), "FREQ=WEEKLY;BYDAY=MO"));
        let theirs = due(json!({"date": "2027-01-04", "string": "cada lunes", "lang": "es", "is_recurring": true}));
        assert_eq!((theirs.tasks[0].custom[0].1.as_str(), theirs.odd.get(&Odd::Repeat)), ("cada lunes", Some(&1)));
        assert_eq!(due(json!({"date": "soon", "string": "soon"})).odd.get(&Odd::Date), Some(&1));
    }

    #[test]
    fn an_answer_that_is_none_is_refused_and_a_strange_one_is_read_without_a_panic() {
        let now: jiff::ZonedDateTime = "2026-12-29T10:00:00[America/New_York]".parse().unwrap();
        let clock = Clock { now, week_start: Weekday::Monday, day_first: None };
        for answer in ["", "[]", "{}", r#"{"error":"Forbidden"}"#, r#"{"items":{},"projects":[]}"#] {
            assert!(read_todoist(answer.as_bytes(), &clock).is_err(), "{answer}");
        }
        for (projects, items) in [
            (json!([{"id": "a", "parent_id": "b"}, {"id": "b", "parent_id": "a"}, 3, null]), json!([{"id": "x", "parent_id": "x"}, {}, 7])),
            (json!([{"id": 5, "inbox_project": true}]), json!([{"id": 1, "project_id": 5, "priority": -900, "due": {"date": "9999-12-31T23:59:59Z", "timezone": "None"}, "duration": {"amount": 99_999_999_999_u64, "unit": "minute"}}])),
        ] {
            read(&json!({"projects": projects, "items": items}));
        }
    }
}
