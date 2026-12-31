//! Reading a calendar followed by its address: everything it holds, each time it is asked, where a file
//! is read once ([`crate::ics`]).
//!
//! What it holds is its events and what is to be done. A `VTODO` is a task, and so is what Canvas, a
//! school's system, writes as an event and is none: an assignment, at the moment it is due. Canvas names
//! each entry's kind in its `UID`, and ends each title with its course's code.
//!
//! Its past is left out: a calendar years old holds thousands of events nobody will plan around, and
//! each would be written into the person's history for good.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use lumenna_core::external::{Told, project_id};
use lumenna_core::id::ProjectId;
use lumenna_core::model::{BlockSeries, Due, ExternalProvider, Priority, Recurrence, Task, TzName};
use lumenna_core::order::OrderKey;
use lumenna_core::recur::{self, Rule};

use crate::ics::{At, Events, Part, Reader, is_calendar, read_but, summary};
use crate::values::Clock;
use crate::{LARGEST, Refusal, few_enough, table};

/// What a to-do says of its task. The rest, when to start it and what it is worth, is the person's.
const TO_DO: &[&str] = &["title", "notes", "due", "priority"];

/// What Canvas says of an assignment: its notes are the person's, begun with what the course says.
const ASSIGNMENT: &[&str] = &["title", "due"];

/// The `UID`s Canvas gives what is due: an assignment, one with a date of its own for some students,
/// and a part of one.
const ASSIGNMENTS: [&str; 3] = ["event-assignment-", "event-assignment-override-", "event-sub-assignment-"];

/// How many days ahead a repeating event is looked for in: one with none in them is over, or as good.
const AHEAD: i32 = 2 * 366;

/// What a calendar holds.
#[derive(Debug, Clone, Default)]
pub struct Feed {
    /// What it calls itself.
    pub name: Option<String>,
    /// The time zone it says it is kept in.
    pub zone: Option<String>,
    /// Its events, from the day asked for on.
    pub blocks: Vec<Told<BlockSeries>>,
    /// What is to be done.
    pub tasks: Vec<Told<Task>>,
    /// Those of [`tasks`](Self::tasks) it says are done, by the name it has for each.
    pub done: BTreeSet<String>,
    /// The projects those are in, a course each, by the identifier each would have here and its code.
    pub projects: BTreeMap<ProjectId, String>,
}

