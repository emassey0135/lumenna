//! OmniFocus' CSV: a row for each folder, project and action, which its outline number ("2.1.3") nests.
//!
//! The columns are those its users' scripts read; the numbers are where a thing stands in that export,
//! and so tell nothing apart from one export to the next. Since 4.7 a thing has a planned date too: that
//! is the day it is to be done, and so due here, and what it calls due is then the deadline.

use std::collections::BTreeMap;

use lumenna_core::model::{Priority, Start};

use crate::found::{Found, FoundTask, Odd, System};
use crate::table::Table;
use crate::values::{Clock, labels_of, length_of, yes};

/// Whether `row` is the header of one.
pub(crate) fn is_header(row: &[String]) -> bool {
    ["Task ID", "Type", "Name", "Status", "Project"].iter().all(|name| row.iter().any(|column| column.trim() == *name))
}

/// What an outline number names.
#[derive(Clone, Copy)]
enum Is {
    Project(usize),
    Task(usize),
}

/// Whether a status, or having a day it was completed, says a thing is over.
fn over(status: &str, completed: &str) -> bool {
    !completed.is_empty() || matches!(status.to_lowercase().as_str(), "completed" | "complete" | "done" | "dropped")
}

/// What a project's status says that being archived or not does not.
fn on_hold(status: &str) -> &'static str {
    if matches!(status.to_lowercase().as_str(), "inactive" | "on hold") { "On Hold" } else { "" }
}

pub(crate) fn read(table: &Table, clock: &Clock) -> Found {
    let mut found = Found::new(System::OmniFocus);
    let mut known: BTreeMap<String, Is> = BTreeMap::new();
    for row in &table.rows {
        let at = |name: &str| table.at(row, name);
        let number = at("Task ID").trim_end_matches('.').to_owned();
        let above = number.rsplit_once('.').and_then(|(above, _)| known.get(above)).copied();
        let kind = at("Type").to_lowercase();
        let labels = [at("Context"), at("Tags")].iter().flat_map(|names| labels_of(names)).collect::<Vec<_>>();
        if matches!(kind.as_str(), "project" | "folder") {
            let inside = match above {
                Some(Is::Project(project)) => Some(project),
                _ => None,
            };
            let project = found.project(at("Name"), inside);
            known.insert(number, Is::Project(project));
            let mut lost = 0;
            let held = &mut found.projects[project];
            held.archived = over(at("Status"), at("Completion Date"));
            let day = |name: &str| clock.day(at(name)).map_or_else(|| at(name).to_owned(), |(date, _)| date.to_string());
            for (name, text) in [("Start Date", day("Start Date")), ("Planned Date", day("Planned Date")), ("Due Date", day("Due Date")), ("Status", on_hold(at("Status")).to_owned()), ("Tags", labels.join(", ")), ("Notes", at("Notes").to_owned())] {
                lost += usize::from(!held.keep(name, &text));
            }
            for _ in 0..lost {
                found.odd(Odd::AboutProject);
            }
            continue;
        }
        let (parent, project) = match above {
            Some(Is::Task(parent)) => (Some(parent), found.tasks[parent].project),
            Some(Is::Project(project)) => (None, Some(project)),
            None if kind == "inbox" => (None, None),
            None => (None, found.named_project(at("Project"))),
        };
        let mut task = FoundTask {
            title: at("Name").to_owned(),
            notes: at("Notes").to_owned(),
            project,
            parent,
            labels,
            priority: if yes(at("Flagged")) == Some(true) { Priority::P1 } else { Priority::P4 },
            ..FoundTask::default()
        };
        match clock.day(at("Start Date")) {
            Some((day, time)) => {
                task.start = Some(Start::On(day));
                if time.is_some() {
                    found.odd(Odd::StartTime);
                }
            }
            None => unread(&mut found, &mut task, "Start", at("Start Date")),
        }
        let mut read = |name: &str| {
            let read = clock.due(at(name)).map(|(due, _)| due);
            if read.is_none() {
                unread(&mut found, &mut task, name.trim_end_matches(" Date"), at(name));
            }
            read
        };
        match (read("Planned Date"), read("Due Date")) {
            (Some(planned), Some(due)) => {
                task.due = Some(planned);
                task.deadline = Some(due.date);
                if due.time.is_some() {
                    found.odd(Odd::DeadlineTime);
                }
            }
            (planned, due) => task.due = planned.or(due),
        }
        match length_of(at("Duration"), false) {
            Some(minutes) => task.estimate_mins = Some(minutes),
            None => task.keep("Duration", at("Duration")),
        }
        task.done = over(at("Status"), at("Completion Date"));
        task.done_at = clock.instant(at("Completion Date"));
        if task.done_at.is_none() {
            unread(&mut found, &mut task, "Completed", at("Completion Date"));
        }
        if at("Status").eq_ignore_ascii_case("dropped") {
            task.keep("Status", "Dropped");
        }
        known.insert(number, Is::Task(found.tasks.len()));
        found.tasks.push(task);
    }
    found
}

/// Keeps a date that does not read in the notes of `task`, and counts it.
pub(crate) fn unread(found: &mut Found, task: &mut FoundTask, name: &str, text: &str) {
    if !text.is_empty() {
        task.note(&format!("{name}: {text}"));
        found.odd(Odd::Date);
    }
}
