//! What a file holds, whichever app wrote it: projects, their sections and their tasks, by where they
//! stand in the file. What each becomes here is [`place`](crate::place)'s to say.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::Date;
use lumenna_core::custom;
use lumenna_core::id::TaskId;
use lumenna_core::model::{Due, Priority, Start};

/// Which app wrote a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    /// Todoist's CSV, one or a ZIP of them.
    Todoist,
}

impl System {
    /// What it is called.
    #[must_use]
    pub const fn name(self) -> Option<&'static str> {
        match self {
            Self::Todoist => Some("Todoist"),
        }
    }

    /// What its files never hold, for the person to be told.
    #[must_use]
    pub const fn leaves_out(self) -> Option<&'static str> {
        match self {
            Self::Todoist => Some("Todoist leaves completed tasks out of the file"),
        }
    }

    /// What its records' identifiers are worked out under ([`lumenna_core::external::file_id`]).
    /// **Frozen**: changed, a file imported before would come in a second time.
    pub(crate) const fn space(self) -> &'static str {
        match self {
            Self::Todoist => "todoist",
        }
    }
}

/// What a file holds.
#[derive(Debug, Clone)]
pub struct Found {
    /// Which app wrote it.
    pub system: System,
    /// Its projects, each after the one it is inside.
    pub projects: Vec<FoundProject>,
    /// Their sections.
    pub sections: Vec<FoundSection>,
    /// Its tasks, each after the one it is under, in their order.
    pub tasks: Vec<FoundTask>,
    /// What could not be kept as it was, and how many times.
    pub odd: BTreeMap<Odd, usize>,
}

/// A project of a file's.
#[derive(Debug, Clone, Default)]
pub struct FoundProject {
    /// Its own identifier there, where the file gives one.
    pub id: Option<String>,
    /// Its name.
    pub name: String,
    /// The project it is inside, by its place in [`Found::projects`].
    pub parent: Option<usize>,
    /// Whether it is finished with there.
    pub archived: bool,
    /// What else it says, by name.
    pub custom: Vec<(String, String)>,
}

/// A heading of a project's.
#[derive(Debug, Clone)]
pub struct FoundSection {
    /// Its project, by its place in [`Found::projects`]; none for the Inbox.
    pub project: Option<usize>,
    /// Its name.
    pub name: String,
}

/// What a task is known by.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Known {
    /// Nothing the file says: where it stands and what it is called, with whatever else there tells
    /// it from another of the name (the day it was made).
    #[default]
    Name,
    /// See [`Known::Name`].
    NameAnd(String),
    /// Its own identifier in the app that wrote the file.
    Theirs(String),
    /// Lumenna's own, in a file that came from here.
    Ours(TaskId),
}

/// A task of a file's.
#[derive(Debug, Clone, Default)]
pub struct FoundTask {
    /// What it is known by.
    pub known: Known,
    /// Its title.
    pub title: String,
    /// Its notes.
    pub notes: String,
    /// Its project, by its place in [`Found::projects`]; none for the Inbox.
    pub project: Option<usize>,
    /// Its section, by its place in [`Found::sections`].
    pub section: Option<usize>,
    /// The task it is under, by its place in [`Found::tasks`].
    pub parent: Option<usize>,
    /// The tasks it waits for, by their places.
    pub depends: Vec<usize>,
    /// Its labels, by name.
    pub labels: Vec<String>,
    /// Its priority.
    pub priority: Priority,
    /// When it starts.
    pub start: Option<Start>,
    /// When it is due, and how it repeats.
    pub due: Option<Due>,
    /// Its deadline.
    pub deadline: Option<Date>,
    /// Its length in minutes.
    pub estimate_mins: Option<u32>,
    /// What else it says, by name.
    pub custom: Vec<(String, String)>,
    /// When it was made.
    pub created: Option<Timestamp>,
    /// Whether it is done.
    pub done: bool,
    /// When, where that is said.
    pub done_at: Option<Timestamp>,
    /// The times a repeating task was done: the day each was due, and when it was done.
    pub rounds: Vec<(Date, Timestamp)>,
}

impl FoundTask {
    /// Adds `text` to its notes, a paragraph of its own.
    pub(crate) fn note(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if !self.notes.is_empty() {
            self.notes.push_str("\n\n");
        }
        self.notes.push_str(text);
    }

    /// Keeps `text`, which the app called `name` and Lumenna has nothing for, as a field of the task's
    /// own; in its notes where a field cannot hold it.
    pub(crate) fn keep(&mut self, name: &str, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let one_line = !text.contains('\n');
        match (custom::read_name(name), custom::read_text(text)) {
            (Ok(name), Ok(Some(text))) if one_line && !self.custom.iter().any(|(held, _)| custom::folded(held) == custom::folded(&name)) => {
                self.custom.push((name, text));
            }
            _ => self.note(&format!("{name}: {text}")),
        }
    }
}

/// What of a file could not be kept as it was, for the person to be told, each said with how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Odd {
    /// A due date, a start or a deadline that does not read, kept in the notes.
    Date,
    /// A repeat that does not read, kept in the notes.
    Repeat,
    /// A date with no year.
    NoYear,
    /// Something said of a project or a section, not of a task.
    AboutProject,
}

impl Odd {
    /// What is said of `count` of them.
    #[must_use]
    pub fn words(self, count: usize) -> String {
        let said = |one: &str, more: &str| if count == 1 { one.to_owned() } else { more.replace("{}", &count.to_string()) };
        match self {
            Self::Date => said("1 date could not be read, and is in its task's notes as it was written", "{} dates could not be read, and are in their tasks' notes as they were written"),
            Self::Repeat => said(
                "1 task repeats in a way Lumenna cannot, which is in its notes as it was written",
                "{} tasks repeat in ways Lumenna cannot, which are in their notes as they were written",
            ),
            Self::NoYear => said("1 date gives no year, and was taken as the next to come", "{} dates give no year, and were taken as the next to come"),
            Self::AboutProject => said("left out 1 comment on a project or a section, which has none here", "left out {} comments on projects or sections, which have none here"),
        }
    }
}

impl Found {
    pub(crate) fn new(system: System) -> Self {
        Self { system, projects: Vec::new(), sections: Vec::new(), tasks: Vec::new(), odd: BTreeMap::new() }
    }

    /// Counts one more `odd`.
    pub(crate) fn odd(&mut self, odd: Odd) {
        *self.odd.entry(odd).or_default() += 1;
    }

    /// The section called `name` of `project`, added if it is not here yet.
    pub(crate) fn section(&mut self, name: &str, project: Option<usize>) -> usize {
        self.sections.iter().position(|section| section.project == project && section.name == name).unwrap_or_else(|| {
            self.sections.push(FoundSection { project, name: name.to_owned() });
            self.sections.len() - 1
        })
    }
}
