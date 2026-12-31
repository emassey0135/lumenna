//! The JSON export: present state, complete enough to rebuild it.
//!
//! Every type here is a mirror of a model record with the field names and encodings fixed for
//! readers: identifiers and dates as their text forms, enums as lowercase words, priority as
//! the number people say. The model can change shape without this changing, and when this has
//! to change, [`VERSION`] does too.
//!
//! **Trash is left out.** A trashed task is history the user asked to be rid of, and an
//! export is the file that leaves the device. So are the completions, assignments and
//! reminders hanging off trashed records, reminder acknowledgements (one device's
//! housekeeping), and the device roster (pairing, not data).

use std::collections::BTreeMap;
use std::str::FromStr;

use jiff::{Timestamp, ZonedDateTime, civil};
use lumenna_core::copy::Contents;
use lumenna_core::custom::{self, CustomFields};
use lumenna_core::id::{
    AssignmentId, CalendarId, CompletionId, FilterId, LabelId, NodeId, ProjectId, ReminderId, SectionId, SeriesId,
    TaskId, TemplateId,
};
use lumenna_core::model::{
    AssignmentStatus, BlockAssignment, BlockException, BlockFlags, BlockKind, BlockRef,
    BlockSeries, Calendar, Delivery, Due, DayChange, ExceptionAction, ExternalProvider, ExternalRef, Label, Priority,
    Project, Recurrence, Reminder, ReminderAnchor, ReminderTarget, SavedFilter, Section, Settings, Task,
    TaskCompletion, Template, TemplateAbout, TemplateKind, Trigger, TzName, Verbosity,
};
use lumenna_core::order::OrderKey;
use lumenna_core::snapshot::Snapshot;
use serde::{Deserialize, Serialize};

use crate::doc::{DocId, Documents};
use crate::error::{Result, StoreError};
use crate::records::Record;
use crate::words::Word;

/// What the `format` field of every export says.
pub const FORMAT: &str = "lumenna-export";

/// The export format's version. Raise it on any change a reader could trip over.
pub const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct File {
    format: String,
    version: u32,
    #[serde(default)]
    exported_at: Option<String>,
    #[serde(default)]
    settings: Option<SettingsOut>,
    #[serde(default)]
    projects: Vec<ProjectOut>,
    #[serde(default)]
    labels: Vec<LabelOut>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sections: Vec<SectionOut>,
    #[serde(default)]
    filters: Vec<FilterOut>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    templates: Vec<TemplateOut>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    calendars: Vec<CalendarOut>,
    #[serde(default)]
    tasks: Vec<TaskOut>,
    #[serde(default)]
    completions: Vec<CompletionOut>,
    #[serde(default)]
    blocks: Vec<BlockOut>,
    #[serde(default)]
    exceptions: Vec<ExceptionOut>,
    #[serde(default)]
    assignments: Vec<AssignmentOut>,
    #[serde(default)]
    reminders: Vec<ReminderOut>,
    /// Fields of the records above that a newer build wrote and this one cannot name, as they
    /// stood, so an import writes them back: builds of different versions sync for good, and a
    /// field one does not know is still another's data.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unknown: Vec<serde_json::Value>,
}

/// The records an export holds, as model values, ready to be written into a store.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Imported {
    /// Settings, if the export carried them.
    pub settings: Option<Settings>,
    /// Projects.
    pub projects: Vec<Project>,
    /// Labels.
    pub labels: Vec<Label>,
    /// Sections of projects.
    pub sections: Vec<Section>,
    /// Saved filters.
    pub filters: Vec<SavedFilter>,
    /// Templates.
    pub templates: Vec<Template>,
    /// Calendars followed.
    pub calendars: Vec<Calendar>,
    /// Tasks.
    pub tasks: Vec<Task>,
    /// Completions.
    pub completions: Vec<TaskCompletion>,
    /// Block series.
    pub series: Vec<BlockSeries>,
    /// Block exceptions.
    pub exceptions: Vec<BlockException>,
    /// Assignments.
    pub assignments: Vec<BlockAssignment>,
    /// Reminders.
    pub reminders: Vec<Reminder>,
    /// What the records above held that this build cannot name, for writing back as they are
    /// created.
    pub(crate) unknown: Vec<crate::doc::Removed>,
}

impl Imported {
    /// How many records there are in all.
    #[must_use]
    pub fn len(&self) -> usize {
        self.projects.len()
            + self.labels.len()
            + self.sections.len()
            + self.filters.len()
            + self.templates.len()
            + self.calendars.len()
            + self.tasks.len()
            + self.completions.len()
            + self.series.len()
            + self.exceptions.len()
            + self.assignments.len()
            + self.reminders.len()
    }

    /// Whether there is nothing at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0 && self.settings.is_none()
    }
}

/// The present state as JSON, from the snapshot alone: what the model holds.
#[must_use]
pub fn export_json(snapshot: &Snapshot, now: Timestamp) -> String {
    serde_json::to_string_pretty(&file_of(snapshot, now, None)).unwrap_or_default()
}

/// The present state as JSON, with what each record holds beyond the model: the fields a
/// newer build wrote, from `docs`, so an import here or elsewhere keeps them.
#[must_use]
pub fn export_json_keeping(snapshot: &Snapshot, now: Timestamp, docs: &Documents) -> String {
    serde_json::to_string_pretty(&file_of(snapshot, now, Some(docs))).unwrap_or_default()
}

/// Whether a section is exported: not deleted, and of a project that is.
fn is_live_section(snapshot: &Snapshot, section: &Section) -> bool {
    section.deleted_at.is_none() && snapshot.projects.get(&section.project_id).is_some_and(|p| p.deleted_at.is_none())
}

