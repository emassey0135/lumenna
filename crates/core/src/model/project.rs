//! Projects, their sections, labels, saved filters, and templates.

use jiff::{Timestamp, civil};

use crate::id::{FilterId, LabelId, ProjectId, SectionId, TemplateId};
use crate::order::OrderKey;

/// An area of work. Tasks belong to exactly one.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Project {
    /// Identity.
    pub id: ProjectId,
    /// Display name.
    pub name: String,
    /// Parent project. May dangle or form a cycle after merge; see [`crate::repair`].
    pub parent_id: Option<ProjectId>,
    /// Presentation only. Never the sole carrier of meaning, since a screen reader does not
    /// say it.
    pub color: Option<String>,
    /// One emoji drawn beside its name, chosen to be seen and never said or brailled
    /// ([`crate::emoji`]).
    pub emoji: Option<String>,
    /// The person's own fields ([`crate::custom`]).
    pub custom: crate::custom::CustomFields,
    /// Position among siblings.
    pub order: OrderKey,
    /// Archived projects keep their tasks but leave the active views.
    pub archived: bool,
    /// Exactly one project has this. Inbox is a real record rather than a null
    /// `project_id`, which keeps ordering, view settings, and queries uniform.
    pub is_inbox: bool,
    /// How much this whole area matters right now — a **multiplier on urgency**.
    ///
    /// **This is not a second priority and must never be called one.** Task priority
    /// answers "how much does this one item matter"; weight answers "how much does this
    /// whole area matter", the state where everything in `#thesis` outranks everything in
    /// `#chores` for a fortnight. Users who meet two fields both named *priority*
    /// immediately ask what a P1 task in a low-priority project means, and there is no good
    /// answer.
    ///
    /// Multiplicative rather than additive, so a heavy project lifts its contents
    /// proportionally instead of swamping due dates. Keep the UI range near
    /// [`Project::WEIGHT_RANGE`]: anything wider lets one project dominate every ranking,
    /// and the user then distrusts the whole feature.
    ///
    /// It **inherits down the tree** unless a sub-project sets its own — see
    /// [`crate::snapshot::Snapshot::effective_weight`]. Making `#thesis` heavy should not
    /// require touching each of its chapters.
    ///
    /// `None` inherits. `Some(1.0)` is a real setting, not a synonym for `None`: it is how a
    /// chapter opts back to neutral under a heavy thesis.
    pub weight: Option<f32>,
    /// How many days apart it is reviewed ([`crate::review`]): `None` the usual week
    /// ([`crate::review::DEFAULT_REVIEW_DAYS`]), `Some(0)` never.
    pub review_every_days: Option<u32>,
    /// When it was last marked reviewed. Never, and its first review counts from when it was
    /// made.
    pub reviewed_at: Option<Timestamp>,
    /// Trash, for undo.
    pub deleted_at: Option<Timestamp>,
}

impl Project {
    /// Neutral weight: contributes nothing to urgency either way.
    pub const NEUTRAL_WEIGHT: f32 = 1.0;

    /// The range the UI should offer, inclusive.
    pub const WEIGHT_RANGE: (f32, f32) = (0.5, 2.0);

    /// A new project that inherits its weight.
    #[must_use]
    pub fn new(name: impl Into<String>, order: OrderKey) -> Self {
        Self {
            id: ProjectId::new(),
            name: name.into(),
            parent_id: None,
            color: None,
            emoji: None,
            custom: crate::custom::CustomFields::default(),
            order,
            archived: false,
            is_inbox: false,
            weight: None,
            review_every_days: None,
            reviewed_at: None,
            deleted_at: None,
        }
    }

    /// The Inbox, which every store has exactly one of, under [`ProjectId::INBOX`].
    #[must_use]
    pub fn inbox() -> Self {
        Self {
            id: ProjectId::INBOX,
            is_inbox: true,
            ..Self::new("Inbox", OrderKey::middle())
        }
    }

    /// Whether the project sets a weight of its own, or inherits one.
    ///
    /// A weight that is not finite, or is not positive, is treated as unset: it can only
    /// have come from a bad import or a future version, and a zero or negative multiplier
    /// would silently erase or invert the urgency of everything beneath it.
    #[must_use]
    pub fn declared_weight(&self) -> Option<f32> {
        self.weight.filter(|w| w.is_finite() && *w > 0.0)
    }
}

