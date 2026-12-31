//! Mutations: what a change *is*, computed here and applied by `store`.
//!
//! Nothing in this module writes anything. Each operation reads a [`Snapshot`] and returns
//! an [`Edit`] — a list of before-and-after record pairs — which `store` turns into Automerge
//! operations. That split exists for three reasons, in ascending order of how much they
//! matter:
//!
//! 1. Core keeps its promise of no I/O, so every rule below is testable against a plain
//!    struct with no CRDT and no database in the room.
//! 2. A caller can inspect or announce a change *before* committing it, which is what the
//!    readbacks and confirmation prompts need.
//! 3. **Undo falls out for free.** Automerge does not provide undo — it provides history,
//!    and rewinding would discard concurrent remote changes along with your own. Undo means computing and applying an *inverse*, and an edit that already
//!    carries both sides of every record is its own inverse when you swap them.
//!
//! # Why operations are not just field assignments
//!
//! Completing a task is the worked example. It writes a
//! [`TaskCompletion`](crate::model::TaskCompletion), cascades to subtasks if the setting
//! says so, and advances the due date if the task recurs — three records' worth of
//! consequence from one keystroke, with rules about each that no caller should have to
//! remember. Leaving that to eleven UI targets would leak business logic into every one of
//! them, and they would drift.

use std::collections::{BTreeMap, BTreeSet};

use jiff::ZonedDateTime;

use crate::id::{AssignmentId, FilterId, LabelId, ProjectId, SectionId, TaskId};
use crate::model::{
    BlockAssignment, BlockException, BlockRef, BlockSeries, Calendar, Device, ExceptionAction, Label,
    Project, Reminder, ReminderAck, SavedFilter, Section, Settings, Task, TaskCompletion, Template,
};
use crate::order::OrderKey;
use crate::recur::{self, Advanced};
use crate::snapshot::Snapshot;
use crate::time;

/// A refusal to compute an edit.
///
/// Deliberately narrow. Almost everything that could be wrong about a record is something
/// CRDT merge can produce anyway, and refusing to load or refusing to edit would be
/// worse than tolerating it. What is here is the small set where proceeding would corrupt
/// something a repair could not sensibly fix.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    /// The record is not in this snapshot. It may exist in a document that is not loaded.
    #[error("no such {kind} in the loaded documents")]
    NotFound {
        /// What was being looked for.
        kind: &'static str,
    },

    /// Reparenting would put something inside itself.
    ///
    /// Merge can still produce a cycle from two concurrent moves, and [`crate::repair`]
    /// exists for that. But a *local* move that closes a cycle is a mistake this device can
    /// see, and letting it through would mean the repair silently undoing what the user just
    /// asked for.
    #[error("that would put an item inside itself")]
    WouldCycle,

    /// The new dependency would close a loop: the task it names already waits, directly or
    /// through others, for the task being given it.
    ///
    /// Merge can still produce one, and [`crate::repair`] drops an edge when it does — but
    /// that edge is the newest task's, which need not be the one just added. Refusing here
    /// is what keeps the repair from quietly undoing some other dependency instead.
    #[error("that would make tasks wait for each other in a circle")]
    DependencyCycle,

    /// A wait that would go on for years after what it is for is done.
    #[error("a wait can go on for two years at most")]
    GapTooLong,

    /// The task is already finished, so completing it again would record a second
    /// completion for one occurrence.
    #[error("that task is already complete")]
    AlreadyComplete,

    /// The task has never been completed, so there is nothing to reverse.
    #[error("that task is not complete")]
    NotComplete,

    /// The block does not occur on the day the assignment names — before its series
    /// starts, after it ends, on a day its rule skips, or on one that was cancelled.
    #[error("that block does not happen on {}", crate::time::long_date(*.date))]
    NoOccurrence {
        /// The day that was asked for.
        date: jiff::civil::Date,
    },

    /// A single occurrence was singled out of a block that happens only once. Its one
    /// occurrence is the block itself, which changes through the series.
    #[error("that block happens once, so change the block itself")]
    NotRepeating,

    /// The block is a break or an event, which take no tasks.
    #[error("that block does not take tasks")]
    RefusesTasks,

    /// The task is in the trash.
    #[error("that task is in the trash")]
    Trashed,

    /// The Inbox was to be copied, and there is one.
    #[error("there is one Inbox, and no copy of it can be made")]
    OneInbox,

    /// Moving what a template holds to the day chosen would take one of its days off the calendar.
    #[error("that day is too far from the days in the template")]
    DayTooFar,

    /// Only a sitting not yet started can be skipped: one worked on happened.
    #[error("only a sitting not yet started can be skipped")]
    NotSkippable,

    /// Planning a sitting again is for one that was skipped.
    #[error("that sitting is not skipped")]
    NotSkipped,

    /// What would change is said by where the record comes from, which is read and never written
    /// ([`crate::external`]).
    #[error("{title} comes from {from}: change its {field} there")]
    ReadOnly {
        /// The task or the block.
        title: String,
        /// What a person calls what would change.
        field: &'static str,
        /// What it comes from.
        from: &'static str,
    },

    /// A stored recurrence rule could not be used.
    #[error(transparent)]
    Recurrence(#[from] recur::RecurError),

    /// A record that could not be: a reminder counted from what its target has not got.
    #[error(transparent)]
    Model(#[from] crate::model::ModelError),
}

/// One record's transition. `None` on either side means it did not exist.
///
/// Every variant carries both sides, which is what makes [`Edit::inverse`] a swap rather
/// than a second implementation of every operation.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Change {
    /// A task.
    Task(Box<Transition<Task>>),
    /// A completion record.
    Completion(Box<Transition<TaskCompletion>>),
    /// A project.
    Project(Box<Transition<Project>>),
    /// A label.
    Label(Box<Transition<Label>>),
    /// A section of a project.
    Section(Box<Transition<Section>>),
    /// A saved filter.
    Filter(Box<Transition<SavedFilter>>),
    /// A template.
    Template(Box<Transition<Template>>),
    /// A calendar followed.
    Calendar(Box<Transition<Calendar>>),
    /// A block series, in the year it starts.
    Series(Box<Transition<BlockSeries>>),
    /// An exception, keyed by the occurrence it modifies.
    Exception(Box<Transition<BlockException>>),
    /// An assignment. Carries its year, because
    /// [`BlockRef::OneOff`](crate::model::BlockRef::OneOff) does not name a date and the
    /// store cannot shard it without reading the series.
    Assignment {
        /// Which `blocks-<year>` document it belongs in.
        year: i16,
        /// The transition.
        transition: Box<Transition<BlockAssignment>>,
    },
    /// A reminder.
    Reminder(Box<Transition<Reminder>>),
    /// A reminder acknowledgement.
    Ack(Box<Transition<ReminderAck>>),
    /// A paired device.
    Device(Box<Transition<Device>>),
    /// The settings singleton, which always exists.
    Settings {
        /// What it was.
        before: Box<Settings>,
        /// What it becomes.
        after: Box<Settings>,
    },
}

/// A record before and after.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Transition<T> {
    /// What was there, if anything.
    pub before: Option<T>,
    /// What is there afterwards. `None` removes the record outright — *purge*, not trash.
    pub after: Option<T>,
}

impl<T> Transition<T> {
    pub(crate) fn created(after: T) -> Self {
        Self { before: None, after: Some(after) }
    }

    fn updated(before: T, after: T) -> Self {
        Self { before: Some(before), after: Some(after) }
    }

    fn removed(before: T) -> Self {
        Self { before: Some(before), after: None }
    }

    fn flip(self) -> Self {
        Self { before: self.after, after: self.before }
    }
}

impl Change {
    /// The same record change, backwards.
    #[must_use]
    pub fn inverse(self) -> Self {
        match self {
            Self::Task(t) => Self::Task(Box::new(t.flip())),
            Self::Completion(t) => Self::Completion(Box::new(t.flip())),
            Self::Project(t) => Self::Project(Box::new(t.flip())),
            Self::Label(t) => Self::Label(Box::new(t.flip())),
            Self::Section(t) => Self::Section(Box::new(t.flip())),
            Self::Filter(t) => Self::Filter(Box::new(t.flip())),
            Self::Template(t) => Self::Template(Box::new(t.flip())),
            Self::Calendar(t) => Self::Calendar(Box::new(t.flip())),
            Self::Series(t) => Self::Series(Box::new(t.flip())),
            Self::Exception(t) => Self::Exception(Box::new(t.flip())),
            Self::Assignment { year, transition } => {
                Self::Assignment { year, transition: Box::new(transition.flip()) }
            }
            Self::Reminder(t) => Self::Reminder(Box::new(t.flip())),
            Self::Ack(t) => Self::Ack(Box::new(t.flip())),
            Self::Device(t) => Self::Device(Box::new(t.flip())),
            Self::Settings { before, after } => Self::Settings { before: after, after: before },
        }
    }
}

/// One user action, as a set of record changes.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Edit {
    /// What the user did, phrased for announcement: *"Completed Review PR"*.
    ///
    /// Undo has to be announceable — *"Undid: completed Review PR"* — because
    /// without a visual channel a mis-keystroke can go unnoticed for minutes, by which point
    /// the context for recovering it is gone.
    pub description: String,
    /// The records that change, in the order they should be applied.
    pub changes: Vec<Change>,
}

impl Edit {
    /// An edit that does nothing.
    #[must_use]
    pub fn nothing() -> Self {
        Self { description: String::new(), changes: Vec::new() }
    }

    /// Whether anything would actually change.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// The edit that puts everything back.
    ///
    /// Changes are reversed in order as well as individually, so an edit that creates a
    /// record and then references it undoes in the order that keeps each step consistent.
    ///
    /// The description is **not** rephrased: it still names the action, and a caller says
    /// *"Undid: {description}"*. Rewriting it here would mean guessing at grammar the
    /// caller can produce correctly.
    #[must_use]
    pub fn inverse(self) -> Self {
        Self {
            description: self.description,
            changes: self.changes.into_iter().rev().map(Change::inverse).collect(),
        }
    }
}

/// Builds an edit, one record at a time.
struct Builder {
    description: String,
    changes: Vec<Change>,
}

impl Builder {
    fn new(description: impl Into<String>) -> Self {
        Self { description: description.into(), changes: Vec::new() }
    }

    fn task(&mut self, transition: Transition<Task>) -> &mut Self {
        self.changes.push(Change::Task(Box::new(transition)));
        self
    }

    fn completion(&mut self, transition: Transition<TaskCompletion>) -> &mut Self {
        self.changes.push(Change::Completion(Box::new(transition)));
        self
    }

    /// The edit, or [`Edit::nothing`] when nothing differs, so no caller says a change that
    /// was never made.
    fn finish(&mut self) -> Edit {
        if self.changes.is_empty() {
            return Edit::nothing();
        }
        Edit { description: std::mem::take(&mut self.description), changes: std::mem::take(&mut self.changes) }
    }
}

