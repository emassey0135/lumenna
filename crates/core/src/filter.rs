//! The filter query language: its shape, its meaning, and its readback.
//!
//! A filter is a **boolean expression over predicates** — `&`, `|`, `!`, parentheses. That
//! is Todoist's level, it is what people arriving from Todoist expect, and it covers
//! essentially every real query:
//!
//! ```text
//! #work & (p1 | overdue) & !@waiting
//! ```
//!
//! One implementation serves two places: saved filters, and
//! [`BlockSeries::task_filter`](crate::model::BlockSeries::task_filter), which scopes what
//! auto-suggestion will offer for a block — *"this is my `#work` block, don't offer me
//! personal errands"*. That second use is what promotes this from a nice-to-have to a
//! load-bearing component.
//!
//! Parsing lives in `parse`. What lives here is the AST, which is **the stable
//! interface** — evaluation strategy can change behind it with no user-visible effect —
//! along with evaluation and the human-readable rendering.
//!
//! # Why there is a readback at all
//!
//! [`Expr::describe`] turns the query above into *"tasks in Work, and either priority 1 or
//! overdue, and not labelled waiting"*. This is not a debugging convenience. **A mis-parsed
//! filter shows wrong results silently**, and wrong results are invisible — there is no
//! squiggle, no highlighting, nothing to notice. Without a readback there is no way to
//! discover that the query did not mean what you thought.
//!
//! # Names, not identifiers
//!
//! Predicates hold the text the user typed. Resolution needs a [`Snapshot`] and is a
//! separate step ([`Expr::unresolved`]) precisely because what could not be resolved has to
//! be *reported* — an unknown `#project` is an error, an unknown `@label` is a new label —
//! rather than silently matching nothing.

use std::collections::BTreeSet;

use jiff::ZonedDateTime;

use crate::energy::Energy;
use crate::id::{LabelId, ProjectId};
use crate::model::{Priority, Task};
use crate::snapshot::Snapshot;
use crate::state::{Facts, State};
use crate::suggest;
use crate::time::DateSpec;

/// A boolean expression over predicates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    /// Matches everything. What an empty query means.
    All,
    /// A single condition.
    Predicate(Predicate),
    /// Negation.
    Not(Box<Expr>),
    /// All of them.
    And(Vec<Expr>),
    /// Any of them.
    Or(Vec<Expr>),
}

/// One condition a task can satisfy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Predicate {
    /// `#work`, or `##work` for the project and everything under it.
    Project {
        /// The name as typed.
        name: String,
        /// Whether to include the full transitive closure of sub-projects.
        ///
        /// Unlimited depth, never depth-limited — there is no `###`. Evaluating it walks
        /// the project tree, so it depends on cycle repair having run; an unguarded
        /// closure walk over a cyclic tree never terminates.
        include_descendants: bool,
    },
    /// `@laptop`.
    Label(String),
    /// `/Errands`: under a section of that name, in whichever project.
    Section(String),
    /// `p1` through `p4`.
    Priority(Priority),
    /// A bare word from [`State`], shared with the accessibility layer.
    State(State),
    /// A condition on the due date.
    Due(DueFilter),
    /// `starts: monday`: a condition on the day it may be begun, read as the due date's is.
    Starts(DueFilter),
    /// `deadline: friday`: a condition on the day it must be done by.
    Deadline(DueFilter),
    /// `assigned: today` — placed into a block on that day.
    Assigned(DateSpec),
    /// `energy: high`, what the person rated the task to take, or `no energy` for one they rated
    /// nothing: an unrated task counts as medium to the planner, and `energy: medium` is only
    /// what was rated so.
    Energy(Option<Energy>),
    /// `client=acme`: a field of the person's own that says that, ignoring case, `*` standing for
    /// anything: `client=*` is a task that has one.
    Field {
        /// The field's name as typed.
        name: String,
        /// What it says.
        text: String,
    },
    /// `search: invoice` — free text over titles, notes and fields.
    Search(String),
}

