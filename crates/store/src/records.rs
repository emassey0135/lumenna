//! How each record is laid out in an Automerge document.
//!
//! One [`Record`] implementation per type, and each reads as the list of its fields. The
//! mechanics — tolerant reads, difference-only writes, sets as maps, text as text — live in
//! [`crate::value`]; what is here is the schema.
//!
//! # Conventions
//!
//! - Every collection is a **map keyed by identifier**, never a list. Records have no
//!   inherent order (ordering is a fractional index instead), and a list would
//!   make concurrent creation a merge problem for nothing.
//! - Enums are stored as **lowercase strings**, not ordinals. An ordinal is one reordered
//!   variant away from silently reinterpreting every stored record, and there is no version
//!   of this app where that failure is worth the bytes saved.
//! - An unrecognised enum string reads as the type's default rather than failing the record,
//!   which is what lets a future version add a variant without older clients refusing to
//!   load documents that use it.

use std::collections::BTreeMap;

use lumenna_core::urgency::Coefficients;
use automerge::ReadDoc;
use automerge::transaction::Transactable;
use jiff::civil;
use lumenna_core::custom::{CustomFields, Field};
use lumenna_core::id::{
    AssignmentId, CalendarId, CompletionId, FilterId, LabelId, NodeId, ProjectId, ReminderId, SectionId, SeriesId,
    TaskId, TemplateId,
};
use lumenna_core::model::{
    AssignmentStatus, BlockAssignment, BlockException, BlockFlags, BlockKind, BlockRef,
    BlockSeries, Calendar, Delivery, Device, Due, DayChange, ExceptionAction, ExternalProvider, ExternalRef, Label,
    Priority, Project, Recurrence, Reminder, ReminderAck, ReminderAction, ReminderAnchor,
    ReminderTarget, SavedFilter, Section, SetFor, Settings, Task, TaskCompletion, Template, Trigger, TzName, Verbosity,
};

use crate::doc::Domain;
use crate::error::Result;
use crate::value::{Nested, Reader, Writer, date_key};
use crate::words::Word;

/// A type that lives in a keyed collection at the root of a document.
pub(crate) trait Record: Sized {
    /// Which document this record lives in.
    const DOMAIN: Domain;

    /// The field of it that is a text whose edits merge, by its key, and what it says, if any.
    fn text(&self) -> Option<(&str, &str)> {
        None
    }

    /// What its source says, where it came from somewhere else.
    fn external(&self) -> Option<&ExternalRef> {
        None
    }

    /// The root key holding this kind of record.
    const COLLECTION: &'static str;

    /// Whether the record is stored inline — a key per field in the collection, rather than
    /// a map of its own (see [`crate::value`]).
    ///
    /// Required of any record whose key two devices can produce independently. A record keyed
    /// by a fresh UUID is only ever created once, so a map is safe and is the default.
    const INLINE: bool = false;

    /// How records of this kind are addressed.
    type Key: Ord + Clone;

    /// This record's key.
    fn key(&self) -> Self::Key;

    /// The key as it appears in the document.
    fn key_string(key: &Self::Key) -> String;

    /// Reads a key back, or `None` if it is not one this version understands.
    fn parse_key(text: &str) -> Option<Self::Key>;

    /// Reads a record, or `None` if it is missing something it cannot do without.
    ///
    /// Returning `None` skips this one record and reports it; it never fails the
    /// load. What counts as indispensable is deliberately narrow — a field the record
    /// cannot be displayed or placed without, such as a task's project or its position.
    /// Everything else falls back to a default, because a task that shows up with the wrong
    /// colour is better than a task that does not show up.
    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, key: Self::Key) -> Option<Self>;

    /// Writes the fields that differ from `before`, or all of them if there is no `before`.
    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, before: Option<&Self>)
    -> Result<()>;
}

// ---------------------------------------------------------------------------------------
// Small composites, written wholesale (see Writer::set_nested).
// ---------------------------------------------------------------------------------------

/// Each small composite as `Writer::set_nested` writes it.
macro_rules! nested {
    ($($ty:ty => $write:ident;)*) => {
        $(impl Nested for $ty {
            fn write<T: Transactable>(&self, w: &mut Writer<'_, T>) -> Result<()> {
                $write(w, self)
            }
        })*
    };
}

nested! {
    Due => write_due;
    ExternalRef => write_external;
    Trigger => write_trigger;
    Delivery => write_delivery;
    BlockRef => write_block_ref;
}

fn read_due<D: ReadDoc>(r: &Reader<'_, D>) -> Option<Due> {
    Some(Due {
        date: r.parsed("date")?,
        time: r.parsed("time"),
        timezone: r.string("timezone").map(TzName::new),
        recurrence: r.map("recurrence").and_then(|rec| {
            Some(Recurrence {
                rrule: rec.string("rrule")?,
                from_completion: rec.bool("from_completion").unwrap_or(false),
            })
        }),
    })
}

fn write_due<T: Transactable>(w: &mut Writer<'_, T>, due: &Due) -> Result<()> {
    w.set_str("date", None, &due.date)?;
    w.set_opt_str("time", None, due.time.as_ref())?;
    w.set_opt_str("timezone", None, due.timezone.as_ref())?;
    if let Some(rec) = &due.recurrence {
        let mut nested = w.map("recurrence")?;
        nested.set_string("rrule", None, &rec.rrule)?;
        nested.set_bool("from_completion", None, rec.from_completion)?;
    }
    Ok(())
}

fn read_external<D: ReadDoc>(r: &Reader<'_, D>) -> Option<ExternalRef> {
    Some(ExternalRef {
        provider: ExternalProvider::read(r.string("provider").as_deref()),
        source: r.string("source").unwrap_or_default(),
        also: r.id_set("also"),
        external_id: r.string("external_id")?,
        read_only: r.bool("read_only").unwrap_or(true),
        said: r.map("said").map(|said| said.keys().into_iter().filter_map(|key| Some((key.clone(), said.string(&key)?))).collect()).unwrap_or_default(),
        gone: r.bool("gone").unwrap_or(false),
        last_synced: r.timestamp("last_synced")?,
    })
}

fn write_external<T: Transactable>(w: &mut Writer<'_, T>, ext: &ExternalRef) -> Result<()> {
    w.set_string("provider", None, ext.provider.word())?;
    w.set_string("external_id", None, &ext.external_id)?;
    w.set_string("source", None, &ext.source)?;
    if !ext.also.is_empty() {
        w.set_members("also", None, &ext.also)?;
    }
    w.set_bool("read_only", None, ext.read_only)?;
    let mut said = w.map("said")?;
    for (field, hash) in &ext.said {
        said.set_string(field, None, hash)?;
    }
    w.set_bool("gone", None, ext.gone)?;
    w.set_time("last_synced", None, &ext.last_synced)
}