// ---------------------------------------------------------------------------------------
// Tasks
// ---------------------------------------------------------------------------------------

/// Adds a task.
#[must_use]
pub fn create_task(task: Task) -> Edit {
    let mut builder = Builder::new(format!("Added {}", task.title));
    builder.task(Transition::created(task));
    builder.finish()
}

/// Replaces a task with an edited copy.
///
/// `before` must be the version the user actually edited — the same rule `store` states for
/// writes, and for the same reason: only the fields that differ produce operations, so a
/// field someone else changed on another device survives.
#[must_use]
pub fn update_task(before: Task, after: Task) -> Edit {
    // Someday lasts until it is given a date.
    let after = crate::when::given_a_date(&before, after);
    if before == after {
        return Edit::nothing();
    }
    let same = Task { emoji: before.emoji.clone(), ..after.clone() } == before;
    let said = emoji_changed("", &after.title, before.emoji.as_deref(), after.emoji.as_deref(), same);
    let same = Task { custom: before.custom.clone(), ..after.clone() } == before;
    let said = said.or_else(|| before.custom.changed(&after.custom, &after.title).filter(|_| same));
    let mut builder = Builder::new(said.unwrap_or_else(|| format!("Edited {}", after.title)));
    builder.task(Transition::updated(before, after));
    builder.finish()
}

/// Marks a task complete, cascading and advancing as the model requires.
///
/// Three things happen, and the order matters only in that they are one edit:
///
/// - A [`TaskCompletion`](crate::model::TaskCompletion) is recorded. For a recurring task it
///   names the occurrence, since a recurring task is one task whose date advances rather
///   than a generated series — and so does one for a subtask of a recurring task,
///   which recurs with it (see [`Snapshot::occurrence_of`]).
/// - **Subtasks cascade**, if [`Settings::cascade_complete_subtasks`] is on. Their
///   completions record what caused them, so uncompleting the parent later reverses only
///   these and not a subtask you independently finished last week.
/// - **A recurring task advances** rather than ending, and its recurring subtasks with it. If
///   the rule has run out, it simply stays complete.
///
/// # Errors
///
/// If the task is not loaded, is already complete, or carries a rule that cannot be expanded.
pub fn complete_task(snapshot: &Snapshot, id: TaskId, now: &ZonedDateTime) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    let facts = snapshot.facts();
    if facts.is_completed(task) {
        return Err(EditError::AlreadyComplete);
    }
    let occurrence = snapshot.occurrence_of(task);

    // Every completion this edit writes shares one timestamp. That is what lets
    // `uncomplete_task` find the cascade that belongs to *this* completion of the parent and
    // leave the cascades of earlier occurrences alone.
    let stamp = time::now();
    let mut builder = Builder::new(format!("Completed {}", task.title));
    builder.completion(Transition::created(TaskCompletion {
        completed_at: stamp,
        ..TaskCompletion::new(id, occurrence)
    }));

    let next = match &task.due {
        Some(due) => match recur::advance(due, now.date(), snapshot.completion_count(id).saturating_add(1))? {
            Advanced::Next(next) => Some((due.date, next)),
            Advanced::NotRecurring | Advanced::Finished => None,
        },
        None => None,
    };
    // What a parent coming round again has closed: a subtask already past it was done for this
    // round, and is left for the next.
    let closed = next.as_ref().map(|(done, _)| (*done).max(now.date()));

    for subtask in descendants(snapshot, id) {
        if subtask.is_deleted() {
            continue;
        }
        let occurrence = snapshot.occurrence_of(subtask);
        let mut count = snapshot.completion_count(subtask.id);
        let mut done = facts.is_completed(subtask);
        if !done
            && snapshot.settings.cascade_complete_subtasks
            && closed.is_none_or(|closed| occurrence.is_none_or(|date| date <= closed))
        {
            // The completion names the subtask's *own* occurrence — its own due date if it
            // recurs, its recurring ancestor's otherwise — since that is what `is_completed`
            // checks it against. Under a recurring parent that is the occurrence just closed,
            // so the subtask reopens when the parent comes round again.
            builder.completion(Transition::created(TaskCompletion {
                completed_at: stamp,
                ..TaskCompletion::cascaded(subtask.id, occurrence, id)
            }));
            done = true;
            count = count.saturating_add(1);
        }
        // A subtask that repeats itself comes round with a parent that does: nothing else
        // would ever open it again. Under one finished for good it stays closed, since moving
        // it on would resurrect the very thing that was just closed out. A rule that cannot be
        // read stops its own subtask, never the parent.
        if done
            && let Some((parents, _)) = &next
            && let Some(due) = &subtask.due
            && let Ok(Advanced::Next(on)) = recur::advance_past(due, now.date(), count, *parents)
        {
            let mut advanced = subtask.clone();
            advanced.due = Some(on);
            builder.task(Transition::updated(subtask.clone(), advanced));
        }
    }

    if let Some((_, next)) = next {
        let mut advanced = task.clone();
        advanced.due = Some(next);
        builder.task(Transition::updated(task.clone(), advanced));
    }
    Ok(builder.finish())
}

/// How far apart a cascade and the completion that caused it may have been stamped.
///
/// Since `complete_task` stamps them identically they are normally equal. Completions written
/// before that took the clock once per record, so they can sit a millisecond or two apart;
/// a second covers that with room to spare, and two separate completions of one parent
/// inside a second of each other are not a real case.
const CASCADE_WINDOW_MS: i64 = 1_000;

/// Reverses the most recent completion of a task.
///
/// For a recurring task this also rolls the due date back to the occurrence that was
/// completed, which is recoverable exactly because the completion record names it; so it does
/// for a recurring subtask the completion closed and moved on.
///
/// Only completions **caused by the completion being reversed** go with it. A subtask you
/// finished independently last week must not be uncompleted because you changed your mind
/// about the parent — and neither must the cascades of a recurring parent's earlier
/// occurrences, which were separate completions.
///
/// A completion a cascade wrote can be reversed on its own, too. The subtask reads as
/// complete, so it has to be possible to say it is not.
///
/// # Errors
///
/// If the task is not loaded or has never been completed.
pub fn uncomplete_task(snapshot: &Snapshot, id: TaskId) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    let latest = snapshot
        .completions
        .values()
        .filter(|c| c.task_id == id)
        .max_by_key(|c| (c.completed_at, c.id))
        .ok_or(EditError::NotComplete)?;

    let mut builder = Builder::new(format!("Uncompleted {}", task.title));
    builder.completion(Transition::removed(latest.clone()));

    roll_back(&mut builder, task, latest);

    if latest.cascaded_from.is_none() {
        let at = latest.completed_at.as_millisecond();
        for completion in snapshot.completions.values() {
            if completion.cascaded_from == Some(id)
                && (completion.completed_at.as_millisecond() - at).abs() <= CASCADE_WINDOW_MS
            {
                builder.completion(Transition::removed(completion.clone()));
                // Unless it has been done again since, on its own.
                if let Some(subtask) = snapshot.tasks.get(&completion.task_id)
                    && !snapshot
                        .completions
                        .values()
                        .any(|c| c.task_id == subtask.id && (c.completed_at, c.id) > (completion.completed_at, completion.id))
                {
                    roll_back(&mut builder, subtask, completion);
                }
            }
        }
    }
    Ok(builder.finish())
}

/// Moves `task` back to the date `completion` closed, where completing it moved it on.
///
/// Only a task that recurs itself moves its date back. A subtask's completion can name its
/// recurring parent's occurrence, which says nothing about the subtask's own due date.
fn roll_back(builder: &mut Builder, task: &Task, completion: &TaskCompletion) {
    if let Some(occurrence) = completion.occurrence_date
        && let Some(due) = &task.due
        && due.recurrence.is_some()
        && due.date != occurrence
    {
        let mut rolled = task.clone();
        if let Some(due) = rolled.due.as_mut() {
            due.date = occurrence;
        }
        builder.task(Transition::updated(task.clone(), rolled));
    }
}

/// Moves a task to the trash, along with everything under it.
///
/// Trash is `deleted_at` on the record, not removal: it syncs, it is undoable, and Automerge
/// needs no tombstone to converge. Subtasks follow, because a subtask left behind
/// when its parent is trashed is unreachable in every view that shows a tree.
///
/// # Errors
///
/// If the task is not loaded.
pub fn trash_task(snapshot: &Snapshot, id: TaskId) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    let stamp = time::now();
    let mut builder = Builder::new(format!("Deleted {}", task.title));

    for target in std::iter::once(task).chain(descendants(snapshot, id)) {
        if target.is_deleted() {
            continue;
        }
        let mut trashed = target.clone();
        trashed.deleted_at = Some(stamp);
        builder.task(Transition::updated(target.clone(), trashed));
    }
    Ok(builder.finish())
}

/// Takes a task back out of the trash, along with everything under it.
///
/// # Errors
///
/// If the task is not loaded.
pub fn restore_task(snapshot: &Snapshot, id: TaskId) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    let mut builder = Builder::new(format!("Restored {}", task.title));

    for target in std::iter::once(task).chain(descendants(snapshot, id)) {
        if !target.is_deleted() {
            continue;
        }
        let mut restored = target.clone();
        restored.deleted_at = None;
        builder.task(Transition::updated(target.clone(), restored));
    }
    Ok(builder.finish())
}

/// Removes a task from the current state, as emptying the trash does. Its content remains in
/// the document's history and in backups.
///
/// What is under it goes with it, but emptying the trash never takes what is not in it: a
/// subtask restored by itself, or added on another device while this one trashed its parent,
/// moves to the top of its project, with everything under it.
///
/// # Errors
///
/// If the task is not loaded.
pub fn purge_task(snapshot: &Snapshot, id: TaskId) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    let mut builder = Builder::new(format!("Deleted {} from the trash", task.title));

    let kept = |target: &Task| task.is_deleted() && !target.is_deleted();
    for target in std::iter::once(task).chain(descendants_until(snapshot, id, kept)) {
        if kept(target) {
            let mut freed = target.clone();
            freed.parent_id = None;
            builder.task(Transition::updated(target.clone(), freed));
            leave_occurrence(&mut builder, snapshot, target);
            continue;
        }
        for completion in snapshot.completions.values() {
            if completion.task_id == target.id {
                builder.completion(Transition::removed(completion.clone()));
            }
        }
        builder.task(Transition::removed(target.clone()));
    }
    Ok(builder.finish())
}