/// A condition on a task's due date.
///
/// `overdue` and `no date` are deliberately absent: they are [`State`] variants, because
/// anything a filter can select on must be something a screen reader can announce, and
/// "overdue" is exactly the kind of thing it must say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DueFilter {
    /// Due on the anchor's own day.
    Today,
    /// Due at any point between today and `days` from now, inclusive. `7 days`.
    Within {
        /// How far ahead to look.
        days: i64,
    },
    /// Due on exactly this day.
    On(DateSpec),
    /// Due strictly before this day.
    Before(DateSpec),
    /// Due strictly after this day.
    After(DateSpec),
}

/// What evaluation needs besides the expression.
///
/// Built once per query with [`Context::new`], which indexes the snapshot so that matching
/// every task in it does not rescan every completion and assignment per task (see
/// [`Facts`]).
#[derive(Debug, Clone)]
pub struct Context<'a> {
    /// The data to match against.
    pub snapshot: &'a Snapshot,
    /// The user's current zoned datetime. Never UTC — every relative date is anchored to
    /// where the user actually is, and a filter is evaluated fresh every time precisely so
    /// that `today` keeps meaning today.
    pub now: &'a ZonedDateTime,
    /// What a name two records share names here: the place's own, in a place.
    pub named: Named,
    facts: Facts<'a>,
}

/// Which record a name two of them share names, in a query or a quick-add line read in a place:
/// the project or label the place is. Without one, a query's name is every record's that has it,
/// and a line's the first made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Named {
    /// The project shown.
    pub project: Option<ProjectId>,
    /// The label shown.
    pub label: Option<LabelId>,
}

impl Named {
    /// The project shown, where it is live and `name` is its name.
    fn own_project<'a>(&self, snapshot: &'a Snapshot, name: &str) -> Option<&'a crate::model::Project> {
        snapshot.projects.get(&self.project?).filter(|p| p.deleted_at.is_none() && suggest::same_name(&p.name, name))
    }

    /// The label shown, where it is live and `name` is its name.
    fn own_label<'a>(&self, snapshot: &'a Snapshot, name: &str) -> Option<&'a crate::model::Label> {
        snapshot.labels.get(&self.label?).filter(|l| l.deleted_at.is_none() && suggest::same_name(&l.name, name))
    }

    /// The live project `name` names here.
    #[must_use]
    pub fn project<'a>(&self, snapshot: &'a Snapshot, name: &str) -> Option<&'a crate::model::Project> {
        self.own_project(snapshot, name).or_else(|| snapshot.project_by_name(name))
    }

    /// The live label `name` names here.
    #[must_use]
    pub fn label<'a>(&self, snapshot: &'a Snapshot, name: &str) -> Option<&'a crate::model::Label> {
        self.own_label(snapshot, name).or_else(|| snapshot.label_by_name(name))
    }
}

impl<'a> Context<'a> {
    /// A context for evaluating against `snapshot` as of `now`.
    #[must_use]
    pub fn new(snapshot: &'a Snapshot, now: &'a ZonedDateTime) -> Self {
        Self { snapshot, now, named: Named::default(), facts: Facts::new(snapshot) }
    }

    /// The same, read in a place: a name two records share is the place's own (`named`).
    #[must_use]
    pub fn within(self, named: Named) -> Self {
        Self { named, ..self }
    }

    /// The snapshot's per-task index.
    #[must_use]
    pub const fn facts(&self) -> &Facts<'a> {
        &self.facts
    }
}

/// The order a task list is in: the `task-order` setting, or a query's `sort:` clause.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Sort {
    /// Most urgent first among siblings, the order added breaking ties. The default.
    #[default]
    Urgency,
    /// The order tasks were added: `sort: added`.
    Added,
}

