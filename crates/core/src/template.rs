//! Templates: what one task, project or block is made of, kept to be made again on other days.
//!
//! A template is a copy kept ([`Contents`]) rather than one made: its days stand as they were
//! saved, and making something from it moves every one of them by the same number, so the first
//! falls on the day chosen and the rest keep their distance from it.

use std::collections::BTreeSet;

use jiff::{Span, ToSpan as _, ZonedDateTime, civil};

use crate::copy::Contents;
use crate::edit::{Change, Edit, EditError, Transition};
use crate::id::{LabelId, ProjectId, TaskId, TemplateId};
use crate::model::{BlockSeries, Due, Project, ReminderAnchor, Start, Task, Template, TemplateAbout, TemplateKind};
use crate::order::OrderKey;
use crate::recur::Rule;
use crate::snapshot::Snapshot;
use crate::suggest::same_name;
use crate::time;

impl Contents {
    /// What it is of, and the first day in it: what a template says of itself without being read
    /// whole.
    #[must_use]
    pub fn about(&self) -> Option<TemplateAbout> {
        let kind = match (self.projects.is_empty(), self.blocks.is_empty(), self.tasks.is_empty()) {
            (false, ..) => TemplateKind::Project,
            (true, false, _) => TemplateKind::Block,
            (true, true, false) => TemplateKind::Task,
            (true, true, true) => return None,
        };
        Some(TemplateAbout { kind, first_day: self.first_day() })
    }

    /// The first day anything in it has. A reminder's own moment counts only where nothing else
    /// has a day: one a week ahead is for the day it is ahead of.
    fn first_day(&self) -> Option<civil::Date> {
        let of_tasks = self.tasks.iter().flat_map(|t| [t.due.as_ref().map(|due| due.date), t.start.and_then(Start::date), t.deadline]);
        let of_blocks = self.blocks.iter().map(|b| Some(b.start_date));
        let of_reminders = self.reminders.iter().filter_map(|r| match &r.trigger.anchor {
            ReminderAnchor::Absolute(at) => Some(at.date()),
            _ => None,
        });
        of_tasks.chain(of_blocks).flatten().min().or_else(|| of_reminders.min())
    }

    /// The same as a template keeps it: what it waited for outside itself, and what it was under,
    /// are the original's alone.
    #[must_use]
    pub fn for_template(mut self) -> Self {
        let held: BTreeSet<TaskId> = self.tasks.iter().map(|t| t.id).collect();
        let of_project = !self.projects.is_empty();
        for task in &mut self.tasks {
            task.depends.retain(|id| held.contains(id));
            task.gaps.retain(|id, _| held.contains(id));
            task.parent_id = task.parent_id.filter(|id| held.contains(id));
        }
        if let Some(root) = self.tasks.first_mut().filter(|_| !of_project) {
            root.parent_id = None;
        }
        if let Some(root) = self.projects.first_mut() {
            root.archived = false;
        }
        self
    }

    /// Every day in it moved by `days`. What repeats begins at the first of its days from there on,
    /// and stops that much later too.
    fn moved(mut self, days: i64) -> Result<Self, EditError> {
        let by = days.days();
        for task in &mut self.tasks {
            if let Some(due) = &mut task.due {
                move_due(due, days)?;
            }
            if let Some(Start::On(date)) = task.start {
                task.start = Some(Start::On(plus(date, by)?));
            }
            task.deadline = task.deadline.map(|date| plus(date, by)).transpose()?;
        }
        for block in &mut self.blocks {
            move_block(block, days)?;
        }
        for reminder in &mut self.reminders {
            if let ReminderAnchor::Absolute(at) = &mut reminder.trigger.anchor {
                *at = at.checked_add(by).map_err(|_| EditError::DayTooFar)?;
            }
        }
        Ok(self)
    }

    /// With the labels its tasks wear as `snapshot` has them: the same one, else the one now called
    /// what it was, else none.
    fn labelled(mut self, snapshot: &Snapshot) -> Self {
        let named = |id: &LabelId| {
            let live = snapshot.labels.get(id).filter(|l| l.deleted_at.is_none());
            live.or_else(|| self.labels.get(id).and_then(|name| snapshot.label_by_name(name))).map(|l| l.id)
        };
        for task in &mut self.tasks {
            task.labels = task.labels.iter().filter_map(named).collect();
        }
        self
    }

