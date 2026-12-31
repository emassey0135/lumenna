//! Tasks: capture, listing, editing, completion, and the trash.

use std::collections::BTreeSet;

use jiff::ZonedDateTime;
use lumenna_core::edit::{self, Edit, EditError, MoveTo};
use lumenna_core::filter::Named;
use lumenna_core::id::LabelId;
use lumenna_core::model::{Due, Label, Priority, Recurrence, Task};
use lumenna_core::order::OrderKey;
use lumenna_parse::quickadd::{Known, Severity, parse_quick_add};
use lumenna_store::Store;

use crate::error::{LumennaError, Result};
use crate::resolve::{self, order_after};
use crate::types::{
    Announced, Change, MoveTarget, Rows, TaskDetail, TaskEdit, TaskShown,
};
use crate::{Lumenna, named, repaired};

/// Applies a person's edit, so it can be undone, and says what it did.
pub(crate) fn record(store: &mut Store, change: &Edit) -> Result<Change> {
    store.apply_recorded(change)?;
    Ok(Change::of(change))
}

/// The task `id` names, in the trash.
fn trashed<'a>(snapshot: &'a lumenna_core::Snapshot, id: &str) -> Result<&'a Task> {
    let task = &snapshot.tasks[&resolve::task_id(snapshot, id)?];
    if task.is_deleted() {
        Ok(task)
    } else {
        Err(LumennaError::new(format!("{} is not in the trash; move it there first", task.title)))
    }
}

/// Refuses a real erasure while a paired device runs a version from before generations, which
/// would go on syncing the history erased with any device that still had it, saying which.
fn too_old_to_follow(snapshot: &lumenna_core::snapshot::Snapshot) -> Result<()> {
    use lumenna_core::model::GENERATIONS;
    if snapshot.all_devices_at_least(GENERATIONS) {
        return Ok(());
    }
    let mut old: Vec<String> =
        snapshot.devices.values().filter(|d| d.schema < GENERATIONS).map(|d| d.name.clone()).collect();
    old.sort_unstable();
    Err(LumennaError::new(format!(
        "Nothing can be erased permanently until every paired device is updated: {} {} an older version of Lumenna",
        crate::words::listed(&old),
        if old.len() == 1 { "runs" } else { "run" }
    )))
}

/// The same, unless there was nothing to do — in which case nothing is written, and the
/// undo history does not fill with entries that appear to do nothing when reversed.
pub(crate) fn record_or(store: &mut Store, change: &Edit, otherwise: &str) -> Result<Change> {
    if change.is_empty() {
        return Ok(Change::unchanged(otherwise));
    }
    record(store, change)
}

impl Lumenna {
    /// Adds a task written the way it would be said: a title, and optionally a date phrase,
    /// `p1` to `p4`, `#project`, `@label` and an estimate like `45m`.
    ///
    /// The announcement is the readback — what was saved, with the resolved date — and
    /// [`Change::task`] is the task itself. Notices say what was understood but not used.
    ///
    /// # Errors
    ///
    /// If the text is empty, or names a project that does not exist. An unknown label is
    /// not an error: it becomes a new label.
    pub fn add_task(&self, text: &str) -> Result<Change> {
        self.add_task_named(text, Named::default())
    }

    /// [`add_task`](Self::add_task), typed in a place: a project's or label's name two records
    /// share is the place's own.
    ///
    /// # Errors
    ///
    /// As `add_task`.
    pub fn add_task_named(&self, text: &str, named: Named) -> Result<Change> {
        self.add_task_into(text, named, None)
    }