/// A name in a query that does not match anything in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unresolved {
    /// What kind of name it was.
    pub kind: NameKind,
    /// The name as typed.
    pub name: String,
    /// The closest thing that does exist, if there is one worth offering.
    pub suggestion: Option<String>,
}

/// What sort of name failed to resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    /// A `#project`.
    Project,
    /// An `@label`.
    Label,
    /// A `/section`.
    Section,
    /// A `field=`.
    Field,
}

impl NameKind {
    /// The word to use when announcing it — *"project Work"*, *"label laptop"*.
    #[must_use]
    pub const fn noun(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Label => "label",
            Self::Section => "section",
            Self::Field => "field",
        }
    }
}

impl Expr {
    /// Whether a task satisfies the expression.
    ///
    /// This says nothing about whether the task should be *shown*; see [`Expr::select`] for
    /// the defaults that apply to a list.
    #[must_use]
    pub fn matches(&self, task: &Task, cx: &Context<'_>) -> bool {
        match self {
            Self::All => true,
            Self::Predicate(p) => p.matches(task, cx),
            Self::Not(inner) => !inner.matches(task, cx),
            Self::And(parts) => parts.iter().all(|p| p.matches(task, cx)),
            Self::Or(parts) => parts.iter().any(|p| p.matches(task, cx)),
        }
    }

