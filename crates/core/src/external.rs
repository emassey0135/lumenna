//! Records that come from somewhere else: a calendar, another task manager, an employer's tool.
//!
//! A source says what a few fields of a record are ([`Told::says`]) and nothing of the rest, which
//! stay the person's: an assignment's title and due date are the course's, its priority and its
//! sittings are not. A fetch ([`take_in`]) writes only what the source says otherwise than it did
//! at the last one, which [`ExternalRef::said`] keeps a short hash of, so what the person changed
//! since stands until the source itself moves on. Where the source is read and never written
//! ([`ExternalRef::read_only`]), a person's edit of a field it says is refused ([`refused`]): it
//! would be put back at the next fetch, and be wrong until then.
//!
//! **Two devices that fetch the same thing make one record.** Its identifier is worked out from the
//! source's own ([`task_id`], [`series_id`]), and the store makes a record of such an identifier by a
//! change every device makes alike (`crates/store/CLAUDE.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use jiff::{Timestamp, civil};
use uuid::Uuid;

use crate::edit::{Change, Edit, EditError, Transition};
use crate::id::{CalendarId, ProjectId, SectionId, SeriesId, TaskId};
use crate::model::{
    BlockException, BlockFlags, BlockKind, BlockSeries, DayChange, Due, ExceptionAction, ExternalProvider, ExternalRef,
    Priority, Project, Section, Start, Task, TzName,
};
use crate::snapshot::Snapshot;
use crate::state::Facts;

/// One place records are read from: a calendar, a feed, an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The system it is.
    pub provider: ExternalProvider,
    /// Which of that system's, the same on every device: a calendar's own identifier, a feed's.
    /// Never its address, which can be a secret, since every device and backup holds it.
    pub id: String,
    /// Whether it is read and never written, so that what it says is not the person's to change.
    pub read_only: bool,
}

/// A record as a source has it.
#[derive(Debug, Clone)]
pub struct Told<R> {
    /// The source's own identifier for it.
    pub external_id: String,
    /// The record, whole: what it is made as where it is new. Its identifier and its
    /// [`ExternalRef`] are given it here.
    pub record: R,
    /// The fields the source says, by name, whether or not it has anything in them.
    pub says: &'static [&'static str],
    /// The days of a repeating block it says are otherwise.
    pub days: BTreeMap<civil::Date, ExceptionAction>,
}

/// What a source held when it was asked.
#[derive(Debug, Clone)]
pub struct Fetched {
    /// Where from.
    pub source: Source,
    /// Projects to make where they are not here yet, under identifiers from [`project_id`]. The
    /// person's from then on, name and all.
    pub projects: Vec<Project>,
    /// Sections, as [`projects`](Self::projects).
    pub sections: Vec<Section>,
    /// Tasks.
    pub tasks: Vec<Told<Task>>,
    /// Blocks.
    pub blocks: Vec<Told<BlockSeries>>,
    /// The days it was asked for whole, if any: what it had there and no longer has is gone from
    /// it. Outside them, a record it does not mention is one it was not asked about.
    pub whole: Option<RangeInclusive<civil::Date>>,
}

/// An identifier worked out from a source's own: the same on every device, and for ever. Calendars
/// name an event alike whichever of them it is read from (an iCalendar UID is one name anywhere),
/// so a meeting in two of them is one block.
fn derived(kind: &str, provider: ExternalProvider, external_id: &str) -> Uuid {
    let space = match provider {
        ExternalProvider::Device | ExternalProvider::CalDav | ExternalProvider::Google | ExternalProvider::Microsoft | ExternalProvider::IcsUrl => "icalendar",
    };
    Uuid::new_v5(&Uuid::NAMESPACE_OID, format!("lumenna\0{kind}\0{space}\0{external_id}").as_bytes())
}

/// The identifier of the `kind` ("task", "project") that a file `system` exported calls `key`: its own
/// identifier there, or, where the file gives none, where it stands and what it is called. The same on
/// every device and at every import of the file, and for ever, so that a file read again makes nothing
/// twice. Unlike what a source fetched makes, the record is the person's from then on, with no
/// [`ExternalRef`].
#[must_use]
pub fn file_id(kind: &str, system: &str, key: &str) -> Uuid {
    Uuid::new_v5(&Uuid::NAMESPACE_OID, format!("lumenna\0{kind}\0file:{system}\0{key}").as_bytes())
}

/// The task `external_id` of `provider` is.
#[must_use]
pub fn task_id(provider: ExternalProvider, external_id: &str) -> TaskId {
    TaskId::from_uuid(derived("task", provider, external_id))
}

/// The block `external_id` of `provider` is.
#[must_use]
pub fn series_id(provider: ExternalProvider, external_id: &str) -> SeriesId {
    SeriesId::from_uuid(derived("series", provider, external_id))
}

/// The project `external_id` of `provider` is: a course, a list.
#[must_use]
pub fn project_id(provider: ExternalProvider, external_id: &str) -> ProjectId {
    ProjectId::from_uuid(derived("project", provider, external_id))
}

/// The calendar fetched as `kind` ("ics", "caldav") from `address` is: the same on every device that
/// follows it, and nothing of the address to be read back from it, since that can be a secret.
/// **Frozen**, as every identifier worked out is.
#[must_use]
pub fn calendar_id(kind: &str, address: &str) -> CalendarId {
    CalendarId::from_uuid(Uuid::new_v5(&Uuid::NAMESPACE_OID, format!("lumenna\0calendar\0{kind}\0{address}").as_bytes()))
}