    /// Adds a task from a quick-add line, under `into` unless the line names a project or a
    /// section of its own.
    pub(crate) fn add_task_into(&self, text: &str, named: Named, into: Option<lumenna_core::id::SectionId>) -> Result<Change> {
        if text.trim().is_empty() {
            return Err(LumennaError::new("nothing to add"));
        }
        // A line that starts with `block` makes a block, read as the block form reads one.
        if let Some(block) = lumenna_parse::block::parse_block_line(text) {
            let block = block.map_err(LumennaError::new)?;
            let (at, minutes, days) = match block.runs {
                lumenna_parse::block::Runs::From(start, minutes) => (crate::words::time_text(start), minutes, None),
                lumenna_parse::block::Runs::Days(days) => (String::new(), 0, Some(days)),
            };
            return self.add_block(crate::types::NewBlock {
                title: block.title,
                at,
                minutes,
                days,
                date: block.date,
                kind: "work".to_owned(),
                repeat: block.repeat,
                ..crate::types::NewBlock::default()
            });
        }
        let now = ZonedDateTime::now();
        self.told(|store| {
            let snapshot = repaired(store);
            let mut preview =
                parse_quick_add(text, &Known::from_snapshot(&snapshot)).resolve_named(&snapshot, &now, named);

            // An unknown project is an error; an unknown label is a new label. A mistyped
            // project would file the task somewhere unexpected, while a label is cheap to make.
            if preview.has_errors() {
                let messages: Vec<&str> =
                    preview.diagnostics.iter().map(|d| d.message.as_str()).collect();
                return Err(LumennaError::new(messages.join("; ")));
            }

            let inbox = snapshot
                .inbox()
                .ok_or_else(|| LumennaError::new("this store has no Inbox"))?;
            // A section's own New Task lands under it, unless the line said somewhere else.
            let into = into
                .and_then(|id| snapshot.section(id))
                .filter(|_| preview.project.is_none() && preview.section.is_none());
            let project_id = into.map(|s| s.project_id).or(preview.project).unwrap_or(inbox.id);
            let section_id = into.map(|s| s.id).or(preview.section);
            // Said where it went, as a line naming them would have been.
            if let Some(section) = into {
                preview.project_name = snapshot.projects.get(&section.project_id).map(|p| p.name.clone()).filter(|_| section.project_id != inbox.id);
                preview.section_name = Some(section.name.clone());
            }

            let mut changes = Vec::new();
            let mut labels: BTreeSet<LabelId> = preview.labels.iter().copied().collect();
            let mut order = order_after(snapshot.labels.values().map(|l| l.order.clone()));
            for name in &preview.new_labels {
                let label = Label::new(name, order.clone());
                order = OrderKey::after(&order);
                labels.insert(label.id);
                changes.extend(edit::create_label(label).changes);
            }

            let mut task = Task::new(
                project_id,
                &preview.title,
                order_after(
                    snapshot
                        .tasks
                        .values()
                        .filter(|t| t.project_id == project_id && t.parent_id.is_none())
                        .map(|t| t.order.clone()),
                ),
            );
            task.section_id = section_id;
            task.due = preview.due.clone();
            task.priority = preview.priority;
            task.estimate_mins = preview.estimate_mins;
            task.sitting_mins = preview.sitting_mins;
            task.start = preview.start;
            task.deadline = preview.deadline;
            task.labels = labels;
            task.custom = preview.fields.clone();
            task.notes = preview.notes.clone();
            let task_id = task.id;
            changes.extend(edit::create_task(task).changes);

            let change = Edit { description: format!("Added {}", preview.title), changes };
            store.apply_recorded(&change)?;

            // The announcement stands in for the inline highlighting a sighted user gets as
            // they type — and always names the resolved date, since "Friday" is the
            // ambiguous part and confirming the phrase back would confirm nothing.
            let mut result = Change::announced(preview.announcement(), &change);
            // Read after applying: labels created alongside it are only nameable once they
            // exist.
            let after = repaired(store);
            result.task = after.tasks.get(&task_id).map(|t| TaskDetail::of(t, &after, &now));
            for diagnostic in &preview.diagnostics {
                if diagnostic.severity == Severity::Notice {
                    result = result.note(diagnostic.message.clone());
                }
            }
            Ok(result)
        })
    }

    /// Tasks matching a filter query, or every open task for an empty one.
    ///
    /// [`Rows::query`] says how the query was understood, and names anything in it that
    /// matched nothing.
    ///
    /// # Errors
    ///
    /// If the query cannot be read; the message says where and what was expected.
    pub fn list_tasks(&self, query: &str) -> Result<Rows> {
        let now = ZonedDateTime::now();
        self.told(|store| crate::lists::tasks(&repaired(store), query, &now))
    }