/// Reads the calendar `bytes` hold, of events from `from` on. A moment that names no place is put on
/// the clock of `clock`, which has to be the calendar's own and not this device's: two devices that
/// each read it by their own would go on changing what the other wrote.
///
/// # Errors
///
/// If it is no calendar, or holds more than is taken in at once.
pub fn read_feed(bytes: &[u8], clock: &Clock, from: Date) -> Result<Feed, Refusal> {
    if bytes.len() > LARGEST {
        return Err(Refusal::new("it holds more than Lumenna reads of a calendar at once"));
    }
    let no_calendar = |text: &str| {
        let page = text.trim_start().get(..1) == Some("<");
        Refusal::new(if page { "that address is a web page and not a calendar: look for one that ends in .ics, or is called iCal" } else { "that address holds no calendar" })
    };
    let Some((text, _)) = table::text_of(bytes) else { return Err(no_calendar("")) };
    if !is_calendar(&text) {
        return Err(no_calendar(&text));
    }
    // What is missing from a whole one is gone from there; from one cut short on its way, nothing is.
    let file = Part::read(&text);
    if file.cut_short {
        return Err(Refusal::new("only part of it came"));
    }
    let said = |names: [&str; 2]| {
        let calendars = file.parts.iter().filter(|part| part.kind == "VCALENDAR");
        calendars.flat_map(|calendar| names.map(|name| one_line(&calendar.text(name)))).find(|said| !said.is_empty())
    };
    let mut feed = Feed { name: said(["X-WR-CALNAME", "NAME"]), zone: said(["X-WR-TIMEZONE", "TIMEZONE-ID"]), ..Feed::default() };
    // One to-do said twice is as first said; a repeating one's days that are otherwise are not kept.
    let mut seen = BTreeSet::new();
    let events = read_but(&file, clock, |reader, part| {
        let uid = part.text("UID");
        let task = match part.kind.as_str() {
            "VTODO" if part.line("RECURRENCE-ID").is_some() || part.text("STATUS").eq_ignore_ascii_case("CANCELLED") => return Ok(true),
            "VTODO" => to_do(reader, part),
            "VEVENT" if ASSIGNMENTS.iter().any(|kind| uid.starts_with(kind)) => feed.assignment(reader, part),
            "VEVENT" => return Ok(is_over(reader, part, from)),
            _ => return Ok(true),
        };
        let Some((task, says)) = task else { return Ok(true) };
        let id = if uid.is_empty() { task.title.clone() } else { uid };
        if !seen.insert(id.clone()) {
            return Ok(true);
        }
        few_enough(seen.len())?;
        if part.kind == "VTODO" && (part.text("STATUS").eq_ignore_ascii_case("COMPLETED") || part.line("COMPLETED").is_some()) {
            feed.done.insert(id.clone());
        }
        feed.tasks.push(Told { external_id: id, record: task, says, days: BTreeMap::new() });
        Ok(true)
    })?;
    let Events { mut blocks, days, .. } = events;
    // A day of an event that is not itself there, as where one is asked to a single meeting of many.
    blocks.extend(days.iter().filter_map(crate::LoneDay::alone));
    let far = from.saturating_add(jiff::Span::new().days(AHEAD));
    blocks.retain(|told| {
        // Its days are found by the one each starts on, and one under way started before.
        let lasts = told.record.days.unwrap_or(told.record.duration_mins / (24 * 60) + 1);
        let since = from.saturating_sub(jiff::Span::new().days(i64::from(lasts.saturating_sub(1))));
        recur::expand(&told.record, |_| None, &(since..=far)).is_ok_and(|days| !days.is_empty()) || told.record.start_date > far
    });
    feed.blocks = blocks;
    Ok(feed)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether the event `part`, which happens once, ended before `from`: told apart before it is read any
/// further, so that what is refused as too much is what would be taken in.
fn is_over(reader: &Reader, part: &Part, from: Date) -> bool {
    if ["RRULE", "RDATE", "RECURRENCE-ID", "DURATION"].iter().any(|name| part.line(name).is_some()) {
        return false;
    }
    let ends = part.line("DTEND").or_else(|| part.line("DTSTART")).and_then(|line| reader.at(line));
    // A day either way, for whatever clocks the two are by.
    ends.is_some_and(|(ends, _)| ends.date().tomorrow().is_ok_and(|day| day < from))
}

/// When `at` is, as a task's due date has it, on the clock of the calendar.
fn due(reader: &Reader, at: &At) -> Due {
    let own = reader.clock.now.time_zone();
    match at {
        At::Day(date) => Due::on(*date),
        At::Time(..) => {
            let here = at.by(Some(own));
            Due { timezone: at.has_place().then(|| own.iana_name()).flatten().map(TzName::new), ..Due::at(here.date(), here.time()) }
        }
    }
}

/// A to-do as a task.
fn to_do(reader: &Reader, part: &Part) -> Option<(Task, &'static [&'static str])> {
    let title = summary(part);
    let mut task = Task::new(ProjectId::INBOX, if title.is_empty() { "To-do with no name" } else { &title }, OrderKey::middle());
    task.notes = part.text("DESCRIPTION");
    // RFC 5545, 3.8.1.9: one is the highest, nine the lowest, and none is said by nought.
    task.priority = match part.text("PRIORITY").parse::<u8>().unwrap_or(0) {
        1..=4 => Priority::P1,
        5 => Priority::P2,
        6..=9 => Priority::P3,
        _ => Priority::P4,
    };
    let on = part.line("DUE").or_else(|| part.line("DTSTART")).and_then(|line| reader.at(line));
    task.due = on.map(|(at, _)| due(reader, &at));
    if let (Some(due), Some(rule)) = (&mut task.due, part.line("RRULE")) {
        let rrule = rule.value.trim().trim_end_matches(';').to_ascii_uppercase();
        due.recurrence = Rule::parse(&rrule).is_ok().then_some(Recurrence { rrule, from_completion: false });
    }
    Some((task, TO_DO))
}