/// The section `external_id` of `provider` is.
#[must_use]
pub fn section_id(provider: ExternalProvider, external_id: &str) -> SectionId {
    SectionId::from_uuid(derived("section", provider, external_id))
}

/// Whether an identifier was worked out from a source's, rather than made by a device.
#[must_use]
pub fn is_derived(id: &Uuid) -> bool {
    id.get_version_num() == 5
}

/// A value as text, for telling whether a source says the same as before. **Frozen**: every device
/// compares what another kept, so one written otherwise would read as the source having moved on.
trait Said {
    fn said(&self) -> String;
}

macro_rules! said_as_shown {
    ($($type:ty),*) => {
        $(impl Said for $type {
            fn said(&self) -> String {
                self.to_string()
            }
        })*
    };
}

said_as_shown!(String, bool, u32, civil::Date, civil::Time, TzName, Start, TaskId, ProjectId, SectionId, crate::id::LabelId);

impl Said for Priority {
    fn said(&self) -> String {
        self.as_u8().to_string()
    }
}

impl Said for BlockKind {
    fn said(&self) -> String {
        self.abbreviation().to_owned()
    }
}

impl Said for BlockFlags {
    fn said(&self) -> String {
        format!("{} {} {}", self.accepts_tasks, self.counts_capacity, self.anchored)
    }
}

/// Nothing is said as nothing at all, so a field gone empty is unlike any it could hold.
impl<T: Said> Said for Option<T> {
    fn said(&self) -> String {
        self.as_ref().map_or_else(String::new, |value| format!("={}", value.said()))
    }
}

impl<T: Said> Said for BTreeSet<T> {
    fn said(&self) -> String {
        self.iter().map(Said::said).collect::<Vec<_>>().join(" ")
    }
}

impl Said for Due {
    fn said(&self) -> String {
        let (rule, from_done) = self.recurrence.as_ref().map(|r| (r.rrule.clone(), r.from_completion)).unzip();
        [self.date.said(), self.time.said(), self.timezone.said(), rule.said(), from_done.said()].join(" ")
    }
}

impl Said for ExceptionAction {
    fn said(&self) -> String {
        match self {
            Self::Cancelled => "cancelled".to_owned(),
            Self::Modified(change) => [
                change.start_time.said(),
                change.duration_mins.said(),
                change.title.said(),
                change.kind.said(),
                change.flags.said(),
                change.location.said(),
                change.travel_mins.said(),
                change.link.said(),
            ]
            .join("\0"),
        }
    }
}

/// Where [`ExternalRef::said`] keeps the notes a source gave, whole, where they are the person's to change too:
/// what it gives next is then put in beside what the person did to them ([`retold`]).
pub const NOTES_SAID: &str = "notes:text";

/// The notes `record` was told, to keep, where its source says them and is not only read.
fn notes_said<R: Sourced>(record: &R, says: &[&str], read_only: bool) -> Option<(String, String)> {
    let field = R::FIELDS.iter().find(|field| field.name == "notes").filter(|field| !read_only && says.contains(&field.name))?;
    Some((NOTES_SAID.to_owned(), (field.said)(record)))
}

/// What the source of `external` last said its notes are, where the person may change them too.
#[must_use]
pub fn notes_of(external: Option<&ExternalRef>) -> Option<&str> {
    external?.said.get(NOTES_SAID).map(String::as_str)
}

/// What the source of a record that was `before` now gives as its notes in `after`, where that is not what it
/// gave before and the person may change them too: the store puts the change in beside what they did.
#[must_use]
pub fn retold<'a>(before: Option<&ExternalRef>, after: Option<&'a ExternalRef>) -> Option<&'a str> {
    let now = notes_of(after)?;
    (*before?.said.get("notes")? != hashed(now)).then_some(now)
}

/// Whether `notes` are what the source of `external` last gave, of which an older build kept only a hash.
#[must_use]
pub fn gave_notes(external: Option<&ExternalRef>, notes: &str) -> bool {
    external.and_then(|external| external.said.get("notes")).is_some_and(|said| *said == hashed(notes))
}

/// A short hash of what was said: FNV-1a, defined to the bit.
fn hashed(said: &str) -> String {
    let hash = said.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3));
    format!("{hash:016x}")
}

/// One field a source can say.
struct Field<R: 'static> {
    /// Its name, as [`ExternalRef::said`] keeps it.
    name: &'static str,
    /// What a person calls it.
    called: &'static str,
    said: fn(&R) -> String,
    take: fn(&mut R, &R),
}

/// A record a source can say things of.
trait Sourced: Clone + PartialEq + 'static {
    const FIELDS: &'static [Field<Self>];
    /// The field the person goes on from though a source, even one only read, says it, where that has
    /// become `after`'s: it stands as they have it until the source says something new.
    fn goes_on(&self, after: &Self) -> Option<&'static str>;
    fn external(&self) -> Option<&ExternalRef>;
    fn external_mut(&mut self) -> &mut Option<ExternalRef>;
    fn deleted(&mut self) -> &mut Option<Timestamp>;
}

macro_rules! sourced {
    ($type:ty, $goes_on:expr; $($field:ident = $called:literal),* $(,)?) => {
        impl Sourced for $type {
            const FIELDS: &'static [Field<Self>] = &[$(Field {
                name: stringify!($field),
                called: $called,
                said: |record| record.$field.said(),
                take: |record, told| record.$field = told.$field.clone(),
            }),*];

            fn goes_on(&self, after: &Self) -> Option<&'static str> {
                let goes_on: fn(&Self, &Self) -> Option<&'static str> = $goes_on;
                goes_on(self, after)
            }

            fn external(&self) -> Option<&ExternalRef> {
                self.external.as_ref()
            }

            fn external_mut(&mut self) -> &mut Option<ExternalRef> {
                &mut self.external
            }

            fn deleted(&mut self) -> &mut Option<Timestamp> {
                &mut self.deleted_at
            }
        }
    };
}

