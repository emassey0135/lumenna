//! Google Tasks, as Google Takeout writes them: `Tasks.json`, every list with its tasks.
//!
//! It is what the Tasks API answers, <https://developers.google.com/workspace/tasks/reference/rest/v1/tasks>,
//! a list's tasks beside it, with a few names of its own (`starred`, `scheduled_time`, and a list's
//! `recurrences`), which Google describes nowhere: they are read as the files people have published have
//! them. Those say one key twice in a list, so nothing here is read as a record that would refuse that.
//!
//! A repeating task is there once for each time it fell, all naming one of the list's `recurrences`:
//! here it is one task, due when the first of those still to do is, those done its completions.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use lumenna_core::model::{Due, Recurrence};
use lumenna_core::recur::Rule;
use serde_json::Value;

use crate::found::{Found, FoundProject, FoundTask, Known, Odd, System, nested};
use crate::omnifocus::unread;
use crate::values::{Clock, days_after, repeating, timestamp, to_the_minute};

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

/// How a file's moments are read.
struct Reading<'a> {
    clock: &'a Clock,
    /// Whether midnight in UTC is a day in it, rather than a time of day where the person is.
    utc_days: bool,
}

/// The day that begins at `at` in `zone`, where one does.
fn begins(at: Timestamp, zone: TimeZone) -> Option<Date> {
    let there = at.to_zoned_datetime(zone);
    (there.time() == Time::midnight()).then(|| there.date())
}

impl Reading<'_> {
    fn here(&self) -> TimeZone {
        self.clock.now.time_zone().clone()
    }

    /// The day `due` says. Google keeps a day alone, as midnight: in UTC, or where the person was.
    fn day(&self, due: &str) -> Option<Date> {
        let at = timestamp(due)?;
        let utc = at.to_zoned_datetime(TimeZone::UTC);
        Some(begins(at, self.here()).unwrap_or_else(|| if utc.hour() < 12 { utc.date() } else { days_after(utc.date(), 1) }))
    }

    /// When `given` is due: where it stands in the calendar, which is a day where it stands at midnight,
    /// and else the day its `due` says.
    fn due(&self, given: &Value) -> Option<Due> {
        let due = text(given, "due");
        let Some(at) = timestamp(stands(given)).filter(|at| Some(*at) != timestamp(due)) else { return self.day(due).map(Due::on) };
        let day = begins(at, self.here()).or_else(|| begins(at, TimeZone::UTC).filter(|_| due.is_empty() && self.utc_days));
        Some(day.map_or_else(
            || {
                let here = at.to_zoned_datetime(self.here());
                Due { time: Some(to_the_minute(here.time())), ..Due::on(here.date()) }
            },
            Due::on,
        ))
    }
}

/// Where a task stands in the calendar, as the file says it.
fn stands(given: &Value) -> &str {
    let times = all(given, "scheduled_time");
    times.iter().rfind(|time| is(time, "current")).or(times.last()).map_or("", |time| text(time, "start"))
}

/// Whether midnight in UTC is a day in `lists`, as in older files, or a time of day, as in those that
/// have a day at midnight where the person is: whichever of the two more of its tasks stand at.
fn utc_days(lists: &[&Value], clock: &Clock) -> bool {
    let (mut utc, mut here) = (0, 0);
    for task in lists.iter().flat_map(|list| all(list, "items")).filter(|task| text(task, "due").is_empty()) {
        if let Some(at) = timestamp(stands(task)) {
            utc += usize::from(begins(at, TimeZone::UTC).is_some());
            here += usize::from(begins(at, clock.now.time_zone().clone()).is_some());
        }
    }
    utc >= here
}

/// How one of a list's `recurrences` repeats, as a rule: none where it says nothing known here.
fn rule_of(recurrence: &Value) -> Option<String> {
    let schedule = &recurrence["schedule"];
    let interval = &schedule["interval"];
    let number = |of: &Value| of.as_i64().or_else(|| of.as_str()?.trim().parse().ok());
    let weekday = |of: &Value| of.as_str().and_then(|name| ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].into_iter().find(|day| name.to_uppercase().starts_with(day)));
    let given = |name: &str| interval.get(name).filter(|of| !of.is_null());
    let mut rule = if given("daily").is_some() {
        "FREQ=DAILY".to_owned()
    } else if let Some(weekly) = given("weekly") {
        let days = all(weekly, "day_of_week").iter().map(weekday).collect::<Option<Vec<_>>>()?;
        if days.is_empty() { "FREQ=WEEKLY".to_owned() } else { format!("FREQ=WEEKLY;BYDAY={}", days.join(",")) }
    } else if let Some(monthly) = given("monthly") {
        if let Some(on) = monthly.get("monthly_day_of_week").filter(|on| !on.is_null()) {
            let week = if is(on, "last_week") { -1 } else { number(&on["week_number"])? };
            format!("FREQ=MONTHLY;BYDAY={week}{}", weekday(&on["day_of_week"])?)
        } else {
            number(&monthly["day_of_month"]).map_or_else(|| "FREQ=MONTHLY".to_owned(), |day| format!("FREQ=MONTHLY;BYMONTHDAY={day}"))
        }
    } else {
        given("yearly")?;
        "FREQ=YEARLY".to_owned()
    };
    match interval.get("interval_multiplier").map(number) {
        None | Some(Some(1)) => {}
        Some(every) => rule.push_str(&format!(";INTERVAL={}", every?)),
    }
    if let Some(end) = schedule.get("end_condition").filter(|end| !end.is_null()) {
        let last = timestamp(text(end, "date_boundary"))?.to_zoned_datetime(TimeZone::UTC).date();
        rule.push_str(&format!(";UNTIL={}", last.strftime("%Y%m%d")));
    }
    Rule::parse(&rule).ok()?;
    Some(rule)
}

