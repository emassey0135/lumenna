//! What a task, a project or a block is made of, taken out of a store to be made again:
//! duplicating it, or keeping it as a template ([`crate::template`]).
//!
//! A copy is what was set up, never what became of it: nothing in it is done, no time was logged
//! on it, no sitting is planned for it, nothing was asked about it, and it comes from nowhere but
//! here, whatever the original came from ([`crate::external`]).

use std::collections::{BTreeMap, BTreeSet};

use jiff::{ToSpan as _, ZonedDateTime, civil};

use crate::edit::{Change, Edit, EditError, Transition, descendants, occurrence_of};
use crate::id::{LabelId, ProjectId, ReminderId, SectionId, SeriesId, TaskId};
use crate::model::{BlockRef, BlockSeries, ExceptionAction, Project, Reminder, ReminderAnchor, ReminderTarget, Section, Task};
use crate::order::OrderKey;
use crate::recur::Rule;
use crate::snapshot::Snapshot;
use crate::words::listed;

/// The records one thing is made of, the thing itself among them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Contents {
    /// The projects: the one copied first, then those inside it.
    pub projects: Vec<Project>,
    /// Their sections.
    pub sections: Vec<Section>,
    /// The tasks: the one copied first where it is a task.
    pub tasks: Vec<Task>,
    /// The block copied.
    pub blocks: Vec<BlockSeries>,
    /// The reminders of their own.
    pub reminders: Vec<Reminder>,
    /// What the labels the tasks wear are called, for a template made after one has gone.
    pub labels: BTreeMap<LabelId, String>,
}

impl Contents {
    /// A task with every subtask under it that is not in the trash.
    ///
    /// # Errors
    ///
    /// If the task is not loaded or is in the trash.
    pub fn of_task(snapshot: &Snapshot, id: TaskId) -> Result<Self, EditError> {
        let root = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
        if root.is_deleted() {
            return Err(EditError::Trashed);
        }
        let mut under: Vec<Task> = descendants(snapshot, id).into_iter().filter(|t| !t.is_deleted()).cloned().collect();
        under.sort_by_key(|t| t.id);
        under.insert(0, root.clone());
        Ok(Self { tasks: under, ..Self::default() }.gathered(snapshot))
    }

    /// A project with its sections, its tasks and the projects inside it, theirs too.
    ///
    /// # Errors
    ///
    /// If the project is not loaded or was deleted, or is the Inbox, of which there is one.
    pub fn of_project(snapshot: &Snapshot, id: ProjectId) -> Result<Self, EditError> {
        let root = snapshot
            .projects
            .get(&id)
            .filter(|p| p.deleted_at.is_none())
            .ok_or(EditError::NotFound { kind: "project" })?;
        if root.is_inbox {
            return Err(EditError::OneInbox);
        }
        let inside = snapshot.projects.values().filter(|p| p.id != id && p.deleted_at.is_none() && snapshot.is_within(p.id, id));
        let projects: Vec<Project> = std::iter::once(root).chain(inside).cloned().collect();
        let held: BTreeSet<ProjectId> = projects.iter().map(|p| p.id).collect();
        let sections = snapshot.sections.values().filter(|s| s.deleted_at.is_none() && held.contains(&s.project_id)).cloned().collect();
        let tasks = snapshot.tasks.values().filter(|t| !t.is_deleted() && held.contains(&t.project_id)).cloned().collect();
        Ok(Self { projects, sections, tasks, ..Self::default() }.gathered(snapshot))
    }

    /// A block with every day it falls on.
    ///
    /// # Errors
    ///
    /// If the block is not loaded or is in the trash.
    pub fn of_block(snapshot: &Snapshot, id: SeriesId) -> Result<Self, EditError> {
        let series = snapshot
            .series
            .get(&id)
            .filter(|s| s.deleted_at.is_none())
            .ok_or(EditError::NotFound { kind: "block" })?;
        Ok(Self { blocks: vec![series.clone()], ..Self::default() }.gathered(snapshot))
    }