// Which time round of a repeating task is next is the person's, who does them, and nothing else of how
// it repeats.
sourced!(Task, |before, after| {
    let (before, after) = (before.due.as_ref()?, after.due.as_ref()?);
    (before.recurrence.is_some() && Due { date: after.date, ..before.clone() } == *after).then_some("due")
};
    title = "title",
    notes = "notes",
    parent_id = "parent task",
    project_id = "project",
    section_id = "section",
    priority = "priority",
    labels = "labels",
    depends = "tasks it waits for",
    due = "due date",
    start = "start date",
    deadline = "deadline",
    estimate_mins = "estimate",
);

// How long a meeting went on is the person's, who was there: of a repeating one, each day's
// (`day_refused`).
sourced!(BlockSeries, |before, _| (!before.is_recurring()).then_some("duration_mins");
    title = "title",
    notes = "notes",
    kind = "kind",
    flags = "settings",
    start_time = "time",
    duration_mins = "length",
    days = "number of days",
    start_date = "day",
    end_date = "last day",
    rrule = "repetition",
    timezone = "time zone",
    location = "place",
    link = "link",
);

/// Whether the source of `external` says what `field` is, and is only read. Whether that leaves
/// anything of it to the person is the record's to say ([`sets_of_task`], [`sets_of_block`]).
#[must_use]
pub fn holds(external: Option<&ExternalRef>, field: &str) -> bool {
    external.is_some_and(|external| external.read_only && !external.gone && external.said.contains_key(field))
}

/// Whether a person cannot change the field `name` of `record`: its source sets it, is only read, and
/// leaves nothing of it to them.
fn sets<R: Sourced>(record: &R, name: &str) -> bool {
    holds(record.external(), name) && record.goes_on(record) != Some(name)
}

/// Whether the source of `task`, only read, alone sets its field `name`.
#[must_use]
pub fn sets_of_task(task: &Task, name: &str) -> bool {
    sets(task, name)
}

/// Whether the source of `series`, only read, alone sets its field `name`.
#[must_use]
pub fn sets_of_block(series: &BlockSeries, name: &str) -> bool {
    sets(series, name)
}

/// What the source of `task` alone sets of it, as a person calls each: "title", "due date".
#[must_use]
pub fn held_of(task: &Task) -> Vec<&'static str> {
    Task::FIELDS.iter().filter(|field| sets(task, field.name)).map(|field| field.called).collect()
}

/// Whether the source of `series`, only read, is what has the day of `held` otherwise, so that a
/// person cannot put it back. Where all it says of the day is how long it goes on, one the person has
/// at another length is theirs.
#[must_use]
pub fn holds_day(series: &BlockSeries, held: &BlockException) -> bool {
    let external = series.external.as_ref();
    let key = day_key(held.original_date);
    let says = |field: &str| external.is_some_and(|external| external.said.contains_key(field));
    holds(external, &key)
        && external.and_then(|external| external.said.get(&key)).is_some_and(|said| {
            let (day, length) = said_of_day(said);
            let theirs = sources(&held.action, says);
            day == hashed(&theirs.said())
                && (theirs != ExceptionAction::Modified(DayChange::default()) || length == hashed(&length_of(&held.action).said()))
        })
}

/// How the day `date` of a repeating block is kept in [`ExternalRef::said`].
fn day_key(date: civil::Date) -> String {
    format!("on:{date}")
}

/// What `action` has of what the source of its block says ([`Told::says`]), but for how long it goes on,
/// which is kept apart: a source only read says that too, and the person may have it otherwise.
fn sources(action: &ExceptionAction, says: impl Fn(&str) -> bool) -> ExceptionAction {
    let ExceptionAction::Modified(change) = action else { return ExceptionAction::Cancelled };
    ExceptionAction::Modified(DayChange {
        start_time: change.start_time.filter(|_| says("start_time")),
        duration_mins: None,
        title: change.title.clone().filter(|_| says("title")),
        kind: change.kind.filter(|_| says("kind")),
        flags: change.flags.filter(|_| says("flags")),
        location: change.location.clone().filter(|_| says("location")),
        travel_mins: None,
        link: change.link.clone().filter(|_| says("link")),
    })
}

/// What a source says of one day, as [`ExternalRef::said`] keeps it: what it changes, then how long it
/// goes on, a hash of each.
fn day_said(action: &ExceptionAction, says: impl Fn(&str) -> bool) -> String {
    format!("{} {}", hashed(&sources(action, says).said()), hashed(&length_of(action).said()))
}

/// How long `action` has its day go on, where it says.
const fn length_of(action: &ExceptionAction) -> Option<u32> {
    match action {
        ExceptionAction::Cancelled => None,
        ExceptionAction::Modified(change) => change.duration_mins,
    }
}

/// [`day_said`]'s two hashes.
fn said_of_day(said: &str) -> (&str, &str) {
    said.split_once(' ').unwrap_or((said, ""))
}

