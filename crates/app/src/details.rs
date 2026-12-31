//! The task in hand's details, as a form: its fields as text, kept as typed until saved.
//!
//! The fields follow the store while nobody is editing them; typing not yet saved is kept when
//! the store changes underneath, and for each task apart, so typing in one task's details keeps
//! another's. Saving sends only what changed, against the task as it was when the typing began
//! (`task_edit`), so a concurrent edit to another field elsewhere holds.

use std::collections::BTreeMap;

use crux_core::Command;
use crux_core::render::render;
use lumenna_records::custom;
use lumenna_records::fields::DetailsLine;
use lumenna_records::types::TaskDetail;
use lumenna_records::{ActionKind, Choice, FormField, TaskFields};
use serde::{Deserialize, Serialize};

use crate::host::{For, HostRequest};
use crate::model::Screen;
use crate::{Effect, Event, Lumenna, say, write};

/// What the person does in the details.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DetailsEvent {
    /// Show this task's details, whatever is in hand: a sitting's task opened from the day.
    Show(String),
    /// The details are put away, by a shell that shows them on a screen of their own (a braille
    /// device): they follow the row in hand again, so with none in hand no command goes to a task
    /// the person no longer sees. What was typed and not saved is kept.
    Close,
    /// A field typed or chosen, by its key in the core's task form: the priority as its number.
    Field {
        /// The field's key: `title`, `due`, `priority`, ….
        key: String,
        /// What it now holds.
        value: String,
    },
    /// Save what changed.
    Save,
    /// Forget what was typed and not saved, for a form closed by its Cancel.
    Discard,
    /// Run the first of these kinds the task shown offers, or say why it has none: a key or a
    /// menu while the details show a sitting's task, whose row in hand is the sitting.
    Run(Vec<ActionKind>),
}

/// Typing not yet saved.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    /// The task, by identifier.
    pub task: String,
    /// The task as it was when the typing began: what saving compares with.
    pub original: TaskDetail,
    /// The fields as typed.
    pub fields: TaskFields,
}

/// The details' state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    /// A task asked for by name, in place of the one in hand, until focus moves.
    pub shown: Option<String>,
    /// Typing not yet saved, by task.
    pub drafts: BTreeMap<String, Draft>,
}

/// The details as shown.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DetailsView {
    /// The task as the store has it.
    pub task: TaskDetail,
    /// The fields: as typed, or as the store has them.
    pub fields: TaskFields,
    /// Whether anything typed is not yet saved.
    pub dirty: bool,
    /// The form's fields, in order, in the core's words: the Section field offering the
    /// sections of the project `fields` holds, and left out where that project has none.
    pub form: Vec<FormField>,
    /// The projects the Project field offers.
    pub projects: Vec<Choice>,
    /// What the details list besides the form, line by line, in the core's words: the task's
    /// state, how it repeats when the form cannot say, what it waits for, its history.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<DetailsLine>,
    /// Each field of the form that holds something but the title, as a line to read: "Priority:
    /// High" (`field_lines`), for details read rather than edited.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub field_lines: Vec<String>,
    /// The row and day commands as `ViewModel::commands` has them, for this task: what a menu
    /// draws while focus is in the details, where a command is this task's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<crate::keys::CommandState>,
}

/// What field `key` of `fields` holds, as text: the priority as its number.
#[must_use]
pub fn get(fields: &TaskFields, key: &str) -> String {
    match key {
        "title" => fields.title.clone(),
        "due" => fields.due.clone(),
        "repeat" => fields.repeat.clone(),
        "priority" => fields.priority.to_string(),
        "estimate" => fields.estimate.clone(),
        "project" => fields.project.clone(),
        "section" => fields.section.clone(),
        "labels" => fields.labels.clone(),
        "notes" => fields.notes.clone(),
        "sittings" => fields.sittings.clone(),
        "start" => fields.start.clone(),
        "deadline" => fields.deadline.clone(),
        "energy" => fields.energy.clone(),
        "emoji" => fields.emoji.clone(),
        custom::ANOTHER => fields.another_field.clone(),
        key => custom::get(&fields.custom, key).unwrap_or_default(),
    }
}