    /// Put where it goes: a task in `into`, else the project it was saved from, else the Inbox; a
    /// project under `into`, else what it was under. Last there, as anything new is.
    fn placed(mut self, snapshot: &Snapshot, into: Option<ProjectId>) -> Self {
        let live = |id: ProjectId| snapshot.projects.get(&id).filter(|p| p.deleted_at.is_none() && !p.archived);
        if let Some(root) = self.projects.first_mut() {
            root.parent_id = into.or(root.parent_id).and_then(live).filter(|p| !p.is_inbox).map(|p| p.id);
            let beside = |p: &&Project| p.deleted_at.is_none() && !p.is_inbox && p.parent_id == root.parent_id;
            root.order = last(snapshot.projects.values().filter(beside).map(|p| &p.order));
        } else if let Some(root) = self.tasks.first() {
            let from = root.project_id;
            let project = into.unwrap_or(from);
            let project = live(project).map_or_else(|| snapshot.inbox().map_or(ProjectId::INBOX, |p| p.id), |p| p.id);
            let section = root.section_id.filter(|id| {
                snapshot.sections.get(id).is_some_and(|s| s.deleted_at.is_none() && s.project_id == project)
            });
            for task in &mut self.tasks {
                (task.project_id, task.section_id) = (project, section);
            }
            let beside = |t: &&Task| !t.is_deleted() && (t.parent_id, t.project_id, t.section_id) == (None, project, section);
            self.tasks[0].order = last(snapshot.tasks.values().filter(beside).map(|t| &t.order));
        }
        self
    }
}

fn last<'a>(orders: impl Iterator<Item = &'a OrderKey>) -> OrderKey {
    orders.max().map_or_else(OrderKey::middle, OrderKey::after)
}

fn plus(date: civil::Date, by: Span) -> Result<civil::Date, EditError> {
    date.checked_add(by).map_err(|_| EditError::DayTooFar)
}

/// How far from `from` something repeating by `rrule` begins, moved by `days`: to the first of its
/// days from there on, since moving a class held on Tuesdays to a Thursday makes the next Tuesday
/// its first. A rule that cannot be read, or has no such day, is moved alone.
fn first_of(rrule: &str, from: civil::Date, days: i64) -> Result<i64, EditError> {
    let to = plus(from, days.days())?;
    // Where it ends goes as far as it does, so it is no part of where it begins.
    let endless = rrule.split(';').filter(|part| !part.trim_start().to_ascii_uppercase().starts_with("UNTIL=")).collect::<Vec<_>>().join(";");
    let first = Rule::parse(&endless).ok().and_then(|rule| rule.first_from(to).ok().flatten());
    Ok(first.and_then(|first| from.until(first).ok()).map_or(days, |span| i64::from(span.get_days())))
}

fn move_due(due: &mut Due, days: i64) -> Result<(), EditError> {
    let mut by = days;
    if let Some(recurrence) = &mut due.recurrence {
        by = first_of(&recurrence.rrule, due.date, days)?;
        recurrence.rrule = until_moved(&recurrence.rrule, by)?;
    }
    due.date = plus(due.date, by.days())?;
    Ok(())
}

fn move_block(block: &mut BlockSeries, days: i64) -> Result<(), EditError> {
    let mut by = days;
    if let Some(rrule) = &mut block.rrule {
        by = first_of(rrule, block.start_date, days)?;
        *rrule = until_moved(rrule, by)?;
    }
    block.start_date = plus(block.start_date, by.days())?;
    block.end_date = block.end_date.map(|date| plus(date, by.days())).transpose()?;
    Ok(())
}

/// A rule's `UNTIL` moved by `days`, the rest as it is: its day is the first eight characters, a time after it or not.
fn until_moved(rrule: &str, days: i64) -> Result<String, EditError> {
    let until = |part: &str| {
        let (_, value) = part.split_once('=').filter(|(name, _)| name.trim().eq_ignore_ascii_case("UNTIL"))?;
        let (day, time) = value.trim().split_at_checked(8)?;
        Some((civil::Date::strptime("%Y%m%d", day).ok()?, time.to_owned()))
    };
    let moved = rrule.split(';').map(|part| match until(part) {
        Some((date, time)) => Ok(format!("UNTIL={}{time}", plus(date, days.days())?.strftime("%Y%m%d"))),
        None => Ok(part.to_owned()),
    });
    Ok(moved.collect::<Result<Vec<_>, EditError>>()?.join(";"))
}