/// `held` as it is once `told` is taken in, or none where that changes nothing.
fn settled<R: Sourced>(held: &R, told: &Told<R>, source: &Source, now: Timestamp) -> Option<R> {
    let was = held.external()?;
    // Another record altogether, as only two names made to clash could be.
    if was.external_id != told.external_id {
        return None;
    }
    let mut after = held.clone();
    // One the person has from another source, which goes on saying what it is until it no longer has it.
    if was.source != source.id && !was.gone {
        let also = after.external_mut().as_mut().is_some_and(|external| external.also.insert(source.id.clone()));
        return also.then_some(after);
    }
    if was.gone {
        *after.deleted() = None;
    } else if after.deleted().is_some() {
        // The person put it in the trash.
        return None;
    }
    let mut said = BTreeMap::new();
    for field in R::FIELDS.iter().filter(|field| told.says.contains(&field.name)) {
        let says = (field.said)(&told.record);
        let new = hashed(&says);
        let here = (field.said)(held);
        let take = match was.said.get(field.name) {
            Some(old) => *old != new || (source.read_only && held.goes_on(held) != Some(field.name) && here != says),
            // It said nothing of this until now: what the person has there stands, unless it is
            // the source's alone.
            None => source.read_only || here.is_empty(),
        };
        if take {
            (field.take)(&mut after, &told.record);
        }
        said.insert(field.name.to_owned(), new);
    }
    said.extend(notes_said(&told.record, told.says, source.read_only));
    said.extend(told.days.iter().map(|(date, action)| (day_key(*date), day_said(action, |field| told.says.contains(&field)))));
    let also = was.also.iter().filter(|also| **also != source.id).cloned().collect();
    let is = ExternalRef { source: source.id.clone(), also, said, gone: false, read_only: source.read_only, provider: source.provider, ..was.clone() };
    if *was != is {
        *after.external_mut() = Some(is);
    }
    if after == *held {
        return None;
    }
    if let Some(external) = after.external_mut() {
        external.last_synced = now;
    }
    Some(after)
}

/// `told` as a record of its own, new here.
fn made<R: Sourced>(told: &Told<R>, source: &Source, now: Timestamp) -> R {
    let mut record = told.record.clone();
    let fields = R::FIELDS.iter().filter(|field| told.says.contains(&field.name));
    let said = fields.map(|field| (field.name.to_owned(), hashed(&(field.said)(&told.record))));
    let days = told.days.iter().map(|(date, action)| (day_key(*date), day_said(action, |field| told.says.contains(&field))));
    *record.external_mut() = Some(ExternalRef {
        provider: source.provider,
        source: source.id.clone(),
        also: BTreeSet::new(),
        external_id: told.external_id.clone(),
        read_only: source.read_only,
        said: said.chain(days).chain(notes_said(&told.record, told.says, source.read_only)).collect(),
        gone: false,
        last_synced: now,
    });
    record
}

/// `held` once `source` no longer has it: in the trash where nothing else does, and none where it was
/// never that source's.
fn left<R: Sourced>(held: &R, source: &Source, now: Timestamp) -> Option<R> {
    let was = held.external().filter(|was| !was.gone && (was.source == source.id || was.also.contains(&source.id)))?;
    let mut after = held.clone();
    if after.deleted().is_some() {
        return None;
    }
    let mut also: BTreeSet<String> = was.also.iter().filter(|also| **also != source.id).cloned().collect();
    if was.source != source.id {
        *after.external_mut() = Some(ExternalRef { also, ..was.clone() });
        return Some(after);
    }
    // Another has it still, which says what it is from its next fetch on; a file it was opened from
    // says nothing more, and it is the person's.
    if let Some(next) = also.pop_first() {
        let read_only = was.read_only && next.parse::<CalendarId>().is_ok();
        *after.external_mut() = Some(ExternalRef { source: next, also, read_only, ..was.clone() });
        return Some(after);
    }
    let gone = ExternalRef { gone: true, last_synced: now, ..was.clone() };
    *after.deleted() = Some(now);
    *after.external_mut() = Some(gone);
    Some(after)
}

/// `now` with what `from` had and `to` has no more taken from it: an edit that took sources from a
/// record, done to it as it stands, whatever they have said of it since or another has it too. None
/// where that edit took none, or there is nothing left to take.
fn left_since<R: Sourced>(from: &R, to: &R, now: &R) -> Option<Option<R>> {
    let had = |record: &R| -> BTreeSet<String> {
        let external = record.external().filter(|external| !external.gone);
        external.into_iter().flat_map(|external| std::iter::once(&external.source).chain(&external.also)).cloned().collect()
    };
    let (before, after) = (had(from), had(to));
    if !after.is_subset(&before) || after == before {
        return None;
    }
    let (provider, at) = to.external().map(|external| (external.provider, external.last_synced))?;
    let sources = before.difference(&after).map(|id| Source { provider, id: id.clone(), read_only: false });
    Some(left_by_all(now, &sources.collect::<Vec<_>>(), at))
}

/// [`left_since`], of a task.
#[must_use]
pub fn task_left_since(from: &Task, to: &Task, now: &Task) -> Option<Option<Task>> {
    left_since(from, to, now)
}

/// [`left_since`], of a block.
#[must_use]
pub fn block_left_since(from: &BlockSeries, to: &BlockSeries, now: &BlockSeries) -> Option<Option<BlockSeries>> {
    left_since(from, to, now)
}

/// The block `external_id` that `source` said and now says is off, put in the trash, from where it
/// comes back if the source has it again; nothing where it is not here, is another source's, or is in
/// the trash already.
#[must_use]
pub fn called_off(snapshot: &Snapshot, source: &Source, external_id: &str, now: Timestamp) -> Edit {
    let held = snapshot.series.get(&series_id(source.provider, external_id));
    let Some((before, after)) = held.and_then(|held| Some((held.clone(), left(held, source, now)?))) else { return Edit::nothing() };
    Edit { description: format!("Deleted block {}", before.title), changes: vec![Change::Series(Box::new(Transition { before: Some(before), after: Some(after) }))] }
}