    /// The tasks a list should show for this expression.
    ///
    /// **Completed and trashed tasks are excluded unless the query mentions them.** A filter
    /// that returned every task ever finished would be useless, and one that quietly
    /// included the trash would be alarming. Asking for them explicitly — `completed`,
    /// `deleted` — opts back in, which is what makes a review view or a Trash view
    /// expressible in the same language rather than needing a special case. `deleted` brings
    /// every task in the trash, finished ones too.
    ///
    /// Results come back in sibling order: position, then identifier to break
    /// ties, so two devices show the same list.
    #[must_use]
    pub fn select<'a>(&self, cx: &Context<'a>) -> Vec<&'a Task> {
        self.select_shown(cx, false)
    }

    /// [`Expr::select`], with what has not started (Someday, or a start still to come) kept out
    /// unless the query mentions it (`someday`, `later`, `starts:`) or `unstarted` keeps it in:
    /// a project's own listing, which shows everything not done in it.
    #[must_use]
    pub fn select_shown<'a>(&self, cx: &Context<'a>, unstarted: bool) -> Vec<&'a Task> {
        let wants_completed = self.mentions(State::Completed);
        let wants_deleted = self.mentions(State::Deleted);
        let wants_someday = unstarted || self.mentions(State::Someday);
        let wants_later = unstarted || self.mentions(State::Later) || self.mentions_start();
        let today = cx.now.date();
        let mut found: Vec<&Task> = cx
            .snapshot
            .tasks
            .values()
            .filter(|task| wants_deleted || !task.is_deleted())
            // One in the trash is there whatever else it is, or the trash would not show all that
            // Erase Everything Deleted erases.
            .filter(|task| {
                task.is_deleted()
                    || (wants_completed || !cx.facts.is_completed(task))
                        && (wants_someday || !crate::when::is_someday(task))
                        && (wants_later || !crate::when::starts_later(task, today))
            })
            .filter(|task| self.matches(task, cx))
            .collect();
        found.sort_by(|a, b| a.order.cmp_with(&a.id, &b.order, &b.id));
        found
    }

    /// Whether the expression refers to a state anywhere inside it, at any nesting depth.
    #[must_use]
    pub fn mentions(&self, state: State) -> bool {
        match self {
            Self::All => false,
            Self::Predicate(Predicate::State(s)) => *s == state,
            Self::Predicate(_) => false,
            Self::Not(inner) => inner.mentions(state),
            Self::And(parts) | Self::Or(parts) => parts.iter().any(|p| p.mentions(state)),
        }
    }

    /// Whether the expression asks about a start date anywhere inside it.
    #[must_use]
    pub fn mentions_start(&self) -> bool {
        match self {
            Self::Predicate(Predicate::Starts(_)) => true,
            Self::All | Self::Predicate(_) => false,
            Self::Not(inner) => inner.mentions_start(),
            Self::And(parts) | Self::Or(parts) => parts.iter().any(Self::mentions_start),
        }
    }

    /// Every name in the query that does not exist in the store.
    ///
    /// The order is the order the names appear, so a message can walk them left to right.
    #[must_use]
    pub fn unresolved(&self, snapshot: &Snapshot) -> Vec<Unresolved> {
        let mut found = Vec::new();
        self.collect_unresolved(snapshot, &mut found);
        found
    }

    fn collect_unresolved(&self, snapshot: &Snapshot, out: &mut Vec<Unresolved>) {
        match self {
            Self::All => {}
            Self::Predicate(Predicate::Project { name, .. }) => {
                let live = snapshot.projects.values().filter(|p| p.deleted_at.is_none());
                out.extend(unresolved(NameKind::Project, name, live.map(|p| p.name.as_str())));
            }
            Self::Predicate(Predicate::Label(name)) => {
                let live = snapshot.labels.values().filter(|l| l.deleted_at.is_none());
                out.extend(unresolved(NameKind::Label, name, live.map(|l| l.name.as_str())));
            }
            Self::Predicate(Predicate::Section(name)) => {
                let live = snapshot.sections.values().filter(|s| s.deleted_at.is_none());
                out.extend(unresolved(NameKind::Section, name, live.map(|s| s.name.as_str())));
            }
            Self::Predicate(Predicate::Field { name, .. }) => {
                let live = snapshot.field_names();
                out.extend(unresolved(NameKind::Field, name, live.iter().map(|(name, _)| name.as_str())));
            }
            Self::Predicate(_) => {}
            Self::Not(inner) => inner.collect_unresolved(snapshot, out),
            Self::And(parts) | Self::Or(parts) => {
                for part in parts {
                    part.collect_unresolved(snapshot, out);
                }
            }
        }
    }

    /// The query in English, for the readback.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::All => "all tasks".to_owned(),
            other => format!("tasks {}", other.describe_body()),
        }
    }

    fn describe_body(&self) -> String {
        match self {
            Self::All => "of any kind".to_owned(),
            Self::Predicate(p) => p.describe(),
            // A negation of several conditions says it covers all of them: "not priority 1,
            // and overdue" is `!p1 & overdue`, and `!(p1 & overdue)` must not read the same.
            Self::Not(inner) => match inner.as_ref() {
                Self::And(parts) if parts.len() == 2 => format!("not both {}", join(parts, " and ")),
                Self::And(parts) if parts.len() > 2 => format!("not all of {}", join(parts, ", ")),
                Self::Or(parts) if parts.len() == 2 => format!("neither {}", join(parts, " nor ")),
                Self::Or(parts) if parts.len() > 2 => format!("none of {}", join(parts, ", ")),
                inner => format!("not {}", inner.describe_body()),
            },
            Self::And(parts) => join(parts, ", and "),
            Self::Or(parts) => match parts.len() {
                0 => "of any kind".to_owned(),
                1 => parts[0].describe_body(),
                _ => format!("either {}", join(parts, " or ")),
            },
        }
    }
}

fn join(parts: &[Expr], separator: &str) -> String {
    parts.iter().map(Expr::describe_body).collect::<Vec<_>>().join(separator)
}

/// `name`, if none of the `live` names is it, with the one nearest.
fn unresolved<'a>(kind: NameKind, name: &str, live: impl Iterator<Item = &'a str>) -> Option<Unresolved> {
    let live: Vec<&str> = live.collect();
    if live.iter().any(|other| suggest::same_name(other, name)) {
        return None;
    }
    let suggestion = suggest::nearest(name, live).map(ToOwned::to_owned);
    Some(Unresolved { kind, name: name.to_owned(), suggestion })
}