/// Notes in `unknown` what `record`, exported from `docs`' document `doc`, holds beyond the model.
fn beside<R: Record>(docs: Option<&Documents>, unknown: &mut Vec<serde_json::Value>, doc: DocId, record: &R) {
    unknown.extend(docs.and_then(|docs| docs.unknown_in(doc, record)).map(|held| held.to_json()));
}

fn file_of(snapshot: &Snapshot, now: Timestamp, docs: Option<&Documents>) -> File {
    let mut unknown = Vec::new();
    let live_task = |id: &TaskId| snapshot.tasks.get(id).is_some_and(|t| !t.is_deleted());
    let live_series =
        |id: &SeriesId| snapshot.series.get(id).is_some_and(|s| s.deleted_at.is_none());

    File {
        format: FORMAT.to_owned(),
        version: VERSION,
        exported_at: Some(now.to_string()),
        settings: Some(SettingsOut::from(&snapshot.settings)),
        projects: snapshot
            .projects
            .values()
            .filter(|p| p.deleted_at.is_none())
            .inspect(|record| beside(docs, &mut unknown, DocId::Core, *record))
            .map(ProjectOut::from)
            .collect(),
        labels: snapshot
            .labels
            .values()
            .filter(|l| l.deleted_at.is_none())
            .inspect(|record| beside(docs, &mut unknown, DocId::Core, *record))
            .map(LabelOut::from)
            .collect(),
        sections: snapshot
            .sections
            .values()
            .filter(|s| is_live_section(snapshot, s))
            .inspect(|record| beside(docs, &mut unknown, DocId::Core, *record))
            .map(SectionOut::from)
            .collect(),
        filters: snapshot
            .saved_filters
            .values()
            .filter(|f| f.deleted_at.is_none())
            .inspect(|record| beside(docs, &mut unknown, DocId::Core, *record))
            .map(FilterOut::from)
            .collect(),
        templates: snapshot
            .templates
            .values()
            .filter(|t| t.deleted_at.is_none())
            .inspect(|record| beside(docs, &mut unknown, DocId::Core, *record))
            .map(TemplateOut::from)
            .collect(),
        calendars: snapshot
            .calendars
            .values()
            .filter(|c| c.deleted_at.is_none())
            .inspect(|record| beside(docs, &mut unknown, DocId::Core, *record))
            .map(CalendarOut::from)
            .collect(),
        // A task in the trash is not exported, so nothing exported names it: a subtask whose
        // parent was trashed (one device trashing it while another added the subtask) is
        // exported at the top, as the Markdown is, and a wait for a trashed task is left out.
        tasks: snapshot
            .tasks
            .values()
            .filter(|t| !t.is_deleted())
            .inspect(|record| beside(docs, &mut unknown, DocId::Core, *record))
            .map(|t| {
                let mut out = TaskOut::from(t);
                out.parent = t.parent_id.filter(|id| live_task(id)).map(|id| id.to_string());
                out.section = t.section_id.filter(|id| snapshot.sections.get(id).is_some_and(|s| is_live_section(snapshot, s))).map(|id| id.to_string());
                out.depends = t.depends.iter().filter(|id| live_task(id)).map(ToString::to_string).collect();
                out.gap_days.retain(|id, _| out.depends.contains(id));
                out
            })
            .collect(),
        completions: snapshot
            .completions
            .values()
            .filter(|c| live_task(&c.task_id))
            .inspect(|record| beside(docs, &mut unknown, DocId::Core, *record))
            .map(CompletionOut::from)
            .collect(),
        blocks: snapshot
            .series
            .values()
            .filter(|s| s.deleted_at.is_none())
            .inspect(|s| beside(docs, &mut unknown, DocId::Blocks(s.start_date.year()), *s))
            .map(BlockOut::from)
            .collect(),
        exceptions: snapshot
            .exceptions
            .values()
            .filter(|e| live_series(&e.series_id))
            .map(ExceptionOut::from)
            .collect(),
        assignments: snapshot
            .assignments
            .values()
            .filter(|a| live_task(&a.task_id) && live_series(&a.block_ref.series_id()))
            .map(AssignmentOut::from)
            .collect(),
        reminders: snapshot
            .reminders
            .values()
            .filter(|r| r.deleted_at.is_none())
            .filter(|r| match r.target {
                ReminderTarget::Task(id) => live_task(&id),
                ReminderTarget::Block(id) => live_series(&id),
                ReminderTarget::Day => false,
            })
            .inspect(|record| beside(docs, &mut unknown, DocId::Core, *record))
            .map(ReminderOut::from)
            .collect(),
        unknown,
    }
}

/// Reads an export back into model records.
///
/// # Errors
///
/// [`StoreError::Unreadable`] if the text is not a Lumenna export, comes from a newer format,
/// or holds a value that cannot be read — named, with the record it was in, so the message
/// says where to look.
pub fn parse_json(text: &str) -> Result<Imported> {
    let file: File = serde_json::from_str(text)
        .map_err(|e| StoreError::Unreadable(format!("that is not a Lumenna export: {e}")))?;
    if file.format != FORMAT {
        return Err(StoreError::Unreadable(format!(
            "that is not a Lumenna export (its format says '{}')",
            file.format
        )));
    }
    if file.version > VERSION {
        return Err(StoreError::Unreadable(format!(
            "that export was made by a newer version of Lumenna (format {}); update to import it",
            file.version
        )));
    }
    Ok(Imported {
        settings: file.settings.map(SettingsOut::into_model).transpose()?,
        projects: collect(file.projects, ProjectOut::into_model)?,
        labels: collect(file.labels, LabelOut::into_model)?,
        sections: collect(file.sections, SectionOut::into_model)?,
        filters: collect(file.filters, FilterOut::into_model)?,
        templates: collect(file.templates, TemplateOut::into_model)?,
        calendars: collect(file.calendars, CalendarOut::into_model)?,
        tasks: collect(file.tasks, TaskOut::into_model)?,
        completions: collect(file.completions, CompletionOut::into_model)?,
        series: collect(file.blocks, BlockOut::into_model)?,
        exceptions: collect(file.exceptions, ExceptionOut::into_model)?,
        assignments: collect(file.assignments, AssignmentOut::into_model)?,
        reminders: collect(file.reminders, ReminderOut::into_model)?,
        // An entry that does not read is left out, as a field this build cannot read is.
        unknown: file.unknown.iter().filter_map(crate::doc::Removed::from_json).collect(),
    })
}