/// [`left`], of each of `sources`: one that two of them have goes with the second.
fn left_by_all<R: Sourced>(held: &R, sources: &[Source], now: Timestamp) -> Option<R> {
    sources.iter().fold(None, |after, source| left(after.as_ref().unwrap_or(held), source, now).or(after))
}

/// What becomes of everything `sources` said once the person has no more to do with them: their
/// blocks and their tasks not done go to the trash as gone from there, but what something else has too,
/// and come back if they are asked again.
#[must_use]
pub fn emptied(snapshot: &Snapshot, sources: &[Source], now: Timestamp) -> Vec<Change> {
    let facts = Facts::new(snapshot);
    let tasks = snapshot.tasks.values().filter(|task| !facts.is_completed(task)).filter_map(|task| {
        let after = left_by_all(task, sources, now)?;
        Some(Change::Task(Box::new(Transition { before: Some(task.clone()), after: Some(after) })))
    });
    let series = snapshot.series.values().filter_map(|series| {
        let after = left_by_all(series, sources, now)?;
        Some(Change::Series(Box::new(Transition { before: Some(series.clone()), after: Some(after) })))
    });
    tasks.chain(series).collect()
}

/// The identifiers of what `fetched` holds that is not here: what is to be made, but for what was
/// here once and has been erased, which only the store can tell.
#[must_use]
pub fn missing(snapshot: &Snapshot, fetched: &Fetched) -> Vec<Uuid> {
    let provider = fetched.source.provider;
    let projects = fetched.projects.iter().filter(|p| !snapshot.projects.contains_key(&p.id)).map(|p| *p.id.as_uuid());
    let sections = fetched.sections.iter().filter(|s| !snapshot.sections.contains_key(&s.id)).map(|s| *s.id.as_uuid());
    let tasks = fetched.tasks.iter().map(|told| task_id(provider, &told.external_id));
    let blocks = fetched.blocks.iter().map(|told| series_id(provider, &told.external_id));
    projects
        .chain(sections)
        .chain(tasks.filter(|id| !snapshot.tasks.contains_key(id)).map(|id| *id.as_uuid()))
        .chain(blocks.filter(|id| !snapshot.series.contains_key(id)).map(|id| *id.as_uuid()))
        .collect()
}

/// The edit that brings what a source holds in. `purged` is those of [`missing`] that were once here
/// and have been erased since, which a source still having them does not bring back.
///
/// It is not the person's, so it is applied without going in their undo history, and says nothing.
#[must_use]
pub fn take_in(snapshot: &Snapshot, fetched: &Fetched, purged: &BTreeSet<Uuid>, now: Timestamp) -> Edit {
    let source = &fetched.source;
    let mut changes = Vec::new();
    let mut made_here = BTreeSet::new();
    for project in fetched.projects.iter().filter(|p| !snapshot.projects.contains_key(&p.id) && !purged.contains(p.id.as_uuid())) {
        made_here.insert(*project.id.as_uuid());
        changes.push(Change::Project(Box::new(Transition::created(project.clone()))));
    }
    // Its project merged into another since, or put in the trash with what was in it, or erased.
    let stands = |id: ProjectId, made: &BTreeSet<Uuid>| made.contains(id.as_uuid()) || snapshot.projects.get(&id).is_some_and(|p| p.deleted_at.is_none());
    for section in fetched.sections.iter().filter(|s| !snapshot.sections.contains_key(&s.id) && !purged.contains(s.id.as_uuid())) {
        if stands(section.project_id, &made_here) {
            made_here.insert(*section.id.as_uuid());
            changes.push(Change::Section(Box::new(Transition { before: None, after: Some(section.clone()) })));
        }
    }

    let mut here = BTreeSet::new();
    for told in &fetched.tasks {
        let id = task_id(source.provider, &told.external_id);
        // Said twice in one answer, the first stands.
        if !here.insert(*id.as_uuid()) {
            continue;
        }
        let mut told = told.clone();
        if !stands(told.record.project_id, &made_here) {
            told.record.project_id = ProjectId::INBOX;
            told.record.section_id = None;
        }
        let section = told.record.section_id;
        told.record.section_id = section.filter(|id| snapshot.sections.contains_key(id) || made_here.contains(id.as_uuid()));
        let transition = match snapshot.tasks.get(&id) {
            Some(held) => settled(held, &told, source, now).map(|after| Transition { before: Some(held.clone()), after: Some(after) }),
            None if purged.contains(id.as_uuid()) => None,
            None => Some(Transition { before: None, after: Some(Task { id, ..made(&told, source, now) }) }),
        };
        changes.extend(transition.map(|transition| Change::Task(Box::new(transition))));
    }
    for told in &fetched.blocks {
        let id = series_id(source.provider, &told.external_id);
        if !here.insert(*id.as_uuid()) {
            continue;
        }
        let held = snapshot.series.get(&id);
        let (transition, theirs) = match held {
            Some(held) => {
                let theirs = held.external.as_ref().is_some_and(|was| {
                    was.external_id == told.external_id && (was.gone || (was.source == source.id && held.deleted_at.is_none()))
                });
                (settled(held, told, source, now).map(|after| Transition { before: Some(held.clone()), after: Some(after) }), theirs)
            }
            None if purged.contains(id.as_uuid()) => (None, false),
            None => (Some(Transition { before: None, after: Some(BlockSeries { id, ..made(told, source, now) }) }), true),
        };
        match transition {
            // A sitting names a repeating block's day and not a one-off's.
            Some(Transition { before: Some(before), after: Some(after) }) => changes.extend(crate::edit::change_series(snapshot, before, after).changes),
            Some(transition) => changes.push(Change::Series(Box::new(transition))),
            None => {}
        }
        if theirs {
            let said = held.and_then(|held| held.external.as_ref()).map(|was| &was.said);
            changes.extend(days(snapshot, id, told, said, source.read_only));
        }
    }

    if let Some(whole) = &fetched.whole {
        let facts = Facts::new(snapshot);
        for task in snapshot.tasks.values().filter(|task| !here.contains(task.id.as_uuid())) {
            // One done is what the person did, whatever becomes of it there.
            if task.due.as_ref().is_some_and(|due| whole.contains(&due.date)) && !facts.is_completed(task) {
                let after = left(task, source, now);
                changes.extend(after.map(|after| Change::Task(Box::new(Transition { before: Some(task.clone()), after: Some(after) }))));
            }
        }
        for series in snapshot.series.values().filter(|series| !here.contains(series.id.as_uuid())) {
            let Some(after) = left(series, source, now) else { continue };
            // One that cannot be read says nothing of its days.
            if crate::recur::expand(series, |_| None, whole).is_ok_and(|days| !days.is_empty()) {
                changes.push(Change::Series(Box::new(Transition { before: Some(series.clone()), after: Some(after) })));
            }
        }
    }
    Edit { description: String::new(), changes }
}