impl Predicate {
    /// Whether a task satisfies this one condition.
    #[must_use]
    pub fn matches(&self, task: &Task, cx: &Context<'_>) -> bool {
        let snapshot = cx.snapshot;
        match self {
            Self::Project { name, include_descendants } => {
                // Every project of the name, but in one of them, itself alone: two devices can each
                // make one before they sync, and a query names both. An unknown project matches nothing. Reporting it is
                // `Expr::unresolved`'s job; silently matching everything would be worse than
                // showing an empty list.
                let own = cx.named.own_project(snapshot, name).map(|p| p.id);
                let named = |p: &crate::model::Project| {
                    p.deleted_at.is_none() && crate::suggest::same_name(&p.name, name) && own.is_none_or(|own| own == p.id)
                };
                if *include_descendants {
                    snapshot.projects.values().any(|p| named(p) && snapshot.is_within(task.project_id, p.id))
                } else {
                    snapshot.projects.get(&task.project_id).is_some_and(named)
                }
            }
            // Any label of the name, as a project's is.
            Self::Label(name) => {
                let own = cx.named.own_label(snapshot, name).map(|l| l.id);
                task.labels.iter().filter(|id| own.is_none_or(|own| own == **id)).any(|id| {
                    snapshot
                        .labels
                        .get(id)
                        .is_some_and(|l| l.deleted_at.is_none() && crate::suggest::same_name(&l.name, name))
                })
            }
            Self::Section(name) => snapshot
                .section_of(task)
                .is_some_and(|section| crate::suggest::same_name(&section.name, name)),
            Self::Priority(p) => task.priority == *p,
            Self::State(s) => cx.facts.has_state(task, *s, cx.now),
            Self::Due(filter) => filter.matches(task.due.as_ref().map(|d| d.date), cx),
            Self::Starts(filter) => filter.matches(task.start.and_then(crate::model::Start::date), cx),
            Self::Deadline(filter) => filter.matches(task.deadline, cx),
            Self::Assigned(spec) => spec
                .resolve_in(cx.now, snapshot.settings.week_start)
                .is_some_and(|date| cx.facts.is_assigned_on(task.id, date)),
            Self::Energy(energy) => task.energy == *energy,
            Self::Field { name, text } => {
                task.custom.get(name).is_some_and(|field| fits(&text.to_lowercase(), &field.text.to_lowercase()))
            }
            Self::Search(needle) => {
                let needle = needle.to_lowercase();
                task.title.to_lowercase().contains(&needle)
                    || task.notes.to_lowercase().contains(&needle)
                    || task.custom.iter().any(|field| field.text.to_lowercase().contains(&needle))
            }
        }
    }

    /// This condition in English.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Project { name, include_descendants: false } => format!("in {name}"),
            Self::Project { name, include_descendants: true } => {
                format!("in {name} or anything under it")
            }
            Self::Label(name) => format!("labelled {name}"),
            Self::Section(name) => format!("in section {name}"),
            Self::Priority(p) => format!("priority {}", p.as_u8()),
            Self::State(s) => s.speech().to_owned(),
            Self::Due(filter) => filter.describe("due"),
            Self::Starts(filter) => filter.describe("starting"),
            Self::Deadline(filter) => filter.describe("with a deadline"),
            Self::Assigned(spec) => format!("assigned {spec}"),
            Self::Energy(Some(energy)) => format!("taking {energy} energy"),
            Self::Energy(None) => "with no energy rated".to_owned(),
            Self::Field { name, text } if text == "*" => format!("with {name} set"),
            Self::Field { name, text } => format!("with {name} {text}"),
            Self::Search(text) => format!("matching {text:?}"),
        }
    }
}

/// Whether `text` is `pattern`, a `*` in it standing for anything, nothing too.
fn fits(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else { return false };
    let Some(last) = parts.next_back() else { return rest.is_empty() };
    for part in parts {
        let Some(at) = rest.find(part) else { return false };
        rest = &rest[at + part.len()..];
    }
    rest.ends_with(last)
}