/// Removes everything deleted from the current state, for a real erasure: every task in the trash, as
/// [`purge_task`] does each, and every deleted project, section, label, saved filter, template and
/// block, whose names nothing shows any more but the history kept.
///
/// What something that stays still names stays too: a project a task is still in, as two devices can
/// leave it, and a block a sitting was planned in, which the task's history says and the time report
/// counts.
///
/// # Errors
///
/// As [`purge_task`].
pub fn purge_everything(snapshot: &Snapshot) -> Result<Vec<Edit>, EditError> {
    let mut edits = snapshot.tasks.values().filter(|t| t.is_deleted()).map(|task| purge_task(snapshot, task.id)).collect::<Result<Vec<_>, _>>()?;
    let mut gone: BTreeSet<TaskId> = BTreeSet::new();
    for change in edits.iter().flat_map(|edit| &edit.changes) {
        if let Change::Task(t) = change {
            gone.extend(t.before.as_ref().filter(|_| t.after.is_none()).map(|task| task.id));
        }
    }
    let in_use: BTreeSet<_> = snapshot.tasks.values().filter(|t| !gone.contains(&t.id)).map(|t| t.project_id).collect();
    let worked: BTreeSet<_> = snapshot.assignments.values().filter(|a| !gone.contains(&a.task_id)).map(|a| a.block_ref.series_id()).collect();
    fn removed<'a, R: Clone + 'a>(all: impl Iterator<Item = &'a R>, made: impl Fn(Box<Transition<R>>) -> Change) -> Vec<Change> {
        all.map(|record| made(Box::new(Transition::removed(record.clone())))).collect()
    }
    let changes = [
        removed(snapshot.projects.values().filter(|p| p.deleted_at.is_some() && !p.is_inbox && !in_use.contains(&p.id)), Change::Project),
        removed(snapshot.sections.values().filter(|s| s.deleted_at.is_some()), Change::Section),
        removed(snapshot.labels.values().filter(|l| l.deleted_at.is_some()), Change::Label),
        removed(snapshot.saved_filters.values().filter(|f| f.deleted_at.is_some()), Change::Filter),
        removed(snapshot.templates.values().filter(|t| t.deleted_at.is_some()), Change::Template),
        removed(snapshot.calendars.values().filter(|c| c.deleted_at.is_some()), Change::Calendar),
        removed(snapshot.series.values().filter(|b| b.deleted_at.is_some() && !worked.contains(&b.id)), Change::Series),
    ];
    edits.push(Edit { description: String::new(), changes: changes.into_iter().flatten().collect() });
    Ok(edits)
}

/// Writes down what [`Snapshot::repair`] does on read, with a sentence for each thing it
/// fixed. Merging can make a loop no device ever wrote — a task under its own subtask, two
/// tasks waiting for each other — and repairing only on read would fix it silently on every
/// read. Written once, it is fixed, and said, once. The repair is deterministic, so devices
/// that each write it agree.
#[must_use]
pub fn repair(snapshot: &Snapshot) -> (Edit, Vec<String>) {
    let mut repaired = snapshot.clone();
    let repairs = repaired.repair();
    let mut builder = Builder::new("Repaired the store");
    let mut said = Vec::new();
    for id in &repairs.reparented_tasks {
        if let (Some(before), Some(after)) = (snapshot.tasks.get(id), repaired.tasks.get(id)) {
            builder.task(Transition::updated(before.clone(), after.clone()));
            said.push(format!(
                "{} was in a loop of subtasks, made by changes from two devices, so it moved to the top level",
                before.title
            ));
        }
    }
    for id in &repairs.reparented_projects {
        if let (Some(before), Some(after)) = (snapshot.projects.get(id), repaired.projects.get(id)) {
            builder.changes.push(Change::Project(Box::new(Transition::updated(before.clone(), after.clone()))));
            said.push(format!(
                "The project {} was in a loop of projects, made by changes from two devices, so it moved to the top level",
                before.name
            ));
        }
    }
    let mut waiting: BTreeSet<TaskId> = BTreeSet::new();
    for (from, to) in &repairs.dropped_dependencies {
        waiting.insert(*from);
        let name = |id: &TaskId| snapshot.tasks.get(id).map_or_else(|| "a task".to_owned(), |t| t.title.clone());
        said.push(format!(
            "{} no longer waits for {}: changes from two devices made them wait for each other",
            name(from),
            name(to)
        ));
    }
    for id in waiting {
        if let (Some(before), Some(after)) = (snapshot.tasks.get(&id), repaired.tasks.get(&id))
            && !repairs.reparented_tasks.contains(&id)
        {
            builder.task(Transition::updated(before.clone(), after.clone()));
        }
    }
    (builder.finish(), said)
}

/// Makes one task wait for another.
///
/// # Errors
///
/// If either task is not loaded, or the edge would close a cycle of any length.
pub fn add_dependency(snapshot: &Snapshot, id: TaskId, on: TaskId) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    let other = snapshot.tasks.get(&on).ok_or(EditError::NotFound { kind: "task" })?;
    if id == on || snapshot.waits_for(on, id) {
        return Err(EditError::DependencyCycle);
    }
    let mut after = task.clone();
    after.depends.insert(on);
    if &after == task {
        return Ok(Edit::nothing());
    }
    let mut builder = Builder::new(format!("{} now waits for {}", task.title, other.title));
    builder.task(Transition::updated(task.clone(), after));
    Ok(builder.finish())
}

/// The most days a wait can go on after what it is for is done: two years.
pub const MOST_GAP_DAYS: u32 = 731;

/// Makes `id` wait for `on` until `days` days after it is done, or, of 0, until it is done.
///
/// # Errors
///
/// If either task is not loaded, the edge would close a cycle, or it is longer than [`MOST_GAP_DAYS`].
pub fn wait_after(snapshot: &Snapshot, id: TaskId, on: TaskId, days: u32) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    if days > MOST_GAP_DAYS {
        return Err(EditError::GapTooLong);
    }
    if !task.depends.contains(&on) && (id == on || snapshot.waits_for(on, id)) {
        return Err(EditError::DependencyCycle);
    }
    let other = snapshot.tasks.get(&on).ok_or(EditError::NotFound { kind: "task" })?;
    let mut after = task.clone();
    after.depends.insert(on);
    if days == 0 {
        after.gaps.remove(&on);
    } else {
        after.gaps.insert(on, days);
    }
    if &after == task {
        return Ok(Edit::nothing());
    }
    let until = match days {
        0 => format!("{} now waits for {}", task.title, other.title),
        1 => format!("{} now waits until 1 day after {} is done", task.title, other.title),
        days => format!("{} now waits until {days} days after {} is done", task.title, other.title),
    };
    let mut builder = Builder::new(until);
    builder.task(Transition::updated(task.clone(), after));
    Ok(builder.finish())
}

/// Stops one task waiting for another.
///
/// # Errors
///
/// If the task is not loaded. The other one need not be: a dependency on a task this device
/// has never seen must still be removable.
pub fn remove_dependency(snapshot: &Snapshot, id: TaskId, on: TaskId) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    let mut after = task.clone();
    if !after.depends.remove(&on) {
        return Ok(Edit::nothing());
    }
    after.gaps.remove(&on);
    let other = snapshot.tasks.get(&on).map_or("a task", |t| t.title.as_str());
    let mut builder = Builder::new(format!("{} no longer waits for {other}", task.title));
    builder.task(Transition::updated(task.clone(), after));
    Ok(builder.finish())
}

/// Where a task is being moved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveTo {
    /// A different project. Subtasks follow, since a subtask in another project from its
    /// parent has no view that can show both. A section is a project's own, so the task leaves
    /// the one it was under.
    Project(ProjectId),
    /// Under a different parent, or to the top level. Tasks have no order of their own to
    /// move within: a list orders them by urgency or by when they were added.
    Parent(Option<TaskId>),
    /// Under a section of a project, joining that project, or out of any section of its own
    /// (`None`). Subtasks follow; a subtask leaves its parent, since it is listed under its
    /// parent and could not be listed under a heading of its own.
    Section(Option<SectionId>),
}

/// Moves a task.
///
/// # Errors
///
/// If the task or section is not loaded, or the move would put it inside itself.
pub fn move_task(snapshot: &Snapshot, id: TaskId, to: MoveTo) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    let mut builder = Builder::new(format!("Moved {}", task.title));
    // Each of the task and its subtasks into `project` and `section`, the task itself off its
    // parent where `detach`.
    let place = |builder: &mut Builder, project: ProjectId, section: Option<SectionId>, detach: bool| {
        for target in std::iter::once(task).chain(descendants(snapshot, id)) {
            let mut moved = target.clone();
            moved.project_id = project;
            moved.section_id = section;
            if target.id == id && detach {
                moved.parent_id = None;
            }
            if moved != *target {
                builder.task(Transition::updated(target.clone(), moved));
            }
        }
        if detach {
            leave_occurrence(builder, snapshot, task);
        }
    };

    match to {
        MoveTo::Project(project) => {
            if task.project_id != project {
                // A subtask whose parent stays behind would sit under a task in another
                // project, which no view can show, so it leaves its parent and lands at the
                // top of the new project.
                let detach = task
                    .parent_id
                    .and_then(|parent| snapshot.tasks.get(&parent))
                    .is_some_and(|parent| parent.project_id != project);
                place(&mut builder, project, None, detach);
            }
        }
        MoveTo::Section(section) => {
            let project = match section {
                Some(section) => snapshot.section(section).ok_or(EditError::NotFound { kind: "section" })?.project_id,
                None => task.project_id,
            };
            let already = snapshot.section_of(task).map(|s| s.id) == section && task.project_id == project;
            if !already || task.parent_id.is_some() {
                place(&mut builder, project, section, true);
            }
        }
        MoveTo::Parent(parent) => {
            if let Some(parent) = parent
                && (parent == id || descendants(snapshot, id).iter().any(|t| t.id == parent))
            {
                return Err(EditError::WouldCycle);
            }
            // Joining a parent means joining its project and its section, subtasks and all,
            // for the same reason as above.
            let (project, section) = match parent {
                Some(parent) => {
                    let parent = snapshot.tasks.get(&parent).ok_or(EditError::NotFound { kind: "task" })?;
                    (parent.project_id, parent.section_id)
                }
                None => (task.project_id, task.section_id),
            };
            if task.parent_id != parent || task.project_id != project || task.section_id != section {
                let mut moved = task.clone();
                moved.parent_id = parent;
                moved.project_id = project;
                moved.section_id = section;
                builder.task(Transition::updated(task.clone(), moved));
                if parent.is_none() {
                    leave_occurrence(&mut builder, snapshot, task);
                }
                for target in descendants(snapshot, id) {
                    let mut moved = target.clone();
                    moved.project_id = project;
                    moved.section_id = section;
                    if moved != *target {
                        builder.task(Transition::updated(target.clone(), moved));
                    }
                }
            }
        }
    }
    Ok(builder.finish())
}