    /// Holds a task's due time to one place's time zone, by its name (`America/New_York`), or
    /// lets it float with `None`.
    ///
    /// # Errors
    ///
    /// If no task matches `id`, it has no due time, or this device does not know the zone.
    pub fn set_task_zone(&self, id: &str, zone: Option<String>) -> Result<Change> {
        let zone = zone_named(zone)?;
        self.told(|store| {
            let snapshot = repaired(store);
            let id = resolve::task_id(&snapshot, id)?;
            let before = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?.clone();
            let mut after = before.clone();
            let due = after.due.as_mut().filter(|due| due.time.is_some()).ok_or_else(|| {
                LumennaError::new("only a task due at a time is held to a time zone")
            })?;
            due.timezone = zone;
            let change = edit::update_task(before, after);
            record_or(store, &change, "it is already in that zone")
        })
    }

    /// What was done over the last two weeks, newest first: each task once, at the last time
    /// it was completed or worked on.
    ///
    /// # Errors
    ///
    /// Never, as things stand; a `Result` as every listing is.
    pub fn history(&self) -> Result<Rows> {
        let now = ZonedDateTime::now();
        self.told(|store| crate::lists::history(&repaired(store), &now))
    }

    /// The days ahead at once, today first: each day's blocks, then the tasks due, starting or
    /// with their deadline that day.
    ///
    /// # Errors
    ///
    /// If a block's repetition cannot be read.
    pub fn upcoming(&self) -> Result<Rows> {
        let now = ZonedDateTime::now();
        self.told(|store| crate::lists::upcoming(&repaired(store), &now))
    }