/// Each field of the task form that holds something, but the title and the emoji, as a line to
/// read: its label then its value as the form names it ("Priority: High", "Project: Work"). The
/// emoji is chosen to be seen, and these lines are read and brailled.
#[must_use]
pub fn field_lines(fields: &TaskFields, form: &[FormField], projects: &[Choice]) -> Vec<String> {
    form.iter()
        .filter(|field| field.key != "title" && field.key != "emoji")
        .filter_map(|field| Some(format!("{}: {}", field.label, held(fields, field, projects)?)))
        .collect()
}

/// What `field` of the form holds as the form names it, if anything.
fn held(fields: &TaskFields, field: &FormField, projects: &[Choice]) -> Option<String> {
    let value = get(fields, &field.key);
    // Nothing held is no line, though a choice names it (No Section, Not Rated).
    if value.trim().is_empty() {
        return None;
    }
    let options = if field.key == "project" { projects } else { &field.options };
    let named = options.iter().find(|option| option.id == value).map_or(value.as_str(), |option| option.title.as_str());
    (!named.trim().is_empty()).then(|| named.to_owned())
}

/// The lines of the details of `task`, with what its `form` leaves to its source said after where it comes
/// from, to be read there and changed at the source.
#[must_use]
pub fn lines(task: &TaskDetail, form: &[FormField], projects: &[Choice], sentence: bool) -> Vec<DetailsLine> {
    let mut lines = lumenna_records::fields::details_lines(task, sentence);
    let fields = lumenna_records::task_fields(task.clone());
    let left = lumenna_records::fields::task_form().into_iter().filter(|field| !form.iter().any(|shown| shown.key == field.key));
    // The title is the details' own, and the section has its line already.
    let said = left.filter(|field| field.key != "title" && field.key != "section");
    let said: Vec<DetailsLine> =
        said.filter_map(|field| Some(DetailsLine { value: held(&fields, &field, projects)?, key: field.key, label: field.label })).collect();
    let at = lines.iter().position(|line| line.key == "source").map_or(lines.len(), |at| at + 1);
    lines.splice(at..at, said);
    lines
}

/// `fields` with `key` set to `value`.
pub fn set(mut fields: TaskFields, key: &str, value: String) -> TaskFields {
    match key {
        "title" => fields.title = value,
        "due" => fields.due = value,
        "repeat" => fields.repeat = value,
        "priority" => fields.priority = value.trim().parse().unwrap_or(fields.priority),
        "estimate" => fields.estimate = value,
        // A section is one project's: another project's form starts under none of its own.
        "project" => {
            if value.trim() != fields.project.trim() {
                fields.section.clear();
            }
            fields.project = value;
        }
        "section" => fields.section = value,
        "labels" => fields.labels = value,
        "notes" => fields.notes = value,
        "sittings" => fields.sittings = value,
        "start" => fields.start = value,
        "deadline" => fields.deadline = value,
        "energy" => fields.energy = value,
        "emoji" => fields.emoji = value,
        custom::ANOTHER => fields.another_field = value,
        key => custom::set(&mut fields.custom, key, value),
    }
    fields
}

impl DetailsView {
    /// What the field `key` of the form holds, as text (the priority as its number): as
    /// `DetailsEvent::Field` is sent it, for a shell that draws the form field by field.
    #[must_use]
    pub fn value(&self, key: &str) -> String {
        get(&self.fields, key)
    }
}