/// `task` leaves its parent for none: what was done of it, and of what is under it, for a
/// repeating parent's current occurrence now stands for good. Without this it would name an
/// occurrence of a task it no longer belongs to, and read as not done.
fn leave_occurrence(builder: &mut Builder, snapshot: &Snapshot, task: &Task) {
    let repeats = |t: &Task| t.due.as_ref().is_some_and(|due| due.recurrence.is_some());
    let Some(occurrence) = snapshot.occurrence_of(task).filter(|_| !repeats(task)) else { return };
    // Under one that repeats itself, an occurrence is that one's.
    let leaving: BTreeSet<TaskId> = std::iter::once(task)
        .chain(descendants_until(snapshot, task.id, repeats))
        .filter(|t| !repeats(t))
        .map(|t| t.id)
        .collect();
    for done in snapshot.completions.values() {
        if leaving.contains(&done.task_id) && done.occurrence_date == Some(occurrence) {
            let kept = TaskCompletion { occurrence_date: None, ..done.clone() };
            builder.completion(Transition::updated(done.clone(), kept));
        }
    }
}

/// Every task beneath `root`, at any depth.
///
/// Walks with a visited set, so an unrepaired parent cycle yields a finite list
/// rather than hanging the caller.
pub(crate) fn descendants(snapshot: &Snapshot, root: TaskId) -> Vec<&Task> {
    descendants_until(snapshot, root, |_| false)
}