fn collect<A, B>(items: Vec<A>, convert: impl Fn(A) -> Result<B>) -> Result<Vec<B>> {
    items.into_iter().map(convert).collect()
}

/// Parses one field, naming it and the record it belongs to when it fails.
fn field<T: FromStr>(record: &str, name: &str, text: &str) -> Result<T> {
    text.parse().map_err(|_| {
        StoreError::Unreadable(format!("{record}: '{text}' is not a valid {name}"))
    })
}

fn optional<T: FromStr>(record: &str, name: &str, text: Option<&String>) -> Result<Option<T>> {
    text.map(|t| field(record, name, t)).transpose()
}

fn is_false(value: &bool) -> bool {
    !*value
}

// ---------------------------------------------------------------------------------------
// Small values
// ---------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct ExternalOut {
    provider: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    source: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    also: std::collections::BTreeSet<String>,
    external_id: String,
    read_only: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    said: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "is_false")]
    gone: bool,
    last_synced: String,
}

impl From<&ExternalRef> for ExternalOut {
    fn from(e: &ExternalRef) -> Self {
        Self {
            provider: e.provider.word().to_owned(),
            source: e.source.clone(),
            also: e.also.clone(),
            external_id: e.external_id.clone(),
            read_only: e.read_only,
            said: e.said.clone(),
            gone: e.gone,
            last_synced: e.last_synced.to_string(),
        }
    }
}

