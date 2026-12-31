//! What a platform's own search finds of Lumenna's: Spotlight's indexed entities, Android's
//! AppSearch, GNOME Shell's search provider and KDE's KRunner. Each indexes, or answers with,
//! the core's [`SearchDocument`]s, and opens one chosen with its `launch` (`Event::Launch`), so
//! no platform decides what matches or how a result reads.
//!
//! A task's document carries what the platform's own entity for it holds too ([`SearchTask`]:
//! its priority, estimate, states and the rest), so Spotlight's entity, App Intents' and
//! Android's AppSearch are made from one call ([`documents`], or [`task_documents`] for the
//! tasks a listing names) and none goes stale beside its search line.

use jiff::ZonedDateTime;
use lumenna_core::snapshot::Snapshot;
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::places::Place;

/// One thing a platform's search can find.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchDocument {
    /// What it is, with its kind, unique among every document: "task:<id>".
    pub id: String,
    /// What kind of thing it is.
    pub kind: SearchKind,
    /// Its name.
    pub title: String,
    /// What a result says under its name: a task's due date, project and labels; a block's
    /// length; a saved filter's query.
    pub line: String,
    /// Words it is also found by, beside its name: a task's notes, project and labels.
    pub keywords: Vec<String>,
    /// When it is due, as an ISO date, for a task that has a date.
    pub due: Option<String>,
    /// What opening it hands the app (`Event::Launch`): its `id`.
    pub launch: String,
    /// The person's own fields it has, each a line as an edit takes it: "Client=Acme".
    pub fields: Vec<String>,
    /// For a task, the rest of what a platform's entity for it holds; none for anything else.
    pub task: Option<SearchTask>,
}

/// What a platform's own entity for a task holds beside its search document: Spotlight's and
/// App Intents' `TaskEntity`, Android's AppSearch document. As the task stands when the
/// document was made, so an entity made from it is never older than its line.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchTask {
    /// The project it is in, by name; none for the Inbox.
    pub project: Option<String>,
    /// The section of its project it sits under, by name.
    pub section: Option<String>,
    /// Its labels' names, without the `@`.
    pub labels: Vec<String>,
    /// 1 to 4, where 1 is highest.
    pub priority: u8,
    /// Its due time, `HH:MM`, beside the document's `due`, for the platform's clock.
    pub due_time: Option<String>,
    /// How long it should take.
    pub estimate_mins: Option<u32>,
    /// How long one sitting of it is, when it is planned in sittings.
    pub sitting_mins: Option<u32>,
    /// When it may be begun: a day, ISO, or `someday`.
    pub start: Option<String>,
    /// The day it must be done by, ISO.
    pub deadline: Option<String>,
    /// What it takes of the person's energy, `low`, `medium` or `high`; absent when not rated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy: Option<String>,
    /// How it repeats, in the words quick add takes ("every weekday").
    pub repetition: Option<String>,
    /// A repeating task's streak, in words: "done 12 times running", "missed Tuesday".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak: Option<String>,
    /// Its states, as the filter language names them: `overdue`, `blocked`, `recurring`, …
    pub states: Vec<String>,
    /// Its notes.
    pub notes: String,
    /// When it was made, RFC 3339.
    pub created_at: String,
    /// Whether its current occurrence is done.
    pub done: bool,
    /// Whether it is in the trash.
    pub deleted: bool,
}

/// What kind of thing a search finds.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchKind {
    /// An open task.
    Task,
    /// A project.
    Project,
    /// A label.
    Label,
    /// A saved filter.
    Filter,
    /// A block series.
    Block,
    /// A calendar followed.
    Calendar,
}