impl DueFilter {
    /// Whether `date`, a task's due date, start or deadline, meets the condition.
    fn matches(&self, date: Option<jiff::civil::Date>, cx: &Context<'_>) -> bool {
        let Some(due) = date else {
            // A task with no such date satisfies no date condition. Selecting for its absence
            // is `no date`, which is a State.
            return false;
        };
        let today = cx.now.date();
        match self {
            Self::Today => due == today,
            Self::Within { days } => match crate::time::offset(today, *days, crate::time::RelativeUnit::Day) {
                Some(limit) if *days >= 0 => due >= today && due <= limit,
                Some(limit) => due <= today && due >= limit,
                None => false,
            },
            Self::On(spec) => spec.resolve_in(cx.now, cx.snapshot.settings.week_start) == Some(due),
            Self::Before(spec) => spec.resolve_in(cx.now, cx.snapshot.settings.week_start).is_some_and(|date| due < date),
            Self::After(spec) => spec.resolve_in(cx.now, cx.snapshot.settings.week_start).is_some_and(|date| due > date),
        }
    }

    /// The condition in English, after what it is said of: "due", "starting".
    fn describe(&self, what: &str) -> String {
        match self {
            Self::Today => format!("{what} today"),
            Self::Within { days } => {
                let plural = if *days == 1 { "" } else { "s" };
                format!("{what} within {days} day{plural}")
            }
            Self::On(spec) => format!("{what} {spec}"),
            Self::Before(spec) => format!("{what} before {spec}"),
            Self::After(spec) => format!("{what} after {spec}"),
        }
    }
}

impl Snapshot {
    /// A project by name, case-insensitively, skipping deleted ones.
    #[must_use]
    pub fn project_by_name(&self, name: &str) -> Option<&crate::model::Project> {
        self.projects
            .values()
            .find(|p| p.deleted_at.is_none() && crate::suggest::same_name(&p.name, name))
    }

    /// A label by name, case-insensitively, skipping deleted ones.
    #[must_use]
    pub fn label_by_name(&self, name: &str) -> Option<&crate::model::Label> {
        self.labels
            .values()
            .find(|l| l.deleted_at.is_none() && crate::suggest::same_name(&l.name, name))
    }

    /// The other live projects called what `project` is, the Inbox never among them: two devices
    /// each made one, or two parents each have one. Whether they are one is the person's to say.
    #[must_use]
    pub fn namesakes_of(&self, project: &crate::model::Project) -> Vec<&crate::model::Project> {
        if project.is_inbox {
            return Vec::new();
        }
        self.projects
            .values()
            .filter(|p| p.id != project.id && !p.is_inbox && p.deleted_at.is_none() && crate::suggest::same_name(&p.name, &project.name))
            .collect()
    }

    /// Whether `project` is `ancestor` or sits anywhere beneath it.
    ///
    /// Walks with a visited set. Cycle repair should have run first, but a closure walk
    /// that hangs on a cyclic tree would take the whole UI with it, and this is cheap
    /// insurance against being called on an unrepaired snapshot.
    #[must_use]
    pub fn is_within(
        &self,
        project: crate::id::ProjectId,
        ancestor: crate::id::ProjectId,
    ) -> bool {
        let mut seen = BTreeSet::new();
        let mut current = Some(project);
        while let Some(id) = current {
            if id == ancestor {
                return true;
            }
            if !seen.insert(id) {
                return false;
            }
            current = self.projects.get(&id).and_then(|p| p.parent_id);
        }
        false
    }

    /// Whether a task is placed into any block occurring on `date`. See
    /// [`Facts::is_assigned_on`].
    #[must_use]
    pub fn is_assigned_on(&self, task: crate::id::TaskId, date: jiff::civil::Date) -> bool {
        self.facts().is_assigned_on(task, date)
    }
}