/// Every task beneath `root`, as [`descendants`], looking no further under one that `stop`s.
fn descendants_until(snapshot: &Snapshot, root: TaskId, stop: impl Fn(&Task) -> bool) -> Vec<&Task> {
    let mut children: BTreeMap<TaskId, Vec<&Task>> = BTreeMap::new();
    for task in snapshot.tasks.values() {
        if let Some(parent) = task.parent_id {
            children.entry(parent).or_default().push(task);
        }
    }
    let mut out = Vec::new();
    let mut seen = BTreeSet::from([root]);
    let mut queue = vec![root];
    while let Some(id) = queue.pop() {
        for child in children.get(&id).into_iter().flatten() {
            if seen.insert(child.id) {
                out.push(*child);
                if !stop(child) {
                    queue.push(child.id);
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------
// Projects and labels
// ---------------------------------------------------------------------------------------

/// Adds a project.
#[must_use]
pub fn create_project(project: Project) -> Edit {
    let description = format!("Added project {}", project.name);
    Edit {
        description,
        changes: vec![Change::Project(Box::new(Transition::created(project)))],
    }
}

/// What a change of colour alone is said as: "Coloured label calls teal", "Took the colour off
/// label calls". `None` when anything else changed too, which its own description says.
fn recoloured(noun: &str, name: &str, before: Option<&str>, after: Option<&str>, rest_same: bool) -> Option<String> {
    if !rest_same || before == after {
        return None;
    }
    Some(match after {
        Some(colour) => format!("Coloured {noun} {name} {colour}"),
        None => format!("Took the colour off {noun} {name}"),
    })
}

/// What a change of emoji alone is said as, never naming the emoji, which is chosen to be seen:
/// "Gave project Work an emoji", "Changed the emoji of project Work", "Took the emoji off project
/// Work". `noun` is empty for a task, whose title is said alone. `None` when anything else changed
/// too, which its own description says.
fn emoji_changed(noun: &str, name: &str, before: Option<&str>, after: Option<&str>, rest_same: bool) -> Option<String> {
    if !rest_same || before == after {
        return None;
    }
    let what = if noun.is_empty() { name.to_owned() } else { format!("{noun} {name}") };
    Some(match (before, after) {
        (None, _) => format!("Gave {what} an emoji"),
        (_, None) => format!("Took the emoji off {what}"),
        _ => format!("Changed the emoji of {what}"),
    })
}

/// Replaces a project with an edited copy.
#[must_use]
pub fn update_project(before: Project, after: Project) -> Edit {
    if before == after {
        return Edit::nothing();
    }
    let same = Project { color: before.color.clone(), ..after.clone() } == before;
    let colour = recoloured("project", &after.name, before.color.as_deref(), after.color.as_deref(), same);
    let same = Project { emoji: before.emoji.clone(), ..after.clone() } == before;
    let emoji = emoji_changed("project", &after.name, before.emoji.as_deref(), after.emoji.as_deref(), same);
    let same = Project { custom: before.custom.clone(), ..after.clone() } == before;
    let field = before.custom.changed(&after.custom, &format!("project {}", after.name)).filter(|_| same);
    Edit {
        description: colour.or(emoji).or(field).unwrap_or_else(|| format!("Edited project {}", after.name)),
        changes: vec![Change::Project(Box::new(Transition::updated(before, after)))],
    }
}

/// Marks a project reviewed at `now`: it leaves the review until its interval comes round.
///
/// # Errors
///
/// If the project is not loaded.
pub fn mark_reviewed(snapshot: &Snapshot, id: ProjectId, now: jiff::Timestamp) -> Result<Edit, EditError> {
    let project = snapshot.projects.get(&id).ok_or(EditError::NotFound { kind: "project" })?;
    let after = Project { reviewed_at: Some(time::truncate(now)), ..project.clone() };
    Ok(Edit {
        description: format!("Reviewed {}", project.name),
        changes: vec![Change::Project(Box::new(Transition::updated(project.clone(), after)))],
    })
}

/// Sets how many days apart a project is reviewed: `None` the usual week, `Some(0)` never.
///
/// # Errors
///
/// If the project is not loaded.
pub fn review_every(snapshot: &Snapshot, id: ProjectId, days: Option<u32>) -> Result<Edit, EditError> {
    let project = snapshot.projects.get(&id).ok_or(EditError::NotFound { kind: "project" })?;
    if project.review_every_days == days {
        return Ok(Edit::nothing());
    }
    let after = Project { review_every_days: days, ..project.clone() };
    let every = crate::review::interval_words(crate::review::review_every(&after));
    Ok(Edit {
        description: format!("{} is reviewed {every}", project.name),
        changes: vec![Change::Project(Box::new(Transition::updated(project.clone(), after)))],
    })
}

/// Keeps a task the planner asked about: not asked about as stale for three weeks, nor as put
/// off until it is put off as often again. `put_off` is how often it has been, all told.
///
/// # Errors
///
/// If the task is not loaded.
pub fn keep_task(snapshot: &Snapshot, id: TaskId, put_off: u32, now: jiff::Timestamp) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    let after = Task { kept_at: Some(time::truncate(now)), kept_put_off: Some(put_off), ..task.clone() };
    let mut builder = Builder::new(format!("Kept {}", task.title));
    builder.task(Transition::updated(task.clone(), after));
    Ok(builder.finish())
}

/// Makes a repeating task repeat half as often ([`crate::review::less_often`]), the planner's
/// question about it answered: it is asked again only once put off as often again from
/// `put_off`, how often it has been all told.
///
/// # Errors
///
/// If the task is not loaded, or does not repeat by a rule that can be made less often.
pub fn make_less_often(snapshot: &Snapshot, id: TaskId, put_off: u32) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    let due = task.due.as_ref().filter(|d| d.recurrence.is_some()).ok_or(EditError::NotFound { kind: "repetition" })?;
    let less = due.recurrence.as_ref().and_then(crate::review::less_often).ok_or(EditError::NotFound { kind: "repetition" })?;
    let after = Task { due: Some(crate::model::Due { recurrence: Some(less), ..due.clone() }), kept_put_off: Some(put_off), ..task.clone() };
    let mut builder = Builder::new(format!("{} repeats less often", task.title));
    builder.task(Transition::updated(task.clone(), after));
    Ok(builder.finish())
}

/// What happens to a project's tasks when it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectDeletion {
    /// Trash them with it. What Todoist does, and what someone deleting a finished project
    /// usually means.
    TrashTasks,
    /// Keep them, moved to the Inbox. What someone reorganising usually means.
    ///
    /// Worth offering rather than picking: the two intentions are indistinguishable from the
    /// keystroke, and guessing wrong silently loses a project's worth of work.
    MoveTasksToInbox,
}

/// Moves a project to the trash, along with its sub-projects.
///
/// # Errors
///
/// If the project is not loaded, or [`ProjectDeletion::MoveTasksToInbox`] was asked for and
/// there is no Inbox in the loaded documents.
pub fn trash_project(
    snapshot: &Snapshot,
    id: ProjectId,
    tasks: ProjectDeletion,
) -> Result<Edit, EditError> {
    let project = snapshot.projects.get(&id).ok_or(EditError::NotFound { kind: "project" })?;
    let stamp = time::now();
    let mut builder = Builder::new(format!("Deleted project {}", project.name));

    let mut affected = BTreeSet::from([id]);
    // The Inbox goes with nothing: an older build could put it under a project, and a store
    // without it can take nothing in. What is under it stays with it.
    let kept = snapshot.projects.values().filter(|p| p.is_inbox && p.id != id && snapshot.is_within(p.id, id));
    let kept: Vec<&Project> = kept.collect();
    for candidate in snapshot.projects.values() {
        if snapshot.is_within(candidate.id, id) && !kept.iter().any(|inbox| snapshot.is_within(candidate.id, inbox.id)) {
            affected.insert(candidate.id);
        }
    }
    for inbox in kept {
        let freed = Project { parent_id: None, ..inbox.clone() };
        builder.changes.push(Change::Project(Box::new(Transition::updated(inbox.clone(), freed))));
    }

    let inbox = match tasks {
        ProjectDeletion::MoveTasksToInbox => {
            Some(snapshot.inbox().ok_or(EditError::NotFound { kind: "inbox" })?.id)
        }
        ProjectDeletion::TrashTasks => None,
    };

    for task in snapshot.tasks.values() {
        if !affected.contains(&task.project_id) {
            continue;
        }
        let mut changed = task.clone();
        match inbox {
            Some(inbox) => {
                changed.project_id = inbox;
                changed.section_id = None;
            }
            None if task.is_deleted() => continue,
            None => changed.deleted_at = Some(stamp),
        }
        builder.task(Transition::updated(task.clone(), changed));
    }

    for project_id in &affected {
        if let Some(project) = snapshot.projects.get(project_id)
            && project.deleted_at.is_none()
        {
            let mut trashed = project.clone();
            trashed.deleted_at = Some(stamp);
            builder.changes.push(Change::Project(Box::new(Transition::updated(
                project.clone(),
                trashed,
            ))));
        }
    }
    // Its sections go with it, so undo brings each back where it was.
    for section in snapshot.sections.values() {
        if section.deleted_at.is_none() && affected.contains(&section.project_id) {
            let mut trashed = section.clone();
            trashed.deleted_at = Some(stamp);
            builder.changes.push(Change::Section(Box::new(Transition::updated(section.clone(), trashed))));
        }
    }
    Ok(builder.finish())
}

/// Adds a label.
#[must_use]
pub fn create_label(label: Label) -> Edit {
    let description = format!("Added label {}", label.name);
    Edit { description, changes: vec![Change::Label(Box::new(Transition::created(label)))] }
}

/// Replaces a label with an edited copy.
///
/// Renaming updates **one record**, and every task wearing it follows. With plain strings
/// this would be a rewrite of every task carrying it, which in a CRDT is a large
/// multi-object change where a concurrent edit can leave the rename half-applied.
#[must_use]
pub fn update_label(before: Label, after: Label) -> Edit {
    if before == after {
        return Edit::nothing();
    }
    let same = Label { color: before.color.clone(), ..after.clone() } == before;
    let colour = recoloured("label", &after.name, before.color.as_deref(), after.color.as_deref(), same);
    Edit {
        description: colour.unwrap_or_else(|| format!("Renamed label {} to {}", before.name, after.name)),
        changes: vec![Change::Label(Box::new(Transition::updated(before, after)))],
    }
}

/// Saves a filter query under a name.
///
/// The query is stored as **text, never as a resolved date range**. A filter
/// containing `today` has to mean today at evaluation time; resolving it at save time
/// produces one that silently rots overnight.
#[must_use]
pub fn create_filter(filter: SavedFilter) -> Edit {
    let description = format!("Saved filter {}", filter.name);
    Edit { description, changes: vec![Change::Filter(Box::new(Transition::created(filter)))] }
}

/// Moves a saved filter to the trash.
///
/// # Errors
///
/// If the filter is not loaded.
pub fn trash_filter(snapshot: &Snapshot, id: FilterId) -> Result<Edit, EditError> {
    let filter = snapshot
        .saved_filters
        .get(&id)
        .ok_or(EditError::NotFound { kind: "filter" })?;
    let mut trashed = filter.clone();
    trashed.deleted_at = Some(time::now());
    Ok(Edit {
        description: format!("Deleted filter {}", filter.name),
        changes: vec![Change::Filter(Box::new(Transition::updated(filter.clone(), trashed)))],
    })
}

/// Moves a label to the trash.
///
/// **Touches no tasks.** Identifiers left pointing at it project as absent, which
/// tolerating dangling references already requires — so undo is free and a large
/// multi-task write is avoided entirely. The consequence is worth remembering: a later
/// label with the same *name* is a different record, and old tasks do not acquire it.
///
/// # Errors
///
/// If the label is not loaded.
pub fn trash_label(snapshot: &Snapshot, id: LabelId) -> Result<Edit, EditError> {
    let label = snapshot.labels.get(&id).ok_or(EditError::NotFound { kind: "label" })?;
    let mut trashed = label.clone();
    trashed.deleted_at = Some(time::now());
    Ok(Edit {
        description: format!("Deleted label {}", label.name),
        changes: vec![Change::Label(Box::new(Transition::updated(label.clone(), trashed)))],
    })
}

/// Folds one label into another.
///
/// A first-class operation precisely because implicit creation makes near-duplicates
/// inevitable: type `@lapto` once and you have one. Merging rewrites the affected tasks'
/// sets and soft-deletes the loser — cheap with records, and impossible with plain strings,
/// where the two tags were never distinguishable from intent in the first place.
///
/// Of two of one name the older is kept, whichever was chosen ([`one_of_a_name`]), looking as the
/// chosen one did, with the other's colour where that had none.
///
/// # Errors
///
/// If either label is not loaded.
pub fn merge_labels(snapshot: &Snapshot, from: LabelId, into: LabelId) -> Result<Edit, EditError> {
    let loser = snapshot.labels.get(&from).ok_or(EditError::NotFound { kind: "label" })?;
    let winner = snapshot.labels.get(&into).ok_or(EditError::NotFound { kind: "label" })?;
    if from == into {
        return Ok(Edit::nothing());
    }

    let mut builder = Builder::new(merged("label", &loser.name, &winner.name));
    let namesakes = crate::suggest::same_name(&loser.name, &winner.name);
    let (gone, kept) = if namesakes { one_of_a_name(loser, winner, |l| *l.id.as_uuid()) } else { (loser, winner) };
    for task in snapshot.tasks.values() {
        if !task.labels.contains(&gone.id) {
            continue;
        }
        let mut changed = task.clone();
        changed.labels.remove(&gone.id);
        changed.labels.insert(kept.id);
        builder.task(Transition::updated(task.clone(), changed));
    }

    let mut trashed = gone.clone();
    trashed.deleted_at = Some(time::now());
    let mut looks = vec![(gone, trashed)];
    if namesakes {
        let color = winner.color.clone().or_else(|| loser.color.clone());
        looks.push((kept, Label { id: kept.id, color, deleted_at: kept.deleted_at, ..winner.clone() }));
    }
    for (before, after) in looks {
        if *before != after {
            builder.changes.push(Change::Label(Box::new(Transition::updated(before.clone(), after))));
        }
    }
    Ok(builder.finish())
}

/// Which of two of one name goes and which is kept, in that order: the older is kept, whichever
/// of them was chosen, so two devices that each merge the pair, one each way, retire the same one
/// and lose nothing. Kept as chosen, each would retire what the other had moved everything to. It
/// is also the one the name alone already finds, on a device yet to hear of the merge.
///
/// One made for somewhere else's (a course, [`crate::external`]) is kept over one made here, since
/// what comes from there next is put in it.
fn one_of_a_name<'a, T>(loser: &'a T, winner: &'a T, id: fn(&T) -> uuid::Uuid) -> (&'a T, &'a T) {
    let first = |one: &T| (!crate::external::is_derived(&id(one)), id(one));
    if first(loser) < first(winner) { (winner, loser) } else { (loser, winner) }
}

/// What a merge is said as: of two of one name, which is kept is the other.
fn merged(kind: &str, loser: &str, winner: &str) -> String {
    let other = if loser == winner { "the other " } else { "" };
    format!("Merged {kind} {loser} into {other}{winner}")
}

/// Folds one project into another, for two devices that each made one of the same name: its
/// tasks, its sections and the projects inside it move to `into`, which keeps its own name, place,
/// colour and weight, and the one left empty goes to the trash. A section whose name `into` has
/// already is folded into that one. Never done by itself: two projects under different parents can
/// share a name and mean it.
///
/// One the other is inside takes its place first, so neither ends up inside itself.
///
/// Of two of one name the older is kept, whichever was chosen ([`one_of_a_name`]). It is the
/// chosen one to anybody looking: its spelling, place, colour, emoji, fields, weight and review, with
/// the other's colour, emoji, fields, weight and review interval where the chosen one had none.
///
/// # Errors
///
/// If either project is not loaded, or is the Inbox.
pub fn merge_projects(snapshot: &Snapshot, from: ProjectId, into: ProjectId) -> Result<Edit, EditError> {
    let project = |id| snapshot.projects.get(&id).filter(|p| !p.is_inbox).ok_or(EditError::NotFound { kind: "project" });
    let (loser, winner) = (project(from)?, project(into)?);
    if from == into {
        return Ok(Edit::nothing());
    }
    let mut builder = Builder::new(merged("project", &loser.name, &winner.name));
    // Where what is kept goes: the chosen one's place, or the other's where it was inside that.
    let place = if snapshot.is_within(into, from) { loser } else { winner };
    let (gone, after) = if crate::suggest::same_name(&loser.name, &winner.name) {
        let (gone, kept) = one_of_a_name(loser, winner, |p| *p.id.as_uuid());
        let looks = Project {
            id: kept.id,
            parent_id: place.parent_id,
            order: place.order.clone(),
            color: winner.color.clone().or_else(|| loser.color.clone()),
            emoji: winner.emoji.clone().or_else(|| loser.emoji.clone()),
            custom: winner.custom.or(&loser.custom),
            weight: winner.weight.or(loser.weight),
            review_every_days: winner.review_every_days.or(loser.review_every_days),
            deleted_at: kept.deleted_at,
            ..winner.clone()
        };
        (gone, looks)
    } else {
        (loser, Project { parent_id: place.parent_id, custom: winner.custom.or(&loser.custom), ..winner.clone() })
    };
    let (from, into) = (gone.id, after.id);

    let mut folded: BTreeMap<SectionId, SectionId> = BTreeMap::new();
    let kept = snapshot.sections_of(into);
    for section in snapshot.sections.values().filter(|s| s.project_id == from) {
        let mut moved = section.clone();
        let same = kept.iter().find(|other| crate::suggest::same_name(&other.name, &section.name));
        if let Some(same) = same.filter(|_| section.deleted_at.is_none()) {
            folded.insert(section.id, same.id);
            moved.deleted_at = Some(time::now());
        } else {
            moved.project_id = into;
        }
        builder.changes.push(Change::Section(Box::new(Transition::updated(section.clone(), moved))));
    }
    // Those in the trash too: restored, a task is where the rest went.
    for task in snapshot.tasks.values().filter(|t| t.project_id == from) {
        let mut moved = task.clone();
        moved.project_id = into;
        moved.section_id = task.section_id.map(|section| folded.get(&section).copied().unwrap_or(section));
        builder.task(Transition::updated(task.clone(), moved));
    }
    for project in snapshot.projects.values() {
        let mut moved = project.clone();
        if project.id == from {
            moved.deleted_at = Some(time::now());
        } else if project.id == into {
            moved = after.clone();
        } else if project.parent_id == Some(from) {
            moved.parent_id = Some(into);
        }
        if moved != *project {
            builder.changes.push(Change::Project(Box::new(Transition::updated(project.clone(), moved))));
        }
    }
    Ok(builder.finish())
}

// ---------------------------------------------------------------------------------------
// Sections
// ---------------------------------------------------------------------------------------

/// Adds a section to its project.
#[must_use]
pub fn create_section(section: Section) -> Edit {
    let description = format!("Added section {}", section.name);
    Edit { description, changes: vec![Change::Section(Box::new(Transition::created(section)))] }
}

/// Replaces a section with an edited copy: renamed, or moved among its project's.
#[must_use]
pub fn update_section(before: Section, after: Section) -> Edit {
    if before == after {
        return Edit::nothing();
    }
    let description = if before.name == after.name {
        format!("Moved section {}", after.name)
    } else {
        format!("Renamed section {} to {}", before.name, after.name)
    };
    Edit { description, changes: vec![Change::Section(Box::new(Transition::updated(before, after)))] }
}

/// What happens to a section's tasks when it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionDeletion {
    /// Trash them with it.
    TrashTasks,
    /// Keep them in the project, under no section. Offered beside trashing for the reason a
    /// project's deletion offers both: the keystroke cannot say which is meant.
    KeepTasks,
}