/// A task's or a block's notes: a text, whose edits merge, but where they are a calendar's to say
/// and no person's, one value. Two devices that each fetched the same new notes would each put the
/// same words into a text, and it would say them twice.
fn write_notes<T: Transactable>(w: &mut Writer<'_, T>, was: Option<&str>, now: &str, external: Option<&ExternalRef>) -> Result<()> {
    if lumenna_core::external::holds(external, "notes") { w.set_string("notes", was, now) } else { w.set_text("notes", was, now) }
}

fn read_flags<D: ReadDoc>(r: &Reader<'_, D>, kind: BlockKind) -> BlockFlags {
    let default = kind.default_flags();
    BlockFlags {
        accepts_tasks: r.bool("accepts_tasks").unwrap_or(default.accepts_tasks),
        counts_capacity: r.bool("counts_capacity").unwrap_or(default.counts_capacity),
        anchored: r.bool("anchored").unwrap_or(default.anchored),
    }
}

fn write_flags<T: Transactable>(w: &mut Writer<'_, T>, flags: &BlockFlags) -> Result<()> {
    w.set_bool("accepts_tasks", None, flags.accepts_tasks)?;
    w.set_bool("counts_capacity", None, flags.counts_capacity)?;
    w.set_bool("anchored", None, flags.anchored)
}

fn read_trigger<D: ReadDoc>(r: &Reader<'_, D>) -> Option<Trigger> {
    let anchor = match r.string("anchor").as_deref() {
        Some("due") => ReminderAnchor::Due,
        Some("block_start") => ReminderAnchor::BlockStart,
        Some("block_end") => ReminderAnchor::BlockEnd,
        Some("absolute") => ReminderAnchor::Absolute(r.parsed("at")?),
        _ => return None,
    };
    let offset = i32::try_from(r.int("offset_mins").unwrap_or(0)).ok()?;
    Some(Trigger { anchor, offset_mins: offset })
}

fn write_trigger<T: Transactable>(w: &mut Writer<'_, T>, trigger: &Trigger) -> Result<()> {
    let name = match &trigger.anchor {
        ReminderAnchor::Due => "due",
        ReminderAnchor::BlockStart => "block_start",
        ReminderAnchor::BlockEnd => "block_end",
        ReminderAnchor::Absolute(at) => {
            w.set_str("at", None, at)?;
            "absolute"
        }
    };
    w.set_string("anchor", None, name)?;
    w.set_int("offset_mins", None, i64::from(trigger.offset_mins))
}

fn read_delivery<D: ReadDoc>(r: &Reader<'_, D>) -> Delivery {
    match r.string("mode").as_deref() {
        Some("only") => Delivery::OnlyDevices(r.id_set("devices")),
        Some("except") => Delivery::ExceptDevices(r.id_set("devices")),
        _ => Delivery::AllDevices,
    }
}

fn write_delivery<T: Transactable>(w: &mut Writer<'_, T>, delivery: &Delivery) -> Result<()> {
    let (mode, devices) = match delivery {
        Delivery::AllDevices => ("all", None),
        Delivery::OnlyDevices(set) => ("only", Some(set)),
        Delivery::ExceptDevices(set) => ("except", Some(set)),
    };
    w.set_string("mode", None, mode)?;
    match devices {
        Some(set) => w.set_members("devices", None, set),
        None => w.clear("devices"),
    }
}

fn read_block_ref<D: ReadDoc>(r: &Reader<'_, D>) -> Option<BlockRef> {
    let series: SeriesId = r.parsed("series")?;
    Some(match r.parsed::<civil::Date>("date") {
        Some(date) => BlockRef::Occurrence(series, date),
        None => BlockRef::OneOff(series),
    })
}

fn write_block_ref<T: Transactable>(w: &mut Writer<'_, T>, block: &BlockRef) -> Result<()> {
    w.set_str("series", None, &block.series_id())?;
    w.set_opt_str("date", None, block.date().as_ref())
}

/// The seconds a sitting logged beyond its whole minutes. Stored as `accumulated_secs`, every
/// second logged, beside `accumulated_mins`, which a build from before reads and writes alone:
/// when the two no longer agree, such a build changed the minutes since, and they stand, with no
/// seconds over.
fn extra_secs<D: ReadDoc>(r: &Reader<'_, D>) -> u32 {
    let mins = r.u32("accumulated_mins").unwrap_or(0);
    match r.int("accumulated_secs").and_then(|secs| u64::try_from(secs).ok()) {
        Some(secs) if secs / 60 == u64::from(mins) => u32::try_from(secs % 60).unwrap_or(0),
        _ => 0,
    }
}

/// Splits `<uuid>@<date>` — the key shape shared by exceptions and reminder
/// acknowledgements, both of which address one occurrence of a repeating thing.
fn split_occurrence_key(text: &str) -> Option<(&str, civil::Date)> {
    let (id, date) = text.split_once('@')?;
    Some((id, date.parse().ok()?))
}

// ---------------------------------------------------------------------------------------
// Task
// ---------------------------------------------------------------------------------------

/// What a custom field's key starts with, its name folded after it.
const CUSTOM: &str = "field:";

/// A record's custom fields. Each is one key of the record, named for the field, so two devices
/// adding fields each keep theirs and two adding the same one have one. It holds the name as it is
/// spelled with the text, `Client=Acme`: a name never holds an `=`, and one write is one value, so
/// one device's spelling is never left beside another's text.
fn read_custom<D: ReadDoc>(r: &Reader<'_, D>) -> CustomFields {
    r.strings_under(CUSTOM)
        .filter_map(|text| {
            let (name, text) = text.split_once('=')?;
            Some(Field { name: name.to_owned(), text: text.to_owned() })
        })
        .collect()
}

fn write_custom<T: Transactable>(w: &mut Writer<'_, T>, was: Option<&CustomFields>, now: &CustomFields) -> Result<()> {
    let none = CustomFields::default();
    let was = was.unwrap_or(&none);
    for (name, _) in was.by_name().filter(|(name, _)| now.get(name).is_none()) {
        w.clear(&format!("{CUSTOM}{name}"))?;
    }
    for (name, field) in now.by_name().filter(|(name, field)| was.get(name) != Some(field)) {
        w.set_string(&format!("{CUSTOM}{name}"), None, &format!("{}={}", field.name, field.text))?;
    }
    Ok(())
}

/// What the key of a wait's gap starts with, the task waited for after it. One key of the record each, as a
/// custom field is, so two devices each giving a gap keep both.
const GAP: &str = "gap:";

fn write_gaps<T: Transactable>(w: &mut Writer<'_, T>, was: Option<&BTreeMap<TaskId, u32>>, now: &BTreeMap<TaskId, u32>) -> Result<()> {
    let none = BTreeMap::new();
    let was = was.unwrap_or(&none);
    for id in was.keys().filter(|id| !now.contains_key(id)) {
        w.clear(&format!("{GAP}{id}"))?;
    }
    for (id, days) in now {
        w.set_opt_u32(&format!("{GAP}{id}"), Some(was.get(id).copied()), Some(*days))?;
    }
    Ok(())
}