    /// One day of a block, with what was changed on that day, as a block of its own that happens
    /// once.
    ///
    /// # Errors
    ///
    /// If the block is not loaded or is in the trash, or does not happen that day.
    pub fn of_day(snapshot: &Snapshot, block: BlockRef) -> Result<Self, EditError> {
        let mut contents = Self::of_block(snapshot, block.series_id())?;
        let day = occurrence_of(snapshot, block)?;
        for series in &mut contents.blocks {
            series.title.clone_from(&day.title);
            series.kind = day.kind;
            // The day's own: what a source holds in place is its to hold, and not the copy's.
            if let Some(ExceptionAction::Modified(change)) = snapshot.exceptions.get(&(series.id, day.date)).map(|e| &e.action) {
                series.flags = change.flags.unwrap_or(series.flags);
            }
            if day.days.is_none() {
                series.start_time = day.start_time;
                series.duration_mins = day.duration_mins;
                series.min_duration_mins = series.min_duration_mins.filter(|least| *least <= day.duration_mins);
                series.travel_mins = day.travel_mins;
            }
            series.location.clone_from(&day.location);
            series.link.clone_from(&day.link);
            (series.start_date, series.end_date, series.rrule) = (day.date, Some(day.date), None);
        }
        Ok(contents)
    }

    /// With the reminders of its own, and without what became of any of it.
    fn gathered(mut self, snapshot: &Snapshot) -> Self {
        let targets: BTreeSet<ReminderTarget> = (self.tasks.iter().map(|t| ReminderTarget::Task(t.id)))
            .chain(self.blocks.iter().map(|b| ReminderTarget::Block(b.id)))
            .collect();
        self.reminders =
            snapshot.reminders.values().filter(|r| r.deleted_at.is_none() && targets.contains(&r.target)).cloned().collect();
        for task in &mut self.tasks {
            (task.external, task.kept_at, task.kept_put_off) = (None, None, None);
        }
        for project in &mut self.projects {
            project.reviewed_at = None;
        }
        for block in &mut self.blocks {
            block.external = None;
        }
        self.labels = (self.tasks.iter().flat_map(|t| &t.labels))
            .filter_map(|id| Some((*id, snapshot.labels.get(id)?.name.clone())))
            .collect();
        self
    }

    /// The same made anew: every record with an identifier of its own, and what named another of
    /// them naming its copy. What named something outside them still does, but a parent and a
    /// section, which a record cannot be put under from another project.
    #[must_use]
    pub fn renewed(mut self) -> Self {
        // In the order the originals were made, so what ties on its place keeps its order.
        let projects: BTreeMap<ProjectId, ProjectId> = fresh(self.projects.iter().map(|p| p.id), ProjectId::new);
        let sections: BTreeMap<SectionId, SectionId> = fresh(self.sections.iter().map(|s| s.id), SectionId::new);
        let tasks: BTreeMap<TaskId, TaskId> = fresh(self.tasks.iter().map(|t| t.id), TaskId::new);
        let blocks: BTreeMap<SeriesId, SeriesId> = fresh(self.blocks.iter().map(|b| b.id), SeriesId::new);
        let made = crate::time::now();

        for (at, project) in self.projects.iter_mut().enumerate() {
            project.id = projects[&project.id];
            if at > 0 {
                project.parent_id = project.parent_id.and_then(|id| projects.get(&id).copied());
            }
        }
        for section in &mut self.sections {
            section.id = sections[&section.id];
            section.project_id = projects.get(&section.project_id).copied().unwrap_or(section.project_id);
        }
        let of_project = !self.projects.is_empty();
        for (at, task) in self.tasks.iter_mut().enumerate() {
            task.id = tasks[&task.id];
            task.created_at = made;
            if of_project || at > 0 {
                task.parent_id = task.parent_id.and_then(|id| tasks.get(&id).copied());
            }
            if let Some(project) = projects.get(&task.project_id) {
                task.project_id = *project;
                task.section_id = task.section_id.and_then(|id| sections.get(&id).copied());
            }
            task.depends = task.depends.iter().map(|id| tasks.get(id).copied().unwrap_or(*id)).collect();
            task.gaps = task.gaps.iter().map(|(id, days)| (tasks.get(id).copied().unwrap_or(*id), *days)).collect();
        }
        for block in &mut self.blocks {
            block.id = blocks[&block.id];
        }
        for reminder in &mut self.reminders {
            reminder.id = ReminderId::new();
            reminder.target = match reminder.target {
                ReminderTarget::Task(id) => ReminderTarget::Task(tasks.get(&id).copied().unwrap_or(id)),
                ReminderTarget::Block(id) => ReminderTarget::Block(blocks.get(&id).copied().unwrap_or(id)),
                ReminderTarget::Day => ReminderTarget::Day,
            };
        }
        self
    }