/// What a fetch does to the single days of a repeating block: those its source says are otherwise,
/// and those it said were and no longer does.
fn days(snapshot: &Snapshot, id: SeriesId, told: &Told<BlockSeries>, said: Option<&BTreeMap<String, String>>, read_only: bool) -> Vec<Change> {
    let mut changes = Vec::new();
    let mut change = |before: Option<&BlockException>, after: Option<BlockException>| {
        if before != after.as_ref() {
            changes.push(Change::Exception(Box::new(Transition { before: before.cloned(), after })));
        }
    };
    let old = |date: civil::Date| said.and_then(|said| said.get(&day_key(date))).map(|said| said_of_day(said));
    let says = |field: &str| told.says.contains(&field);
    for (date, action) in &told.days {
        let held = snapshot.exceptions.get(&(id, *date));
        let after = day_told(held, action, old(*date), says, read_only);
        change(held, after.map(|action| BlockException { series_id: id, original_date: *date, action }));
    }
    for held in snapshot.exceptions.values().filter(|held| held.series_id == id && !told.days.contains_key(&held.original_date)) {
        let Some(old) = old(held.original_date) else { continue };
        let after = match &held.action {
            ExceptionAction::Cancelled if old.0 == hashed(&ExceptionAction::Cancelled.said()) => None,
            ExceptionAction::Cancelled => continue,
            ExceptionAction::Modified(here) => {
                let nothing = ExceptionAction::Modified(DayChange::default());
                let new = day_said(&nothing, says);
                // What the person has of it that day is theirs still.
                let left = if read_only || old.0 == hashed(&sources(&held.action, says).said()) {
                    day(here, &nothing, (Some(old), said_of_day(&new)), says, read_only)
                } else {
                    held.action.clone()
                };
                Some(left).filter(|left| *left != nothing)
            }
        };
        change(Some(held), after.map(|action| BlockException { action, ..held.clone() }));
    }
    changes
}

/// What becomes of a day that is `held` otherwise, if it is, once its source says `action` of it; none
/// for one as the rest are. `old` is the hashes of what it said before, if anything.
fn day_told(
    held: Option<&BlockException>,
    action: &ExceptionAction,
    old: Option<(&str, &str)>,
    says: impl Fn(&str) -> bool + Copy,
    read_only: bool,
) -> Option<ExceptionAction> {
    let new = day_said(action, says);
    let new = said_of_day(&new);
    match held.map(|held| &held.action) {
        // Put back by the person, where that is theirs to do.
        None if !read_only && old == Some(new) => None,
        None => Some(action.clone()),
        // A day the person calls off stays off until the source says something new of it.
        Some(ExceptionAction::Cancelled) if old == Some(new) => Some(ExceptionAction::Cancelled),
        Some(ExceptionAction::Cancelled) => Some(action.clone()),
        Some(ExceptionAction::Modified(here)) => Some(day(here, action, (old, new), says, read_only)),
    }
}

/// What a source does to the repeating block `held`, one of its own, by telling of `days` of it alone:
/// each is taken in as [`take_in`] takes it with the whole, and kept as said, so that the whole told
/// again without it puts it back. What it said of the block, and of its other days, stands.
#[must_use]
pub fn take_in_days(snapshot: &Snapshot, held: &BlockSeries, days: &BTreeMap<civil::Date, ExceptionAction>, now: Timestamp) -> Edit {
    let Some(was) = &held.external else { return Edit::nothing() };
    let says = |field: &str| was.said.contains_key(field);
    let mut is = was.clone();
    let mut changes = Vec::new();
    for (date, action) in days {
        let before = snapshot.exceptions.get(&(held.id, *date));
        let old = was.said.get(&day_key(*date)).map(|said| said_of_day(said));
        let after = day_told(before, action, old, says, was.read_only).map(|action| BlockException { series_id: held.id, original_date: *date, action });
        if before != after.as_ref() {
            changes.push(Change::Exception(Box::new(Transition { before: before.cloned(), after })));
        }
        is.said.insert(day_key(*date), day_said(action, says));
    }
    if is != *was {
        is.last_synced = now;
        let after = BlockSeries { external: Some(is), ..held.clone() };
        changes.push(Change::Series(Box::new(Transition { before: Some(held.clone()), after: Some(after) })));
    }
    Edit { description: String::new(), changes }
}

