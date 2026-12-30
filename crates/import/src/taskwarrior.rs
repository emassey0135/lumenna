//! Taskwarrior's `task export`: a JSON array of tasks, or an object a line where `json.array` is off.
//!
//! The attributes are those of <https://github.com/GothenburgBitFactory/taskwarrior/blob/develop/doc/devel/rfcs/task.md>. One that repeats is a
//! template there, `recurring`, with a task of its own for each time it falls: here it is one task,
//! due when the first of those still to do is, those done its completions.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Time;
use lumenna_core::model::{Due, Priority, Recurrence, Start};
use lumenna_core::recur::Rule;
use serde_json::{Map, Value};

use crate::found::{Found, FoundTask, Known, Odd, System};
use crate::values::{Clock, Moment, repeating, timestamp};

type Attributes = Map<String, Value>;

/// The tasks in `text`, where it is an export.
pub(crate) fn tasks(text: &str) -> Option<Vec<Attributes>> {
    let whole = serde_json::from_str::<Vec<Attributes>>(text);
    let tasks = whole.or_else(|_| {
        text.lines().map(|line| line.trim().trim_end_matches(',')).filter(|line| !line.is_empty()).map(serde_json::from_str).collect::<Result<Vec<Attributes>, _>>()
    });
    tasks.ok().filter(|tasks| !tasks.is_empty() && tasks.iter().all(|task| ["uuid", "description", "status"].iter().all(|name| task.contains_key(*name))))
}

/// What Taskwarrior itself gives a task that is read by name below, or that is its own working.
const ITS_OWN: [&str; 26] = [
    "id", "uuid", "description", "status", "entry", "modified", "start", "end", "due", "until", "wait", "scheduled", "recur", "rtype", "mask", "imask", "parent", "last",
    "template", "project", "priority", "depends", "tags", "annotations", "urgency", "relativeRecurrence",
];

fn text<'a>(of: &'a Attributes, name: &str) -> &'a str {
    of.get(name).and_then(Value::as_str).map_or("", str::trim)
}

/// When `text` says, on the person's clock. The last second of a day, as `eod` and `eom` are written,
/// is the day.
fn when(text: &str, clock: &Clock) -> Option<Moment> {
    let (date, time) = clock.local(timestamp(text)?);
    Some((date, time.filter(|time| *time != Time::constant(23, 59, 0, 0))))
}

/// `recur` as a rule: "weekly", "3wks", "2 months", "P1M".
fn rule_of(recur: &str) -> Option<String> {
    let recur = recur.trim().to_lowercase();
    let (every, unit) = match recur.as_str() {
        "weekdays" => return Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".to_owned()),
        "daily" => (1, "d"),
        "weekly" => (1, "w"),
        "biweekly" | "fortnight" | "sennight" => (if recur == "sennight" { 1 } else { 2 }, "w"),
        "monthly" => (1, "mo"),
        "bimonthly" => (2, "mo"),
        "quarterly" => (3, "mo"),
        "semiannual" => (6, "mo"),
        "annual" | "yearly" => (1, "y"),
        "biannual" | "biyearly" => (2, "y"),
        _ => {
            let iso = recur.strip_prefix('p');
            let given = iso.unwrap_or(&recur);
            let digits = given.find(|c: char| !c.is_ascii_digit())?;
            let every = if digits == 0 { 1 } else { given[..digits].parse().ok()? };
            // In ISO's a month is an M; by itself Taskwarrior has it as minutes.
            (every, match given[digits..].trim() { "m" if iso.is_some() => "mo", unit => unit })
        }
    };
    let (freq, times) = match unit {
        "d" | "day" | "days" => ("DAILY", 1),
        "w" | "wk" | "wks" | "week" | "weeks" => ("WEEKLY", 1),
        "mo" | "mos" | "mth" | "mths" | "mnth" | "mnths" | "month" | "months" => ("MONTHLY", 1),
        "q" | "qtr" | "qtrs" | "quarter" | "quarters" => ("MONTHLY", 3),
        "y" | "yr" | "yrs" | "year" | "years" => ("YEARLY", 1),
        _ => return None,
    };
    let every: u32 = u32::checked_mul(every, times)?;
    let rule = if every == 1 { format!("FREQ={freq}") } else { format!("FREQ={freq};INTERVAL={every}") };
    Rule::parse(&rule).ok()?;
    Some(rule)
}

/// The times a repeating task fell, by its template's identifier.
#[derive(Default)]
struct Series<'a> {
    template: Option<&'a Attributes>,
    falls: Vec<&'a Attributes>,
}