impl Record for Task {
    const DOMAIN: Domain = Domain::Core;
    const COLLECTION: &'static str = "tasks";
    type Key = TaskId;

    fn text(&self) -> Option<(&str, &str)> {
        (!lumenna_core::external::holds(self.external.as_ref(), "notes")).then_some(("notes", &self.notes))
    }

    fn external(&self) -> Option<&ExternalRef> {
        self.external.as_ref()
    }

    fn key(&self) -> TaskId {
        self.id
    }

    fn key_string(key: &TaskId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<TaskId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, id: TaskId) -> Option<Self> {
        Some(Self {
            id,
            title: r.string("title").unwrap_or_default(),
            notes: r.text("notes"),
            parent_id: r.parsed("parent_id"),
            // A task with no project cannot be shown anywhere: Inbox is a real project,
            // so this is never legitimately absent.
            project_id: r.parsed("project_id")?,
            section_id: r.parsed("section_id"),
            priority: Priority::from_u8(r.u32("priority").unwrap_or(4).try_into().unwrap_or(4)),
            labels: r.id_set("labels"),
            depends: r.id_set("depends"),
            gaps: r.u32s_under(GAP),
            due: r.map("due").and_then(|due| read_due(&due)),
            estimate_mins: r.u32("estimate_mins"),
            sitting_mins: r.u32("sitting_mins"),
            // A level a newer build added reads as unrated, and survives: a write sends only
            // what changed.
            energy: r.parsed("energy"),
            emoji: r.string("emoji"),
            custom: read_custom(r),
            start: r.parsed("start"),
            deadline: r.parsed("deadline"),
            kept_at: r.timestamp("kept_at"),
            kept_put_off: r.u32("kept_put_off"),
            // Position is not something this device may invent: a locally generated order
            // key would differ on every replica and reorder the list on each sync.
            order: r.parsed("order")?,
            external: r.map("external").and_then(|e| read_external(&e)),
            created_at: r.timestamp("created_at")?,
            deleted_at: r.timestamp("deleted_at"),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        w.set_string("title", was.map(|b| b.title.as_str()), &self.title)?;
        write_notes(w, was.map(|b| b.notes.as_str()), &self.notes, self.external.as_ref())?;
        w.set_opt_str("parent_id", was.map(|b| b.parent_id.as_ref()), self.parent_id.as_ref())?;
        w.set_str("project_id", was.map(|b| &b.project_id), &self.project_id)?;
        w.set_opt_str("section_id", was.map(|b| b.section_id.as_ref()), self.section_id.as_ref())?;
        w.set_int(
            "priority",
            was.map(|b| i64::from(b.priority.as_u8())),
            i64::from(self.priority.as_u8()),
        )?;
        w.set_members("labels", was.map(|b| &b.labels), &self.labels)?;
        w.set_members("depends", was.map(|b| &b.depends), &self.depends)?;
        write_gaps(w, was.map(|b| &b.gaps), &self.gaps)?;
        w.set_nested("due", was.map(|b| b.due.as_ref()), self.due.as_ref())?;
        w.set_opt_u32("estimate_mins", was.map(|b| b.estimate_mins), self.estimate_mins)?;
        w.set_opt_u32("sitting_mins", was.map(|b| b.sitting_mins), self.sitting_mins)?;
        w.set_opt_str("energy", was.map(|b| b.energy.as_ref()), self.energy.as_ref())?;
        w.set_opt_str("emoji", was.map(|b| b.emoji.as_ref()), self.emoji.as_ref())?;
        write_custom(w, was.map(|b| &b.custom), &self.custom)?;
        w.set_opt_str("start", was.map(|b| b.start.as_ref()), self.start.as_ref())?;
        w.set_opt_str("deadline", was.map(|b| b.deadline.as_ref()), self.deadline.as_ref())?;
        w.set_opt_time("kept_at", was.map(|b| b.kept_at.as_ref()), self.kept_at.as_ref())?;
        w.set_opt_u32("kept_put_off", was.map(|b| b.kept_put_off), self.kept_put_off)?;
        w.set_str("order", was.map(|b| &b.order), &self.order)?;
        w.set_nested(
            "external",
            was.map(|b| b.external.as_ref()),
            self.external.as_ref(),
        )?;
        w.set_time("created_at", was.map(|b| &b.created_at), &self.created_at)?;
        w.set_opt_time("deleted_at", was.map(|b| b.deleted_at.as_ref()), self.deleted_at.as_ref())
    }
}

// ---------------------------------------------------------------------------------------
// TaskCompletion
// ---------------------------------------------------------------------------------------

impl Record for TaskCompletion {
    const DOMAIN: Domain = Domain::Core;
    const COLLECTION: &'static str = "completions";
    type Key = CompletionId;

    fn key(&self) -> CompletionId {
        self.id
    }

    fn key_string(key: &CompletionId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<CompletionId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, id: CompletionId) -> Option<Self> {
        Some(Self {
            id,
            task_id: r.parsed("task_id")?,
            completed_at: r.timestamp("completed_at")?,
            occurrence_date: r.parsed("occurrence_date"),
            cascaded_from: r.parsed("cascaded_from"),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        w.set_str("task_id", was.map(|b| &b.task_id), &self.task_id)?;
        w.set_time("completed_at", was.map(|b| &b.completed_at), &self.completed_at)?;
        w.set_opt_str(
            "occurrence_date",
            was.map(|b| b.occurrence_date.as_ref()),
            self.occurrence_date.as_ref(),
        )?;
        w.set_opt_str(
            "cascaded_from",
            was.map(|b| b.cascaded_from.as_ref()),
            self.cascaded_from.as_ref(),
        )
    }
}

// ---------------------------------------------------------------------------------------
// Project, Label, SavedFilter
// ---------------------------------------------------------------------------------------

impl Record for Project {
    const DOMAIN: Domain = Domain::Core;
    const COLLECTION: &'static str = "projects";
    type Key = ProjectId;

    fn key(&self) -> ProjectId {
        self.id
    }

    fn key_string(key: &ProjectId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<ProjectId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, id: ProjectId) -> Option<Self> {
        Some(Self {
            id,
            name: r.string("name").unwrap_or_default(),
            parent_id: r.parsed("parent_id"),
            color: r.string("color"),
            emoji: r.string("emoji"),
            custom: read_custom(r),
            order: r.parsed("order")?,
            archived: r.bool("archived").unwrap_or(false),
            is_inbox: r.bool("is_inbox").unwrap_or(false),
            // `own_weight` is present exactly when the project sets one. Stores from before
            // it wrote `weight` on every project, 1.0 for "inherit", so there a 1.0 means
            // unset and anything else is the project's own.
            weight: r.f32("own_weight").or_else(|| {
                r.f32("weight").filter(|w| *w != Self::NEUTRAL_WEIGHT)
            }),
            review_every_days: r.u32("review_every_days"),
            reviewed_at: r.timestamp("reviewed_at"),
            deleted_at: r.timestamp("deleted_at"),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        w.set_string("name", was.map(|b| b.name.as_str()), &self.name)?;
        w.set_opt_str("parent_id", was.map(|b| b.parent_id.as_ref()), self.parent_id.as_ref())?;
        w.set_opt_str("color", was.map(|b| b.color.as_ref()), self.color.as_ref())?;
        w.set_opt_str("emoji", was.map(|b| b.emoji.as_ref()), self.emoji.as_ref())?;
        write_custom(w, was.map(|b| &b.custom), &self.custom)?;
        w.set_str("order", was.map(|b| &b.order), &self.order)?;
        w.set_bool("archived", was.map(|b| b.archived), self.archived)?;
        w.set_bool("is_inbox", was.map(|b| b.is_inbox), self.is_inbox)?;
        if was.map(|b| b.weight) != Some(self.weight) {
            match self.weight {
                Some(weight) => w.set_f32("own_weight", None, weight)?,
                None => w.clear("own_weight")?,
            }
            // The legacy key would otherwise go on overriding an inherited weight.
            w.clear("weight")?;
        }
        w.set_opt_u32("review_every_days", was.map(|b| b.review_every_days), self.review_every_days)?;
        w.set_opt_time("reviewed_at", was.map(|b| b.reviewed_at.as_ref()), self.reviewed_at.as_ref())?;
        w.set_opt_time("deleted_at", was.map(|b| b.deleted_at.as_ref()), self.deleted_at.as_ref())
    }
}

impl Record for Label {
    const DOMAIN: Domain = Domain::Core;
    const COLLECTION: &'static str = "labels";
    type Key = LabelId;

    fn key(&self) -> LabelId {
        self.id
    }

    fn key_string(key: &LabelId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<LabelId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, id: LabelId) -> Option<Self> {
        Some(Self {
            id,
            name: r.string("name").unwrap_or_default(),
            color: r.string("color"),
            order: r.parsed("order")?,
            deleted_at: r.timestamp("deleted_at"),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        w.set_string("name", was.map(|b| b.name.as_str()), &self.name)?;
        w.set_opt_str("color", was.map(|b| b.color.as_ref()), self.color.as_ref())?;
        w.set_str("order", was.map(|b| &b.order), &self.order)?;
        w.set_opt_time("deleted_at", was.map(|b| b.deleted_at.as_ref()), self.deleted_at.as_ref())
    }
}

impl Record for Section {
    const DOMAIN: Domain = Domain::Core;
    const COLLECTION: &'static str = crate::doc::SECTIONS;
    type Key = SectionId;

    fn key(&self) -> SectionId {
        self.id
    }

    fn key_string(key: &SectionId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<SectionId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, id: SectionId) -> Option<Self> {
        Some(Self {
            id,
            // A section of no project heads nothing anywhere.
            project_id: r.parsed("project_id")?,
            name: r.string("name").unwrap_or_default(),
            order: r.parsed("order")?,
            deleted_at: r.timestamp("deleted_at"),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        w.set_str("project_id", was.map(|b| &b.project_id), &self.project_id)?;
        w.set_string("name", was.map(|b| b.name.as_str()), &self.name)?;
        w.set_str("order", was.map(|b| &b.order), &self.order)?;
        w.set_opt_time("deleted_at", was.map(|b| b.deleted_at.as_ref()), self.deleted_at.as_ref())
    }
}

impl Record for Template {
    const DOMAIN: Domain = Domain::Core;
    const COLLECTION: &'static str = crate::doc::TEMPLATES;
    type Key = TemplateId;

    fn key(&self) -> TemplateId {
        self.id
    }

    fn key_string(key: &TemplateId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<TemplateId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, id: TemplateId) -> Option<Self> {
        let contents = r.string("contents").unwrap_or_default();
        Some(Self {
            id,
            name: r.string("name").unwrap_or_default(),
            about: crate::export::template_about(&contents),
            contents,
            deleted_at: r.timestamp("deleted_at"),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        w.set_string("name", was.map(|b| b.name.as_str()), &self.name)?;
        // One plain value and never a text: two templates saved at once would merge into neither.
        w.set_string("contents", was.map(|b| b.contents.as_str()), &self.contents)?;
        w.set_opt_time("deleted_at", was.map(|b| b.deleted_at.as_ref()), self.deleted_at.as_ref())
    }
}

/// What a key of a calendar that names a set it is in starts with, the set's name folded after it.
const SET: &str = "set:";

/// Not [`INLINE`](Record::INLINE), though two devices make one alike: its identifier is worked out from
/// what it is fetched from, so its map is made by a change both make ([`crate::doc`]'s `Alike`).
impl Record for Calendar {
    const DOMAIN: Domain = Domain::Core;
    const COLLECTION: &'static str = crate::doc::CALENDARS;
    type Key = CalendarId;

    fn key(&self) -> CalendarId {
        self.id
    }

    fn key_string(key: &CalendarId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<CalendarId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, id: CalendarId) -> Option<Self> {
        Some(Self {
            id,
            provider: ExternalProvider::read(r.string("provider").as_deref()),
            name: r.string("name").unwrap_or_default(),
            zone: r.string("zone").map(TzName::new),
            color: r.string("color"),
            hidden: r.bool("hidden").unwrap_or(false),
            sets: r.strings_under(SET).collect(),
            deleted_at: r.timestamp("deleted_at"),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        w.set_string("provider", was.map(|b| b.provider.word()), self.provider.word())?;
        w.set_string("name", was.map(|b| b.name.as_str()), &self.name)?;
        w.set_opt_str("zone", was.map(|b| b.zone.as_ref()), self.zone.as_ref())?;
        w.set_opt_str("color", was.map(|b| b.color.as_ref()), self.color.as_ref())?;
        w.set_bool("hidden", was.map(|b| b.hidden), self.hidden)?;
        // A key for each, so two devices each putting it in one leave it in both.
        let folded = |c: &Self| c.sets.iter().map(|set| (lumenna_core::custom::folded(set), set.clone())).collect::<std::collections::BTreeMap<_, _>>();
        let (had, has) = (was.map(folded).unwrap_or_default(), folded(self));
        for name in had.keys().filter(|name| !has.contains_key(*name)) {
            w.clear(&format!("{SET}{name}"))?;
        }
        for (name, set) in has.iter().filter(|(name, set)| had.get(*name) != Some(*set)) {
            w.set_string(&format!("{SET}{name}"), None, set)?;
        }
        w.set_opt_time("deleted_at", was.map(|b| b.deleted_at.as_ref()), self.deleted_at.as_ref())
    }
}

impl Record for SavedFilter {
    const DOMAIN: Domain = Domain::Core;
    const COLLECTION: &'static str = "filters";
    type Key = FilterId;

    fn key(&self) -> FilterId {
        self.id
    }

    fn key_string(key: &FilterId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<FilterId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, id: FilterId) -> Option<Self> {
        Some(Self {
            id,
            name: r.string("name").unwrap_or_default(),
            // Stored as text, never as a resolved date range: a filter saved as
            // "due before next Friday" must still mean that next month.
            query: r.string("query")?,
            order: r.parsed("order")?,
            color: r.string("color"),
            deleted_at: r.timestamp("deleted_at"),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        w.set_string("name", was.map(|b| b.name.as_str()), &self.name)?;
        w.set_string("query", was.map(|b| b.query.as_str()), &self.query)?;
        w.set_str("order", was.map(|b| &b.order), &self.order)?;
        w.set_opt_str("color", was.map(|b| b.color.as_ref()), self.color.as_ref())?;
        w.set_opt_time("deleted_at", was.map(|b| b.deleted_at.as_ref()), self.deleted_at.as_ref())
    }
}

// ---------------------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------------------

impl Record for BlockSeries {
    const DOMAIN: Domain = Domain::Blocks;
    const COLLECTION: &'static str = "series";
    type Key = SeriesId;

    fn text(&self) -> Option<(&str, &str)> {
        (!lumenna_core::external::holds(self.external.as_ref(), "notes")).then_some(("notes", &self.notes))
    }

    fn external(&self) -> Option<&ExternalRef> {
        self.external.as_ref()
    }

    fn key(&self) -> SeriesId {
        self.id
    }

    fn key_string(key: &SeriesId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<SeriesId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, id: SeriesId) -> Option<Self> {
        let kind = BlockKind::read(r.string("kind").as_deref());
        Some(Self {
            id,
            title: r.string("title").unwrap_or_default(),
            notes: r.text("notes"),
            kind,
            flags: r.map("flags").map_or_else(|| kind.default_flags(), |f| read_flags(&f, kind)),
            start_time: r.parsed("start_time")?,
            // Duration, not end time. Zero is not a block.
            duration_mins: r.u32("duration_mins").filter(|d| *d > 0)?,
            min_duration_mins: r.u32("min_duration_mins"),
            days: r.u32("days").filter(|d| *d > 0),
            day_mins: r.u32("day_mins"),
            location: r.string("location"),
            travel_mins: r.u32("travel_mins"),
            link: r.string("link"),
            start_date: r.parsed("start_date")?,
            end_date: r.parsed("end_date"),
            rrule: r.string("rrule"),
            timezone: r.string("timezone").map(TzName::new),
            color: r.string("color"),
            emoji: r.string("emoji"),
            custom: read_custom(r),
            task_filter: r.string("task_filter"),
            hours: r.parsed("hours"),
            external: r.map("external").and_then(|e| read_external(&e)),
            deleted_at: r.timestamp("deleted_at"),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        w.set_string("title", was.map(|b| b.title.as_str()), &self.title)?;
        write_notes(w, was.map(|b| b.notes.as_str()), &self.notes, self.external.as_ref())?;
        w.set_string("kind", was.map(|b| b.kind.word()), self.kind.word())?;
        if was.map(|b| b.flags) != Some(self.flags) {
            let mut flags = w.map("flags")?;
            write_flags(&mut flags, &self.flags)?;
        }
        w.set_str("start_time", was.map(|b| &b.start_time), &self.start_time)?;
        w.set_int(
            "duration_mins",
            was.map(|b| i64::from(b.duration_mins)),
            i64::from(self.duration_mins),
        )?;
        w.set_opt_u32(
            "min_duration_mins",
            was.map(|b| b.min_duration_mins),
            self.min_duration_mins,
        )?;
        w.set_opt_u32("days", was.map(|b| b.days), self.days)?;
        w.set_opt_u32("day_mins", was.map(|b| b.day_mins), self.day_mins)?;
        w.set_opt_str("location", was.map(|b| b.location.as_ref()), self.location.as_ref())?;
        w.set_opt_u32("travel_mins", was.map(|b| b.travel_mins), self.travel_mins)?;
        w.set_opt_str("link", was.map(|b| b.link.as_ref()), self.link.as_ref())?;
        w.set_str("start_date", was.map(|b| &b.start_date), &self.start_date)?;
        w.set_opt_str("end_date", was.map(|b| b.end_date.as_ref()), self.end_date.as_ref())?;
        w.set_opt_str("rrule", was.map(|b| b.rrule.as_ref()), self.rrule.as_ref())?;
        w.set_opt_str("timezone", was.map(|b| b.timezone.as_ref()), self.timezone.as_ref())?;
        w.set_opt_str("color", was.map(|b| b.color.as_ref()), self.color.as_ref())?;
        w.set_opt_str("emoji", was.map(|b| b.emoji.as_ref()), self.emoji.as_ref())?;
        write_custom(w, was.map(|b| &b.custom), &self.custom)?;
        w.set_opt_str(
            "task_filter",
            was.map(|b| b.task_filter.as_ref()),
            self.task_filter.as_ref(),
        )?;
        w.set_opt_str("hours", was.map(|b| b.hours.as_ref()), self.hours.as_ref())?;
        w.set_nested(
            "external",
            was.map(|b| b.external.as_ref()),
            self.external.as_ref(),
        )?;
        w.set_opt_time("deleted_at", was.map(|b| b.deleted_at.as_ref()), self.deleted_at.as_ref())
    }
}

impl Record for BlockException {
    const DOMAIN: Domain = Domain::Blocks;
    const COLLECTION: &'static str = "exceptions";
    // Keyed by series and date, which any device editing that occurrence arrives at.
    const INLINE: bool = true;
    type Key = (SeriesId, civil::Date);

    fn key(&self) -> Self::Key {
        (self.series_id, self.original_date)
    }

    fn key_string(key: &Self::Key) -> String {
        format!("{}@{}", key.0, date_key(key.1))
    }

    fn parse_key(text: &str) -> Option<Self::Key> {
        let (id, date) = split_occurrence_key(text)?;
        Some((id.parse().ok()?, date))
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, key: Self::Key) -> Option<Self> {
        let action = if r.string("action").as_deref() == Some("cancelled") {
            ExceptionAction::Cancelled
        } else {
            ExceptionAction::Modified(DayChange {
                start_time: r.parsed("start_time"),
                duration_mins: r.u32("duration_mins"),
                title: r.string("title"),
                kind: r.string("kind").map(|k| BlockKind::read(Some(&k))),
                flags: r.map("flags").map(|f| read_flags(&f, BlockKind::read(r.string("kind").as_deref()))),
                location: r.string("location"),
                travel_mins: r.u32("travel_mins"),
                link: r.string("link"),
            })
        };
        Some(Self { series_id: key.0, original_date: key.1, action })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        if was.map(|b| &b.action) == Some(&self.action) {
            return Ok(());
        }
        match &self.action {
            ExceptionAction::Cancelled => {
                w.set_string("action", None, "cancelled")?;
                for key in ["start_time", "duration_mins", "title", "kind", "flags", "location", "travel_mins", "link"] {
                    w.clear(key)?;
                }
            }
            ExceptionAction::Modified(change) => {
                // Field by field against what was there, so that two devices changing
                // different things about one occurrence both keep their change.
                let before = was.and_then(BlockException::change);
                w.set_string("action", before.map(|_| "modified"), "modified")?;
                w.set_opt_str("start_time", before.map(|b| b.start_time.as_ref()), change.start_time.as_ref())?;
                w.set_opt_u32("duration_mins", before.map(|b| b.duration_mins), change.duration_mins)?;
                w.set_opt_str("title", before.map(|b| b.title.as_ref()), change.title.as_ref())?;
                if before.map(|b| b.kind) != Some(change.kind) {
                    match change.kind {
                        Some(k) => w.set_string("kind", None, k.word())?,
                        None => w.clear("kind")?,
                    }
                }
                if before.map(|b| b.flags) != Some(change.flags) {
                    match &change.flags {
                        Some(f) => {
                            let mut nested = w.map("flags")?;
                            write_flags(&mut nested, f)?;
                        }
                        None => w.clear("flags")?,
                    }
                }
                w.set_opt_str("location", before.map(|b| b.location.as_ref()), change.location.as_ref())?;
                w.set_opt_u32("travel_mins", before.map(|b| b.travel_mins), change.travel_mins)?;
                w.set_opt_str("link", before.map(|b| b.link.as_ref()), change.link.as_ref())?;
            }
        }
        Ok(())
    }
}

impl Record for BlockAssignment {
    const DOMAIN: Domain = Domain::Blocks;
    const COLLECTION: &'static str = "assignments";
    type Key = AssignmentId;

    fn key(&self) -> AssignmentId {
        self.id
    }

    fn key_string(key: &AssignmentId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<AssignmentId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, id: AssignmentId) -> Option<Self> {
        Some(Self {
            id,
            block_ref: r.map("block").and_then(|b| read_block_ref(&b))?,
            task_id: r.parsed("task_id")?,
            planned_mins: r.u32("planned_mins"),
            accumulated_mins: r.u32("accumulated_mins").unwrap_or(0),
            extra_secs: extra_secs(r),
            running_since: r.timestamp("running_since"),
            status: AssignmentStatus::read(r.string("status").as_deref()),
            order: r.parsed("order")?,
            created_at: r.timestamp("created_at")?,
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        w.set_nested(
            "block",
            was.map(|b| Some(&b.block_ref)),
            Some(&self.block_ref),
        )?;
        w.set_str("task_id", was.map(|b| &b.task_id), &self.task_id)?;
        w.set_opt_u32("planned_mins", was.map(|b| b.planned_mins), self.planned_mins)?;
        w.set_int(
            "accumulated_mins",
            was.map(|b| i64::from(b.accumulated_mins)),
            i64::from(self.accumulated_mins),
        )?;
        w.set_int(
            "accumulated_secs",
            was.map(|b| i64::try_from(b.logged_secs()).unwrap_or(i64::MAX)),
            i64::try_from(self.logged_secs()).unwrap_or(i64::MAX),
        )?;
        w.set_opt_time(
            "running_since",
            was.map(|b| b.running_since.as_ref()),
            self.running_since.as_ref(),
        )?;
        w.set_string("status", was.map(|b| b.status.word()), self.status.word())?;
        w.set_str("order", was.map(|b| &b.order), &self.order)?;
        w.set_time("created_at", was.map(|b| &b.created_at), &self.created_at)
    }
}

// ---------------------------------------------------------------------------------------
// Reminders
// ---------------------------------------------------------------------------------------

impl Record for Reminder {
    const DOMAIN: Domain = Domain::Core;
    const COLLECTION: &'static str = "reminders";
    type Key = ReminderId;

    fn key(&self) -> ReminderId {
        self.id
    }

    fn key_string(key: &ReminderId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<ReminderId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, id: ReminderId) -> Option<Self> {
        let target = match r.string("target_kind").as_deref() {
            Some("task") => ReminderTarget::Task(r.parsed("target_id")?),
            Some("block") => ReminderTarget::Block(r.parsed("target_id")?),
            _ => return None,
        };
        let trigger = r.map("trigger").and_then(|t| read_trigger(&t))?;
        // An anchor that cannot apply to its target means a writer that was wrong,
        // and there is no sound way to guess which half it meant.
        if !trigger.anchor.applies_to(&target) {
            return None;
        }
        Some(Self {
            id,
            target,
            trigger,
            delivery: r.map("delivery").map_or(Delivery::AllDevices, |d| read_delivery(&d)),
            deleted_at: r.timestamp("deleted_at"),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        let (kind, id) = match self.target {
            ReminderTarget::Task(id) => ("task", id.to_string()),
            ReminderTarget::Block(id) => ("block", id.to_string()),
            ReminderTarget::Day => ("day", String::new()),
        };
        // Only what changed, as every field: rewritten on every edit, these won against a
        // concurrent edit elsewhere for no reason.
        let was_target = was.map(|b| match b.target {
            ReminderTarget::Task(id) => ("task", id.to_string()),
            ReminderTarget::Block(id) => ("block", id.to_string()),
            ReminderTarget::Day => ("day", String::new()),
        });
        w.set_string("target_kind", was_target.as_ref().map(|(kind, _)| *kind), kind)?;
        w.set_string("target_id", was_target.as_ref().map(|(_, id)| id.as_str()), &id)?;
        w.set_nested(
            "trigger",
            was.map(|b| Some(&b.trigger)),
            Some(&self.trigger),
        )?;
        w.set_nested(
            "delivery",
            was.map(|b| Some(&b.delivery)),
            Some(&self.delivery),
        )?;
        w.set_opt_time("deleted_at", was.map(|b| b.deleted_at.as_ref()), self.deleted_at.as_ref())
    }
}

impl Record for ReminderAck {
    const DOMAIN: Domain = Domain::Core;
    const COLLECTION: &'static str = "acks";
    // Keyed by reminder and date, which every device that dismisses that firing arrives at.
    const INLINE: bool = true;
    type Key = (ReminderId, civil::Date);

    fn key(&self) -> Self::Key {
        (self.reminder_id, self.occurrence_date)
    }

    fn key_string(key: &Self::Key) -> String {
        format!("{}@{}", key.0, date_key(key.1))
    }

    fn parse_key(text: &str) -> Option<Self::Key> {
        let (id, date) = split_occurrence_key(text)?;
        Some((id.parse().ok()?, date))
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, key: Self::Key) -> Option<Self> {
        let action = match r.string("action").as_deref() {
            Some("snoozed") => ReminderAction::Snoozed { until: r.parsed("until")? },
            Some("dismissed") => ReminderAction::Dismissed,
            _ => return None,
        };
        Some(Self {
            reminder_id: key.0,
            occurrence_date: key.1,
            action,
            acked_at: r.timestamp("acked_at")?,
            acked_by: r.parsed("acked_by")?,
            target: match r.string("target_kind").as_deref() {
                Some("task") => r.parsed("target_id").map(ReminderTarget::Task),
                Some("block") => r.parsed("target_id").map(ReminderTarget::Block),
                Some("day") => Some(ReminderTarget::Day),
                _ => None,
            },
            set_for: r.parsed("set_for").map(|clock| SetFor { clock, zone: r.string("set_for_zone").map(TzName::new) }),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        if was.map(|b| &b.action) != Some(&self.action) {
            match &self.action {
                ReminderAction::Dismissed => {
                    w.set_string("action", None, "dismissed")?;
                    w.clear("until")?;
                }
                ReminderAction::Snoozed { until } => {
                    w.set_string("action", None, "snoozed")?;
                    w.set_str("until", None, until)?;
                }
            }
        }
        w.set_time("acked_at", was.map(|b| &b.acked_at), &self.acked_at)?;
        w.set_str("acked_by", was.map(|b| &b.acked_by), &self.acked_by)?;
        let target = |ack: &Self| {
            ack.target.map(|target| match target {
                ReminderTarget::Task(id) => ("task", id.to_string()),
                ReminderTarget::Block(id) => ("block", id.to_string()),
                ReminderTarget::Day => ("day", String::new()),
            })
        };
        let (was_target, target) = (was.map(target), target(self));
        if was_target.as_ref() != Some(&target)
            && let Some((kind, id)) = &target
        {
            w.set_string("target_kind", None, kind)?;
            w.set_string("target_id", None, id)?;
        }
        let was = was.map(|b| b.set_for.as_ref());
        w.set_opt_str("set_for", was.map(|set| set.map(|set| &set.clock)), self.set_for.as_ref().map(|set| &set.clock))?;
        let zone = |set: Option<&SetFor>| set.and_then(|set| set.zone.clone());
        w.set_opt_str("set_for_zone", was.map(zone).as_ref().map(Option::as_ref), zone(self.set_for.as_ref()).as_ref())
    }
}

// ---------------------------------------------------------------------------------------
// Device
// ---------------------------------------------------------------------------------------

impl Record for Device {
    const DOMAIN: Domain = Domain::Devices;
    const COLLECTION: &'static str = "devices";
    // Keyed by the device's public key, which both sides of a pairing write.
    const INLINE: bool = true;
    type Key = NodeId;

    fn key(&self) -> NodeId {
        self.node_id
    }

    fn key_string(key: &NodeId) -> String {
        key.to_string()
    }

    fn parse_key(text: &str) -> Option<NodeId> {
        text.parse().ok()
    }

    fn hydrate<D: ReadDoc>(r: &Reader<'_, D>, node_id: NodeId) -> Option<Self> {
        Some(Self {
            node_id,
            name: r.string("name").unwrap_or_default(),
            platform: r.string("platform").unwrap_or_default(),
            paired_at: r.timestamp("paired_at")?,
            last_seen: r.timestamp("last_seen")?,
            schema: r.u32("schema").unwrap_or(0),
            accounts: r.string("accounts").map(|names| names.lines().map(str::to_owned).collect()).unwrap_or_default(),
        })
    }

    fn write<T: Transactable>(&self, w: &mut Writer<'_, T>, was: Option<&Self>) -> Result<()> {
        w.set_string("name", was.map(|b| b.name.as_str()), &self.name)?;
        w.set_string("platform", was.map(|b| b.platform.as_str()), &self.platform)?;
        w.set_time("paired_at", was.map(|b| &b.paired_at), &self.paired_at)?;
        w.set_time("last_seen", was.map(|b| &b.last_seen), &self.last_seen)?;
        w.set_int("schema", was.map(|b| i64::from(b.schema)), i64::from(self.schema))?;
        // A line each in one value: the device that writes it is the only one that does.
        if was.is_none() && self.accounts.is_empty() {
            // Nor is it said to have none by the device that pairs with it.
            return Ok(());
        }
        let accounts = |device: &Self| device.accounts.join("\n");
        w.set_string("accounts", was.map(accounts).as_deref(), &accounts(self))
    }
}

// ---------------------------------------------------------------------------------------
// Settings — a singleton, not a collection.
// ---------------------------------------------------------------------------------------

/// Reads settings, falling back field by field to the defaults.
///
/// Never fails and never skips: an unreadable setting is one preference reverting, which is
/// annoying, whereas refusing the whole record would silently reset all of them at once.
pub(crate) fn read_settings<D: ReadDoc>(r: &Reader<'_, D>) -> Settings {
    let defaults = Settings::default();
    // An absent key means the setting was never written, so the default applies. A key
    // holding an empty map means the user emptied the list, which is a different thing and
    // must survive a reload.
    let triggers = |key: &str, default: &[Trigger]| -> Vec<Trigger> {
        r.map(key).map_or_else(|| default.to_vec(), |list| {
            let mut keys = list.keys();
            keys.sort();
            keys.iter().filter_map(|k| list.map(k)).filter_map(|t| read_trigger(&t)).collect()
        })
    };
    // One no build of ours lays a page out by is passed over.
    let whole = |key: &str, taken: &std::ops::RangeInclusive<u32>| r.int(key).and_then(|n| u32::try_from(n).ok()).filter(|n| taken.contains(n));
    let task_reminders = triggers("default_task_reminders", &defaults.default_task_reminders);
    let block_reminders = triggers("default_block_reminders", &defaults.default_block_reminders);
    Settings {
        cascade_complete_subtasks: r
            .bool("cascade_complete_subtasks")
            .unwrap_or(defaults.cascade_complete_subtasks),
        show_completed_subtasks: r.bool("show_completed_subtasks").unwrap_or(defaults.show_completed_subtasks),
        verbosity: Verbosity::read(r.string("verbosity").as_deref()),
        default_task_reminders: task_reminders,
        default_block_reminders: block_reminders,
        all_day_reminder_hour: r
            .parsed("all_day_reminder_hour")
            .unwrap_or(defaults.all_day_reminder_hour),
        day_window: (
            r.parsed("day_start").unwrap_or(defaults.day_window.0),
            r.parsed("day_end").unwrap_or(defaults.day_window.1),
        ),
        week_start: r
            .int("week_start")
            .and_then(|n| i8::try_from(n).ok())
            .and_then(|n| civil::Weekday::from_monday_zero_offset(n).ok())
            .unwrap_or(defaults.week_start),
        week_numbers: r.bool("week_numbers").unwrap_or(defaults.week_numbers),
        period: r.string("period").and_then(|word| lumenna_core::period::Period::read(&word)).unwrap_or(defaults.period),
        braille: lumenna_core::model::BraillePage {
            cells: whole("braille_cells", &lumenna_core::model::BraillePage::CELLS).unwrap_or(defaults.braille.cells),
            lines: whole("braille_lines", &lumenna_core::model::BraillePage::LINES).unwrap_or(defaults.braille.lines),
            contracted: r.bool("braille_contracted").unwrap_or(defaults.braille.contracted),
        },
        drawing: r.string("drawing").and_then(|word| lumenna_core::model::Drawn::read(&word)).unwrap_or(defaults.drawing),
        task_order: match r.string("task_order").as_deref() {
            Some("added") => lumenna_core::filter::Sort::Added,
            _ => lumenna_core::filter::Sort::Urgency,
        },
        urgency: {
            // A weight each, so two devices changing different ones both keep theirs.
            let d = defaults.urgency;
            let w = |key: &str, default: f32| r.f32(&format!("urgency_{key}")).unwrap_or(default);
            Coefficients {
                due: w("due", d.due),
                priority: [w("p1", d.priority[0]), w("p2", d.priority[1]), w("p3", d.priority[2]), w("p4", d.priority[3])],
                age: w("age", d.age),
                started: w("started", d.started),
                blocking: w("blocking", d.blocking),
                blocked: w("blocked", d.blocked),
                assigned_today: w("assigned_today", d.assigned_today),
            }
        },
        energy_capacity: r.u32("energy_capacity").filter(|m| *m > 0),
        energy_today: r.parsed("energy_today"),
        best_hours: r.parsed("best_hours"),
        worst_hours: r.parsed("worst_hours"),
        energy_check_in: r.parsed("energy_check_in"),
        briefing: r.parsed("briefing"),
    }
}

/// Writes the settings that differ from `before`.
pub(crate) fn write_settings<T: Transactable>(
    w: &mut Writer<'_, T>,
    before: Option<&Settings>,
    now: &Settings,
) -> Result<()> {
    w.set_bool(
        "cascade_complete_subtasks",
        before.map(|b| b.cascade_complete_subtasks),
        now.cascade_complete_subtasks,
    )?;
    w.set_bool("show_completed_subtasks", before.map(|b| b.show_completed_subtasks), now.show_completed_subtasks)?;
    w.set_string("verbosity", before.map(|b| b.verbosity.word()), now.verbosity.word())?;
    write_triggers(
        w,
        "default_task_reminders",
        before.map(|b| b.default_task_reminders.as_slice()),
        &now.default_task_reminders,
    )?;
    write_triggers(
        w,
        "default_block_reminders",
        before.map(|b| b.default_block_reminders.as_slice()),
        &now.default_block_reminders,
    )?;
    w.set_str(
        "all_day_reminder_hour",
        before.map(|b| &b.all_day_reminder_hour),
        &now.all_day_reminder_hour,
    )?;
    w.set_str("day_start", before.map(|b| &b.day_window.0), &now.day_window.0)?;
    w.set_str("day_end", before.map(|b| &b.day_window.1), &now.day_window.1)?;
    w.set_int(
        "week_start",
        before.map(|b| i64::from(b.week_start.to_monday_zero_offset())),
        i64::from(now.week_start.to_monday_zero_offset()),
    )?;
    w.set_bool("week_numbers", before.map(|b| b.week_numbers), now.week_numbers)?;
    w.set_string("period", before.map(|b| b.period.as_str()), now.period.as_str())?;
    w.set_string("drawing", before.map(|b| b.drawing.as_str()), now.drawing.as_str())?;
    w.set_int("braille_cells", before.map(|b| i64::from(b.braille.cells)), i64::from(now.braille.cells))?;
    w.set_int("braille_lines", before.map(|b| i64::from(b.braille.lines)), i64::from(now.braille.lines))?;
    w.set_bool("braille_contracted", before.map(|b| b.braille.contracted), now.braille.contracted)?;
    let weights = |c: &Coefficients| {
        [
            ("due", c.due),
            ("p1", c.priority[0]),
            ("p2", c.priority[1]),
            ("p3", c.priority[2]),
            ("p4", c.priority[3]),
            ("age", c.age),
            ("started", c.started),
            ("blocking", c.blocking),
            ("blocked", c.blocked),
            ("assigned_today", c.assigned_today),
        ]
    };
    let order = |o: lumenna_core::filter::Sort| match o {
        lumenna_core::filter::Sort::Urgency => "urgency",
        lumenna_core::filter::Sort::Added => "added",
    };
    w.set_string("task_order", before.map(|b| order(b.task_order)), order(now.task_order))?;
    let was = before.map(|b| weights(&b.urgency));
    for (index, (key, value)) in weights(&now.urgency).into_iter().enumerate() {
        w.set_f32(&format!("urgency_{key}"), was.map(|was| was[index].1), value)?;
    }
    w.set_opt_u32("energy_capacity", before.map(|b| b.energy_capacity), now.energy_capacity)?;
    w.set_opt_str("energy_today", before.map(|b| b.energy_today.as_ref()), now.energy_today.as_ref())?;
    w.set_opt_str("best_hours", before.map(|b| b.best_hours.as_ref()), now.best_hours.as_ref())?;
    w.set_opt_str("worst_hours", before.map(|b| b.worst_hours.as_ref()), now.worst_hours.as_ref())?;
    w.set_opt_str("energy_check_in", before.map(|b| b.energy_check_in.as_ref()), now.energy_check_in.as_ref())?;
    w.set_opt_str("briefing", before.map(|b| b.briefing.as_ref()), now.briefing.as_ref())?;
    Ok(())
}

/// Writes a list of triggers as a map keyed by position.
///
/// A map rather than a list because the whole thing is replaced when it changes: these are
/// short preference lists edited in one screen, so preserving concurrent insertions into
/// them would be machinery serving nothing.
fn write_triggers<T: Transactable>(
    w: &mut Writer<'_, T>,
    key: &str,
    before: Option<&[Trigger]>,
    now: &[Trigger],
) -> Result<()> {
    if before == Some(now) {
        return Ok(());
    }
    w.clear(key)?;
    let mut list = w.map(key)?;
    for (index, trigger) in now.iter().enumerate() {
        let mut entry = list.map(&format!("{index:04}"))?;
        write_trigger(&mut entry, trigger)?;
    }
    Ok(())
}
