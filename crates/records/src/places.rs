//! Somewhere to go, and the sidebar that lists them: the same places, in the same order and
//! the same words, in every app that has a sidebar — Windows, GTK, the web, the iPad.
//!
//! Named for what they are beside the rest of the surface (`SidebarEntry`): a bare `Group`
//! would shadow SwiftUI's in the Swift bindings.

use jiff::ZonedDateTime;
use lumenna_core::filter::Named;
use lumenna_core::id::ProjectId;
use lumenna_core::model::{Calendar, Label, Project, SavedFilter};
use lumenna_core::snapshot::Snapshot;
use serde::{Deserialize, Serialize};

use crate::error::{LumennaError, Result};
use crate::types::RowView;

use crate::{label_reference, project_reference};

/// Somewhere to go. A project, a label, a saved filter and a calendar are named by their record's identifier,
/// so two of one name (two devices can each make a project called Work before they sync) are two
/// places; the name beside it is what the place is called, as the store last had it.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Place {
    /// The day planner.
    Today,
    /// Every open task.
    Tasks,
    /// One project's tasks.
    Project {
        /// The project's identifier.
        id: String,
        /// Its name.
        name: String,
    },
    /// The tasks wearing one label.
    Label {
        /// The label's identifier.
        id: String,
        /// Its name.
        name: String,
    },
    /// A saved filter's tasks.
    Filter {
        /// The saved filter's identifier.
        id: String,
        /// Its name.
        name: String,
        /// The query it runs.
        query: String,
    },
    /// What is coming in a calendar followed.
    Calendar {
        /// The calendar's identifier.
        id: String,
        /// Its name.
        name: String,
    },
    /// Every block series of the person's own.
    Blocks,
    /// Trashed tasks.
    Trash,
    /// What was done lately: tasks completed and worked on, newest first.
    History,
    /// The days ahead at once: each day's blocks, and the tasks due, starting or with their
    /// deadline then.
    Upcoming,
    /// A week, a month, a quarter or a year at once (`crate::period`), a row to a day, a week or a
    /// month. Which of them, and when, is the screen's.
    Weeks,
    /// What is due for a second look: the projects due for review, and the tasks the planner
    /// asks about.
    Review,
    /// The time sittings logged over the last weeks, by week, project and label, with the
    /// estimates beside it (`crate::report`).
    Report,
    /// How full the weeks ahead are, what would be late, and when each project would be done
    /// (`crate::ahead`).
    Ahead,
}

impl Place {
    /// `project`'s tasks.
    #[must_use]
    pub fn project(project: &Project) -> Self {
        Self::Project { id: project.id.to_string(), name: project.name.clone() }
    }

    /// The tasks wearing `label`.
    #[must_use]
    pub fn label(label: &Label) -> Self {
        Self::Label { id: label.id.to_string(), name: label.name.clone() }
    }

    /// What `filter` lists.
    #[must_use]
    pub fn filter(filter: &SavedFilter) -> Self {
        Self::Filter { id: filter.id.to_string(), name: filter.name.clone(), query: filter.query.clone() }
    }

    /// What is coming in `calendar`.
    #[must_use]
    pub fn calendar(calendar: &Calendar) -> Self {
        Self::Calendar { id: calendar.id.to_string(), name: calendar.name.clone() }
    }

    /// The place as text, to keep and to hand back ([`Place::of_id`], `Event::Launch`): "today",
    /// "project:<identifier>". It holds no name, so a rename leaves it as it was.
    #[must_use]
    pub fn id(&self) -> String {
        match self {
            Self::Today => "today".to_owned(),
            Self::Tasks => "tasks".to_owned(),
            Self::Project { id, .. } => format!("project:{id}"),
            Self::Label { id, .. } => format!("label:{id}"),
            Self::Filter { id, .. } => format!("filter:{id}"),
            Self::Calendar { id, .. } => format!("calendar:{id}"),
            Self::Blocks => "blocks".to_owned(),
            Self::Trash => "trash".to_owned(),
            Self::History => "history".to_owned(),
            Self::Upcoming => "upcoming".to_owned(),
            Self::Weeks => "weeks".to_owned(),
            Self::Review => "review".to_owned(),
            Self::Report => "report".to_owned(),
            Self::Ahead => "ahead".to_owned(),
        }
    }

