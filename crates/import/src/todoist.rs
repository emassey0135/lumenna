//! Todoist's CSV: a project a file, as its backups (a ZIP of them) and its Export as CSV write it.
//!
//! Todoist's own table of the columns is
//! <https://www.todoist.com/help/articles/format-a-csv-file-to-import-into-todoist-UVUXTmm6>. A task's
//! priority there is 1 for the highest, unlike its API's; its labels stand at the end of its name; a
//! `note` row is a comment on the task above it; `INDENT` is its depth, from 1. Its backups have a few
//! columns that table does not (`REMINDER_TYPE` and what goes with it).

use lumenna_core::model::Priority;

use crate::found::{Found, FoundTask, Odd, System};
use crate::stem;
use crate::table::Table;
use crate::values::{Clock, length_of};

/// Whether `row` is the header of one.
pub(crate) fn is_header(row: &[String]) -> bool {
    ["TYPE", "CONTENT", "INDENT"].iter().all(|name| row.iter().any(|column| column.trim() == *name))
}

/// The project a file is of: its name less its extension, and the identifier a backup puts after it
/// ("Work [2203306141].csv").
fn project_of(path: &str) -> (&str, Option<&str>) {
    let name = stem(path);
    match name.strip_suffix(']').and_then(|rest| rest.rsplit_once('[')) {
        Some((before, id)) if !before.trim().is_empty() && id.len() >= 6 && id.chars().all(|c| c.is_ascii_alphanumeric()) => (before.trim(), Some(id)),
        _ => (name, None),
    }
}

/// `content` less the labels at its end, and those: "Buy milk @errand @shop".
fn title_and_labels(content: &str) -> (&str, Vec<String>) {
    let (mut title, mut labels) = (content.trim(), Vec::new());
    while let Some((before, last)) = title.rsplit_once(char::is_whitespace)
        && let Some(label) = last.strip_prefix('@').filter(|label| !label.is_empty())
    {
        labels.insert(0, label.to_owned());
        title = before.trim_end();
    }
    (title, labels)
}

/// Adds what `table`, the file at `path`, holds to `found`.
pub(crate) fn add(found: &mut Found, path: &str, table: &Table, clock: &Clock) {
    let (name, id) = project_of(path);
    let project = (!name.eq_ignore_ascii_case("inbox") && !name.is_empty()).then(|| {
        // Two files of one name are two projects.
        found.projects.push(crate::FoundProject { id: id.map(str::to_owned), name: name.to_owned(), ..crate::FoundProject::default() });
        found.projects.len() - 1
    });
    let mut section = None;
    // The last task at each depth, whose subtasks come next.
    let mut above: Vec<usize> = Vec::new();
    for row in &table.rows {
        let at = |name: &str| table.at(row, name);
        match at("TYPE").to_lowercase().as_str() {
            "section" => {
                above.clear();
                section = Some(found.section(at("CONTENT"), project));
                if !at("DESCRIPTION").is_empty() {
                    found.odd(Odd::AboutProject);
                }
            }
            "note" => match above.last() {
                Some(task) => found.tasks[*task].note(at("CONTENT")),
                None => found.odd(Odd::AboutProject),
            },
            "task" => {
                let depth = at("INDENT").parse::<usize>().unwrap_or(1).max(1) - 1;
                above.truncate(depth);
                let (title, labels) = title_and_labels(at("CONTENT"));
                let mut task = FoundTask {
                    title: title.to_owned(),
                    labels,
                    notes: at("DESCRIPTION").to_owned(),
                    project,
                    section: if above.is_empty() { section } else { None },
                    parent: above.last().copied(),
                    priority: at("PRIORITY").parse().map_or(Priority::P4, Priority::from_u8),
                    ..FoundTask::default()
                };
                dates(found, &mut task, &at, clock);
                let responsible = at("RESPONSIBLE");
                task.keep("Responsible", responsible.rsplit_once(" (").map_or(responsible, |(name, _)| name));
                if ["REMINDER_TYPE", "REMINDER_OFFSET", "REMINDER_DATE"].iter().any(|name| !at(name).is_empty()) {
                    found.odd(Odd::Reminder);
                }
                above.push(found.tasks.len());
                found.tasks.push(task);
            }
            _ => {}
        }
    }
}

/// Its due date, deadline and length.
fn dates<'a>(found: &mut Found, task: &mut FoundTask, at: &impl Fn(&str) -> &'a str, clock: &Clock) {
    // A phrase in another language could read as another day in English ("mar", Tuesday in Spanish):
    // only what is in numbers is believed there.
    let numbers = |text: &str| !text.contains(|c: char| c.is_alphabetic() && !matches!(c, 'T' | 'Z'));
    let readable = |lang: &str, text: &str| at(lang).is_empty() || at(lang).starts_with("en") || numbers(text);
    let date = at("DATE");
    if !date.is_empty() {
        match clock.due(date).filter(|_| readable("DATE_LANG", date)) {
            Some((mut due, no_year)) => {
                if let Some(time) = due.time {
                    due.timezone = clock.elsewhere(at("TIMEZONE"), due.date, time);
                }
                task.due = Some(due);
                if no_year {
                    found.odd(Odd::NoYear);
                }
            }
            None => {
                task.note(&format!("Due: {date}"));
                let repeats = ["every", "ev "].iter().any(|word| date.to_lowercase().starts_with(word));
                found.odd(if repeats { Odd::Repeat } else { Odd::Date });
            }
        }
    }
    let deadline = at("DEADLINE");
    if !deadline.is_empty() {
        match clock.due(deadline).filter(|(due, _)| due.recurrence.is_none() && readable("DEADLINE_LANG", deadline)) {
            Some((due, no_year)) => {
                task.deadline = Some(due.date);
                if no_year {
                    found.odd(Odd::NoYear);
                }
            }
            None => {
                task.note(&format!("Deadline: {deadline}"));
                found.odd(Odd::Date);
            }
        }
    }
    let (length, unit) = (at("DURATION"), at("DURATION_UNIT").to_lowercase());
    if !length.is_empty() && !length.eq_ignore_ascii_case("none") {
        match length_of(length, false).filter(|_| unit.is_empty() || unit.starts_with("min")) {
            Some(minutes) => task.estimate_mins = Some(minutes),
            None => task.keep("Duration", format!("{length} {unit}").trim()),
        }
    }
}

impl Found {
    /// What Todoist's files hold, each with its path.
    pub(crate) fn of_todoist(files: &[(String, Table)], clock: &Clock) -> Self {
        let mut found = Self::new(System::Todoist);
        for (path, table) in files {
            add(&mut found, path, table, clock);
        }
        found
    }
}
