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
    /// Todoist's CSV, one or a ZIP of them, or its API's answer.
    Todoist,
    /// OmniFocus' CSV.
    OmniFocus,
    /// TickTick's backup, a CSV.
    TickTick,
    /// Google Tasks, as Google Takeout writes them.
    GoogleTasks,
    /// Taskwarrior's `task export`.
    Taskwarrior,
    /// A todo.txt, of any tool's or Lumenna's own.
    TodoTxt,
    /// VantagePM's CSV.
    VantagePm,
    /// Apple's Reminders, as its devices hand them over.
    AppleReminders,
    /// A CSV of no known app's, its columns matched by their names or by the person.
    Csv,
}

impl System {
    /// What it is called.
    #[must_use]
    pub const fn name(self) -> Option<&'static str> {
        match self {
            Self::Todoist => Some("Todoist"),
            Self::OmniFocus => Some("OmniFocus"),
            Self::TickTick => Some("TickTick"),
            Self::GoogleTasks => Some("Google Tasks"),
            Self::Taskwarrior => Some("Taskwarrior"),
            Self::TodoTxt => Some("todo.txt"),
            Self::VantagePm => Some("VantagePM"),
            Self::AppleReminders => Some("Reminders"),
            Self::Csv => None,
        }
    }

    /// What its files never hold, for the person to be told.
    #[must_use]
    pub const fn leaves_out(self) -> Option<&'static str> {
        match self {
            Self::Todoist => Some("Todoist leaves completed tasks out"),
            Self::OmniFocus => Some("OmniFocus leaves how a project or a task repeats out of the file"),
            Self::VantagePm => Some("VantagePM leaves descriptions, comments and what a task depends on out of the file"),
            Self::AppleReminders => Some("Reminders does not hand over sections, tags or which reminder is under which"),
            Self::TickTick | Self::GoogleTasks | Self::Taskwarrior | Self::TodoTxt | Self::Csv => None,
        }
    }

    /// What its records' identifiers are worked out under ([`lumenna_core::external::file_id`]).
    /// **Frozen**: changed, a file imported before would come in a second time.
    pub(crate) const fn space(self) -> &'static str {
        match self {
            Self::Todoist => "todoist",
            Self::OmniFocus => "omnifocus",
            Self::TickTick => "ticktick",
            Self::GoogleTasks => "google-tasks",
            Self::Taskwarrior => "taskwarrior",
            Self::TodoTxt => "todotxt",
            Self::VantagePm => "vantagepm",
            Self::AppleReminders => "apple-reminders",
            Self::Csv => "csv",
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

impl Known {
    /// By `id`, as a file of no one app's gives it: a short number is every file's, counted from one, and
    /// says only which of a name it is.
    pub(crate) fn by(id: &str) -> Self {
        let id = id.trim();
        match id {
            "" => Self::Name,
            _ if id.len() < 8 || (id.len() < 13 && id.chars().all(|c| c.is_ascii_digit())) => Self::NameAnd(id.to_owned()),
            _ => Self::Theirs(id.to_owned()),
        }
    }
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
    /// Whether nothing is said of it but that it is there.
    pub(crate) fn is_blank(&self) -> bool {
        let Self { title, notes, labels, start, due, deadline, estimate_mins, custom, .. } = self;
        title.trim().is_empty() && notes.is_empty() && labels.is_empty() && start.is_none() && due.is_none() && deadline.is_none() && estimate_mins.is_none() && custom.is_empty()
    }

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
    /// A repeat that does not read, kept in the notes or a field.
    Repeat,
    /// Not of a task, but of the file: it does not say how what repeats in it does.
    RepeatUnsaid,
    /// A date with no year.
    NoYear,
    /// Something said of a project or a section, not of a task, too long for a field.
    AboutProject,
    /// A time of day a task starts at.
    StartTime,
    /// A time of day a deadline is at.
    DeadlineTime,
    /// A reminder.
    Reminder,
    /// A task deleted there.
    Deleted,
    /// A note, which is no task.
    Note,
    /// What a task waits for, which the file leaves out.
    Waits,
    /// Not of a task, but of what a ZIP holds: a table that is not the app's.
    File,
    /// Not of a task, but of the file: its letters are in an old encoding it does not name.
    Letters,
}

impl Odd {
    /// What is said of `count` of them.
    #[must_use]
    pub fn words(self, count: usize) -> String {
        let said = |one: &str, more: &str| if count == 1 { one.to_owned() } else { more.replace("{}", &count.to_string()) };
        match self {
            Self::Date => said("1 date could not be read, and is in its task's notes as it was written", "{} dates could not be read, and are in their tasks' notes as they were written"),
            Self::Repeat => said(
                "1 task repeats in a way Lumenna cannot, which it says as it was written",
                "{} tasks repeat in ways Lumenna cannot, which they say as they were written",
            ),
            Self::RepeatUnsaid => "Google leaves how a task repeats out of the file".to_owned(),
            Self::NoYear => said("1 date gives no year, and was taken as the next to come", "{} dates give no year, and were taken as the next to come"),
            Self::AboutProject => said("left out 1 note on a project or a section, which has none here", "left out {} notes on projects or sections, which have none here"),
            Self::StartTime => said("1 task starts at a time of day, of which only the day was kept", "{} tasks start at a time of day, of which only the day was kept"),
            Self::DeadlineTime => said("1 deadline is at a time of day, of which only the day was kept", "{} deadlines are at a time of day, of which only the day was kept"),
            Self::Reminder => said("left out the reminders of 1 task", "left out the reminders of {} tasks"),
            Self::Deleted => said("left out 1 task deleted there", "left out {} tasks deleted there"),
            Self::Waits => said("1 task waits for one that is not in the file, which was left out", "{} tasks wait for others that are not in the file, which were left out"),
            Self::File => said("left out 1 CSV file in it that is not a project's", "left out {} CSV files in it that are not projects"),
            Self::Letters => "the file does not say how its letters are written, and was read as Windows writes them: check any with accents".to_owned(),
            Self::Note => said("1 note came in as a task for someday", "{} notes came in as tasks for someday"),
        }
    }
}

impl FoundProject {
    /// Keeps `text`, which the app called `name`, as a field of the project's; false where a field
    /// cannot hold it.
    pub(crate) fn keep(&mut self, name: &str, text: &str) -> bool {
        match (custom::read_name(name), custom::read_text(text)) {
            (_, Ok(None)) => true,
            (Ok(name), Ok(Some(text))) => {
                self.custom.push((name, text));
                true
            }
            _ => false,
        }
    }
}

/// The places of things each under the one its `parents` says, every one after what it is under and
/// those under one thing together, in the order they were in. The first in a loop is under nothing.
pub(crate) fn nested(parents: &mut [Option<usize>]) -> Vec<usize> {
    // Which way up came to each first, so that none is gone up twice.
    let mut way: Vec<Option<usize>> = vec![None; parents.len()];
    for from in 0..parents.len() {
        let mut next = Some(from);
        while let Some(at) = next.filter(|at| way[*at].is_none()) {
            way[at] = Some(from);
            next = parents[at];
        }
        // Come round to where this way has been already.
        let Some(met) = next.filter(|at| way[*at] == Some(from)) else { continue };
        let round = std::iter::successors(parents[met], |at| parents[*at].filter(|_| *at != met));
        let first = round.min().unwrap_or(met);
        parents[first] = None;
    }
    let mut under: Vec<Vec<usize>> = vec![Vec::new(); parents.len()];
    for (at, parent) in parents.iter().enumerate() {
        if let Some(parent) = parent {
            under[*parent].push(at);
        }
    }
    let mut next: Vec<usize> = (0..parents.len()).rev().filter(|at| parents[*at].is_none()).collect();
    let mut order = Vec::new();
    while let Some(at) = next.pop() {
        order.push(at);
        next.extend(under[at].iter().rev());
    }
    order
}

impl Found {
    pub(crate) fn new(system: System) -> Self {
        Self { system, projects: Vec::new(), sections: Vec::new(), tasks: Vec::new(), odd: BTreeMap::new() }
    }

    /// Counts one more `odd`.
    pub(crate) fn odd(&mut self, odd: Odd) {
        *self.odd.entry(odd).or_default() += 1;
    }

    /// The project called `name` inside `parent`, added if it is not here yet.
    pub(crate) fn project(&mut self, name: &str, parent: Option<usize>) -> usize {
        let same = |project: &FoundProject| project.parent == parent && project.name == name;
        self.projects.iter().position(same).unwrap_or_else(|| {
            self.projects.push(FoundProject { name: name.to_owned(), parent, ..FoundProject::default() });
            self.projects.len() - 1
        })
    }

    /// The project a file names by itself: none for the Inbox, which every app has and calls that.
    pub(crate) fn named_project(&mut self, name: &str) -> Option<usize> {
        let name = name.trim();
        (!name.is_empty() && !name.eq_ignore_ascii_case("inbox")).then(|| self.project(name, None))
    }

    /// The section called `name` of `project`, added if it is not here yet.
    pub(crate) fn section(&mut self, name: &str, project: Option<usize>) -> usize {
        self.sections.iter().position(|section| section.project == project && section.name == name).unwrap_or_else(|| {
            self.sections.push(FoundSection { project, name: name.to_owned() });
            self.sections.len() - 1
        })
    }
}

#[cfg(test)]
mod tests {
    use super::nested;

    #[test]
    fn what_is_nested_follows_what_it_is_under_and_a_loop_is_cut() {
        assert_eq!(nested(&mut [Some(2), None, None, Some(0), Some(2)]), [1, 2, 0, 3, 4]);
        let mut looped = [Some(1), Some(0), Some(2), Some(0)];
        assert_eq!(nested(&mut looped), [0, 1, 3, 2]);
        assert_eq!(looped, [None, Some(0), None, Some(0)]);
        // One reached from a task before it is cut where the loop itself first is.
        let mut later = [Some(3), Some(2), Some(3), Some(1)];
        assert_eq!(nested(&mut later), [1, 3, 0, 2]);
        assert_eq!(later, [Some(3), None, Some(3), Some(1)]);
    }

    #[test]
    fn a_loop_everything_is_under_is_cut_without_going_round_it_for_each() {
        let count = 100_000;
        let mut all: Vec<Option<usize>> = (1..count).map(Some).collect();
        all.push(Some(count - 2));
        let at = std::time::Instant::now();
        assert_eq!(nested(&mut all).len(), count);
        assert_eq!(all.iter().filter(|parent| parent.is_none()).count(), 1);
        assert!(at.elapsed().as_secs() < 5, "{:?}", at.elapsed());
    }
}