    /// Its own name: the project's, the block's or the task's.
    #[must_use]
    pub fn title(&self) -> &str {
        let project = self.projects.first().map(|project| &project.name);
        project.or_else(|| self.blocks.first().map(|block| &block.title)).or_else(|| self.tasks.first().map(|task| &task.title)).map_or("", String::as_str)
    }

    /// What it is called: "Pack for a trip", "project Trip", "block Deep work".
    #[must_use]
    pub fn called(&self) -> String {
        let what = if !self.projects.is_empty() { "project " } else if !self.blocks.is_empty() { "block " } else { "" };
        format!("{what}{}", self.title())
    }

    /// The same with how much came with it: "Pack for a trip with 6 subtasks", "project Trip with
    /// 2 projects and 12 tasks".
    #[must_use]
    pub fn described(&self) -> String {
        let of_project = !self.projects.is_empty();
        let tasks = if of_project { self.tasks.len() } else { self.tasks.len().saturating_sub(1) };
        let counts = [(self.projects.len().saturating_sub(1), "project"), (tasks, if of_project { "task" } else { "subtask" })];
        let with: Vec<String> = (counts.iter().filter(|(count, _)| *count > 0))
            .map(|(count, noun)| format!("{count} {noun}{}", if *count == 1 { "" } else { "s" }))
            .collect();
        if with.is_empty() { self.called() } else { format!("{} with {}", self.called(), listed(&with)) }
    }

    /// The records made, in the order each finds what it names already there.
    #[must_use]
    pub fn created(self, description: String) -> Edit {
        let changes = (self.projects.into_iter().map(|p| Change::Project(Box::new(Transition::created(p)))))
            .chain(self.sections.into_iter().map(|s| Change::Section(Box::new(Transition::created(s)))))
            .chain(self.tasks.into_iter().map(|t| Change::Task(Box::new(Transition::created(t)))))
            .chain(self.blocks.into_iter().map(|b| Change::Series(Box::new(Transition::created(b)))))
            .chain(self.reminders.into_iter().map(|r| Change::Reminder(Box::new(Transition::created(r)))))
            .collect();
        Edit { description, changes }
    }

    /// Without the reminders whose own moment has gone, which would never go off or go off at once.
    pub(crate) fn without_past_reminders(mut self, now: &ZonedDateTime) -> Self {
        self.reminders.retain(|r| match &r.trigger.anchor {
            ReminderAnchor::Absolute(at) => at > now,
            _ => true,
        });
        self
    }

    fn duplicated(self) -> Edit {
        let described = self.described();
        self.renewed().created(format!("Duplicated {described}"))
    }
}

fn fresh<I: Ord + Copy>(ids: impl Iterator<Item = I>, new: impl Fn() -> I) -> BTreeMap<I, I> {
    let ids: BTreeSet<I> = ids.collect();
    ids.into_iter().map(|id| (id, new())).collect()
}

