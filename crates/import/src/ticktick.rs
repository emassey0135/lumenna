//! TickTick's backup, which its web app makes: one CSV of every list, its header under a few lines that
//! say when it was made and what a status's number means.
//!
//! The columns, and what is in them, are as the backups published with other importers' tests have
//! them. Its `taskId` numbers the rows of that one backup, so a task is known by when it was made.

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use lumenna_core::model::{Due, Priority, Start};

use crate::found::{Found, FoundTask, Known, Odd, System, nested};
use crate::omnifocus::unread;
use crate::table::Table;
use crate::values::{Clock, Moment, days_after, labels_of, repeating, rule_of, timestamp, yes};

/// Whether `row` is the header of one.
pub(crate) fn is_header(row: &[String]) -> bool {
    ["List Name", "Title", "Is Check list", "Status"].iter().all(|name| row.iter().any(|column| column.trim() == *name))
}

/// A checklist's items, "▫" before one to do and "▪" before one done, and what is written before them.
fn items(content: &str) -> (&str, Vec<(&str, bool)>) {
    const MARKS: [char; 2] = ['▫', '▪'];
    let Some(first) = content.find(MARKS) else { return (content, Vec::new()) };
    let mut all = Vec::new();
    let mut rest = &content[first..];
    while let Some(mark) = rest.chars().next() {
        let after = &rest[mark.len_utf8()..];
        let end = after.find(MARKS).unwrap_or(after.len());
        let title = after[..end].trim();
        if !title.is_empty() {
            all.push((title, mark == '▪'));
        }
        rest = &after[end..];
    }
    (content[..first].trim(), all)
}

pub(crate) fn read(table: &Table, clock: &Clock) -> Found {
    let mut found = Found::new(System::TickTick);
    // Its own order, which the rows are not always in; where a list first comes is the lists'.
    let mut rows: Vec<&Vec<String>> = table.rows.iter().collect();
    for row in &rows {
        list(&mut found, table, row);
    }
    let number = |row: &[String], name: &str| table.at(row, name).parse::<f64>().unwrap_or(0.0);
    rows.sort_by(|a, b| number(a, "Column Order").total_cmp(&number(b, "Column Order")));
    for row in &rows {
        column(&mut found, table, row);
    }
    rows.sort_by(|a, b| number(a, "Order").total_cmp(&number(b, "Order")));

    let ids: BTreeMap<&str, usize> = rows.iter().enumerate().map(|(place, row)| (table.at(row, "taskId"), place)).filter(|(id, _)| !id.is_empty()).collect();
    let mut parents: Vec<Option<usize>> = rows.iter().map(|row| ids.get(table.at(row, "parentId")).copied()).collect();
    let mut places = vec![0; rows.len()];
    for at in nested(&mut parents) {
        places[at] = found.tasks.len();
        let parent = parents[at].map(|parent| places[parent]);
        task(&mut found, table, rows[at], parent, clock);
    }
    found
}

/// The list `row` is in: none for the Inbox.
fn list(found: &mut Found, table: &Table, row: &[String]) -> Option<usize> {
    let (folder, list) = (table.at(row, "Folder Name"), table.at(row, "List Name"));
    if folder.is_empty() {
        return found.named_project(list);
    }
    let folder = found.project(folder, None);
    Some(if list.is_empty() { folder } else { found.project(list, Some(folder)) })
}

/// The column of its list's board `row` is in, which is a section.
fn column(found: &mut Found, table: &Table, row: &[String]) -> Option<usize> {
    let name = table.at(row, "Column Name");
    if name.is_empty() || name.eq_ignore_ascii_case("not sectioned") {
        return None;
    }
    let project = list(found, table, row);
    Some(found.section(name, project))
}