/// Whether a time a repeating task fell went by without being done.
fn missed(given: &Value) -> bool {
    text(given, "visibility") == "PAST_HIDDEN"
}

/// The one task a repeating one is, from the times it `fell`, given in any order. `parent` is what the
/// first of them is under.
fn repeated(found: &mut Found, recurrence: &Value, fell: &[&Value], project: Option<usize>, parent: Option<usize>, reading: &Reading<'_>) -> FoundTask {
    let day = |given: &Value| reading.due(given).map(|due| (due.date, due.time));
    let mut fell = fell.to_vec();
    fell.sort_by_key(|given| day(given));
    let completed = |given: &Value| text(given, "status") == "completed";
    let to_do = fell.iter().find(|given| !completed(given) && !missed(given)).copied();
    let from = to_do.or_else(|| fell.iter().rfind(|given| completed(given)).copied()).or(fell.last().copied()).expect("a repeating task fell at least once");
    let mut made = task(found, from, project, parent, reading);
    made.known = Known::Theirs(text(recurrence, "id").to_owned());
    let rule = rule_of(recurrence).map(|rrule| Recurrence { rrule, from_completion: false });
    if rule.is_none() {
        made.keep("Repeats", &recurrence["schedule"].to_string());
        found.odd(Odd::Repeat);
    }
    let rule = rule.filter(|_| !is(recurrence, "stopped"));
    // With none left to do, it is due when it next falls. If it never does, it stands as the last time it
    // was done has it, or is still to do where it never was.
    let last = fell.iter().filter_map(|given| day(given)).next_back().map(|(day, _)| day);
    let next = match (&rule, last) {
        (Some(rule), Some(last)) if to_do.is_none() => Rule::parse(&rule.rrule).and_then(|rule| rule.next_after(last, last)).ok().flatten(),
        _ => None,
    };
    if let (Some(due), Some(next)) = (&mut made.due, next) {
        due.date = next;
    }
    if next.is_some() {
        (made.done, made.done_at) = (false, None);
    }
    if let Some(rule) = rule.filter(|_| to_do.is_some() || next.is_some()) {
        made.due = repeating(reading.clock, made.due.take(), rule);
    }
    for given in fell {
        let on = day(given).map(|(day, _)| day);
        if !std::ptr::eq(given, from) {
            // What only that time says is kept, by the day it was.
            let other = task(found, given, project, parent, reading);
            let dated = |said: &str| on.map_or_else(|| said.to_owned(), |on| format!("{on}: {said}"));
            if other.title != made.title && !other.title.is_empty() {
                made.note(&dated(&other.title));
            }
            if !other.notes.is_empty() && !made.notes.contains(&other.notes) {
                made.note(&dated(&other.notes));
            }
            for label in other.labels {
                if !made.labels.contains(&label) {
                    made.labels.push(label);
                }
            }
        }
        if let (Some(on), Some(at)) = (on, timestamp(text(given, "completed")))
            && completed(given)
            && !(made.done && std::ptr::eq(given, from))
            && !made.rounds.iter().any(|(round, _)| *round == on)
        {
            made.rounds.push((on, at));
        }
    }
    made
}

/// How many tasks `lists` hold.
pub(crate) fn count(lists: &[&Value]) -> usize {
    lists.iter().map(|list| all(list, "items").len()).sum()
}

pub(crate) fn read(lists: &[&Value], clock: &Clock) -> Found {
    let mut found = Found::new(System::GoogleTasks);
    let reading = Reading { clock, utc_days: utc_days(lists, clock) };
    // Older files say nothing of what repeats.
    let mut unsaid = !lists.iter().any(|list| list.get("recurrences").is_some());
    for list in lists {
        let recurrences: BTreeMap<&str, &Value> = all(list, "recurrences").iter().map(|recurrence| (text(recurrence, "id"), recurrence)).filter(|(id, _)| !id.is_empty()).collect();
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
        let mut fell: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
        for task in &tasks {
            let of = text(task, "task_recurrence_id");
            if recurrences.contains_key(of) {
                fell.entry(of).or_default().push(task);
            }
            unsaid |= !of.is_empty() && !recurrences.contains_key(of);
        }
        let mut made: BTreeMap<&str, usize> = BTreeMap::new();
        let mut places = vec![0; tasks.len()];
        for at in nested(&mut parents) {
            let of = text(tasks[at], "task_recurrence_id");
            if let Some(place) = made.get(of) {
                // Any other time it falls went in with the first.
                places[at] = *place;
                continue;
            }
            places[at] = found.tasks.len();
            let parent = parents[at].map(|parent| places[parent]);
            let read = match fell.get(of) {
                Some(fell) => {
                    made.insert(of, places[at]);
                    repeated(&mut found, recurrences[of], fell, project, parent, &reading)
                }
                None => task(&mut found, tasks[at], project, parent, &reading),
            };
            found.tasks.push(read);
        }
    }
    if unsaid {
        found.odd(Odd::RepeatUnsaid);
    }
    found
}

fn task(found: &mut Found, given: &Value, project: Option<usize>, parent: Option<usize>, reading: &Reading<'_>) -> FoundTask {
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
    task.due = reading.due(given);
    for (name, text) in [("Due", said("due")), ("Scheduled", stands(given)), ("Created", said("created")), ("Completed", said("completed"))] {
        if timestamp(text).is_none() {
            unread(found, &mut task, name, text);
        }
    }
    task
}