impl Feed {
    /// An assignment of Canvas's as a task, in the project of its course.
    fn assignment(&mut self, reader: &Reader, part: &Part) -> Option<(Task, &'static [&'static str])> {
        let whole = summary(part);
        let (title, course) = match whole.strip_suffix(']').and_then(|rest| rest.rsplit_once(" [")) {
            Some((title, course)) if !title.trim().is_empty() && !course.trim().is_empty() => (title.trim(), Some(course.trim())),
            _ => (whole.as_str(), None),
        };
        let project = course.map_or(ProjectId::INBOX, |course| {
            let id = project_id(ExternalProvider::IcsUrl, &format!("course:{course}"));
            self.projects.insert(id, course.to_owned());
            id
        });
        let mut task = Task::new(project, if title.is_empty() { "Assignment with no name" } else { title }, OrderKey::middle());
        task.due = part.line("DTSTART").and_then(|line| reader.at(line)).map(|(at, _)| due(reader, &at));
        let page = part.text("URL");
        let notes = [part.text("DESCRIPTION"), page];
        task.notes = notes.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n");
        Some((task, ASSIGNMENT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::tests::clock;
    use jiff::civil::date;

    fn read(inside: &str) -> Feed {
        let text = format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{}\r\nEND:VCALENDAR\r\n", inside.trim().replace('\n', "\r\n"));
        read_feed(text.as_bytes(), &clock(), date(2026, 12, 1)).unwrap()
    }

    fn event(uid: &str, says: &str) -> String {
        format!("BEGIN:VEVENT\nUID:{uid}\nSUMMARY:{uid}\n{says}\nEND:VEVENT\n")
    }

    fn names(feed: &Feed) -> Vec<&str> {
        feed.blocks.iter().map(|told| told.external_id.as_str()).collect()
    }

    #[test]
    fn a_calendar_says_its_name_and_its_events_from_the_day_asked_for_on() {
        let feed = read(&format!(
            "X-WR-CALNAME:Kim's\\, team\nX-WR-TIMEZONE:America/Chicago\n{}{}{}{}{}{}",
            event("long-ago", "DTSTART;VALUE=DATE:20200105\nDTEND;VALUE=DATE:20200106"),
            event("over", "DTSTART:20250105T150000Z\nDURATION:PT1H\nRRULE:FREQ=WEEKLY;COUNT=3"),
            event("weekly", "DTSTART:20250105T150000Z\nDTEND:20250105T160000Z\nRRULE:FREQ=WEEKLY"),
            event("under-way", "DTSTART;VALUE=DATE:20261120\nDTEND;VALUE=DATE:20261205"),
            event("soon", "DTSTART:20261215T150000Z\nDTEND:20261215T160000Z"),
            event("far", "DTSTART;VALUE=DATE:20350105"),
        ));
        assert_eq!((feed.name.as_deref(), feed.zone.as_deref()), (Some("Kim's, team"), Some("America/Chicago")));
        assert_eq!(names(&feed), ["weekly", "under-way", "soon", "far"]);
        assert!(feed.tasks.is_empty());
    }

    #[test]
    fn a_single_day_of_a_meeting_not_there_itself_is_an_event_of_its_own() {
        let feed = read(&event("standup", "RECURRENCE-ID:20261215T150000Z\nDTSTART:20261215T160000Z\nDTEND:20261215T163000Z"));
        assert_eq!(names(&feed), ["standup#lumenna-day=20261215"]);
    }

    #[test]
    fn a_to_do_is_a_task_with_what_it_says_of_when_and_how_much_it_matters() {
        let feed = read(
            "BEGIN:VTODO\nUID:a\nSUMMARY:Pay the rent\nDESCRIPTION:By transfer\nPRIORITY:1\nDUE;VALUE=DATE:20261231\nRRULE:FREQ=MONTHLY\nEND:VTODO
BEGIN:VTODO\nUID:b\nSUMMARY:Call\nPRIORITY:5\nDUE:20261230T170000Z\nEND:VTODO
BEGIN:VTODO\nUID:c\nSUMMARY:Posted\nSTATUS:COMPLETED\nEND:VTODO
BEGIN:VTODO\nUID:d\nSUMMARY:Called off\nSTATUS:CANCELLED\nEND:VTODO
BEGIN:VJOURNAL\nUID:d\nSUMMARY:Dear diary\nEND:VJOURNAL",
        );
        let [rent, call, posted] = &feed.tasks[..] else { panic!("{:?}", feed.tasks) };
        assert_eq!((rent.record.title.as_str(), rent.record.notes.as_str(), rent.record.priority), ("Pay the rent", "By transfer", Priority::P1));
        let due = rent.record.due.as_ref().unwrap();
        assert_eq!((due.date, due.time, due.recurrence.as_ref().unwrap().rrule.as_str()), (date(2026, 12, 31), None, "FREQ=MONTHLY"));
        let own = clock().now;
        let at = date(2026, 12, 30).at(17, 0, 0, 0).in_tz("UTC").unwrap().with_time_zone(own.time_zone().clone());
        let due = call.record.due.as_ref().unwrap();
        assert_eq!((due.date, due.time, due.timezone.as_ref().map(TzName::as_str)), (at.date(), Some(at.time()), own.time_zone().iana_name()));
        assert_eq!((call.record.priority, posted.record.due.is_none()), (Priority::P2, true));
        assert_eq!(feed.done, ["c".to_owned()].into());
        assert!(feed.blocks.is_empty());
    }

    #[test]
    fn what_canvas_says_is_due_is_a_task_in_its_courses_project_and_its_events_are_events() {
        let feed = read(&format!(
            "{}{}{}{}",
            "BEGIN:VEVENT\nUID:event-assignment-11\nSUMMARY:Lab report 3 [BIOS 101]\nDTSTART:20261216T055900Z\nDTEND:20261216T055900Z\nDESCRIPTION:Two pages\nURL:https://canvas.example.edu/a/11\nEND:VEVENT\n",
            "BEGIN:VEVENT\nUID:event-assignment-override-12\nSUMMARY:Essay [draft] [ENGL 200]\nDTSTART;VALUE=DATE:20261220\nEND:VEVENT\n",
            "BEGIN:VEVENT\nUID:event-sub-assignment-13\nSUMMARY:Reading\nDTSTART;VALUE=DATE:20261221\nEND:VEVENT\n",
            "BEGIN:VEVENT\nUID:event-calendar-event-14\nSUMMARY:Lecture [BIOS 101]\nDTSTART:20261217T150000Z\nDTEND:20261217T160000Z\nEND:VEVENT\n",
        ));
        let said: Vec<(&str, Option<&str>)> =
            feed.tasks.iter().map(|told| (told.record.title.as_str(), feed.projects.get(&told.record.project_id).map(String::as_str))).collect();
        assert_eq!(said, [("Lab report 3", Some("BIOS 101")), ("Essay [draft]", Some("ENGL 200")), ("Reading", None)]);
        let lab = &feed.tasks[0];
        assert_eq!((lab.record.notes.as_str(), lab.says), ("Two pages\n\nhttps://canvas.example.edu/a/11", ASSIGNMENT));
        assert_eq!((feed.tasks[1].record.due.as_ref().unwrap().time, names(&feed)), (None, vec!["event-calendar-event-14"]));
    }

    #[test]
    fn what_is_no_calendar_says_so() {
        let refused = |bytes: &[u8]| read_feed(bytes, &clock(), date(2026, 12, 1)).unwrap_err().to_string();
        assert!(refused(b"\n<!DOCTYPE html><html>").contains("is a web page"));
        assert_eq!(refused(b"{}"), "that address holds no calendar");
        assert_eq!(refused(b""), "that address holds no calendar");
    }
}