impl ExternalOut {
    fn into_model(self, record: &str) -> Result<ExternalRef> {
        Ok(ExternalRef {
            provider: ExternalProvider::read(Some(&self.provider)),
            source: self.source,
            also: self.also,
            external_id: self.external_id,
            read_only: self.read_only,
            said: self.said,
            gone: self.gone,
            last_synced: field(record, "timestamp", &self.last_synced)?,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct FlagsOut {
    accepts_tasks: bool,
    counts_capacity: bool,
    anchored: bool,
}

impl From<&BlockFlags> for FlagsOut {
    fn from(f: &BlockFlags) -> Self {
        Self { accepts_tasks: f.accepts_tasks, counts_capacity: f.counts_capacity, anchored: f.anchored }
    }
}

impl From<FlagsOut> for BlockFlags {
    fn from(f: FlagsOut) -> Self {
        Self { accepts_tasks: f.accepts_tasks, counts_capacity: f.counts_capacity, anchored: f.anchored }
    }
}

#[derive(Serialize, Deserialize)]
struct TriggerOut {
    anchor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at: Option<String>,
    #[serde(default)]
    offset_mins: i32,
}

impl From<&Trigger> for TriggerOut {
    fn from(t: &Trigger) -> Self {
        let (anchor, at) = match &t.anchor {
            ReminderAnchor::Due => ("due", None),
            ReminderAnchor::BlockStart => ("block_start", None),
            ReminderAnchor::BlockEnd => ("block_end", None),
            ReminderAnchor::Absolute(at) => ("absolute", Some(at.to_string())),
        };
        Self { anchor: anchor.to_owned(), at, offset_mins: t.offset_mins }
    }
}

impl TriggerOut {
    fn into_model(self, record: &str) -> Result<Trigger> {
        let anchor = match self.anchor.as_str() {
            "due" => ReminderAnchor::Due,
            "block_start" => ReminderAnchor::BlockStart,
            "block_end" => ReminderAnchor::BlockEnd,
            "absolute" => ReminderAnchor::Absolute(field::<ZonedDateTime>(
                record,
                "zoned time",
                self.at.as_deref().unwrap_or_default(),
            )?),
            other => {
                return Err(StoreError::Unreadable(format!(
                    "{record}: '{other}' is not a reminder anchor"
                )));
            }
        };
        Ok(Trigger { anchor, offset_mins: self.offset_mins })
    }
}

// ---------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct SettingsOut {
    cascade_complete_subtasks: bool,
    verbosity: String,
    default_task_reminders: Vec<TriggerOut>,
    default_block_reminders: Vec<TriggerOut>,
    all_day_reminder_hour: String,
    day_start: String,
    day_end: String,
    week_start: String,
    #[serde(default)]
    week_numbers: bool,
    #[serde(default)]
    period: lumenna_core::period::Period,
    #[serde(default)]
    drawing: lumenna_core::model::Drawn,
    #[serde(default)]
    braille: lumenna_core::model::BraillePage,
    #[serde(default)]
    urgency: lumenna_core::urgency::Coefficients,
    #[serde(default)]
    task_order: lumenna_core::filter::Sort,
    #[serde(default)]
    show_completed_subtasks: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    energy_capacity: Option<u32>,
    /// `YYYY-MM-DD level`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    energy_today: Option<String>,
    /// `HH:MM-HH:MM`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    best_hours: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worst_hours: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    energy_check_in: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    briefing: Option<String>,
}

impl From<&Settings> for SettingsOut {
    fn from(s: &Settings) -> Self {
        Self {
            cascade_complete_subtasks: s.cascade_complete_subtasks,
            verbosity: s.verbosity.word().to_owned(),
            default_task_reminders: s.default_task_reminders.iter().map(TriggerOut::from).collect(),
            default_block_reminders: s
                .default_block_reminders
                .iter()
                .map(TriggerOut::from)
                .collect(),
            all_day_reminder_hour: s.all_day_reminder_hour.to_string(),
            day_start: s.day_window.0.to_string(),
            day_end: s.day_window.1.to_string(),
            week_start: lumenna_core::time::weekday_name(s.week_start).to_lowercase(),
            week_numbers: s.week_numbers,
            period: s.period,
            drawing: s.drawing,
            braille: s.braille,
            urgency: s.urgency,
            task_order: s.task_order,
            show_completed_subtasks: s.show_completed_subtasks,
            energy_capacity: s.energy_capacity,
            energy_today: s.energy_today.map(|c| c.to_string()),
            best_hours: s.best_hours.map(|r| r.to_string()),
            worst_hours: s.worst_hours.map(|r| r.to_string()),
            energy_check_in: s.energy_check_in.map(|t| t.to_string()),
            briefing: s.briefing.map(|t| t.to_string()),
        }
    }
}

impl SettingsOut {
    fn into_model(self) -> Result<Settings> {
        let record = "settings";
        let triggers = |list: Vec<TriggerOut>| -> Result<Vec<Trigger>> {
            list.into_iter().map(|t| t.into_model(record)).collect()
        };
        Ok(Settings {
            cascade_complete_subtasks: self.cascade_complete_subtasks,
            verbosity: Verbosity::read(Some(&self.verbosity)),
            default_task_reminders: triggers(self.default_task_reminders)?,
            default_block_reminders: triggers(self.default_block_reminders)?,
            all_day_reminder_hour: field(record, "time", &self.all_day_reminder_hour)?,
            day_window: (
                field(record, "time", &self.day_start)?,
                field(record, "time", &self.day_end)?,
            ),
            week_start: weekday(&self.week_start).ok_or_else(|| {
                StoreError::Unreadable(format!("settings: '{}' is not a weekday", self.week_start))
            })?,
            week_numbers: self.week_numbers,
            period: self.period,
            drawing: self.drawing,
            braille: self.braille,
            urgency: self.urgency,
            task_order: self.task_order,
            show_completed_subtasks: self.show_completed_subtasks,
            energy_capacity: self.energy_capacity,
            energy_today: optional(record, "check-in", self.energy_today.as_ref())?,
            best_hours: optional(record, "time of day", self.best_hours.as_ref())?,
            worst_hours: optional(record, "time of day", self.worst_hours.as_ref())?,
            energy_check_in: optional(record, "time", self.energy_check_in.as_ref())?,
            briefing: optional(record, "time", self.briefing.as_ref())?,
        })
    }
}

fn weekday(name: &str) -> Option<civil::Weekday> {
    use civil::Weekday::{Friday, Monday, Saturday, Sunday, Thursday, Tuesday, Wednesday};
    [Monday, Tuesday, Wednesday, Thursday, Friday, Saturday, Sunday]
        .into_iter()
        .find(|day| lumenna_core::time::weekday_name(*day).eq_ignore_ascii_case(name))
}

// ---------------------------------------------------------------------------------------
// Projects, labels, filters
// ---------------------------------------------------------------------------------------

fn fields_out(fields: &CustomFields) -> BTreeMap<String, String> {
    fields.iter().map(|field| (field.name.clone(), field.text.clone())).collect()
}

/// A record's fields, each name and text held to what a person can type: a file is anybody's.
fn fields_in(record: &str, fields: BTreeMap<String, String>) -> Result<CustomFields> {
    let mut out = CustomFields::default();
    for (name, text) in fields {
        let name = custom::read_name(&name).map_err(|why| StoreError::Unreadable(format!("{record}: {why}")))?;
        let text = custom::read_text(&text).map_err(|why| StoreError::Unreadable(format!("{record}: {why}")))?;
        out.set(&name, text);
    }
    Ok(out)
}

#[derive(Serialize, Deserialize)]
struct ProjectOut {
    id: String,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    emoji: Option<String>,
    /// The person's own fields, each name to what it says.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    fields: BTreeMap<String, String>,
    order: String,
    #[serde(default, skip_serializing_if = "is_false")]
    archived: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    inbox: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    weight: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    review_every_days: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewed_at: Option<String>,
}

impl From<&Project> for ProjectOut {
    fn from(p: &Project) -> Self {
        Self {
            id: p.id.to_string(),
            name: p.name.clone(),
            parent: p.parent_id.map(|id| id.to_string()),
            color: p.color.clone(),
            emoji: p.emoji.clone(),
            fields: fields_out(&p.custom),
            order: p.order.to_string(),
            archived: p.archived,
            inbox: p.is_inbox,
            weight: p.weight,
            review_every_days: p.review_every_days,
            reviewed_at: p.reviewed_at.map(|t| t.to_string()),
        }
    }
}

impl ProjectOut {
    fn into_model(self) -> Result<Project> {
        let record = format!("project '{}'", self.name);
        Ok(Project {
            id: field::<ProjectId>(&record, "identifier", &self.id)?,
            parent_id: optional(&record, "identifier", self.parent.as_ref())?,
            order: field::<OrderKey>(&record, "order key", &self.order)?,
            name: self.name,
            color: self.color,
            emoji: self.emoji,
            custom: fields_in(&record, self.fields)?,
            archived: self.archived,
            is_inbox: self.inbox,
            weight: self.weight,
            review_every_days: self.review_every_days,
            reviewed_at: optional(&record, "timestamp", self.reviewed_at.as_ref())?,
            deleted_at: None,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct LabelOut {
    id: String,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    order: String,
}

impl From<&Label> for LabelOut {
    fn from(l: &Label) -> Self {
        Self { id: l.id.to_string(), name: l.name.clone(), color: l.color.clone(), order: l.order.to_string() }
    }
}

impl LabelOut {
    fn into_model(self) -> Result<Label> {
        let record = format!("label '{}'", self.name);
        Ok(Label {
            id: field::<LabelId>(&record, "identifier", &self.id)?,
            order: field(&record, "order key", &self.order)?,
            name: self.name,
            color: self.color,
            deleted_at: None,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct SectionOut {
    id: String,
    project: String,
    name: String,
    order: String,
}

impl From<&Section> for SectionOut {
    fn from(s: &Section) -> Self {
        Self { id: s.id.to_string(), project: s.project_id.to_string(), name: s.name.clone(), order: s.order.to_string() }
    }
}

impl SectionOut {
    fn into_model(self) -> Result<Section> {
        let record = format!("section '{}'", self.name);
        Ok(Section {
            id: field::<SectionId>(&record, "identifier", &self.id)?,
            project_id: field::<ProjectId>(&record, "project identifier", &self.project)?,
            order: field(&record, "order key", &self.order)?,
            name: self.name,
            deleted_at: None,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct FilterOut {
    id: String,
    name: String,
    query: String,
    order: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
}

impl From<&SavedFilter> for FilterOut {
    fn from(f: &SavedFilter) -> Self {
        Self {
            id: f.id.to_string(),
            name: f.name.clone(),
            query: f.query.clone(),
            order: f.order.to_string(),
            color: f.color.clone(),
        }
    }
}

impl FilterOut {
    fn into_model(self) -> Result<SavedFilter> {
        let record = format!("filter '{}'", self.name);
        Ok(SavedFilter {
            id: field::<FilterId>(&record, "identifier", &self.id)?,
            order: field(&record, "order key", &self.order)?,
            name: self.name,
            query: self.query,
            color: self.color,
            deleted_at: None,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct CalendarOut {
    id: String,
    provider: String,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    hidden: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sets: Vec<String>,
}

impl From<&Calendar> for CalendarOut {
    fn from(c: &Calendar) -> Self {
        Self {
            id: c.id.to_string(),
            provider: c.provider.word().to_owned(),
            name: c.name.clone(),
            zone: c.zone.as_ref().map(ToString::to_string),
            color: c.color.clone(),
            hidden: c.hidden,
            sets: c.sets.iter().cloned().collect(),
        }
    }
}

impl CalendarOut {
    fn into_model(self) -> Result<Calendar> {
        let record = format!("calendar '{}'", self.name);
        Ok(Calendar {
            id: field::<CalendarId>(&record, "identifier", &self.id)?,
            provider: ExternalProvider::read(Some(&self.provider)),
            name: self.name,
            zone: self.zone.map(TzName::new),
            color: self.color,
            hidden: self.hidden,
            sets: self.sets.into_iter().collect(),
            deleted_at: None,
        })
    }
}

/// A template as an export has it: what it holds as the text it is stored as, so what a newer build
/// put in one comes back as it was.
#[derive(Serialize, Deserialize)]
struct TemplateOut {
    id: String,
    name: String,
    contents: String,
}

impl From<&Template> for TemplateOut {
    fn from(t: &Template) -> Self {
        Self { id: t.id.to_string(), name: t.name.clone(), contents: t.contents.clone() }
    }
}

impl TemplateOut {
    fn into_model(self) -> Result<Template> {
        let record = format!("template '{}'", self.name);
        Ok(Template {
            id: field::<TemplateId>(&record, "identifier", &self.id)?,
            about: template_about(&self.contents),
            name: self.name,
            contents: self.contents,
            deleted_at: None,
        })
    }
}

// ---------------------------------------------------------------------------------------
// What a template holds
// ---------------------------------------------------------------------------------------

/// What the `format` field of every template's contents says.
const TEMPLATE_FORMAT: &str = "lumenna-template";

/// The version of what a template holds. Raise it when a build from before the change would make
/// something else of one than the build that saved it: such a build then says the template was made
/// by a newer version, rather than leave part of it out unsaid.
const TEMPLATE_VERSION: u32 = 1;

/// What a template holds, as text: the records as an export has them.
#[derive(Serialize, Deserialize)]
struct ContentsOut {
    format: String,
    version: u32,
    kind: TemplateKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_day: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    projects: Vec<ProjectOut>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sections: Vec<SectionOut>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tasks: Vec<TaskOut>,
    /// The labels its tasks wear, each identifier to its name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    labels: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    blocks: Vec<BlockOut>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reminders: Vec<ReminderOut>,
}

/// As much of [`ContentsOut`] as says what the template is, read of every template there is.
#[derive(Deserialize)]
struct ContentsHead {
    format: String,
    version: u32,
    kind: TemplateKind,
    #[serde(default)]
    first_day: Option<String>,
}

/// What the text of a template says of itself; `None` where this build cannot read it.
#[must_use]
pub fn template_about(contents: &str) -> Option<TemplateAbout> {
    let head: ContentsHead = serde_json::from_str(contents).ok()?;
    (head.format == TEMPLATE_FORMAT && head.version <= TEMPLATE_VERSION).then_some(())?;
    Some(TemplateAbout { kind: head.kind, first_day: head.first_day.map(|day| day.parse()).transpose().ok()? })
}

/// A template of `contents` called `name`; `None` where there is nothing in them.
#[must_use]
pub fn template_of(name: &str, contents: &Contents) -> Option<Template> {
    let about = contents.about()?;
    let out = ContentsOut {
        format: TEMPLATE_FORMAT.to_owned(),
        version: TEMPLATE_VERSION,
        kind: about.kind,
        first_day: about.first_day.map(|day| day.to_string()),
        projects: contents.projects.iter().map(ProjectOut::from).collect(),
        sections: contents.sections.iter().map(SectionOut::from).collect(),
        tasks: contents.tasks.iter().map(TaskOut::from).collect(),
        labels: contents.labels.iter().map(|(id, name)| (id.to_string(), name.clone())).collect(),
        blocks: contents.blocks.iter().map(BlockOut::from).collect(),
        reminders: contents.reminders.iter().map(ReminderOut::from).collect(),
    };
    let contents = serde_json::to_string(&out).ok()?;
    Some(Template { id: TemplateId::new(), name: name.to_owned(), contents, about: Some(about), deleted_at: None })
}

/// What `template` holds, read.
///
/// # Errors
///
/// [`StoreError::Unreadable`] if this build cannot read it: a newer one saved it, or it is damaged.
pub fn template_contents(template: &Template) -> Result<Contents> {
    let unreadable = |why: &str| StoreError::Unreadable(format!("the template {} {why}", template.name));
    let newer = "was made by a newer version of Lumenna; update to use it";
    if template_about(&template.contents).is_none() {
        return Err(unreadable(newer));
    }
    let read: ContentsOut = serde_json::from_str(&template.contents).map_err(|_| unreadable(newer))?;
    let record = format!("template '{}'", template.name);
    let contents = Contents {
        projects: collect(read.projects, ProjectOut::into_model)?,
        sections: collect(read.sections, SectionOut::into_model)?,
        tasks: collect(read.tasks, TaskOut::into_model)?,
        labels: read
            .labels
            .into_iter()
            .map(|(id, name)| Ok((field::<LabelId>(&record, "label identifier", &id)?, name)))
            .collect::<Result<_>>()?,
        blocks: collect(read.blocks, BlockOut::into_model)?,
        reminders: collect(read.reminders, ReminderOut::into_model)?,
    };
    if contents.about().is_none() {
        return Err(unreadable("holds nothing"));
    }
    Ok(contents)
}

// ---------------------------------------------------------------------------------------
// Tasks and completions
// ---------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct DueOut {
    date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timezone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repeat: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    from_completion: bool,
}

impl From<&Due> for DueOut {
    fn from(d: &Due) -> Self {
        Self {
            date: d.date.to_string(),
            time: d.time.map(|t| t.to_string()),
            timezone: d.timezone.as_ref().map(ToString::to_string),
            repeat: d.recurrence.as_ref().map(|r| r.rrule.clone()),
            from_completion: d.recurrence.as_ref().is_some_and(|r| r.from_completion),
        }
    }
}

impl DueOut {
    fn into_model(self, record: &str) -> Result<Due> {
        Ok(Due {
            date: field(record, "date", &self.date)?,
            time: optional(record, "time", self.time.as_ref())?,
            timezone: self.timezone.map(TzName::new),
            recurrence: self
                .repeat
                .map(|rrule| Recurrence { rrule, from_completion: self.from_completion }),
        })
    }
}

#[derive(Serialize, Deserialize)]
struct TaskOut {
    id: String,
    title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    section: Option<String>,
    priority: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    depends: Vec<String>,
    /// How many days after each of those is done it can start, where it is more than none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    gap_days: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    due: Option<DueOut>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    estimate_mins: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sitting_mins: Option<u32>,
    /// `low`, `medium` or `high`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    energy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    emoji: Option<String>,
    /// The person's own fields, each name to what it says.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    fields: BTreeMap<String, String>,
    /// A day, ISO, or `someday`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    deadline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kept_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kept_put_off: Option<u32>,
    order: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    external: Option<ExternalOut>,
    created_at: String,
}

impl From<&Task> for TaskOut {
    fn from(t: &Task) -> Self {
        Self {
            id: t.id.to_string(),
            title: t.title.clone(),
            notes: t.notes.clone(),
            parent: t.parent_id.map(|id| id.to_string()),
            project: t.project_id.to_string(),
            section: t.section_id.map(|id| id.to_string()),
            priority: t.priority.as_u8(),
            labels: t.labels.iter().map(ToString::to_string).collect(),
            depends: t.depends.iter().map(ToString::to_string).collect(),
            gap_days: t.gaps.iter().filter(|(id, _)| t.depends.contains(id)).map(|(id, days)| (id.to_string(), *days)).collect(),
            due: t.due.as_ref().map(DueOut::from),
            estimate_mins: t.estimate_mins,
            sitting_mins: t.sitting_mins,
            energy: t.energy.map(|e| e.to_string()),
            emoji: t.emoji.clone(),
            fields: fields_out(&t.custom),
            start: t.start.map(|s| s.to_string()),
            deadline: t.deadline.map(|d| d.to_string()),
            kept_at: t.kept_at.map(|t| t.to_string()),
            kept_put_off: t.kept_put_off,
            order: t.order.to_string(),
            external: t.external.as_ref().map(ExternalOut::from),
            created_at: t.created_at.to_string(),
        }
    }
}

impl TaskOut {
    fn into_model(self) -> Result<Task> {
        let record = format!("task '{}'", self.title);
        Ok(Task {
            id: field::<TaskId>(&record, "identifier", &self.id)?,
            parent_id: optional(&record, "identifier", self.parent.as_ref())?,
            project_id: field(&record, "identifier", &self.project)?,
            section_id: optional(&record, "section identifier", self.section.as_ref())?,
            priority: Priority::from_u8(self.priority),
            labels: self
                .labels
                .iter()
                .map(|id| field::<LabelId>(&record, "label identifier", id))
                .collect::<Result<_>>()?,
            depends: self
                .depends
                .iter()
                .map(|id| field::<TaskId>(&record, "task identifier", id))
                .collect::<Result<_>>()?,
            gaps: self
                .gap_days
                .iter()
                .map(|(id, days)| Ok((field::<TaskId>(&record, "task identifier", id)?, *days)))
                .collect::<Result<_>>()?,
            due: self.due.map(|due| due.into_model(&record)).transpose()?,
            estimate_mins: self.estimate_mins,
            sitting_mins: self.sitting_mins,
            energy: optional(&record, "energy", self.energy.as_ref())?,
            emoji: self.emoji,
            custom: fields_in(&record, self.fields)?,
            start: optional(&record, "start", self.start.as_ref())?,
            deadline: optional(&record, "date", self.deadline.as_ref())?,
            kept_at: optional(&record, "timestamp", self.kept_at.as_ref())?,
            kept_put_off: self.kept_put_off,
            order: field(&record, "order key", &self.order)?,
            external: self.external.map(|e| e.into_model(&record)).transpose()?,
            created_at: field(&record, "timestamp", &self.created_at)?,
            title: self.title,
            notes: self.notes,
            deleted_at: None,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct CompletionOut {
    id: String,
    task: String,
    completed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    occurrence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cascaded_from: Option<String>,
}

impl From<&TaskCompletion> for CompletionOut {
    fn from(c: &TaskCompletion) -> Self {
        Self {
            id: c.id.to_string(),
            task: c.task_id.to_string(),
            completed_at: c.completed_at.to_string(),
            occurrence: c.occurrence_date.map(|d| d.to_string()),
            cascaded_from: c.cascaded_from.map(|id| id.to_string()),
        }
    }
}

impl CompletionOut {
    fn into_model(self) -> Result<TaskCompletion> {
        let record = format!("completion {}", self.id);
        Ok(TaskCompletion {
            id: field::<CompletionId>(&record, "identifier", &self.id)?,
            task_id: field(&record, "identifier", &self.task)?,
            completed_at: field(&record, "timestamp", &self.completed_at)?,
            occurrence_date: optional(&record, "date", self.occurrence.as_ref())?,
            cascaded_from: optional(&record, "identifier", self.cascaded_from.as_ref())?,
        })
    }
}

// ---------------------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct BlockOut {
    id: String,
    title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    notes: String,
    kind: String,
    flags: FlagsOut,
    start_date: String,
    start_time: String,
    duration_mins: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    min_duration_mins: Option<u32>,
    /// How many days it lasts, with no time of day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    days: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    day_mins: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    travel_mins: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repeat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timezone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    emoji: Option<String>,
    /// The person's own fields, each name to what it says.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    fields: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task_filter: Option<String>,
    /// `best` or `worst`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hours: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    external: Option<ExternalOut>,
}

impl From<&BlockSeries> for BlockOut {
    fn from(s: &BlockSeries) -> Self {
        Self {
            id: s.id.to_string(),
            title: s.title.clone(),
            notes: s.notes.clone(),
            kind: s.kind.word().to_owned(),
            flags: FlagsOut::from(&s.flags),
            start_date: s.start_date.to_string(),
            start_time: s.start_time.to_string(),
            duration_mins: s.duration_mins,
            min_duration_mins: s.min_duration_mins,
            days: s.days,
            day_mins: s.day_mins,
            location: s.location.clone(),
            travel_mins: s.travel_mins,
            link: s.link.clone(),
            end_date: s.end_date.map(|d| d.to_string()),
            repeat: s.rrule.clone(),
            timezone: s.timezone.as_ref().map(ToString::to_string),
            color: s.color.clone(),
            emoji: s.emoji.clone(),
            fields: fields_out(&s.custom),
            task_filter: s.task_filter.clone(),
            hours: s.hours.map(|h| h.to_string()),
            external: s.external.as_ref().map(ExternalOut::from),
        }
    }
}

impl BlockOut {
    fn into_model(self) -> Result<BlockSeries> {
        let record = format!("block '{}'", self.title);
        Ok(BlockSeries {
            id: field::<SeriesId>(&record, "identifier", &self.id)?,
            kind: BlockKind::read(Some(&self.kind)),
            flags: self.flags.into(),
            start_date: field(&record, "date", &self.start_date)?,
            start_time: field(&record, "time", &self.start_time)?,
            duration_mins: self.duration_mins,
            min_duration_mins: self.min_duration_mins,
            days: self.days.filter(|days| *days > 0),
            day_mins: self.day_mins,
            location: self.location,
            travel_mins: self.travel_mins,
            link: self.link,
            end_date: optional(&record, "date", self.end_date.as_ref())?,
            rrule: self.repeat,
            timezone: self.timezone.map(TzName::new),
            color: self.color,
            emoji: self.emoji,
            custom: fields_in(&record, self.fields)?,
            task_filter: self.task_filter,
            hours: optional(&record, "hours", self.hours.as_ref())?,
            external: self.external.map(|e| e.into_model(&record)).transpose()?,
            title: self.title,
            notes: self.notes,
            deleted_at: None,
        })
    }
}

#[derive(Serialize, Deserialize)]
struct ExceptionOut {
    block: String,
    date: String,
    #[serde(default, skip_serializing_if = "is_false")]
    cancelled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    duration_mins: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    flags: Option<FlagsOut>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    travel_mins: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link: Option<String>,
}

impl From<&BlockException> for ExceptionOut {
    fn from(e: &BlockException) -> Self {
        let mut out = Self {
            block: e.series_id.to_string(),
            date: e.original_date.to_string(),
            cancelled: false,
            start_time: None,
            duration_mins: None,
            title: None,
            kind: None,
            flags: None,
            location: None,
            travel_mins: None,
            link: None,
        };
        match &e.action {
            ExceptionAction::Cancelled => out.cancelled = true,
            ExceptionAction::Modified(change) => {
                out.start_time = change.start_time.map(|t| t.to_string());
                out.duration_mins = change.duration_mins;
                out.title.clone_from(&change.title);
                out.kind = change.kind.map(|k| k.word().to_owned());
                out.flags = change.flags.as_ref().map(FlagsOut::from);
                out.location.clone_from(&change.location);
                out.travel_mins = change.travel_mins;
                out.link.clone_from(&change.link);
            }
        }
        out
    }
}

impl ExceptionOut {
    fn into_model(self) -> Result<BlockException> {
        let record = format!("change to block {} on {}", self.block, self.date);
        let action = if self.cancelled {
            ExceptionAction::Cancelled
        } else {
            ExceptionAction::Modified(DayChange {
                start_time: optional(&record, "time", self.start_time.as_ref())?,
                duration_mins: self.duration_mins,
                title: self.title,
                kind: self.kind.as_deref().map(|kind| BlockKind::read(Some(kind))),
                flags: self.flags.map(Into::into),
                location: self.location,
                travel_mins: self.travel_mins,
                link: self.link,
            })
        };
        Ok(BlockException {
            series_id: field(&record, "identifier", &self.block)?,
            original_date: field(&record, "date", &self.date)?,
            action,
        })
    }
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if hands a reference")]
fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[derive(Serialize, Deserialize)]
struct AssignmentOut {
    id: String,
    block: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    date: Option<String>,
    task: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    planned_mins: Option<u32>,
    #[serde(default)]
    logged_mins: u32,
    /// Seconds logged beyond `logged_mins`, under a minute; absent from files from before.
    #[serde(default, skip_serializing_if = "is_zero")]
    logged_extra_secs: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    running_since: Option<String>,
    status: String,
    order: String,
    created_at: String,
}

impl From<&BlockAssignment> for AssignmentOut {
    fn from(a: &BlockAssignment) -> Self {
        Self {
            id: a.id.to_string(),
            block: a.block_ref.series_id().to_string(),
            date: a.block_ref.date().map(|d| d.to_string()),
            task: a.task_id.to_string(),
            planned_mins: a.planned_mins,
            logged_mins: a.accumulated_mins,
            logged_extra_secs: a.extra_secs,
            running_since: a.running_since.map(|t| t.to_string()),
            status: a.status.word().to_owned(),
            order: a.order.to_string(),
            created_at: a.created_at.to_string(),
        }
    }
}

impl AssignmentOut {
    fn into_model(self) -> Result<BlockAssignment> {
        let record = format!("assignment {}", self.id);
        let series: SeriesId = field(&record, "identifier", &self.block)?;
        let block_ref = match optional::<civil::Date>(&record, "date", self.date.as_ref())? {
            Some(date) => BlockRef::Occurrence(series, date),
            None => BlockRef::OneOff(series),
        };
        Ok(BlockAssignment {
            id: field::<AssignmentId>(&record, "identifier", &self.id)?,
            block_ref,
            task_id: field(&record, "identifier", &self.task)?,
            planned_mins: self.planned_mins,
            accumulated_mins: self.logged_mins,
            extra_secs: self.logged_extra_secs.min(59),
            running_since: optional(&record, "timestamp", self.running_since.as_ref())?,
            status: AssignmentStatus::read(Some(&self.status)),
            order: field(&record, "order key", &self.order)?,
            created_at: field(&record, "timestamp", &self.created_at)?,
        })
    }
}

// ---------------------------------------------------------------------------------------
// Reminders
// ---------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct ReminderOut {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    block: Option<String>,
    trigger: TriggerOut,
    delivery: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    devices: Vec<String>,
}

impl From<&Reminder> for ReminderOut {
    fn from(r: &Reminder) -> Self {
        let (task, block) = match r.target {
            ReminderTarget::Task(id) => (Some(id.to_string()), None),
            ReminderTarget::Block(id) => (None, Some(id.to_string())),
            ReminderTarget::Day => (None, None),
        };
        let (delivery, devices) = match &r.delivery {
            Delivery::AllDevices => ("all", Vec::new()),
            Delivery::OnlyDevices(set) => ("only", set.iter().map(ToString::to_string).collect()),
            Delivery::ExceptDevices(set) => {
                ("except", set.iter().map(ToString::to_string).collect())
            }
        };
        Self { id: r.id.to_string(), task, block, trigger: TriggerOut::from(&r.trigger), delivery: delivery.to_owned(), devices }
    }
}

impl ReminderOut {
    fn into_model(self) -> Result<Reminder> {
        let record = format!("reminder {}", self.id);
        let target = match (&self.task, &self.block) {
            (Some(task), _) => ReminderTarget::Task(field(&record, "identifier", task)?),
            (None, Some(block)) => ReminderTarget::Block(field(&record, "identifier", block)?),
            (None, None) => {
                return Err(StoreError::Unreadable(format!("{record}: it names no task or block")));
            }
        };
        let devices = self
            .devices
            .iter()
            .map(|id| field::<NodeId>(&record, "device identifier", id))
            .collect::<Result<_>>()?;
        Ok(Reminder {
            id: field::<ReminderId>(&record, "identifier", &self.id)?,
            target,
            trigger: self.trigger.into_model(&record)?,
            delivery: match self.delivery.as_str() {
                "only" => Delivery::OnlyDevices(devices),
                "except" => Delivery::ExceptDevices(devices),
                _ => Delivery::AllDevices,
            },
            deleted_at: None,
        })
    }
}