impl Screen {
    /// A save of `task`'s details answered, its fields sent as `sent`: the draft goes, but for what
    /// the person typed since, put over the task as it now is. Only that: a field they did not
    /// touch is the store's, or the next save would send its old value back over a change made
    /// elsewhere.
    pub(crate) fn saved_details(&mut self, task: &str, sent: &TaskFields) {
        let Some(draft) = self.details.drafts.remove(task) else { return };
        if &draft.fields == sent {
            return;
        }
        let mut original = self
            .store
            .as_ref()
            .and_then(|store| lumenna_records::plan::task_shown(&store.snapshot, task, &store.now).ok())
            .map_or(draft.original, |shown| shown.task);
        let saved = lumenna_records::task_fields(original.clone());
        // In the form's order, a project before its section, which another project's would clear.
        let fields = lumenna_records::fields::task_form().iter().fold(saved.clone(), |fields, field| {
            let typed = get(&draft.fields, &field.key);
            if typed == get(sent, &field.key) { fields } else { set(fields, &field.key, typed) }
        });
        // The person's own, one the task no longer has given it again: the save took it off, and what
        // was typed in its line since is to be kept.
        let fields = draft.fields.custom.iter().fold(fields, |mut fields, field| {
            let key = custom::key_of(&field.name);
            if get(sent, &key) == field.text {
                return fields;
            }
            if !field.text.trim().is_empty() && !fields.custom.iter().any(|held| custom::key_of(&held.name) == key) {
                fields.custom.push(field.clone());
                // Its line where it was: they come in the order of their names.
                fields.custom.sort_by_key(|held| custom::key_of(&held.name));
            }
            set(fields, &key, field.text.clone())
        });
        if fields != saved {
            // Notes typed on over what was sent, which another device's may have joined since.
            if fields.notes != saved.notes {
                original.notes.clone_from(&sent.notes);
            }
            self.details.drafts.insert(task.to_owned(), Draft { task: draft.task, original, fields });
        }
    }
}

impl Lumenna {
    pub(crate) fn details(&self, event: DetailsEvent, model: &mut Screen) -> Command<Effect, Event> {
        match event {
            DetailsEvent::Show(task) => {
                model.details.shown = Some(task);
                render()
            }
            DetailsEvent::Close => {
                model.details.shown = None;
                render()
            }
            DetailsEvent::Run(kinds) => {
                let Some(task) = model.details_shown() else { return Command::done() };
                self.run_among(&task.actions, &kinds, lumenna_records::Subject::Task, model)
            }
            DetailsEvent::Field { key, value } => {
                let Some(task) = model.details_shown() else { return Command::done() };
                // Typing begins: what saving will compare with is the task as it is now.
                let draft = model.details.drafts.remove(&task.id).unwrap_or_else(|| Draft {
                    task: task.id.clone(),
                    fields: lumenna_records::task_fields(task.clone()),
                    original: task,
                });
                let fields = set(draft.fields, &key, value);
                model.details.drafts.insert(draft.task.clone(), Draft { fields, ..draft });
                render()
            }
            DetailsEvent::Discard => {
                let Some(task) = model.details_shown() else { return Command::done() };
                model.details.drafts.remove(&task.id);
                render()
            }
            DetailsEvent::Save => {
                let Some(task) = model.details_shown() else { return Command::done() };
                let (original, fields) = match model.details.drafts.get(&task.id) {
                    Some(draft) => (draft.original.clone(), draft.fields.clone()),
                    None => (task.clone(), lumenna_records::task_fields(task.clone())),
                };
                match lumenna_records::task_edit(original, fields.clone()) {
                    // Typed back to how it began, with another save on its way: kept, to save after it.
                    None if model.sending(|what| matches!(what, For::Details { task: saved, .. } if *saved == task.id)) => Command::done(),
                    None => {
                        model.details.drafts.remove(&task.id);
                        crate::asking::close_form_for(model, &task.id);
                        render().and(say(lumenna_records::fields::nothing_changed()))
                    }
                    Some(edit) => {
                        let saving = For::Details { task: task.id.clone(), fields };
                        // Save pressed twice saves once.
                        if model.sending(|what| *what == saving) {
                            return Command::done();
                        }
                        write(model, HostRequest::EditTask { id: task.id, edit }, saving).1
                    }
                }
            }
        }
    }
}