/// Moves a section to the trash, its tasks with it or kept in the project.
///
/// Kept tasks have their section cleared rather than left naming a deleted one, so undo, which
/// gives the section back, gives them back their place under it too.
///
/// # Errors
///
/// If the section is not loaded.
pub fn trash_section(snapshot: &Snapshot, id: SectionId, tasks: SectionDeletion) -> Result<Edit, EditError> {
    let section = snapshot.sections.get(&id).ok_or(EditError::NotFound { kind: "section" })?;
    let stamp = time::now();
    let mut builder = Builder::new(format!("Deleted section {}", section.name));
    let under: Vec<&Task> = snapshot.tasks.values().filter(|t| t.section_id == Some(id)).collect();
    for task in under {
        let mut changed = task.clone();
        match tasks {
            SectionDeletion::KeepTasks => changed.section_id = None,
            SectionDeletion::TrashTasks if task.is_deleted() || task.project_id != section.project_id => {
                changed.section_id = None;
            }
            SectionDeletion::TrashTasks => changed.deleted_at = Some(stamp),
        }
        builder.task(Transition::updated(task.clone(), changed));
    }
    if section.deleted_at.is_none() {
        let mut trashed = section.clone();
        trashed.deleted_at = Some(stamp);
        builder.changes.push(Change::Section(Box::new(Transition::updated(section.clone(), trashed))));
    }
    Ok(builder.finish())
}
// ---------------------------------------------------------------------------------------
// Blocks, assignments and timers — the join between the two halves
// ---------------------------------------------------------------------------------------

/// Adds a block series, one-off or recurring.
#[must_use]
pub fn create_series(series: BlockSeries) -> Edit {
    Edit {
        description: format!("Added block {}", series.title),
        changes: vec![Change::Series(Box::new(Transition::created(series)))],
    }
}

/// Moves a block series to the trash.
///
/// Its assignments are left alone, as a label's tasks are: identifiers pointing at a trashed
/// series project as absent, and restoring it brings them back with it.
///
/// # Errors
///
/// If the series is not loaded.
pub fn trash_series(snapshot: &Snapshot, id: crate::id::SeriesId) -> Result<Edit, EditError> {
    let series = snapshot.series.get(&id).ok_or(EditError::NotFound { kind: "block" })?;
    if series.deleted_at.is_some() {
        return Ok(Edit::nothing());
    }
    let mut trashed = series.clone();
    trashed.deleted_at = Some(time::now());
    Ok(Edit {
        description: format!("Deleted block {}", series.title),
        changes: vec![Change::Series(Box::new(Transition::updated(series.clone(), trashed)))],
    })
}

/// Changes a block for every occurrence: the "whole series" answer when a repeating block is
/// changed. A one-off block has only the one occurrence, so this is how it changes at all.
///
/// Exceptions already written for single occurrences keep their overrides; only the fields
/// they leave alone follow the series. A change that may turn a one-off into a repeating block,
/// or the reverse, is [`change_series`]'s.
#[must_use]
pub fn update_series(before: BlockSeries, after: BlockSeries) -> Edit {
    if before == after {
        return Edit::nothing();
    }
    let same = BlockSeries { emoji: before.emoji.clone(), ..after.clone() } == before;
    let emoji = emoji_changed("block", &after.title, before.emoji.as_deref(), after.emoji.as_deref(), same);
    let same = BlockSeries { custom: before.custom.clone(), ..after.clone() } == before;
    let field = before.custom.changed(&after.custom, &format!("block {}", after.title)).filter(|_| same);
    Edit {
        description: emoji.or(field).unwrap_or_else(|| format!("Changed block {}", after.title)),
        changes: vec![Change::Series(Box::new(Transition::updated(before, after)))],
    }
}

/// [`update_series`], for a change that may make a block repeat or happen once: what was put in
/// it on its first day stays in it. A sitting names a repeating block's day and not a one-off's
/// ([`BlockRef`]), so without this the block would lose what was planned in it. Sittings on a
/// repeating block's other days keep the days they name.
#[must_use]
pub fn change_series(snapshot: &Snapshot, before: BlockSeries, after: BlockSeries) -> Edit {
    let (was, is) = (before.reference(before.start_date), after.reference(after.start_date));
    let repeats = after.is_recurring();
    let turned = before.is_recurring() != repeats;
    // The store takes a one-off's sittings along as it moves to another year, so a sitting names
    // no day while the block moves.
    let year = if repeats { after.start_date.year() } else { before.start_date.year() };
    let mut edit = update_series(before, after);
    if turned {
        let sittings = snapshot.assignments.values().filter(|a| a.block_ref == was).map(|a| Change::Assignment {
            year,
            transition: Box::new(Transition::updated(a.clone(), BlockAssignment { block_ref: is, ..a.clone() })),
        });
        let at = if repeats { edit.changes.len() } else { 0 };
        edit.changes.splice(at..at, sittings);
    }
    edit
}

/// Changes one occurrence of a repeating block — the "this one only" answer — by writing
/// a sparse exception, rather than touching the series.
///
/// # Errors
///
/// If the series is not loaded, is a one-off (whose only occurrence is the block itself,
/// changed by [`update_series`]), or does not occur on `date`.
pub fn except_occurrence(
    snapshot: &Snapshot,
    series_id: crate::id::SeriesId,
    date: jiff::civil::Date,
    action: ExceptionAction,
) -> Result<Edit, EditError> {
    let series = snapshot.series.get(&series_id).ok_or(EditError::NotFound { kind: "block" })?;
    if !series.is_recurring() {
        return Err(EditError::NotRepeating);
    }
    let before = snapshot.exceptions.get(&(series_id, date)).cloned();
    // An occurrence already changed or cancelled is still one the rule placed there; a date
    // the rule never reaches is not an occurrence at all.
    let placed =
        before.is_some() || !recur::expand(series, |_| None, &(date..=date))?.is_empty();
    if !placed {
        return Err(EditError::NoOccurrence { date });
    }
    let after = BlockException { series_id, original_date: date, action };
    if before.as_ref() == Some(&after) {
        return Ok(Edit::nothing());
    }
    let description = match &after.action {
        // The day in words, never ISO digits; a whole date, since the description is kept for
        // undo and "tomorrow" would not stay true.
        ExceptionAction::Cancelled => format!("Cancelled {} on {}", series.title, time::long_date(date)),
        ExceptionAction::Modified(_) => format!("Changed {} on {} only", series.title, time::long_date(date)),
    };
    let transition = match before {
        Some(before) => Transition::updated(before, after),
        None => Transition::created(after),
    };
    Ok(Edit { description, changes: vec![Change::Exception(Box::new(transition))] })
}

/// Puts one occurrence of a repeating block back as the series has it, removing its
/// exception.
///
/// # Errors
///
/// If the series is not loaded.
pub fn restore_occurrence(
    snapshot: &Snapshot,
    series_id: crate::id::SeriesId,
    date: jiff::civil::Date,
) -> Result<Edit, EditError> {
    let series = snapshot.series.get(&series_id).ok_or(EditError::NotFound { kind: "block" })?;
    let Some(before) = snapshot.exceptions.get(&(series_id, date)).cloned() else {
        return Ok(Edit::nothing());
    };
    Ok(Edit {
        description: format!("Put {} on {} back as the series has it", series.title, time::long_date(date)),
        changes: vec![Change::Exception(Box::new(Transition::removed(before)))],
    })
}

/// Changes a saved filter's name or query. The query is stored as text, never resolved, so a
/// filter saying `today` keeps meaning today.
#[must_use]
pub fn update_filter(before: SavedFilter, after: SavedFilter) -> Edit {
    if before == after {
        return Edit::nothing();
    }
    let same = SavedFilter { color: before.color.clone(), ..after.clone() } == before;
    let colour = recoloured("saved filter", &after.name, before.color.as_deref(), after.color.as_deref(), same);
    Edit {
        description: colour.unwrap_or_else(|| format!("Changed filter {}", after.name)),
        changes: vec![Change::Filter(Box::new(Transition::updated(before, after)))],
    }
}

/// Places a task into a block.
///
/// `year` says which `blocks-<year>` document it belongs in. It cannot be derived for a
/// one-off block, whose reference names only the series so that moving the block carries its
/// assignments with it.
///
/// There is deliberately **no uniqueness check** on task and date. Planning three sittings
/// for a long essay up front is a first-class use case, not an accident to prevent.
///
/// The occurrence is checked, though: it has to exist and take tasks. A sitting planned into
/// a day the block skips, or into a break, is invisible in every view of that day and would
/// read as planned work that silently never happened.
///
/// # Errors
///
/// If the task or block is not loaded, the task is in the trash, the block does not occur on
/// that day, or it takes no tasks.
pub fn assign_task(
    snapshot: &Snapshot,
    task_id: TaskId,
    block: BlockRef,
    year: i16,
) -> Result<Edit, EditError> {
    assign_task_with(snapshot, task_id, block, year, |_| {})
}

/// [`assign_task`], the new sitting finished by `with`: how long it is planned for, its timer
/// running.
///
/// # Errors
///
/// As [`assign_task`].
pub fn assign_task_with(
    snapshot: &Snapshot,
    task_id: TaskId,
    block: BlockRef,
    year: i16,
    with: impl FnOnce(&mut BlockAssignment),
) -> Result<Edit, EditError> {
    let task = snapshot.tasks.get(&task_id).ok_or(EditError::NotFound { kind: "task" })?;
    if task.is_deleted() {
        return Err(EditError::Trashed);
    }
    let occurrence = occurrence_of(snapshot, block)?;
    if !occurrence.flags.accepts_tasks {
        return Err(EditError::RefusesTasks);
    }

    let last = snapshot
        .assignments
        .values()
        .filter(|a| a.block_ref == block)
        .map(|a| a.order.clone())
        .max();
    let order = last.map_or_else(OrderKey::middle, |last| OrderKey::after(&last));
    let mut sitting = BlockAssignment::new(block, task_id, order);
    with(&mut sitting);

    Ok(Edit {
        description: format!("Scheduled {}", task.title),
        changes: vec![Change::Assignment { year, transition: Box::new(Transition::created(sitting)) }],
    })
}

/// The occurrence a block reference names, with its exception applied.
///
/// # Errors
///
/// If the series is not loaded or is trashed, the reference is the wrong shape for the
/// series — a date on a one-off, or none on a repeating block — or the series does not
/// occur on that day.
pub fn occurrence_of(snapshot: &Snapshot, block: BlockRef) -> Result<recur::Occurrence, EditError> {
    let series = snapshot
        .series
        .get(&block.series_id())
        .filter(|s| s.deleted_at.is_none())
        .ok_or(EditError::NotFound { kind: "block" })?;
    let date = snapshot.block_date(block).unwrap_or(series.start_date);
    recur::expand(
        series,
        |day| snapshot.exceptions.get(&(series.id, day)).map(|e| &e.action),
        &(date..=date),
    )?
    .into_iter()
    .find(|occurrence| occurrence.block_ref(series) == block)
    .ok_or(EditError::NoOccurrence { date })
}

/// The most a timer running in `block` may add: that day's occurrence's own length, which an
/// exception may have changed, or its series' where the occurrence cannot be found, since a
/// timer is still worth stopping then. In a block with no time of day, a day: it says nothing of
/// how long is too long but that. `None` for a block not loaded.
#[must_use]
pub fn timer_cap(snapshot: &Snapshot, block: BlockRef) -> Option<u32> {
    if snapshot.series.get(&block.series_id())?.days.is_some() {
        return Some(BlockSeries::LONGEST_MINS);
    }
    occurrence_of(snapshot, block)
        .map(|occurrence| occurrence.duration_mins)
        .ok()
        .or_else(|| snapshot.series.get(&block.series_id()).map(|series| series.duration_mins))
}