    /// The place `text` names, as [`Place::id`] wrote it. A project, label or saved filter has its
    /// name only once it is [`found`](Self::found) in the store: until then what `text` held, which
    /// from an older build is the name itself. None where `text` names no place.
    #[must_use]
    pub fn of_id(text: &str) -> Option<Self> {
        Some(match text {
            "today" => Self::Today,
            "tasks" => Self::Tasks,
            "blocks" => Self::Blocks,
            "trash" => Self::Trash,
            "history" => Self::History,
            "upcoming" => Self::Upcoming,
            "weeks" => Self::Weeks,
            "review" => Self::Review,
            "report" => Self::Report,
            "ahead" => Self::Ahead,
            _ => {
                let (kind, id) = text.split_once(':').filter(|(_, id)| !id.is_empty())?;
                // An identifier is no name to show while the store is still to come.
                let name = if id.parse::<ProjectId>().is_ok() { String::new() } else { id.to_owned() };
                let id = id.to_owned();
                match kind {
                    "project" => Self::Project { id, name },
                    "label" => Self::Label { id, name },
                    "filter" => Self::Filter { id, name, query: String::new() },
                    "calendar" => Self::Calendar { id, name },
                    _ => return None,
                }
            }
        })
    }

    /// The place as the store has it now, by its record's identifier: renamed, by its new name; a
    /// filter with its query now. What an older build kept holds a name where the identifier is,
    /// and finds the one record that has it.
    ///
    /// # Errors
    ///
    /// If its record is gone, or a name kept is more than one record's.
    pub fn found(&self, snapshot: &Snapshot) -> Result<Self> {
        match self {
            Self::Project { id, .. } => {
                let live = snapshot.projects.values().filter(|p| p.deleted_at.is_none());
                one("project", id, id.parse().ok().map(|id| snapshot.projects.get(&id).filter(|p| p.deleted_at.is_none())), live, |p| &p.name).map(Self::project)
            }
            Self::Label { id, .. } => {
                let live = snapshot.labels.values().filter(|l| l.deleted_at.is_none());
                one("label", id, id.parse().ok().map(|id| snapshot.labels.get(&id).filter(|l| l.deleted_at.is_none())), live, |l| &l.name).map(Self::label)
            }
            Self::Filter { id, .. } => {
                let live = snapshot.saved_filters.values().filter(|f| f.deleted_at.is_none());
                one("saved filter", id, id.parse().ok().map(|id| snapshot.saved_filters.get(&id).filter(|f| f.deleted_at.is_none())), live, |f| &f.name)
                    .map(Self::filter)
            }
            Self::Calendar { id, .. } => {
                let live = lumenna_core::calendars::followed(snapshot);
                let by_id = id.parse().ok().map(|id| lumenna_core::calendars::live(snapshot, id).ok());
                one("calendar", id, by_id, live.into_iter(), |c| &c.name).map(Self::calendar)
            }
            other => Ok(other.clone()),
        }
    }

    /// What the window and the list are called while it is shown.
    pub fn title(&self) -> String {
        match self {
            Self::Today => "Today".to_owned(),
            Self::Tasks => "Tasks".to_owned(),
            Self::Project { name, .. } | Self::Label { name, .. } | Self::Filter { name, .. } | Self::Calendar { name, .. } => name.clone(),
            Self::Blocks => "Blocks".to_owned(),
            Self::Trash => "Trash".to_owned(),
            Self::History => "History".to_owned(),
            Self::Upcoming => "Upcoming".to_owned(),
            Self::Weeks => "Weeks and Months".to_owned(),
            Self::Review => "Review".to_owned(),
            Self::Report => "Time Report".to_owned(),
            Self::Ahead => crate::ahead::TITLE.to_owned(),
        }
    }

    /// The query a task list starts from, by name, as a person reads and types it. Read here, a
    /// name that two records share is this place's own ([`Place::named`]).
    pub fn query(&self) -> String {
        match self {
            Self::Project { name, .. } => project_reference(name.clone()),
            Self::Label { name, .. } => label_reference(name.clone()),
            Self::Filter { query, .. } => query.clone(),
            Self::Trash => "deleted".to_owned(),
            Self::Today | Self::Tasks | Self::Calendar { .. } | Self::Blocks | Self::History | Self::Review | Self::Report | Self::Ahead | Self::Upcoming | Self::Weeks => String::new(),
        }
    }

    /// What a new task typed here starts with, so it lands where it was added: read as
    /// [`query`](Self::query) is.
    pub fn quick_add_prefix(&self) -> String {
        match self {
            Self::Project { name, .. } => format!("{} ", project_reference(name.clone())),
            Self::Label { name, .. } => format!("{} ", label_reference(name.clone())),
            _ => String::new(),
        }
    }

    /// What a name two records share names here, in a query or a quick-add line: this place's
    /// own record.
    #[must_use]
    pub fn named(&self) -> Named {
        match self {
            Self::Project { id, .. } => Named { project: id.parse().ok(), label: None },
            Self::Label { id, .. } => Named { project: None, label: id.parse().ok() },
            _ => Named::default(),
        }
    }
}