/// A place right after `order`, before whatever of `siblings` comes next.
fn after<'a>(order: &OrderKey, siblings: impl Iterator<Item = &'a OrderKey>) -> OrderKey {
    let next = siblings.filter(|other| *other > order).min();
    OrderKey::between(Some(order), next).unwrap_or_else(|_| OrderKey::after(order))
}

/// Copies a task with everything under it, right after it.
///
/// Dependencies between the tasks copied are the copies'; one on another task is kept.
///
/// # Errors
///
/// If the task is not loaded or is in the trash.
pub fn duplicate_task(snapshot: &Snapshot, id: TaskId, now: &ZonedDateTime) -> Result<Edit, EditError> {
    let mut contents = Contents::of_task(snapshot, id)?.without_past_reminders(now);
    let of = &snapshot.tasks[&id];
    let beside = |t: &&Task| !t.is_deleted() && (t.parent_id, t.project_id, t.section_id) == (of.parent_id, of.project_id, of.section_id);
    contents.tasks[0].order = after(&of.order, snapshot.tasks.values().filter(beside).map(|t| &t.order));
    Ok(contents.duplicated())
}

/// Copies a project with everything in it, right after it.
///
/// # Errors
///
/// If the project is not loaded or was deleted, or is the Inbox.
pub fn duplicate_project(snapshot: &Snapshot, id: ProjectId, now: &ZonedDateTime) -> Result<Edit, EditError> {
    let mut contents = Contents::of_project(snapshot, id)?.without_past_reminders(now);
    let of = &snapshot.projects[&id];
    let beside = snapshot.projects.values().filter(|p| p.deleted_at.is_none() && !p.is_inbox && p.parent_id == of.parent_id);
    contents.projects[0].order = after(&of.order, beside.map(|p| &p.order));
    // A project put away is copied to be used.
    contents.projects[0].archived = false;
    Ok(contents.duplicated())
}

/// Copies a block with every day it still has to come, starting as the original ends: at the same
/// time the two would overlap on every one of them.
///
/// The days it had already are not copied, since nothing happened in the copy on them.
///
/// # Errors
///
/// If the block is not loaded or is in the trash.
pub fn duplicate_block(snapshot: &Snapshot, id: SeriesId, now: &ZonedDateTime) -> Result<Edit, EditError> {
    let mut contents = Contents::of_block(snapshot, id)?.without_past_reminders(now);
    contents.blocks.iter_mut().for_each(|block| {
        starting_as_it_ends(block);
        from_today(block, now.date());
    });
    Ok(contents.duplicated())
}

/// Copies one day of a block as a block of its own that happens once, that day, starting as the
/// original ends.
///
/// # Errors
///
/// If the block is not loaded or is in the trash, or does not happen that day.
pub fn duplicate_day(snapshot: &Snapshot, block: BlockRef, now: &ZonedDateTime) -> Result<Edit, EditError> {
    let mut contents = Contents::of_day(snapshot, block)?.without_past_reminders(now);
    contents.blocks.iter_mut().for_each(starting_as_it_ends);
    Ok(contents.duplicated())
}

/// Moves a block's start to its own end, but where that is another day, or it has no time of day.
fn starting_as_it_ends(block: &mut BlockSeries) {
    if block.days.is_none()
        && let Ok(end) = block.start_time.checked_add(i64::from(block.duration_mins).minutes())
    {
        block.start_time = end;
    }
}

/// Begins a repeating block at the first of its days still to come. One that counts its days, or
/// has none left, is copied as it is: begun later, it would have more of them.
fn from_today(block: &mut BlockSeries, today: civil::Date) {
    let Some(rule) = block.rrule.as_deref().and_then(|text| Rule::parse(text).ok()) else { return };
    if block.start_date >= today || rule.count().is_some() {
        return;
    }
    if let Ok(yesterday) = today.yesterday()
        && let Ok(Some(next)) = rule.next_after(block.start_date, yesterday)
        && block.end_date.is_none_or(|end| next <= end)
    {
        block.start_date = next;
    }
}