/// The live template called `name`, the first made where merge left two.
#[must_use]
pub fn named<'a>(snapshot: &'a Snapshot, name: &str) -> Option<&'a Template> {
    snapshot.templates.values().find(|t| t.deleted_at.is_none() && same_name(&t.name, name))
}

/// Saves `template`, in place of any there is of its name: each keeps the identifier it had, and
/// where two devices each made one, one is left.
#[must_use]
pub fn save(snapshot: &Snapshot, template: Template, what: &str) -> Edit {
    let mut of_the_name = snapshot.templates.values().filter(|t| t.deleted_at.is_none() && same_name(&t.name, &template.name));
    let Some(before) = of_the_name.next() else {
        let description = format!("Saved {what} as the template {}", template.name);
        return Edit { description, changes: vec![Change::Template(Box::new(Transition::created(template)))] };
    };
    let description = format!("Replaced the template {} with {what}", template.name);
    let after = Template { id: before.id, ..template.clone() };
    let mut changes = vec![Change::Template(Box::new(Transition { before: Some(before.clone()), after: Some(after) }))];
    changes.extend(of_the_name.map(|other| Change::Template(Box::new(deleted(other)))));
    Edit { description, changes }
}

/// Renames a template.
///
/// # Errors
///
/// If it is not loaded or was deleted.
pub fn rename(snapshot: &Snapshot, id: TemplateId, name: &str) -> Result<Edit, EditError> {
    let before = live(snapshot, id)?;
    if before.name == name {
        return Ok(Edit::nothing());
    }
    let after = Template { name: name.to_owned(), ..before.clone() };
    Ok(Edit {
        description: format!("Renamed the template {} to {name}", before.name),
        changes: vec![Change::Template(Box::new(Transition { before: Some(before.clone()), after: Some(after) }))],
    })
}

/// Deletes a template. What was made from it stays.
///
/// # Errors
///
/// If it is not loaded or was deleted.
pub fn trash(snapshot: &Snapshot, id: TemplateId) -> Result<Edit, EditError> {
    let template = live(snapshot, id)?;
    Ok(Edit { description: format!("Deleted the template {}", template.name), changes: vec![Change::Template(Box::new(deleted(template)))] })
}

/// A template deleted keeps nothing of what it held: no trash shows it, so nothing could be done
/// about what stayed in it. Undo writes it back.
fn deleted(template: &Template) -> Transition<Template> {
    let after = Template { contents: String::new(), about: None, deleted_at: Some(time::now()), ..template.clone() };
    Transition { before: Some(template.clone()), after: Some(after) }
}

fn live(snapshot: &Snapshot, id: TemplateId) -> Result<&Template, EditError> {
    snapshot.templates.get(&id).filter(|t| t.deleted_at.is_none()).ok_or(EditError::NotFound { kind: "template" })
}

/// Makes what `contents` holds, read from the template called `name`: its first day on `day`, and
/// every other as far from it as it was. `into` is the project it goes in, where one is meant.
///
/// # Errors
///
/// If a day in it would fall outside the calendar.
pub fn make(
    snapshot: &Snapshot,
    name: &str,
    contents: Contents,
    day: Option<civil::Date>,
    into: Option<ProjectId>,
    now: &ZonedDateTime,
) -> Result<Edit, EditError> {
    let by = match (contents.first_day(), day) {
        (Some(first), Some(day)) => i64::from(first.until(day).map_err(|_| EditError::DayTooFar)?.get_days()),
        _ => 0,
    };
    let made = contents.moved(by)?.labelled(snapshot).placed(snapshot, into).without_past_reminders(now);
    let starting = made.first_day().map(|day| format!(", starting {}", time::day_words_long(day, now.date()))).unwrap_or_default();
    let described = made.described();
    Ok(made.renewed().created(format!("Added {described} from the template {name}{starting}")))
}