fn task(found: &mut Found, table: &Table, row: &[String], parent: Option<usize>, clock: &Clock) {
    let at = |name: &str| table.at(row, name);
    let (notes, items) = if yes(at("Is Check list")) == Some(true) || at("Kind").eq_ignore_ascii_case("checklist") { items(at("Content")) } else { (at("Content"), Vec::new()) };
    let (project, section) = (list(found, table, row), column(found, table, row));
    let mut task = FoundTask {
        known: if at("Created Time").is_empty() { Known::Name } else { Known::NameAnd(at("Created Time").to_owned()) },
        title: at("Title").to_owned(),
        notes: notes.to_owned(),
        project,
        section: section.filter(|_| parent.is_none()),
        parent,
        labels: labels_of(at("Tags")),
        priority: match at("Priority") {
            "5" => Priority::P1,
            "3" => Priority::P2,
            "1" => Priority::P3,
            _ => Priority::P4,
        },
        created: clock.instant(at("Created Time")),
        done: !matches!(at("Status"), "" | "0"),
        done_at: clock.instant(at("Completed Time")),
        ..FoundTask::default()
    };
    if !matches!(at("Priority"), "" | "0" | "1" | "3" | "5") {
        task.keep("Priority", at("Priority"));
    }
    if at("Status") == "-1" {
        task.keep("Status", "Won't Do");
    }
    if at("Kind").eq_ignore_ascii_case("note") {
        task.start = Some(Start::Someday);
        found.odd(Odd::Note);
    }
    when(found, &mut task, &at, clock);
    if !at("Reminder").is_empty() {
        found.odd(Odd::Reminder);
    }
    let above = found.tasks.len();
    let (done, done_at) = (task.done, task.done_at);
    found.tasks.push(task);
    found.tasks.extend(items.into_iter().map(|(title, ticked)| FoundTask {
        title: title.to_owned(),
        project,
        parent: Some(above),
        done: done || ticked,
        done_at,
        ..FoundTask::default()
    }));
}

/// When a task starts and is due, and how it repeats. A task of one day has it as both its dates, or as
/// its start alone; one with an hour or two of a day is due when they begin, and takes that long.
fn when<'a>(found: &mut Found, task: &mut FoundTask, at: &impl Fn(&str) -> &'a str, clock: &Clock) {
    let whole_day = yes(at("Is All Day")) == Some(true);
    // A day all day long is midnight in the zone it was made in.
    let zone = TimeZone::get(at("Timezone")).unwrap_or_else(|_| clock.now.time_zone().clone());
    let mut read = |name: &str| -> Option<Moment> {
        let text = at(name);
        let moment = if whole_day { timestamp(text).map(|at| (at.to_zoned_datetime(zone.clone()).date(), None)) } else { clock.day(text) };
        if moment.is_none() {
            unread(found, task, name, text);
        }
        moment
    };
    let (starts, ends) = (read("Start Date"), read("Due Date"));
    let on = |(date, time): Moment| Due { time, ..Due::on(date) };
    task.due = match (starts, ends) {
        (Some((day, Some(from))), Some((same, Some(until)))) if day == same && until > from => {
            task.estimate_mins = u32::try_from((until - from).get_hours() as i64 * 60 + (until - from).get_minutes()).ok();
            Some(on((day, Some(from))))
        }
        (Some((first, _)), Some((last, time))) if first < last => {
            // The last day all day long ends as the next begins.
            let last = if whole_day { days_after(last, -1) } else { last };
            if first < last {
                task.start = task.start.or(Some(Start::On(first)));
            }
            Some(on((last, time)))
        }
        (_, Some(due)) | (Some(due), None) => Some(on(due)),
        (None, None) => None,
    };
    let repeat = at("Repeat");
    if repeat.is_empty() {
        return;
    }
    match rule_of(repeat).and_then(|rule| repeating(clock, task.due.clone(), rule)) {
        Some(due) => task.due = Some(due),
        None => {
            task.note(&format!("Repeats: {repeat}"));
            found.odd(Odd::Repeat);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::items;

    #[test]
    fn a_checklist_is_taken_apart() {
        assert_eq!(items("For the trip\n▫Passport\n▪Tickets, both"), ("For the trip", vec![("Passport", false), ("Tickets, both", true)]));
        assert_eq!(items("▫One▫Two"), ("", vec![("One", false), ("Two", false)]));
        assert_eq!(items("Plain"), ("Plain", vec![]));
    }
}