/// Every document a platform keeps an index of: open tasks, projects, labels, saved filters,
/// calendars and blocks. What is done or in the trash is left out, so a search never offers it.
///
/// # Errors
///
/// If the listings cannot be made.
pub fn documents(snapshot: &Snapshot, now: &ZonedDateTime) -> Result<Vec<SearchDocument>> {
    let mut found = Vec::new();
    let facts = snapshot.facts();
    for row in crate::lists::tasks_selected(snapshot, "", now)?.rows {
        if let Some(task) = row.id.parse().ok().and_then(|id| snapshot.tasks.get(&id)) {
            found.push(task_document(snapshot, &facts, task, now));
        }
    }
    for project in snapshot.projects.values().filter(|p| p.deleted_at.is_none() && !p.archived && !p.is_inbox) {
        found.push(with_fields(named(SearchKind::Project, &Place::project(project), "Project"), &project.custom));
    }
    for label in snapshot.labels.values().filter(|l| l.deleted_at.is_none()) {
        found.push(named(SearchKind::Label, &Place::label(label), "Label"));
    }
    for filter in snapshot.saved_filters.values().filter(|f| f.deleted_at.is_none()) {
        found.push(named(SearchKind::Filter, &Place::filter(filter), &filter.query));
    }
    for calendar in lumenna_core::calendars::followed(snapshot) {
        found.push(named(SearchKind::Calendar, &Place::calendar(calendar), "Calendar"));
    }
    for series in snapshot.series.values().filter(|s| s.deleted_at.is_none()) {
        let id = format!("block:{}", series.id);
        // How long it runs, which needs no clock: a time of day is the platform's to say.
        let line = crate::plan::lasts(series);
        let document = SearchDocument {
            id: id.clone(),
            kind: SearchKind::Block,
            title: series.title.clone(),
            line,
            keywords: series.location.iter().cloned().collect(),
            due: None,
            launch: id,
            fields: Vec::new(),
            task: None,
        };
        found.push(with_fields(document, &series.custom));
    }
    Ok(found)
}

/// The documents of the tasks `ids` names, in that order, done and trashed ones too: what a
/// platform makes its entities of for the tasks a listing or an operation answered with, in one
/// call. An identifier that names no task here is passed over.
#[must_use]
pub fn task_documents(snapshot: &Snapshot, ids: &[String], now: &ZonedDateTime) -> Vec<SearchDocument> {
    let facts = snapshot.facts();
    ids.iter()
        .filter_map(|id| crate::resolve::task_id(snapshot, id).ok())
        .filter_map(|id| snapshot.tasks.get(&id))
        .map(|task| task_document(snapshot, &facts, task, now))
        .collect()
}

/// What a search for `text` finds, most fitting first: the tasks the core's own search finds,
/// then projects, labels, saved filters and blocks whose names, or
/// whose own fields, hold it, and blocks at a place that does.
///
/// # Errors
///
/// If the search cannot be made.
pub fn results(snapshot: &Snapshot, text: &str, now: &ZonedDateTime) -> Result<Vec<SearchDocument>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let facts = snapshot.facts();
    let mut found: Vec<SearchDocument> = crate::lists::search_selected(snapshot, text, now)?
        .rows
        .iter()
        .filter_map(|row| row.id.parse().ok().and_then(|id| snapshot.tasks.get(&id)))
        .map(|task| task_document(snapshot, &facts, task, now))
        .collect();
    let wanted = text.to_lowercase();
    found.extend(
        documents(snapshot, now)?
            .into_iter()
            .filter(|doc| doc.kind != SearchKind::Task)
            .filter(|doc| std::iter::once(&doc.title).chain(&doc.keywords).any(|text| text.to_lowercase().contains(&wanted))),
    );
    Ok(found)
}

/// A place's document, named by its record's identifier: a rename leaves it the same document.
fn named(kind: SearchKind, place: &Place, line: &str) -> SearchDocument {
    SearchDocument { id: place.id(), kind, title: place.title(), line: line.to_owned(), keywords: Vec::new(), due: None, launch: place.id(), fields: Vec::new(), task: None }
}

/// `document` with the person's own `fields`, found by what they say.
fn with_fields(mut document: SearchDocument, fields: &lumenna_core::custom::CustomFields) -> SearchDocument {
    document.keywords.extend(fields.iter().map(|field| field.text.clone()));
    document.fields = fields.iter().map(|field| crate::custom::line(&field.name, &field.text)).collect();
    document
}