/// Cross-cutting context: `@laptop`, `@errand`.
///
/// # Why labels are records rather than strings
///
/// Taskwarrior and `todo.txt` treat tags as plain strings on the task — `+home` exists
/// because something wears it and vanishes when nothing does. This model is the other kind,
/// and [`Task::labels`](super::Task::labels) is a set of identifiers, for three reasons:
///
/// 1. **Rename works.** Renaming `@work` to `@office` updates one record. With strings it
///    is a rewrite of every task carrying it, which in a CRDT is a large multi-object change
///    where a concurrent edit can leave the rename half-applied.
/// 2. **A label list can exist at all.** A set derived from whatever tasks happen to mention
///    it cannot carry colour or ordering, and cannot be curated.
/// 3. **Typo detection needs a closed set.** *"unknown label 'lapto' — did you mean
///    'laptop'?"* needs one. With free strings there is no such thing as an unknown label, and
///    every typo silently becomes a new one that quietly splits a filter's results.
///
/// **Creation is still implicit.** Typing `@errand` for a label that does not exist creates
/// it — no dialog, no management screen. Being a record is an implementation fact the user
/// should never have to think about during capture. The two pull against each other and the
/// resolution is *confirm-on-new, never prompt-on-known*.
///
/// **Deletion touches no tasks.** It soft-deletes this record; identifiers left pointing at
/// it project as absent, which tolerating dangling references already requires.
/// Undo is free and a large multi-task write is avoided. The consequence is worth stating:
/// a later label with the same *name* is a different record, and old tasks do not acquire it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Label {
    /// Identity.
    pub id: LabelId,
    /// Display name, without the leading `@`.
    pub name: String,
    /// Presentation only.
    pub color: Option<String>,
    /// Position in the label list.
    pub order: OrderKey,
    /// Trash, for undo.
    pub deleted_at: Option<Timestamp>,
}

impl Label {
    /// A new label.
    #[must_use]
    pub fn new(name: impl Into<String>, order: OrderKey) -> Self {
        Self {
            id: LabelId::new(),
            name: name.into(),
            color: None,
            order,
            deleted_at: None,
        }
    }
}

/// A named query.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SavedFilter {
    /// Identity.
    pub id: FilterId,
    /// Display name.
    pub name: String,
    /// Stored as **text, never as a resolved date range**. A filter saved as
    /// "due before next Friday" must still mean that next month. The same language appears
    /// inline in [`BlockSeries::task_filter`](super::BlockSeries::task_filter).
    pub query: String,
    /// Position in the filter list.
    pub order: OrderKey,
    /// Presentation only.
    pub color: Option<String>,
    /// Trash, for undo.
    pub deleted_at: Option<Timestamp>,
}

/// A task, a project or a block kept to be made again ([`crate::template`]).
///
/// What it holds is **one text, whole**: a template is saved over and never edited in place, so
/// the last device to save one wins all of it, rather than merge putting together something nobody
/// saved. The text is kept as it was written, whatever wrote it: what a newer build put in one,
/// this build carries on, renames and deletes without reading.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Template {
    /// Identity.
    pub id: TemplateId,
    /// What the person calls it, which need not be what it makes.
    pub name: String,
    /// What it holds, as the store writes and reads it.
    pub contents: String,
    /// What `contents` says of itself, read from it and never written: `None` where this build
    /// cannot read it.
    pub about: Option<TemplateAbout>,
    /// Trash, for undo.
    pub deleted_at: Option<Timestamp>,
}

/// What a template makes, and whether it is asked for which day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TemplateAbout {
    /// What it makes.
    pub kind: TemplateKind,
    /// The first day in it, as it was saved; `None` where nothing in it has one.
    pub first_day: Option<civil::Date>,
}

/// What a template makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum TemplateKind {
    /// A task with its subtasks.
    Task,
    /// A project with all in it.
    Project,
    /// A block, once or repeating.
    Block,
}

/// A named heading a project's tasks sit under: Todoist's sections, Things' headings.
///
/// Lighter than a subproject: no weight, colour or tree of its own, and its tasks are the
/// project's still, in every filter that names the project. A record of its own rather than a
/// name on each task, for the reasons a label is one: renaming it is one write, an empty one
/// can stand ready for tasks, and its order is its own.
///
/// **A task's section is believed only while it is this project's and not deleted**
/// ([`Snapshot::section_of`](crate::snapshot::Snapshot::section_of)): merge can leave a task
/// naming a section deleted elsewhere, or one of the project it has since left, and the task
/// then sits in the project with no section, as it does with none.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Section {
    /// Identity.
    pub id: SectionId,
    /// The project it heads tasks in.
    pub project_id: ProjectId,
    /// Display name.
    pub name: String,
    /// Position among the project's sections.
    pub order: OrderKey,
    /// Trash, for undo.
    pub deleted_at: Option<Timestamp>,
}

impl Section {
    /// A new section of `project`.
    #[must_use]
    pub fn new(project_id: ProjectId, name: impl Into<String>, order: OrderKey) -> Self {
        Self { id: SectionId::new(), project_id, name: name.into(), order, deleted_at: None }
    }
}
