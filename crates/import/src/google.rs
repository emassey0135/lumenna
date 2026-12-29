//! Google Tasks, as Google Takeout writes them: `Tasks.json`, every list with its tasks.
//!
//! It is what the Tasks API answers, <https://developers.google.com/workspace/tasks/reference/rest/v1/tasks>,
//! a list's tasks beside it, with a few names of its own (`starred`, `scheduled_time`). Files people have
//! published say one key twice in a list, so nothing here is read as a record that would refuse that.

use std::collections::BTreeMap;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use lumenna_core::model::Due;
use serde_json::Value;

use crate::found::{Found, FoundProject, FoundTask, Known, Odd, System, nested};
use crate::omnifocus::unread;
use crate::values::{Clock, days_after, timestamp, to_the_minute};

fn text<'a>(of: &'a Value, name: &str) -> &'a str {
    of.get(name).and_then(Value::as_str).map_or("", str::trim)
}

fn all<'a>(of: &'a Value, name: &str) -> &'a [Value] {
    of.get(name).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn is(of: &Value, name: &str) -> bool {
    of.get(name).and_then(Value::as_bool) == Some(true)
}

/// The lists of `json`, where it is Google's: all of them, or the one it is.
pub(crate) fn lists(json: &Value) -> Option<Vec<&Value>> {
    match text(json, "kind") {
        "tasks#taskLists" => Some(all(json, "items").iter().collect()),
        "tasks#tasks" | "tasks#taskList" => Some(vec![json]),
        _ => None,
    }
}

/// The day a task is due. Google keeps a day alone, as midnight: in UTC, or, in older files, where the
/// person was.
fn day(due: &str) -> Option<Date> {
    let at = timestamp(due)?.to_zoned_datetime(TimeZone::UTC);
    Some(if at.hour() < 12 { at.date() } else { days_after(at.date(), 1) })
}

/// How many tasks `lists` hold.
pub(crate) fn count(lists: &[&Value]) -> usize {
    lists.iter().map(|list| all(list, "items").len()).sum()
}

pub(crate) fn read(lists: &[&Value], clock: &Clock) -> Found {
    let mut found = Found::new(System::GoogleTasks);
    for list in lists {
        let (name, id) = (text(list, "title"), text(list, "id"));
        let project = (!name.eq_ignore_ascii_case("inbox")).then(|| {
            let id = (!id.is_empty()).then(|| id.to_owned());
            found.projects.push(FoundProject { id, name: name.to_owned(), ..FoundProject::default() });
            found.projects.len() - 1
        });
        let (mut tasks, deleted): (Vec<&Value>, Vec<&Value>) = all(list, "items").iter().partition(|task| !is(task, "deleted"));
        for _ in deleted {
            found.odd(Odd::Deleted);
        }
        // Each one's place among those beside it, written so that text sorts it.
        tasks.sort_by_key(|task| text(task, "position"));
        let ids: BTreeMap<&str, usize> = tasks.iter().enumerate().map(|(at, task)| (text(task, "id"), at)).filter(|(id, _)| !id.is_empty()).collect();
        let mut parents: Vec<Option<usize>> = tasks.iter().map(|task| ids.get(text(task, "parent")).copied()).collect();
        let mut places = vec![0; tasks.len()];
        for at in nested(&mut parents) {
            places[at] = found.tasks.len();
            let read = task(&mut found, tasks[at], project, parents[at].map(|parent| places[parent]), clock);
            found.tasks.push(read);
        }
    }
    found
}

fn task(found: &mut Found, given: &Value, project: Option<usize>, parent: Option<usize>, clock: &Clock) -> FoundTask {
    let said = |name: &str| text(given, name);
    let mut task = FoundTask {
        known: if said("id").is_empty() { Known::Name } else { Known::Theirs(said("id").to_owned()) },
        title: said("title").to_owned(),
        notes: said("notes").to_owned(),
        project,
        parent,
        created: timestamp(said("created")),
        done: said("status") == "completed",
        done_at: timestamp(said("completed")),
        ..FoundTask::default()
    };
    if is(given, "starred") {
        task.labels.push("Starred".to_owned());
    }
    // What it was made from: a mail, a document.
    for link in all(given, "links") {
        task.note([text(link, "description"), text(link, "link")].join(" ").trim());
    }
    // A time of day is only in when it stands in the calendar; one that says no more than the day is
    // the day.
    let stands = all(given, "scheduled_time").iter().rfind(|time| is(time, "current")).map_or("", |time| text(time, "start"));
    task.due = match timestamp(stands).filter(|at| Some(*at) != timestamp(said("due"))) {
        Some(at) => {
            let here = at.to_zoned_datetime(clock.now.time_zone().clone());
            Some(Due { time: Some(to_the_minute(here.time())), ..Due::on(here.date()) })
        }
        None => day(said("due")).map(Due::on),
    };
    for (name, text) in [("Due", said("due")), ("Scheduled", stands), ("Created", said("created")), ("Completed", said("completed"))] {
        if timestamp(text).is_none() {
            unread(found, &mut task, name, text);
        }
    }
    task
}