fn task_document(snapshot: &Snapshot, facts: &lumenna_core::state::Facts<'_>, task: &lumenna_core::model::Task, now: &ZonedDateTime) -> SearchDocument {
    let project = snapshot.projects.get(&task.project_id).filter(|p| !p.is_inbox).map(|p| p.name.clone());
    let labels: Vec<String> = snapshot.labels_of(task).iter().map(|l| l.name.clone()).collect();
    let due = task.due.as_ref();
    let mut line = Vec::new();
    // As its row says it: "due tomorrow", the time left to the platform's clock.
    line.extend(due.map(|due| lumenna_core::time::due_words(due.date, now.date())));
    line.extend(project.clone());
    line.extend(labels.iter().map(|l| format!("@{l}")));
    let mut keywords: Vec<String> = project.iter().cloned().chain(labels.iter().cloned()).collect();
    if !task.notes.trim().is_empty() {
        keywords.push(task.notes.trim().to_owned());
    }
    let id = format!("task:{}", task.id);
    let repetition = due
        .and_then(|due| due.recurrence.as_ref())
        .and_then(|r| crate::types::repetition_phrase(&r.rrule, r.from_completion));
    let document = SearchDocument {
        id: id.clone(),
        kind: SearchKind::Task,
        title: task.title.clone(),
        line: line.join(", "),
        keywords,
        due: due.map(|d| d.date.to_string()),
        launch: id,
        fields: Vec::new(),
        task: Some(SearchTask {
            project,
            section: snapshot.section_of(task).map(|s| s.name.clone()),
            labels,
            priority: task.priority.as_u8(),
            due_time: due.and_then(|d| d.time).map(lumenna_core::time::time_text),
            estimate_mins: task.estimate_mins,
            sitting_mins: task.sitting_mins,
            start: task.start.map(|start| start.to_string()),
            deadline: task.deadline.map(|date| date.to_string()),
            energy: task.energy.map(|e| e.as_str().to_owned()),
            repetition,
            streak: crate::review::streak_of(snapshot, task, now),
            states: facts.states_of(task, now).iter().map(|s| s.keyword().to_owned()).collect(),
            notes: task.notes.clone(),
            created_at: task.created_at.to_string(),
            done: facts.is_completed(task),
            deleted: task.is_deleted(),
        }),
    };
    with_fields(document, &task.custom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_core::model::{Due, Priority, Project, Task, TaskCompletion};
    use lumenna_core::order::OrderKey;

    #[test]
    fn a_tasks_document_carries_what_its_entity_holds_and_the_tasks_named_come_in_one_call() {
        let now: ZonedDateTime = "2026-10-20T09:00:00[UTC]".parse().unwrap();
        let mut snapshot = Snapshot::default();
        let inbox = Project::inbox();
        let mut open = Task::new(inbox.id, "Call the bank", OrderKey::middle());
        open.priority = Priority::P1;
        open.estimate_mins = Some(15);
        open.due = Some(Due::at(jiff::civil::date(2026, 10, 19), jiff::civil::time(9, 30, 0, 0)));
        let done = Task::new(inbox.id, "Buy milk", OrderKey::middle());
        let completion = TaskCompletion::new(done.id, None);
        snapshot.projects.insert(inbox.id, inbox);
        snapshot.tasks.insert(open.id, open.clone());
        snapshot.tasks.insert(done.id, done.clone());
        snapshot.completions.insert(completion.id, completion);

        let indexed = documents(&snapshot, &now).unwrap();
        let task = indexed.iter().find(|d| d.id == format!("task:{}", open.id)).unwrap().task.clone().unwrap();
        assert_eq!((task.priority, task.estimate_mins, task.due_time.as_deref()), (1, Some(15), Some("09:30")));
        assert!(task.states.iter().any(|s| s == "overdue"), "{:?}", task.states);
        assert!(!indexed.iter().any(|d| d.title == "Buy milk"), "a search never offers what is done");

        let named = task_documents(&snapshot, &[done.id.to_string(), "nothing".to_owned(), open.id.to_string()], &now);
        let titles: Vec<&str> = named.iter().map(|d| d.title.as_str()).collect();
        assert_eq!(titles, ["Buy milk", "Call the bank"], "in the order named, done ones too");
        assert!(named[0].task.as_ref().unwrap().done);
    }

    #[test]
    fn a_task_a_project_and_a_block_are_found_by_what_their_own_fields_say() {
        use lumenna_core::model::{BlockKind, BlockSeries};
        let now: ZonedDateTime = "2026-10-20T09:00:00[UTC]".parse().unwrap();
        let mut snapshot = Snapshot::default();
        let mut project = Project::new("Work", OrderKey::middle());
        let mut task = Task::new(project.id, "Send the bill", OrderKey::middle());
        let mut series = BlockSeries::one_off("Call", BlockKind::Work, now.date(), jiff::civil::time(9, 0, 0, 0), 60).unwrap();
        for fields in [&mut project.custom, &mut task.custom, &mut series.custom] {
            fields.set("Client", Some("Acme".to_owned()));
        }
        snapshot.projects.insert(project.id, project);
        snapshot.tasks.insert(task.id, task);
        snapshot.series.insert(series.id, series);
        let found = results(&snapshot, "acme", &now).unwrap();
        assert_eq!(found.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), ["Send the bill", "Work", "Call"]);
        assert!(found.iter().all(|d| d.fields == ["Client=Acme"]));
    }

    #[test]
    fn a_block_is_found_by_where_it_is() {
        use lumenna_core::model::{BlockKind, BlockSeries};
        let now: ZonedDateTime = "2026-10-20T09:00:00[UTC]".parse().unwrap();
        let mut snapshot = Snapshot::default();
        let mut series = BlockSeries::one_off("Lecture", BlockKind::Event, now.date(), jiff::civil::time(9, 0, 0, 0), 60).unwrap();
        series.location = Some("Smith Hall".to_owned());
        snapshot.series.insert(series.id, series);
        assert_eq!(results(&snapshot, "smith", &now).unwrap()[0].title, "Lecture");
    }

    #[test]
    fn what_was_deleted_is_never_found() {
        use lumenna_core::id::FilterId;
        use lumenna_core::model::{BlockKind, BlockSeries, Label, SavedFilter};
        let now: ZonedDateTime = "2026-10-20T09:00:00[UTC]".parse().unwrap();
        let deleted_at = Some(now.timestamp());
        let mut snapshot = Snapshot::default();
        let mut project = Project::new("Errands project", OrderKey::middle());
        let mut label = Label::new("errands", OrderKey::middle());
        let mut filter =
            SavedFilter { id: FilterId::new(), name: "Errands filter".to_owned(), query: "p1".to_owned(), order: OrderKey::middle(), color: None, deleted_at: None };
        let mut series = BlockSeries::one_off("Errands block", BlockKind::Work, now.date(), jiff::civil::time(9, 0, 0, 0), 60).unwrap();
        let found = |snapshot: &Snapshot| results(snapshot, "errands", &now).unwrap().len();
        let hold = |snapshot: &mut Snapshot, project: &Project, label: &Label, filter: &SavedFilter, series: &BlockSeries| {
            snapshot.projects.insert(project.id, project.clone());
            snapshot.labels.insert(label.id, label.clone());
            snapshot.saved_filters.insert(filter.id, filter.clone());
            snapshot.series.insert(series.id, series.clone());
        };
        hold(&mut snapshot, &project, &label, &filter, &series);
        assert_eq!(found(&snapshot), 4);
        (project.deleted_at, label.deleted_at, filter.deleted_at, series.deleted_at) = (deleted_at, deleted_at, deleted_at, deleted_at);
        hold(&mut snapshot, &project, &label, &filter, &series);
        assert_eq!(found(&snapshot), 0);
        assert!(documents(&snapshot, &now).unwrap().is_empty());
    }
}