/// What a sitting has had at `now`: the time logged, and its timer's while it runs, to at most
/// its block's length ([`timer_cap`]).
#[must_use]
pub fn time_had(snapshot: &Snapshot, sitting: &BlockAssignment, now: jiff::Timestamp) -> crate::model::Elapsed {
    let cap = if sitting.is_running() { timer_cap(snapshot, sitting.block_ref) } else { None };
    sitting.elapsed(now, cap)
}

/// Takes a task back out of a block.
///
/// # Errors
///
/// If the assignment is not loaded.
pub fn unassign(
    snapshot: &Snapshot,
    assignment_id: AssignmentId,
    year: i16,
) -> Result<Edit, EditError> {
    let assignment = sitting(snapshot, assignment_id)?;
    let title = snapshot
        .tasks
        .get(&assignment.task_id)
        .map_or("task", |t| t.title.as_str())
        .to_owned();
    Ok(Edit {
        description: format!("Unscheduled {title}"),
        changes: vec![Change::Assignment {
            year,
            transition: Box::new(Transition::removed(assignment.clone())),
        }],
    })
}

fn sitting(snapshot: &Snapshot, id: AssignmentId) -> Result<&crate::model::BlockAssignment, EditError> {
    snapshot.assignments.get(&id).ok_or(EditError::NotFound { kind: "assignment" })
}

/// The edit that leaves a sitting as `after`, or nothing where that is as it was.
fn change_sitting(
    year: i16,
    before: &crate::model::BlockAssignment,
    after: crate::model::BlockAssignment,
    description: String,
) -> Edit {
    if &after == before {
        return Edit::nothing();
    }
    let transition = Box::new(Transition::updated(before.clone(), after));
    Edit { description, changes: vec![Change::Assignment { year, transition }] }
}

/// Starts the timer on an assignment.
///
/// Writes a fact — when it started — rather than a counter, so nothing ticks in storage and
/// two devices starting the same timer is a harmless last-write-wins on one timestamp.
///
/// # Errors
///
/// If the assignment is not loaded.
pub fn start_timer(
    snapshot: &Snapshot,
    assignment_id: AssignmentId,
    year: i16,
    now: &ZonedDateTime,
) -> Result<Edit, EditError> {
    let assignment = sitting(snapshot, assignment_id)?;
    if assignment.is_running() {
        return Ok(Edit::nothing());
    }
    let mut started = assignment.clone();
    started.start(time::truncate(now.timestamp()));
    Ok(change_sitting(year, assignment, started, "Started timer".to_owned()))
}

/// Stops the timer, folding the running interval into the accumulated total.
///
/// `cap_mins` should be the containing occurrence's duration. A timer left running past the
/// end of its block — started on a phone that then died — would otherwise record the
/// wall-clock time since, so the running interval is capped and the caller is told.
/// **Confirm with the user rather than recording the capped figure silently**; a truncated
/// number presented as fact is its own kind of wrong, and [`log_minutes`] is how the user's
/// own figure replaces it.
///
/// A timer that is not running produces [`Edit::nothing`], with the time already logged.
///
/// # Errors
///
/// If the assignment is not loaded.
pub fn stop_timer(
    snapshot: &Snapshot,
    assignment_id: AssignmentId,
    year: i16,
    cap_mins: Option<u32>,
    now: &ZonedDateTime,
) -> Result<(Edit, crate::model::Elapsed), EditError> {
    let assignment = sitting(snapshot, assignment_id)?;
    if !assignment.is_running() {
        let logged = crate::model::Elapsed { mins: assignment.accumulated_mins, capped: false };
        // A paused sitting is still in progress; stopping it is what ends it.
        if assignment.status != crate::model::AssignmentStatus::InProgress {
            return Ok((Edit::nothing(), logged));
        }
        let mut ended = assignment.clone();
        ended.status = crate::model::AssignmentStatus::Worked;
        return Ok((
            change_sitting(year, assignment, ended, format!("Logged {}", time::minutes_words(logged.mins))),
            logged,
        ));
    }
    let mut stopped = assignment.clone();
    let elapsed = stopped.pause(time::truncate(now.timestamp()), cap_mins);
    if stopped.status == crate::model::AssignmentStatus::InProgress {
        stopped.status = crate::model::AssignmentStatus::Worked;
    }
    Ok((
        change_sitting(year, assignment, stopped, format!("Logged {}", time::minutes_words(elapsed.mins))),
        elapsed,
    ))
}

/// Pauses the timer: the running interval is folded into the accumulated total, as for
/// [`stop_timer`], but the sitting stays in progress, to be resumed with [`start_timer`] or
/// ended with [`stop_timer`].
///
/// A timer that is not running produces [`Edit::nothing`], with the time already logged.
///
/// # Errors
///
/// If the assignment is not loaded.
pub fn pause_timer(
    snapshot: &Snapshot,
    assignment_id: AssignmentId,
    year: i16,
    cap_mins: Option<u32>,
    now: &ZonedDateTime,
) -> Result<(Edit, crate::model::Elapsed), EditError> {
    let assignment = sitting(snapshot, assignment_id)?;
    if !assignment.is_running() {
        let logged = crate::model::Elapsed { mins: assignment.accumulated_mins, capped: false };
        return Ok((Edit::nothing(), logged));
    }
    let mut paused = assignment.clone();
    let elapsed = paused.pause(time::truncate(now.timestamp()), cap_mins);
    Ok((
        change_sitting(year, assignment, paused, format!("Paused timer, {} so far", time::minutes_words(elapsed.mins))),
        elapsed,
    ))
}

/// Sets how long a sitting took, by hand.
///
/// The timer is optional, so this is the other way time gets recorded — and the way
/// a capped figure from an orphaned timer is put right. A running timer stops, since the
/// figure given is the whole of the sitting.
///
/// # Errors
///
/// If the assignment is not loaded.
pub fn log_minutes(
    snapshot: &Snapshot,
    assignment_id: AssignmentId,
    year: i16,
    mins: u32,
) -> Result<Edit, EditError> {
    let assignment = sitting(snapshot, assignment_id)?;
    let mut logged = assignment.clone();
    logged.set_logged_mins(mins);
    logged.running_since = None;
    if mins > 0
        && matches!(
            logged.status,
            crate::model::AssignmentStatus::Planned | crate::model::AssignmentStatus::InProgress
        )
    {
        logged.status = crate::model::AssignmentStatus::Worked;
    }
    Ok(change_sitting(year, assignment, logged, format!("Logged {}", time::minutes_words(mins))))
}

/// Sets how long a sitting is meant to take, or clears it.
///
/// What was planned, not what was done: the logged minutes and the status are left alone, so
/// changing the plan halfway through a sitting does not rewrite what already happened.
///
/// # Errors
///
/// If the assignment is not loaded.
pub fn plan_minutes(
    snapshot: &Snapshot,
    assignment_id: AssignmentId,
    year: i16,
    mins: Option<u32>,
) -> Result<Edit, EditError> {
    let assignment = sitting(snapshot, assignment_id)?;
    if assignment.planned_mins == mins {
        return Ok(Edit::nothing());
    }
    let mut planned = assignment.clone();
    planned.planned_mins = mins;
    let description = match mins {
        Some(mins) => format!("Planned {}", time::minutes_words(mins)),
        None => "Cleared the planned length".to_owned(),
    };
    Ok(change_sitting(year, assignment, planned, description))
}

/// Marks a sitting as moved on: it did not get its planned time and the rest went to another
/// block ([`AssignmentStatus::Deferred`](crate::model::AssignmentStatus::Deferred)). What was
/// logged stays, and a timer running stops, its time added as [`stop_timer`] adds it.
///
/// # Errors
///
/// If the assignment is not loaded.
pub fn defer_sitting(
    snapshot: &Snapshot,
    assignment_id: AssignmentId,
    year: i16,
    now: &ZonedDateTime,
) -> Result<Edit, EditError> {
    let assignment = sitting(snapshot, assignment_id)?;
    if assignment.status == crate::model::AssignmentStatus::Deferred {
        return Ok(Edit::nothing());
    }
    let mut deferred = assignment.clone();
    deferred.pause(time::truncate(now.timestamp()), timer_cap(snapshot, assignment.block_ref));
    deferred.status = crate::model::AssignmentStatus::Deferred;
    Ok(change_sitting(year, assignment, deferred, "Moved the rest on".to_owned()))
}

/// Skips a planned sitting, or plans a skipped one again: the person's decision that it will
/// not happen in this block, kept on the record rather than unassigned, so its history says
/// it was put here and left.
///
/// # Errors
///
/// [`EditError::NotFound`] if there is no such sitting; [`EditError::NotSkippable`] if it is
/// not planned, to skip, or [`EditError::NotSkipped`] if it is not skipped, to plan again.
pub fn skip_sitting(snapshot: &Snapshot, assignment_id: AssignmentId, year: i16, skip: bool) -> Result<Edit, EditError> {
    use crate::model::AssignmentStatus as S;
    let assignment = sitting(snapshot, assignment_id)?;
    let (from, to) = if skip { (S::Planned, S::Skipped) } else { (S::Skipped, S::Planned) };
    if assignment.status == to {
        return Ok(Edit::nothing());
    }
    if assignment.status != from {
        return Err(if skip { EditError::NotSkippable } else { EditError::NotSkipped });
    }
    let title = snapshot.tasks.get(&assignment.task_id).map_or("the sitting", |t| t.title.as_str());
    let mut after = assignment.clone();
    after.status = to;
    Ok(change_sitting(year, assignment, after, if skip { format!("Skipped {title}") } else { format!("Planned {title} again") }))
}

/// Puts a sitting at `order` among its block's sittings: moved up or down by the person.
///
/// # Errors
///
/// [`EditError::NotFound`] if there is no such sitting.
pub fn reorder_sitting(snapshot: &Snapshot, assignment_id: AssignmentId, year: i16, order: OrderKey, up: bool) -> Result<Edit, EditError> {
    let assignment = sitting(snapshot, assignment_id)?;
    if assignment.order == order {
        return Ok(Edit::nothing());
    }
    let title = snapshot.tasks.get(&assignment.task_id).map_or("the sitting", |t| t.title.as_str());
    let mut after = assignment.clone();
    after.order = order;
    Ok(change_sitting(year, assignment, after, format!("Moved {title} {}", if up { "up" } else { "down" })))
}

// ---------------------------------------------------------------------------------------
// Devices
// ---------------------------------------------------------------------------------------