    /// A week, a month, a quarter or a year (`period`, what the `period` setting says without one),
    /// the one holding `date` as a person types it, today's without one: a row to a day, a week or a
    /// month, each with how many blocks and tasks it holds.
    ///
    /// # Errors
    ///
    /// If `period` is none of them or `date` cannot be read.
    pub fn period(&self, period: Option<String>, date: Option<String>) -> Result<Rows> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            let snapshot = repaired(store);
            let period = match period {
                Some(word) => lumenna_core::period::Period::read(&word)
                    .ok_or_else(|| LumennaError::new(format!("'{word}' is not a week, month, quarter or year")))?,
                None => snapshot.settings.period,
            };
            let day = resolve::date(date.as_deref(), &now, snapshot.settings.week_start)?;
            crate::period::period(&snapshot, period, day, &now)
        })
    }

    /// Looking ahead: how full today and the weeks after it are, what would be late, and when each project and each
    /// task with subtasks would be done with the blocks as they are, and what holds it back. Only told.
    ///
    /// # Errors
    ///
    /// Never, as things stand; a `Result` as every listing is.
    pub fn look_ahead(&self) -> Result<Rows> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            // Half a year reaches into the next.
            store.load_all_years()?;
            let snapshot = repaired(store);
            lumenna_records::ahead::ahead(&snapshot, &now, &lumenna_records::ahead::forecast(&snapshot, &now))
        })
    }

    /// The time report: what every sitting logged over the last four weeks, by week, project and
    /// label, with the estimates of the tasks worked beside it, as a listing.
    ///
    /// # Errors
    ///
    /// Never, as things stand; a `Result` as every listing is.
    pub fn report(&self) -> Result<Rows> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            // Sittings live in their year's document: every year the weeks reach is read.
            store.load_all_years()?;
            lumenna_records::report::report(&repaired(store), &now)
        })
    }

    /// Tasks whose title or notes contain `text`.
    ///
    /// # Errors
    ///
    /// If there is nothing to search for.
    pub fn search_tasks(&self, text: &str) -> Result<Rows> {
        let now = ZonedDateTime::now();
        self.told(|store| crate::lists::search(&repaired(store), text, &now))
    }

    /// Everything a platform's search keeps an index of (`lumenna_records::search`): open tasks,
    /// projects, labels, saved filters and blocks, each opened by its `launch`.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn search_documents(&self) -> Result<Vec<lumenna_records::search::SearchDocument>> {
        let now = ZonedDateTime::now();
        self.with(|store| {
            store.load_all_years()?;
            lumenna_records::search::documents(&repaired(store), &now)
        })
    }

    /// What a platform's search finds for `text`, most fitting first, for one that asks as the
    /// person types (GNOME Shell, KRunner).
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn search_results(&self, text: &str) -> Result<Vec<lumenna_records::search::SearchDocument>> {
        let now = ZonedDateTime::now();
        self.with(|store| {
            store.load_all_years()?;
            lumenna_records::search::results(&repaired(store), text, &now)
        })
    }

    /// The search documents of the tasks `ids` names, done and trashed ones too, each with what
    /// a platform's entity for it holds: for the tasks a listing answered with, in one call.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn task_documents(&self, ids: &[String]) -> Result<Vec<lumenna_records::search::SearchDocument>> {
        let now = ZonedDateTime::now();
        self.with(|store| Ok(lumenna_records::search::task_documents(&repaired(store), ids, &now)))
    }

    /// Everything about one task.
    ///
    /// # Errors
    ///
    /// If no task matches `id`.
    pub fn show_task(&self, id: &str) -> Result<TaskShown> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            let snapshot = repaired(store);
            let mut shown = crate::plan::task_shown(&snapshot, id, &now)?;
            if let Some(task) = shown.task.id.parse().ok().and_then(|id| snapshot.tasks.get(&id)).filter(|task| lumenna_records::ahead::is_told_of(&snapshot, task)) {
                shown.task.ahead = lumenna_records::ahead::of_task(&snapshot, task, &lumenna_records::ahead::forecast(&snapshot, &now), now.date());
            }
            Ok(shown)
        })
    }

    /// Changes the fields of a task that `edit` sets.
    ///
    /// A new project moves the task the way [`move_task`](Self::move_task) does, so its
    /// subtasks follow.
    ///
    /// # Errors
    ///
    /// If no task matches `id`, the title is blank, the priority is not 1 to 4, or a field
    /// cannot be read.
    pub fn edit_task(&self, id: &str, edit: TaskEdit) -> Result<Change> {
        let now = ZonedDateTime::now();
        if let Some(title) = &edit.title {
            named("task", "a title", title)?;
        }
        // Refused, not folded into the lowest: every way in says the same as the automation's.
        if let Some(priority) = edit.priority
            && !(1..=4).contains(&priority)
        {
            return Err(LumennaError::new(format!("Priority takes 1 to 4, where 1 is highest, not {priority}.")));
        }
        self.told(|store| {
            let snapshot = repaired(store);
            let id = resolve::task_id(&snapshot, id)?;
            let before =
                snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?.clone();
            let mut after = before.clone();

            if let Some(title) = edit.title {
                after.title = title;
            }
            if let Some(due) = &edit.due {
                let (kept, zone) = after.due.take().map(|d| (d.recurrence, d.timezone)).unwrap_or_default();
                after.due = resolve::due(due, &now, snapshot.settings.week_start)?;
                // A new date that names no repetition moves the task; it does not stop it
                // repeating. `none`, or `repeat: none`, is how that is said.
                if let Some(due) = after.due.as_mut()
                    && due.recurrence.is_none()
                {
                    due.recurrence = kept;
                }
                // Nor does it let go of the time zone it is held to, which only a time has:
                // Time Zone is how that is said.
                if let Some(due) = after.due.as_mut().filter(|due| due.time.is_some()) {
                    due.timezone = zone;
                }
            }
            if let Some(repeat) = &edit.repeat {
                if repeat.trim().eq_ignore_ascii_case("none") {
                    if let Some(due) = after.due.as_mut() {
                        due.recurrence = None;
                    }
                } else {
                    let (spec, from_completion) = resolve::repetition(repeat)?;
                    let recurrence = Recurrence { rrule: spec.to_rrule(), from_completion };
                    match after.due.as_mut() {
                        Some(due) => due.recurrence = Some(recurrence),
                        None => {
                            // Due on the first day it lands on, as quick add does with
                            // "every monday" alone.
                            let first = lumenna_core::recur::Rule::parse(&recurrence.rrule)?
                                .first_from(now.date())?
                                .ok_or_else(|| {
                                    LumennaError::new(format!("'{repeat}' never happens"))
                                })?;
                            after.due = Some(Due {
                                date: first,
                                time: None,
                                timezone: None,
                                recurrence: Some(recurrence),
                            });
                        }
                    }
                }
            }
            if let Some(priority) = edit.priority {
                after.priority = Priority::from_u8(priority);
            }
            if let Some(estimate) = &edit.estimate {
                after.estimate_mins = if estimate.eq_ignore_ascii_case("none") {
                    None
                } else {
                    Some(resolve::minutes(estimate)?)
                };
            }
            if let Some(sittings) = &edit.sittings {
                after.sitting_mins = if sittings.trim().eq_ignore_ascii_case("none") {
                    None
                } else {
                    match resolve::minutes(sittings)? {
                        0 => return Err(LumennaError::new("a sitting has to be at least a minute long")),
                        minutes => Some(minutes),
                    }
                };
            }
            if let Some(emoji) = &edit.emoji {
                after.emoji = lumenna_records::colours::emoji_given(emoji)?;
            }
            if let Some(fields) = &edit.fields {
                after.custom = lumenna_records::custom::given(&snapshot, &after.custom, fields)?;
            }
            if let Some(start) = &edit.start {
                after.start = resolve::start(start, &now, snapshot.settings.week_start)?;
            }
            if let Some(deadline) = &edit.deadline {
                after.deadline = resolve::day(deadline, &now, snapshot.settings.week_start)?;
            }
            if let Some(energy) = &edit.energy {
                after.energy = resolve::energy(energy)?;
            }
            // Someday lasts until it is given a date, however the edit reaches the store.
            let mut after = lumenna_core::when::given_a_date(&before, after);
            if let Some(notes) = edit.notes {
                after.notes = notes_over(edit.notes_from.as_deref(), notes, &before.notes);
            }
            // Names that are not labels yet become labels, as in quick add, and are
            // created in the same edit so one undo takes both back.
            let mut created = Vec::new();
            let mut notices = Vec::new();
            if let Some(names) = &edit.labels {
                let mut order = order_after(snapshot.labels.values().map(|l| l.order.clone()));
                let mut wearing = BTreeSet::new();
                // Named twice, a new one is still one label.
                let mut made: Vec<&str> = Vec::new();
                for name in names.iter().map(|n| n.trim().trim_start_matches('@')).filter(|n| !n.is_empty()) {
                    // Of two of one name, the one it wears already.
                    let worn: Vec<LabelId> = snapshot
                        .labels_of(&before)
                        .iter()
                        .filter(|label| lumenna_core::suggest::same_name(&label.name, name))
                        .map(|label| label.id)
                        .collect();
                    if !worn.is_empty() {
                        wearing.extend(worn);
                    } else if let Some(label) = snapshot.label_by_name(name) {
                        wearing.insert(label.id);
                    } else if !made.iter().any(|made| lumenna_core::suggest::same_name(made, name)) {
                        made.push(name);
                        let label = Label::new(name, order.clone());
                        order = OrderKey::after(&order);
                        wearing.insert(label.id);
                        notices.push(format!("new label '{name}'"));
                        created.extend(edit::create_label(label).changes);
                    }
                }
                after.labels = wearing;
            }
            // A new project goes through the move, so subtasks follow and a parent left
            // behind is let go of. The other fields are laid over the task's half of it.
            // A section is the project it ends up in's: given one, the move is to it, which
            // brings its project; given none, a new project's move leaves it under none.
            let project = edit.project.as_deref().map(|p| resolve::project(&snapshot, p)).transpose()?;
            let section = match edit.section.as_deref().map(str::trim) {
                Some(name) if !name.eq_ignore_ascii_case("none") && !name.is_empty() => {
                    let within = project.map_or(before.project_id, |p| p.id).to_string();
                    Some(Some(resolve::section(&snapshot, name, Some(&within))?.id))
                }
                Some(_) if project.is_none() => Some(None),
                _ => None,
            };
            let to = match (section, project) {
                (Some(section), _) => Some(MoveTo::Section(section)),
                (None, Some(project)) => Some(MoveTo::Project(project.id)),
                (None, None) => None,
            };
            let moved = to.map(|to| edit::move_task(&snapshot, id, to)).transpose()?;
            let change = match moved.filter(|m| !m.is_empty()) {
                Some(mut moved) => {
                    for change in &mut moved.changes {
                        if let edit::Change::Task(transition) = change
                            && let Some(task) = transition.after.as_mut()
                            && task.id == id
                        {
                            let (project, section, parent) = (task.project_id, task.section_id, task.parent_id);
                            *task = after.clone();
                            task.project_id = project;
                            task.section_id = section;
                            task.parent_id = parent;
                        }
                    }
                    moved.description = format!("Edited {}", after.title);
                    moved
                }
                None => edit::update_task(before, after),
            };
            let change = if created.is_empty() || change.is_empty() {
                change
            } else {
                Edit { description: change.description, changes: [created, change.changes].concat() }
            };
            let mut result = record_or(store, &change, "nothing changed")?;
            if result.changed {
                result.notices = notices;
            }
            Ok(result)
        })
    }

    /// Marks a task done, cascading to its subtasks per the setting and moving a
    /// recurring one to its next date.
    ///
    /// # Errors
    ///
    /// If no task matches `id`.
    pub fn complete_task(&self, id: &str) -> Result<Change> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            let snapshot = repaired(store);
            let change = edit::complete_task(&snapshot, resolve::task_id(&snapshot, id)?, &now)?;
            record(store, &change)
        })
    }

    /// Takes back a task's most recent completion.
    ///
    /// # Errors
    ///
    /// If no task matches `id`, or it has no completion to take back.
    pub fn uncomplete_task(&self, id: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let change = edit::uncomplete_task(&snapshot, resolve::task_id(&snapshot, id)?)?;
            record(store, &change)
        })
    }

    /// Moves a task, and its subtasks, to the trash — recoverable with
    /// [`restore_task`](Self::restore_task).
    ///
    /// # Errors
    ///
    /// If no task matches `id`.
    pub fn trash_task(&self, id: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let change = edit::trash_task(&snapshot, resolve::task_id(&snapshot, id)?)?;
            record(store, &change)
        })
    }

    /// Copies a task with its subtasks, right after it, nothing in the copy done or worked on.
    ///
    /// # Errors
    ///
    /// If no task matches `id`, or it is in the trash.
    pub fn duplicate_task(&self, id: &str) -> Result<Change> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            let snapshot = repaired(store);
            let change = lumenna_core::copy::duplicate_task(&snapshot, resolve::task_id(&snapshot, id)?, &now)?;
            let mut made = record(store, &change)?;
            let after = repaired(store);
            let copy = made.affected.tasks.first().and_then(|id| after.tasks.get(&id.parse().ok()?));
            made.task = copy.map(|task| TaskDetail::of(task, &after, &now));
            Ok(made)
        })
    }

    /// Takes a task back out of the trash.
    ///
    /// # Errors
    ///
    /// If no task matches `id`.
    pub fn restore_task(&self, id: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let change = edit::restore_task(&snapshot, resolve::task_id(&snapshot, id)?)?;
            record(store, &change)
        })
    }

    /// Deletes a task from the trash, so a client asks first — nothing here can. Undo brings it
    /// back, and its content stays in the document's history and in backups until it is erased
    /// permanently (`erase_task_permanently`).
    ///
    /// # Errors
    ///
    /// If no task matches `id`, or it is not in the trash.
    pub fn erase_task(&self, id: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let task = trashed(&snapshot, id)?.id;
            let change = edit::purge_task(&snapshot, task)?;
            record(store, &change)
        })
    }

    /// Erases a trashed task permanently: from the store's history, on every device, not only
    /// from the current state. The store begins its history again without it (and without
    /// the history of everything deleted before), which every device takes in as it next
    /// syncs, so a client asks first; nothing can undo it. Refused, saying which, while any
    /// paired device runs a version that would not follow it.
    ///
    /// # Errors
    ///
    /// If no task matches `id`, it is not in the trash, or a device is too old.
    pub fn erase_task_permanently(&self, id: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let found = trashed(&snapshot, id)?;
            let (task, title) = (found.id, found.title.clone());
            too_old_to_follow(&snapshot)?;
            let edit = edit::purge_task(&snapshot, task)?;
            store.erase_all(vec![edit])?;
            Ok(Change { changed: true, ..Change::unchanged(format!("Erased {title} permanently")) })
        })
    }

    /// Erases everything deleted permanently: every task in the trash, whatever is left of anything
    /// else deleted ([`edit::purge_everything`]), and the history of everything ever deleted, as
    /// [`erase_task_permanently`](Self::erase_task_permanently) does one.
    ///
    /// # Errors
    ///
    /// If a device is too old to follow, or the store cannot be written.
    pub fn erase_everything_deleted(&self) -> Result<Change> {
        self.told(|store| {
            // A block deleted, and its sittings, are in the year of each.
            store.load_all_years()?;
            let snapshot = repaired(store);
            too_old_to_follow(&snapshot)?;
            let edits = edit::purge_everything(&snapshot)?;
            // A subtask goes with its parent, so may be named twice.
            let erased: BTreeSet<_> = edits.iter().flat_map(lumenna_store::Documents::erased_by).collect();
            let tasks = erased.iter().filter(|key| key.starts_with("tasks/")).count();
            store.erase_all(edits)?;
            let said = match tasks {
                0 => "Erased the history of everything deleted".to_owned(),
                n => format!("Erased {} and the history of everything deleted", crate::words::count_line(n, "task")),
            };
            Ok(Change { changed: true, ..Change::unchanged(said) })
        })
    }

    /// Moves a task under another, into a project, or to the top of its project.
    ///
    /// # Errors
    ///
    /// If either task cannot be found, the project does not exist, or the move would put a
    /// task under itself.
    pub fn move_task(&self, id: &str, to: MoveTarget) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let id = resolve::task_id(&snapshot, id)?;
            let destination = match to {
                MoveTarget::Parent { id } => {
                    MoveTo::Parent(Some(resolve::task_id(&snapshot, &id)?))
                }
                MoveTarget::Project { name } => {
                    MoveTo::Project(resolve::project(&snapshot, &name)?.id)
                }
                MoveTarget::Top => MoveTo::Parent(None),
            };
            let change = edit::move_task(&snapshot, id, destination)?;
            record_or(store, &change, "it is already there")
        })
    }

    /// Says that `id` cannot start until `on` is done.
    ///
    /// # Errors
    ///
    /// If either task cannot be found, or the dependency would close a cycle.
    pub fn add_dependency(&self, id: &str, on: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let id = resolve::task_id(&snapshot, id)?;
            let dependency = resolve::task_id(&snapshot, on)?;
            if id == dependency {
                return Err(LumennaError::new("a task cannot wait for itself"));
            }
            // A local edge that closes a cycle of any length is a mistake this device can
            // see, even though merge can still produce one and `repair` exists for that.
            // Core refuses it, so every client does.
            let change = edit::add_dependency(&snapshot, id, dependency)?;
            record_or(store, &change, "nothing changed")
        })
    }

    /// Says that `id` cannot start until so long after `on` is done: "5 days", "2 weeks", or, of no days, as
    /// soon as it is.
    ///
    /// # Errors
    ///
    /// If either task cannot be found, the dependency would close a cycle, or `after` says no number of days.
    pub fn wait_after(&self, id: &str, on: &str, after: &str) -> Result<Change> {
        let days = lumenna_records::waits::parse_gap(after)?;
        self.told(|store| {
            let snapshot = repaired(store);
            let id = resolve::task_id(&snapshot, id)?;
            let dependency = resolve::task_id(&snapshot, on)?;
            let change = edit::wait_after(&snapshot, id, dependency, days)?;
            record_or(store, &change, "nothing changed")
        })
    }

    /// Takes away a dependency.
    ///
    /// # Errors
    ///
    /// If either task cannot be found.
    pub fn remove_dependency(&self, id: &str, on: &str) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let id = resolve::task_id(&snapshot, id)?;
            let dependency = resolve::task_id(&snapshot, on)?;
            let change = edit::remove_dependency(&snapshot, id, dependency)?;
            record_or(store, &change, "nothing changed")
        })
    }
}

/// The notes `typed`, over those there `now`: in their place, or, edited `from` what they were as
/// the typing began, with whatever another device has done to them since kept beside.
pub(crate) fn notes_over(from: Option<&str>, typed: String, now: &str) -> String {
    match from {
        Some(from) => lumenna_store::edited_over(from, typed, now),
        None => typed,
    }
}

/// A zone by its name, as this device's time zone database has it, so it is stored as the
/// database spells it; `None`, or an empty name, floats.
///
/// # Errors
///
/// If the database does not know it.
pub(crate) fn zone_named(zone: Option<String>) -> Result<Option<lumenna_core::model::TzName>> {
    let Some(name) = zone.map(|z| z.trim().to_owned()).filter(|z| !z.is_empty() && !z.eq_ignore_ascii_case("none")) else {
        return Ok(None);
    };
    let found = jiff::tz::TimeZone::get(&name)
        .map_err(|_| LumennaError::new(format!("'{name}' is not a time zone this device knows; try one such as Europe/London")))?;
    Ok(Some(lumenna_core::model::TzName::new(found.iana_name().unwrap_or(&name))))
}