pub(crate) fn read(tasks: &[Attributes], clock: &Clock) -> Found {
    let mut found = Found::new(System::Taskwarrior);
    let mut series: BTreeMap<&str, Series<'_>> = BTreeMap::new();
    for task in tasks {
        if text(task, "status") == "recurring" {
            series.entry(text(task, "uuid")).or_default().template = Some(task);
        } else if !text(task, "parent").is_empty() && text(task, "status") != "deleted" {
            series.entry(text(task, "parent")).or_default().falls.push(task);
        }
    }
    // One is a series only where its rule reads, and none once its template is deleted.
    series.retain(|_, series| series.template.or(series.falls.first().copied()).is_some_and(|from| rule_of(text(from, "recur")).is_some()));
    let gone: BTreeSet<&str> = tasks.iter().filter(|task| text(task, "status") == "deleted").map(|task| text(task, "uuid")).collect();
    series.retain(|template, _| !gone.contains(template));

    let mut places: BTreeMap<&str, usize> = BTreeMap::new();
    let mut waits: Vec<&Attributes> = Vec::new();
    let fell: BTreeSet<&str> = tasks.iter().map(|task| text(task, "parent")).filter(|parent| !parent.is_empty()).collect();
    let mut made: BTreeSet<&str> = BTreeSet::new();
    for task in tasks {
        let own = if text(task, "status") == "recurring" { text(task, "uuid") } else { text(task, "parent") };
        if let Some(fell) = series.get(own).filter(|_| text(task, "status") != "deleted") {
            if made.insert(own) {
                let place = found.tasks.len();
                places.insert(own, place);
                places.extend(fell.falls.iter().map(|fall| (text(fall, "uuid"), place)));
                let (from, read) = repeated(&mut found, own, fell, clock);
                found.tasks.push(read);
                waits.push(from);
            }
            // Any other time it falls went in with the first.
            continue;
        }
        match text(task, "status") {
            "deleted" => found.odd(Odd::Deleted),
            status => {
                let mut read = one(&mut found, task, clock);
                if !text(task, "recur").is_empty() {
                    read.keep("Repeats", text(task, "recur"));
                    if status == "recurring" {
                        found.odd(Odd::Repeat);
                    }
                }
                // A template whose rule does not read has its times as tasks already.
                if status == "recurring" && fell.contains(text(task, "uuid")) {
                    continue;
                }
                places.insert(text(task, "uuid"), found.tasks.len());
                found.tasks.push(read);
                waits.push(task);
            }
        }
    }
    for (at, task) in waits.iter().enumerate() {
        let on: Vec<&str> = match task.get("depends") {
            Some(Value::Array(all)) => all.iter().filter_map(Value::as_str).collect(),
            Some(Value::String(all)) => all.split(',').map(str::trim).collect(),
            _ => Vec::new(),
        };
        if on.iter().any(|on| !on.is_empty() && !places.contains_key(on) && !gone.contains(on)) {
            found.odd(Odd::Waits);
        }
        let mut depends: Vec<usize> = on.iter().filter_map(|on| places.get(on).copied()).filter(|on| *on != at).collect();
        depends.dedup();
        found.tasks[at].depends = depends;
    }
    found
}

/// The one task a repeating one is, `own` its template's identifier, and which of the file's it was
/// read from: the first time it falls that is still to do, which may have been changed by itself.
fn repeated<'a>(found: &mut Found, own: &str, series: &Series<'a>, clock: &Clock) -> (&'a Attributes, FoundTask) {
    let mut to_do: Vec<&Attributes> = series.falls.iter().filter(|fall| !matches!(text(fall, "status"), "completed" | "deleted")).copied().collect();
    to_do.sort_by_key(|fall| text(fall, "due"));
    let from = to_do.first().copied().or(series.template).or(series.falls.last().copied()).expect("a series has a template or a time it fell");
    let mut task = one(found, from, clock);
    let template = series.template.unwrap_or(from);
    task.known = Known::Theirs(own.to_owned());
    // With none left to do and no template there is nothing to come.
    task.done = to_do.is_empty() && series.template.is_none();
    if let Some(rule) = rule_of(text(template, "recur")) {
        let until = clock.day(text(template, "until")).map(|(day, _)| format!("{rule};UNTIL={}", day.strftime("%Y%m%d"))).filter(|rule| Rule::parse(rule).is_ok());
        if until.is_some() {
            task.custom.retain(|(name, _)| name != "Until");
        }
        task.due = repeating(clock, task.due.take(), Recurrence { rrule: until.unwrap_or(rule), from_completion: false });
    }
    for fall in &series.falls {
        if !std::ptr::eq(*fall, from) {
            // What only that time says is kept, by the day it was.
            let other = one(&mut Found::new(System::Taskwarrior), fall, clock);
            let day = other.due.as_ref().map(|due| format!("{}, ", due.date)).unwrap_or_default();
            for said @ (name, text) in &other.custom {
                if !task.custom.contains(said) && !["Started", "Until"].contains(&name.as_str()) {
                    task.note(&format!("{day}{name}: {text}"));
                }
            }
            if !task.notes.contains(&other.notes) {
                task.note(&other.notes);
            }
        }
        if text(fall, "status") == "completed"
            && let (Some((day, _)), Some(at)) = (when(text(fall, "due"), clock), timestamp(text(fall, "end")))
        {
            task.rounds.push((day, at));
        }
    }
    (from, task)
}