/// The record a place's `id` is: `by_id` where it reads as an identifier, else the one of `live`
/// that has it for a name.
fn one<'a, R: 'a>(kind: &str, id: &str, by_id: Option<Option<&'a R>>, live: impl Iterator<Item = &'a R>, name: impl Fn(&R) -> &String) -> Result<&'a R> {
    if let Some(found) = by_id {
        return found.ok_or_else(|| LumennaError::new(crate::no_longer_here()));
    }
    let mut called = live.filter(|record| lumenna_core::suggest::same_name(name(record), id));
    match (called.next(), called.next()) {
        (Some(one), None) => Ok(one),
        (Some(_), Some(_)) => Err(LumennaError::new(format!("More than one {kind} is called {id}. Open the one you mean from the list of places."))),
        (None, _) => Err(LumennaError::new(crate::no_longer_here())),
    }
}

/// What a sidebar row is.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SidebarKind {
    /// Somewhere to go.
    Place(Place),
    /// "Projects", "Labels", "Saved Filters", "Calendars": a heading over places, with its own actions.
    Group(SidebarGroup),
}

/// The sidebar's headings.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SidebarGroup {
    /// The project tree.
    Projects,
    /// Every label.
    Labels,
    /// The saved filters.
    Filters,
    /// The calendars followed.
    Calendars,
}

impl SidebarGroup {
    /// How many of the group's places there are, in words: "no projects", "1 label".
    #[must_use]
    pub fn count(self, count: usize) -> String {
        let noun = match self {
            Self::Projects => "project",
            Self::Labels => "label",
            Self::Filters => "filter",
            Self::Calendars => "calendar",
        };
        crate::words::count_line(count, noun)
    }

    /// What the group's list says with nothing in it, as its listing says it.
    #[must_use]
    pub fn empty(self) -> String {
        match self {
            Self::Projects => "No projects.".to_owned(),
            Self::Labels => "No labels.".to_owned(),
            Self::Filters => "No saved filters. A filter's query is kept here under a name.".to_owned(),
            Self::Calendars => "No calendars. One you add shows its events in your days.".to_owned(),
        }
    }
}

/// One sidebar row.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidebarEntry {
    /// What it is.
    pub kind: SidebarKind,
    /// What identifies it across a reload, so the row in hand stays put: [`SidebarEntry::key_of`].
    pub key: String,
    /// The line as read: the name, then what is in it.
    pub text: String,
    /// Its name alone: "Work", "Projects".
    pub title: String,
    /// What is in it, for a second line or a description: "3 open tasks". Empty for a heading.
    pub detail: String,
    /// How deep it sits: a subproject is one deeper than its parent.
    pub depth: u32,
    /// For a project: whether it is archived, which decides "Archive" or "Unarchive".
    pub archived: bool,
    /// A project's, label's or saved filter's colour, to draw beside its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swatch: Option<crate::types::Swatch>,
    /// A project's emoji, to draw beside its name and never to say: neither `text` nor `title`
    /// holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// What can be done to it: a project's, label's or saved filter's own, a heading's New.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<crate::actions::Action>,
    /// What can be done to it, in short, as a view offers it (see [`crate::actions::Offered`]);
    /// empty outside a view, where `actions` are whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offered: Vec<crate::actions::Offered>,
    /// Folded away under a collapsed row, in a view: a tree control that folds by itself takes
    /// every row, a flat list shows only the rows not hidden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// For a row with rows under it, in a view: whether they are shown. None for a row with
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expanded: Option<bool>,
    /// In a view, "level 2" where the level differs from the row shown before, as a list's rows
    /// say it (`words::level`); depth said on every row says too much.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
}

impl SidebarEntry {
    /// A row: its line is its title, then what is in it.
    #[must_use]
    pub fn new(kind: SidebarKind, title: &str, detail: &str, depth: u32, actions: Vec<crate::actions::Action>) -> Self {
        Self {
            key: Self::key_of(&kind),
            text: line(title, detail),
            title: title.to_owned(),
            detail: detail.to_owned(),
            kind,
            depth,
            archived: false,
            swatch: None,
            emoji: None,
            actions,
            offered: Vec::new(),
            hidden: false,
            expanded: None,
            level: None,
        }
    }

    /// What identifies it across a reload, so the selection stays put.
    pub fn key(&self) -> String {
        self.key.clone()
    }

    /// What identifies a row of this kind, whether or not one is listed.
    #[must_use]
    pub fn key_of(kind: &SidebarKind) -> String {
        match kind {
            SidebarKind::Group(group) => format!("group:{group:?}"),
            SidebarKind::Place(place) => format!("place:{}", place.id()),
        }
    }
}