/// Adds devices to the roster, or brings their records up to date — what pairing writes.
///
/// Membership in `devices` is the trust boundary: a device listed there is one every
/// other device will sync with. So this is only ever called once the words have been compared
/// and confirmed on both sides; nothing learned any other way belongs here.
#[must_use]
pub fn enroll_devices(snapshot: &Snapshot, devices: &[Device]) -> Edit {
    let mut changes = Vec::new();
    for device in devices {
        let before = snapshot.devices.get(&device.node_id);
        // Keep the original pairing time; it is history, not something a re-pair rewrites.
        let after = match before {
            // Nor does it lower the version the device has said it runs.
            Some(existing) => Device {
                paired_at: existing.paired_at,
                schema: existing.schema.max(device.schema),
                accounts: existing.accounts.clone(),
                ..device.clone()
            },
            None => device.clone(),
        };
        if before != Some(&after) {
            changes.push(Change::Device(Box::new(Transition {
                before: before.cloned(),
                after: Some(after),
            })));
        }
    }
    let names: Vec<&str> = devices.iter().map(|d| d.name.as_str()).collect();
    Edit { description: format!("Paired {}", names.join(" and ")), changes }
}

/// Renames a device.
///
/// # Errors
///
/// If it is not in the roster.
pub fn rename_device(
    snapshot: &Snapshot,
    id: crate::id::NodeId,
    name: &str,
) -> Result<Edit, EditError> {
    let before = snapshot.devices.get(&id).ok_or(EditError::NotFound { kind: "device" })?;
    if before.name == name {
        return Ok(Edit::nothing());
    }
    let after = Device { name: name.to_owned(), ..before.clone() };
    Ok(Edit {
        description: format!("Renamed {} to {name}", before.name),
        changes: vec![Change::Device(Box::new(Transition::updated(before.clone(), after)))],
    })
}

/// Records the stored-format version this device runs, in its own entry in the device list,
/// so the others can tell when it is behind. Only a device writes its own.
#[must_use]
pub fn note_own_version(snapshot: &Snapshot, this: crate::id::NodeId) -> Edit {
    match snapshot.devices.get(&this) {
        Some(before) if before.schema != crate::model::SCHEMA_VERSION => Edit {
            description: format!("{} runs version {}", before.name, crate::model::SCHEMA_VERSION),
            changes: vec![Change::Device(Box::new(Transition::updated(
                before.clone(),
                Device { schema: crate::model::SCHEMA_VERSION, ..before.clone() },
            )))],
        },
        _ => Edit::nothing(),
    }
}

/// Records what this device signs in with, in its own entry in the device list, so the others can say
/// which of them has what. Only a device writes its own.
#[must_use]
pub fn note_own_accounts(snapshot: &Snapshot, this: crate::id::NodeId, accounts: Vec<String>) -> Edit {
    match snapshot.devices.get(&this) {
        Some(before) if before.accounts != accounts => Edit {
            description: format!("{} changed what it signs in with", before.name),
            changes: vec![Change::Device(Box::new(Transition::updated(before.clone(), Device { accounts, ..before.clone() })))],
        },
        _ => Edit::nothing(),
    }
}

/// Takes a device out of the roster, so the others stop syncing with it.
///
/// **Not revocation**: the device keeps everything it already holds, and nothing in a
/// CRDT stops a malicious one writing itself back. Unpair a device that was replaced; one that
/// was stolen needs the account key rotated, which is a different and much larger thing.
///
/// # Errors
///
/// If it is not in the roster.
pub fn unpair_device(snapshot: &Snapshot, id: crate::id::NodeId) -> Result<Edit, EditError> {
    let before = snapshot.devices.get(&id).ok_or(EditError::NotFound { kind: "device" })?;
    Ok(Edit {
        description: format!("Unpaired {}", before.name),
        changes: vec![Change::Device(Box::new(Transition::removed(before.clone())))],
    })
}

// ---------------------------------------------------------------------------------------
// The Inbox
// ---------------------------------------------------------------------------------------

/// Folds any Inbox other than the canonical one into it.
///
/// [`ProjectId::INBOX`](crate::id::ProjectId::INBOX) is the same on every device, so two
/// devices cannot bring an Inbox each to a merge. A store older than that identifier may have
/// one of its own: its tasks move to the canonical Inbox, and it stops being an Inbox and goes to
/// the trash, which keeps the step undoable.
///
/// Nothing to do — the usual case — is [`Edit::nothing`]. So is a store whose canonical
/// Inbox is not loaded, since there would be nowhere to move anything to.
#[must_use]
pub fn adopt_inbox(snapshot: &Snapshot) -> Edit {
    let canonical = crate::id::ProjectId::INBOX;
    if snapshot.projects.get(&canonical).is_none_or(|p| p.deleted_at.is_some()) {
        return Edit::nothing();
    }
    let legacy: BTreeSet<ProjectId> = snapshot
        .projects
        .values()
        .filter(|p| p.is_inbox && p.id != canonical)
        .map(|p| p.id)
        .collect();
    if legacy.is_empty() {
        return Edit::nothing();
    }

    let stamp = time::now();
    let mut builder = Builder::new("Merged the Inbox");
    for task in snapshot.tasks.values().filter(|t| legacy.contains(&t.project_id)) {
        let mut moved = task.clone();
        moved.project_id = canonical;
        builder.task(Transition::updated(task.clone(), moved));
    }
    for id in &legacy {
        let before = &snapshot.projects[id];
        let mut retired = before.clone();
        retired.is_inbox = false;
        if retired.deleted_at.is_none() {
            retired.deleted_at = Some(stamp);
        }
        builder.changes.push(Change::Project(Box::new(Transition::updated(
            before.clone(),
            retired,
        ))));
    }
    builder.finish()
}

// ---------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------

/// Changes settings.
#[must_use]
pub fn update_settings(before: Settings, after: Settings) -> Edit {
    if before == after {
        return Edit::nothing();
    }
    Edit {
        description: "Changed settings".to_owned(),
        changes: vec![Change::Settings { before: Box::new(before), after: Box::new(after) }],
    }
}

// ---------------------------------------------------------------------------------------
// Reminders
// ---------------------------------------------------------------------------------------

/// Adds a reminder, said as `description` (the surface words what it is about).
#[must_use]
pub fn create_reminder(reminder: Reminder, description: String) -> Edit {
    Edit { description, changes: vec![Change::Reminder(Box::new(Transition::created(reminder)))] }
}

/// Moves a reminder to the trash, said as `description`.
///
/// # Errors
///
/// If the reminder is not loaded.
pub fn trash_reminder(snapshot: &Snapshot, id: crate::id::ReminderId, description: String) -> Result<Edit, EditError> {
    let reminder = snapshot.reminders.get(&id).ok_or(EditError::NotFound { kind: "reminder" })?;
    if reminder.deleted_at.is_some() {
        return Ok(Edit::nothing());
    }
    let mut trashed = reminder.clone();
    trashed.deleted_at = Some(time::now());
    Ok(Edit { description, changes: vec![Change::Reminder(Box::new(Transition::updated(reminder.clone(), trashed)))] })
}

/// Changes a reminder to `after`: when it goes off, which devices it goes off on. Said as
/// `description`.
///
/// Set for another time, what was done with the time it was set for goes with that time, in the
/// same change: what was dismissed or snoozed goes off at the new one, and a snooze never ends at
/// the old. Only where the new time has gone by already does a reminder dealt with stay so,
/// rather than come due at once.
///
/// # Errors
///
/// If the reminder is not loaded, or `after` counts from what its target has not got.
pub fn change_reminder(
    snapshot: &Snapshot,
    after: crate::model::Reminder,
    now: &ZonedDateTime,
    description: String,
) -> Result<Edit, EditError> {
    let before = snapshot.reminders.get(&after.id).ok_or(EditError::NotFound { kind: "reminder" })?;
    if *before == after {
        return Ok(Edit::nothing());
    }
    // One no device could read back: the reminder would be gone.
    if !after.trigger.anchor.applies_to(&after.target) {
        return Err(crate::model::ModelError::AnchorNotApplicable { anchor: after.trigger.anchor }.into());
    }
    let mut changes = Vec::new();
    if before.trigger != after.trigger {
        changes = settle_acks(snapshot, &after, now);
    }
    changes.insert(0, Change::Reminder(Box::new(Transition::updated(before.clone(), after))));
    Ok(Edit { description, changes })
}

/// What becomes of the acknowledgements of the reminder `after` was, now it is set for its new time.
fn settle_acks(snapshot: &Snapshot, after: &crate::model::Reminder, now: &ZonedDateTime) -> Vec<Change> {
    use crate::model::ReminderAction;
    let acks: Vec<&ReminderAck> = snapshot.acks.values().filter(|ack| ack.reminder_id == after.id).collect();
    if acks.is_empty() {
        return Vec::new();
    }
    let mut changed = snapshot.clone();
    changed.reminders.insert(after.id, after.clone());
    let days: Vec<_> = acks.iter().map(|ack| ack.occurrence_date).collect();
    let moments = crate::remind::set_moments(&changed, after.id, &days, now.time_zone());
    // Nothing looks for a reminder further back than a day.
    let since = now.timestamp().saturating_sub(jiff::SignedDuration::from_hours(24)).unwrap_or(jiff::Timestamp::MIN);
    acks.into_iter()
        .filter_map(|ack| {
            let (at, set_for) = moments.get(&ack.occurrence_date)?;
            let settled = if *at > now.timestamp() {
                None
            } else if *at < since || (ack.action == ReminderAction::Dismissed && ack.answers(*at, set_for.as_ref())) {
                return None;
            } else {
                Some(ReminderAck { action: ReminderAction::Dismissed, acked_at: time::truncate(now.timestamp()), set_for: set_for.clone(), ..ack.clone() })
            };
            Some(Change::Ack(Box::new(Transition { before: Some(ack.clone()), after: settled })))
        })
        .collect()
}

/// Records what was done with one firing of a reminder, replacing what was done before: a
/// dismissal after a snooze ends it. It syncs, so every device stops showing that firing.
#[must_use]
pub fn acknowledge(snapshot: &Snapshot, ack: ReminderAck, description: String) -> Edit {
    // What it is for, said now, while the default reminders are the ones it fired under.
    let target = ack.target.or_else(|| crate::remind::target_of(snapshot, ack.reminder_id));
    let before = snapshot.acks.get(&(ack.reminder_id, ack.occurrence_date)).cloned();
    // And what it was set for, or was last known to be.
    let set_for = ack.set_for.clone().or_else(|| crate::remind::set_for(snapshot, ack.reminder_id, ack.occurrence_date));
    let set_for = set_for.or_else(|| before.as_ref()?.set_for.clone());
    let ack = ReminderAck { target, set_for, ..ack };
    if before.as_ref() == Some(&ack) {
        return Edit::nothing();
    }
    Edit { description, changes: vec![Change::Ack(Box::new(Transition { before, after: Some(ack) }))] }
}