/// A day that is `here` once its source says `told` of it: what the source says of it now, and of the rest
/// what the person has. `said` is the hashes of what it said before, if anything, and says now.
fn day(
    here: &DayChange,
    told: &ExceptionAction,
    (old, new): (Option<(&str, &str)>, (&str, &str)),
    says: impl Fn(&str) -> bool + Copy,
    read_only: bool,
) -> ExceptionAction {
    let ExceptionAction::Modified(told) = told else { return ExceptionAction::Cancelled };
    let mut after = here.clone();
    if read_only || old.map(|old| old.0) != Some(new.0) {
        if says("start_time") {
            after.start_time = told.start_time;
        }
        if says("title") {
            after.title.clone_from(&told.title);
        }
        if says("kind") {
            after.kind = told.kind;
        }
        if says("flags") {
            after.flags = told.flags;
        }
        if says("location") {
            after.location.clone_from(&told.location);
        }
        if says("link") {
            after.link.clone_from(&told.link);
        }
    }
    // Nothing said of its length before is as if it had said there was none of its own.
    let none = hashed(&None::<u32>.said());
    let was = hashed(&here.duration_mins.said());
    let old = old.map_or(none.as_str(), |old| old.1);
    if old != new.1 && (told.duration_mins.is_some() || was == old) {
        after.duration_mins = told.duration_mins;
    }
    ExceptionAction::Modified(after)
}

/// Why a person's `edit` cannot be made, if it changes what a source that is only read says.
/// `series` finds a block by its identifier.
#[must_use]
pub fn refused(edit: &Edit, series: impl Fn(SeriesId) -> Option<BlockSeries>) -> Option<EditError> {
    edit.changes.iter().find_map(|change| match change {
        Change::Task(change) => field_refused(change, |task| &task.title),
        Change::Series(change) => field_refused(change, |series| &series.title),
        Change::Exception(change) => {
            let either = change.after.as_ref().or(change.before.as_ref())?;
            let series = series(either.series_id)?;
            day_refused(&series, change.before.as_ref(), change.after.as_ref())
                .map(|field| refusal(&series.title, field, series.external.as_ref()))
        }
        _ => None,
    })
}

fn refusal(title: &str, field: &'static str, external: Option<&ExternalRef>) -> EditError {
    EditError::ReadOnly { title: title.to_owned(), field, from: external.map_or("somewhere else", |external| external.provider.called()) }
}

fn field_refused<R: Sourced>(change: &Transition<R>, title: fn(&R) -> &String) -> Option<EditError> {
    let (before, after) = (change.before.as_ref()?, change.after.as_ref()?);
    let goes_on = before.goes_on(after);
    let field = R::FIELDS.iter().find(|field| holds(before.external(), field.name) && goes_on != Some(field.name) && (field.said)(before) != (field.said)(after))?;
    Some(refusal(title(before), field.called, before.external()))
}