/// A place in the sidebar, with what is in it: "Work, 3 tasks".
#[must_use]
pub fn line(title: &str, detail: &str) -> String {
    if detail.is_empty() { title.to_owned() } else { format!("{title}, {detail}") }
}

/// The sidebar, for an app that cannot call [`sidebar`] itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Places {
    /// How many places there are, in a sentence.
    pub announcement: String,
    /// Anything else worth saying.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// Every row, in order: groups at depth 0 with their places beneath.
    pub entries: Vec<SidebarEntry>,
}

crate::announced!(Places);

/// What a place is called while it is shown.
#[must_use]
pub fn place_title(place: &Place) -> String {
    place.title()
}

/// Every place, as the sidebar lists them: Today, Upcoming, Weeks and Months, Looking Ahead, Tasks, the project
/// tree, labels, saved filters, calendars, blocks, history, the time report, the trash.
///
/// A listing that fails leaves its group empty rather than the whole sidebar: the places
/// that do not depend on it still work.
pub fn sidebar(snapshot: &Snapshot, now: &ZonedDateTime) -> Vec<SidebarEntry> {
    let place = |place: Place, detail: &str, depth: u32| {
        let title = place.title();
        SidebarEntry::new(SidebarKind::Place(place), &title, detail, depth, Vec::new())
    };
    let group = |group: SidebarGroup, title: &str| {
        SidebarEntry::new(SidebarKind::Group(group), title, "", 0, crate::actions::heading(group))
    };
    let detail = |row: &RowView| {
        row.value.iter().cloned().chain(row.state.iter().cloned()).collect::<Vec<_>>().join(", ")
    };

    // Upcoming beside Today, the days after it.
    let mut entries = vec![place(Place::Today, "", 0), place(Place::Upcoming, "", 0), place(Place::Weeks, "", 0), place(Place::Ahead, &crate::ahead::count(snapshot, now), 0), place(Place::Tasks, "", 0)];

    entries.push(group(SidebarGroup::Projects, "Projects"));
    for row in crate::lists::projects(snapshot).map(|r| r.rows).unwrap_or_default() {
        let mut entry = place(Place::Project { id: row.id.clone(), name: row.title.clone() }, &detail(&row), row.depth + 1);
        entry.archived = row.state.iter().any(|s| s == "archived");
        entry.swatch = row.swatch;
        entry.emoji = row.emoji;
        entry.actions = row.actions;
        entries.push(entry);
    }

    entries.push(group(SidebarGroup::Labels, "Labels"));
    for row in crate::lists::labels(snapshot).map(|r| r.rows).unwrap_or_default() {
        let mut entry = place(Place::Label { id: row.id.clone(), name: row.title.clone() }, &detail(&row), 1);
        entry.swatch = row.swatch;
        entry.actions = row.actions;
        entries.push(entry);
    }

    entries.push(group(SidebarGroup::Filters, "Saved Filters"));
    for filter in crate::lists::filters(snapshot).map(|f| f.filters).unwrap_or_default() {
        let detail = filter.colour.as_ref().map_or_else(|| filter.query.clone(), |colour| format!("{}, {colour}", filter.query));
        let mut entry = place(Place::Filter { id: filter.id, name: filter.name, query: filter.query }, &detail, 1);
        entry.swatch = filter.swatch;
        entry.actions = filter.actions;
        entries.push(entry);
    }

    let mut heading = group(SidebarGroup::Calendars, "Calendars");
    heading.actions = crate::calendars::heading(snapshot);
    entries.push(heading);
    for calendar in crate::calendars::calendars(snapshot).calendars {
        let mut entry = place(Place::Calendar { id: calendar.id, name: calendar.name }, &calendar.detail, 1);
        entry.swatch = calendar.swatch;
        entry.actions = calendar.actions;
        entries.push(entry);
    }

    // How many block series, as the trash says how many tasks: a list of places that does not
    // show them beneath (the iPhone's Browse) says what is in each.
    let blocks = crate::plan::blocks(snapshot, now.date()).map(|r| r.announcement).unwrap_or_default();
    entries.push(place(Place::Blocks, &blocks, 0));
    let review = crate::review::count(snapshot, now);
    entries.push(place(Place::Review, &review, 0));
    let done = crate::lists::history(snapshot, now).map(|r| r.announcement).unwrap_or_default();
    entries.push(place(Place::History, &done, 0));
    let logged = crate::report::report(snapshot, now).map(|r| r.announcement).unwrap_or_default();
    entries.push(place(Place::Report, &logged, 0));
    let trashed = crate::lists::tasks(snapshot, "deleted", now).map(|r| r.announcement).unwrap_or_default();
    entries.push(place(Place::Trash, &trashed, 0));
    entries
}