fn one(found: &mut Found, given: &Attributes, clock: &Clock) -> FoundTask {
    let said = |name: &str| text(given, name);
    let mut project = None;
    for name in said("project").split('.').map(str::trim).filter(|name| !name.is_empty()) {
        project = Some(found.project(name, project));
    }
    let mut task = FoundTask {
        known: Known::Theirs(said("uuid").to_owned()),
        title: said("description").to_owned(),
        project,
        labels: given.get("tags").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
        created: timestamp(said("entry")),
        done: said("status") == "completed",
        done_at: timestamp(said("end")),
        ..FoundTask::default()
    };
    match said("priority") {
        "H" => task.priority = Priority::P1,
        "M" => task.priority = Priority::P2,
        "L" => task.priority = Priority::P3,
        other => task.keep("Priority", other),
    }
    task.due = when(said("due"), clock).map(|(date, time)| Due { time, ..Due::on(date) });
    if task.due.is_none() {
        crate::omnifocus::unread(found, &mut task, "Due", said("due"));
    }
    // It is out of the way until the later of the two, which is when it starts.
    let mut starts: Vec<(&str, Moment)> = Vec::new();
    for (name, text) in [("Wait", said("wait")), ("Scheduled", said("scheduled"))] {
        match when(text, clock) {
            Some(at) => starts.push((name, at)),
            None => crate::omnifocus::unread(found, &mut task, name, text),
        }
    }
    starts.sort_by_key(|(_, at)| *at);
    if let Some((_, (date, time))) = starts.pop() {
        // `someday` and `later` are a day at the end of its calendar, which was once the end of 32 bits.
        let ends = date.year() >= 9999 || (date.year(), date.month()) == (2038, 1) && (17..=19).contains(&date.day());
        task.start = Some(if ends { Start::Someday } else { Start::On(date) });
        if time.is_some() {
            found.odd(Odd::StartTime);
        }
        for (name, at) in starts.into_iter().filter(|(_, at)| at.0 != date) {
            task.keep(name, &spoken(at));
        }
    }
    for (name, attribute) in [("Until", "until"), ("Started", "start")] {
        task.keep(name, &when(said(attribute), clock).map_or_else(|| said(attribute).to_owned(), spoken));
    }
    for annotation in given.get("annotations").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object) {
        let day = when(text(annotation, "entry"), clock).map(|(day, _)| format!("{day}: ")).unwrap_or_default();
        task.note(&format!("{day}{}", text(annotation, "description")));
    }
    // What the person defined, by the name they gave it.
    for (name, value) in given.iter().filter(|(name, _)| !ITS_OWN.contains(&name.as_str())) {
        let value = match value {
            Value::Null => continue,
            Value::String(text) => when(text, clock).map_or_else(|| text.clone(), spoken),
            // A whole number is written as Taskwarrior does, "3.000000".
            Value::Number(number) => number.as_f64().map_or_else(|| number.to_string(), |number| number.to_string()),
            other => other.to_string(),
        };
        task.keep(name, &value);
    }
    task
}

/// A day, and its time where it has one, as a field says it.
fn spoken((date, time): Moment) -> String {
    time.map_or_else(|| date.to_string(), |time| format!("{date} {}", time.strftime("%H:%M")))
}

#[cfg(test)]
mod tests {
    use super::rule_of;

    #[test]
    fn a_repeat_is_read_however_taskwarrior_writes_it() {
        for (recur, rule) in [
            ("weekly", "FREQ=WEEKLY"),
            ("weekdays", "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"),
            ("3wks", "FREQ=WEEKLY;INTERVAL=3"),
            ("2 months", "FREQ=MONTHLY;INTERVAL=2"),
            ("P1M", "FREQ=MONTHLY"),
            ("P2W", "FREQ=WEEKLY;INTERVAL=2"),
            ("2q", "FREQ=MONTHLY;INTERVAL=6"),
            ("day", "FREQ=DAILY"),
        ] {
            assert_eq!(rule_of(recur).as_deref(), Some(rule), "{recur}");
        }
        for recur in ["PT4H", "30min", "5m", "", "when I can"] {
            assert_eq!(rule_of(recur), None, "{recur}");
        }
    }
}