/// The field of a day of `series` that a change of that day alone would have otherwise than its
/// source has it, if any. Calling a day off is the person's, and so are how long it went on and the way
/// there.
fn day_refused(series: &BlockSeries, before: Option<&BlockException>, after: Option<&BlockException>) -> Option<&'static str> {
    let external = series.external.as_ref();
    let Some(after) = after else {
        return before.filter(|before| holds_day(series, before)).map(|_| "day");
    };
    let none = DayChange::default();
    let now = after.change()?;
    let was = before.map_or(&none, |before| before.change().unwrap_or(&none));
    if before.is_some_and(|before| before.action == ExceptionAction::Cancelled && holds_day(series, before)) {
        return Some("day");
    }
    let changed = [
        ("start_time", "time", was.start_time != now.start_time),
        ("title", "title", was.title != now.title),
        ("kind", "kind", was.kind != now.kind),
        ("flags", "settings", was.flags != now.flags),
        ("location", "place", was.location != now.location),
        ("link", "link", was.link != now.link),
    ];
    changed.into_iter().find(|(field, _, changed)| *changed && holds(external, field)).map(|(_, called, _)| called)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::order::OrderKey;
    use jiff::civil::{date, time};

    const NOW: Timestamp = Timestamp::UNIX_EPOCH;

    fn feed(id: &str, read_only: bool) -> Fetched {
        let source = Source { provider: ExternalProvider::IcsUrl, id: id.to_owned(), read_only };
        Fetched { source, projects: Vec::new(), sections: Vec::new(), tasks: Vec::new(), blocks: Vec::new(), whole: None }
    }

    fn told(title: &str) -> Told<Task> {
        let record = Task { due: Some(Due::on(date(2030, 4, 9))), ..Task::new(ProjectId::INBOX, title, OrderKey::middle()) };
        Told { external_id: "a".to_owned(), record, says: &["title", "due"], days: BTreeMap::new() }
    }

    fn having(from: Fetched, tasks: Vec<Told<Task>>) -> Fetched {
        Fetched { tasks, ..from }
    }

    fn after(snapshot: &Snapshot, fetched: &Fetched) -> Snapshot {
        let mut snapshot = snapshot.clone();
        for change in take_in(&snapshot, fetched, &BTreeSet::new(), NOW).changes {
            match change {
                Change::Task(change) => {
                    let task = change.after.unwrap();
                    snapshot.tasks.insert(task.id, task);
                }
                Change::Series(change) => {
                    let series = change.after.unwrap();
                    snapshot.series.insert(series.id, series);
                }
                other => panic!("{other:?}"),
            }
        }
        snapshot
    }

    fn only(snapshot: &Snapshot) -> &Task {
        assert_eq!(snapshot.tasks.len(), 1);
        snapshot.tasks.values().next().unwrap()
    }

    /// Kept in every store, and worked out again by every device: neither may ever come out otherwise.
    #[test]
    fn identifiers_and_what_was_said_are_worked_out_as_they_always_were() {
        assert_eq!(task_id(ExternalProvider::IcsUrl, "a").to_string(), "316fc23d-dbb4-5b63-90c9-aad242ca68e2");
        assert_eq!(file_id("task", "todotxt", "a").to_string(), "39452839-203f-51c6-94f7-312cc21aa2d0");
        assert_eq!(series_id(ExternalProvider::IcsUrl, "a").to_string(), "0ee45e3f-5408-5c5c-b60f-03b0216ddfbf");
        assert_eq!(series_id(ExternalProvider::Device, "a"), series_id(ExternalProvider::CalDav, "a"), "a meeting is one in any calendar");
        assert_eq!(calendar_id("ics", "https://example.com/a.ics").to_string(), "cf40b5ad-5453-5f01-80bb-93b4d6401546");
        assert_eq!(hashed(""), "cbf29ce484222325");
        assert_eq!(hashed("a"), "af63dc4c8601ec8c", "FNV-1a's own test vector");
        assert_eq!(Due::on(date(2030, 4, 9)).said(), "2030-04-09    ");
        let moved = ExceptionAction::Modified(DayChange { start_time: Some(time(11, 0, 0, 0)), ..DayChange::default() });
        assert_eq!(moved.said(), "=11:00:00\0\0\0\0\0\0\0");
    }

    #[test]
    fn a_thing_another_source_has_is_left_to_it_until_it_is_gone_from_there() {
        let held = after(&Snapshot::default(), &having(feed("one", true), vec![told("Lab")]));
        let other = having(feed("two", true), vec![told("Lab, as the other has it")]);
        let both = after(&held, &other);
        assert_eq!((only(&both).title.as_str(), only(&both).external.as_ref().unwrap().source.as_str()), ("Lab", "one"));
        assert!(take_in(&both, &other, &BTreeSet::new(), NOW).is_empty());
        // Gone from the first, it is there all along, and as the other has it once that is asked.
        let nothing = Fetched { whole: Some(date(2030, 1, 1)..=date(2030, 12, 31)), ..feed("one", true) };
        let gone = after(&both, &nothing);
        assert!(!only(&gone).is_deleted());
        let taken = after(&gone, &other);
        let external = only(&taken).external.as_ref().unwrap();
        assert_eq!((only(&taken).title.as_str(), external.source.as_str(), external.also.len()), ("Lab, as the other has it", "two", 0));
        // With nothing else to have it, it goes to the trash, from where whatever has it brings it back.
        let gone = after(&held, &nothing);
        assert!(only(&gone).is_deleted());
        let taken = after(&gone, &other);
        assert_eq!((only(&taken).is_deleted(), only(&taken).external.as_ref().unwrap().source.as_str()), (false, "two"));
    }

    #[test]
    fn a_thing_said_twice_in_one_answer_is_taken_as_first_said() {
        let held = after(&Snapshot::default(), &having(feed("one", true), vec![told("First"), told("Second")]));
        assert_eq!(only(&held).title, "First");
    }

    #[test]
    fn a_task_done_stays_done_when_its_source_drops_it() {
        let mut held = after(&Snapshot::default(), &having(feed("one", true), vec![told("Lab")]));
        let id = only(&held).id;
        let now = NOW.in_tz("UTC").unwrap();
        for change in crate::edit::complete_task(&held, id, &now).unwrap().changes {
            if let Change::Completion(change) = change {
                let done = change.after.unwrap();
                held.completions.insert(done.id, done);
            }
        }
        let nothing = Fetched { whole: Some(date(2030, 1, 1)..=date(2030, 12, 31)), ..feed("one", true) };
        assert!(take_in(&held, &nothing, &BTreeSet::new(), NOW).is_empty());
    }

    #[test]
    fn a_source_that_comes_to_say_more_leaves_what_the_person_gave_unless_it_alone_says() {
        for read_only in [false, true] {
            let mut held = after(&Snapshot::default(), &having(feed("one", read_only), vec![told("Lab")]));
            held.tasks.values_mut().next().unwrap().estimate_mins = Some(30);
            let mut more = told("Lab");
            more.says = &["title", "due", "estimate_mins"];
            more.record.estimate_mins = Some(60);
            let held = after(&held, &having(feed("one", read_only), vec![more]));
            assert_eq!(only(&held).estimate_mins, Some(if read_only { 60 } else { 30 }));
        }
    }

    #[test]
    fn a_task_whose_date_its_source_moves_is_not_asked_about_as_put_off() {
        let mut held = after(&Snapshot::default(), &having(feed("one", true), vec![told("Lab")]));
        let id = only(&held).id;
        held.postponed.insert(id, 50);
        let now = NOW.in_tz("UTC").unwrap();
        let asked = |held: &Snapshot| {
            let facts = held.facts();
            let counts = crate::review::Counts::new(held, &facts, &now);
            crate::review::reconsider(held, &facts, &counts, only(held), &now)
        };
        assert!(!matches!(asked(&held), Some(crate::review::Reconsider::PutOff { .. })));
        held.tasks.values_mut().next().unwrap().external = None;
        assert!(matches!(asked(&held), Some(crate::review::Reconsider::PutOff { .. })));
    }
}
