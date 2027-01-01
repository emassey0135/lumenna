//! Automerge documents, and how the data is sharded between them.
//!
//! Automerge loads and syncs **whole documents**, so how the data is divided between them
//! is a modelling decision with consequences you cannot undo later:
//!
//! - **`core`** — tasks, projects, labels, filters, reminders, settings. Small, and needed
//!   on every device including the watch.
//! - **`blocks-<year>`** — block series, exceptions, and assignments for one calendar year.
//!   This is what bounds memory on constrained devices and stops history growing without
//!   limit in one document. Years load lazily, only when viewed.
//! - **`devices`** — the paired roster.
//!
//! **There is no referential integrity across documents.** An assignment in `blocks-2027`
//! may name a task the local `core` has not merged yet, and a device holding only this year
//! is not holding a broken store. Everything downstream — hydration here, repair and
//! queries in core — has to treat a dangling reference as ordinary.

use std::collections::BTreeMap;

use automerge::transaction::Transactable;
use automerge::transaction::CommitOptions;
use automerge::{ActorId, AutoCommit, ChangeHash, ObjId, ObjType, ROOT, ReadDoc, Value};
use jiff::civil;
use lumenna_core::model::SCHEMA_VERSION;
use lumenna_core::model::{
    BlockAssignment, BlockException, BlockSeries, Calendar, Device, Label, Project, Reminder, ReminderAck,
    SavedFilter, Section, Settings, Task, TaskCompletion, Template,
};
use lumenna_core::edit::{Change, Edit, Transition};
use lumenna_core::id::ProjectId;
use lumenna_core::snapshot::Snapshot;

use crate::error::{Result, StoreError};
use crate::generation::Gone;
use crate::records::{Record, read_settings, write_settings};
use crate::seen::Seen;
use crate::value::{Reader, Writer};

/// The actor that writes every document's genesis change.
///
/// Shared by every device on purpose, and used for exactly one change. See [`Doc::new`].
const GENESIS_ACTOR: &[u8] = b"lumenna-genesis-0";

/// The root map in `core` that records which years hold a recurring block series.
const SERIES_YEARS: &str = "series_years";

/// `core`'s second change, and its hash. See [`Doc::ensure_schema`].
///
/// **Frozen.** Its bytes are part of every store's history and must come out identical from
/// every build that ever makes it, so it writes literal keys rather than going through
/// [`Record::write`](crate::records::Record::write), whose layout is free to change. Never
/// edit what this writes; a further schema step is a further change on top.
fn core_schema_change() -> &'static (ChangeHash, Vec<u8>) {
    static CHANGE: std::sync::OnceLock<(ChangeHash, Vec<u8>)> = std::sync::OnceLock::new();
    CHANGE.get_or_init(|| {
        let mut doc = Doc::new(DocId::Core).doc;
        let genesis = doc.get_heads();
        write_as(&mut doc, ActorId::from(GENESIS_ACTOR));
        let projects = match doc.get(ROOT, "projects") {
            Ok(Some((Value::Object(ObjType::Map), id))) => id,
            _ => unreachable!("the genesis creates `projects`"),
        };
        let inbox = doc
            .put_object(&projects, ProjectId::INBOX.to_string(), ObjType::Map)
            .expect("a fresh map accepts a key");
        for (key, value) in [("name", "Inbox"), ("order", "V")] {
            doc.put(&inbox, key, value).expect("a fresh map accepts a key");
        }
        for (key, value) in [("archived", false), ("is_inbox", true)] {
            doc.put(&inbox, key, value).expect("a fresh map accepts a key");
        }
        doc.put_object(ROOT, SERIES_YEARS, ObjType::Map).expect("the root accepts a map");
        doc.commit_with(CommitOptions::default().with_time(0).with_message("inbox"));
        let change = doc
            .get_changes(&genesis)
            .into_iter()
            .next()
            .expect("the change just committed");
        (change.hash(), change.raw_bytes().to_vec())
    })
}

/// The root maps in `core` that came after its genesis, whose collections are fixed, in the order they
/// came: every project's sections, every template, every calendar followed.
///
/// Each is made by a change of its own on top of the one before ([`core_later_changes`]). **Frozen**:
/// a new one goes at the end, and none is ever moved or renamed.
const LATER: [&str; 3] = [SECTIONS, TEMPLATES, CALENDARS];
pub(crate) const SECTIONS: &str = "sections";
pub(crate) const TEMPLATES: &str = "templates";
pub(crate) const CALENDARS: &str = "calendars";

/// `core`'s changes after its second, each with its hash: one for each of [`LATER`], which every device
/// makes byte for byte alike, rather than one each device would make on its first section and merge
/// would choose between. See [`Doc::ensure_schema`].
fn core_later_changes() -> &'static [(ChangeHash, Vec<u8>)] {
    static CHANGES: std::sync::OnceLock<Vec<(ChangeHash, Vec<u8>)>> = std::sync::OnceLock::new();
    CHANGES.get_or_init(|| {
        let mut doc = Doc::new(DocId::Core).doc;
        doc.load_incremental(&core_schema_change().1).expect("the second change follows the genesis");
        write_as(&mut doc, ActorId::from(GENESIS_ACTOR));
        LATER
            .iter()
            .map(|name| {
                let before = doc.get_heads();
                doc.put_object(ROOT, *name, ObjType::Map).expect("the root accepts a map");
                doc.commit_with(CommitOptions::default().with_time(0).with_message(*name));
                let change = doc.get_changes(&before).into_iter().next().expect("the change just committed");
                (change.hash(), change.raw_bytes().to_vec())
            })
            .collect()
    })
}

/// Which document this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DocId {
    /// Tasks, projects, labels, filters, reminders, settings.
    Core,
    /// One calendar year of blocks.
    Blocks(i16),
    /// The paired device roster.
    Devices,
}

impl DocId {
    /// The name this document is stored and synced under.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Core => "core".to_owned(),
            Self::Blocks(year) => format!("blocks-{year}"),
            Self::Devices => "devices".to_owned(),
        }
    }

    /// The document a stored or synced name refers to, if it is one this version knows.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "core" => Some(Self::Core),
            "devices" => Some(Self::Devices),
            _ => name.strip_prefix("blocks-")?.parse().ok().map(Self::Blocks),
        }
    }

    /// The root collections a document of this kind holds, in a fixed order.
    ///
    /// Fixed because [`Doc::new`] writes them in a genesis change that must come out
    /// bit-identical on every device; see there for why.
    fn collections(self) -> &'static [&'static str] {
        match self {
            Self::Core => {
                &["tasks", "completions", "projects", "labels", "filters", "reminders", "acks",
                  "settings"]
            }
            Self::Blocks(_) => &["series", "exceptions", "assignments"],
            Self::Devices => &["devices"],
        }
    }

    fn domain(self) -> Domain {
        match self {
            Self::Core => Domain::Core,
            Self::Blocks(_) => Domain::Blocks,
            Self::Devices => Domain::Devices,
        }
    }
}

/// A document as a sync, a link or a backup names it: which document, and which generation of
/// the store's history it belongs to (see [`crate::generation`]). A real erasure starts every
/// document again without its history, under names an older build does not read, so the two
/// histories never meet.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SyncName {
    /// Which document.
    pub id: DocId,
    /// Which generation: `None` for the store's first, from before any erasure.
    pub generation: Option<String>,
}

impl SyncName {
    /// Document `id` of `generation`.
    #[must_use]
    pub fn new(id: DocId, generation: Option<&str>) -> Self {
        Self { id, generation: generation.map(str::to_owned) }
    }

    /// The name it goes by: the document's own for the first generation, `core@<generation>`
    /// after.
    #[must_use]
    pub fn name(&self) -> String {
        match &self.generation {
            None => self.id.name(),
            Some(generation) => format!("{}@{generation}", self.id.name()),
        }
    }

    /// The document a name refers to, if it is one this version knows.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name.split_once('@') {
            Some((_, "")) => None,
            Some((doc, generation)) => Some(Self { id: DocId::parse(doc)?, generation: Some(generation.to_owned()) }),
            None => Some(Self { id: DocId::parse(name)?, generation: None }),
        }
    }
}

/// Which kind of document a record belongs in.
///
/// A runtime check rather than a type-level one: encoding it in the type system would mean
/// a marker parameter on every record for a mistake only this crate can make, and
/// [`Doc::put`] catches it on the first write in any case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Domain {
    /// The `core` document.
    Core,
    /// A `blocks-<year>` document.
    Blocks,
    /// The `devices` document.
    Devices,
}

/// One Automerge document.
///
/// Wraps `AutoCommit` rather than `Automerge` because every write here is a single logical
/// edit that should become a change immediately; there is no place in this design where a
/// caller wants to batch several unrelated edits into one atomic change and roll them back.
pub struct Doc {
    id: DocId,
    doc: AutoCommit,
    /// Records as they stood, to write back first when they are created again (an undo of an
    /// erase, an import): fields this build cannot name survive that way. By collection and key.
    revive: BTreeMap<(String, String), Raw>,
    /// Whether every device follows a text kept by words ([`Documents::note_devices`]).
    by_word: bool,
    /// The changes made alike, for finding what a source has said of a text ([`Doc::told`]).
    alike: Followers,
}

impl Doc {
    /// A new document, with its root collections created in a **deterministic genesis
    /// change**.
    ///
    /// # Why the genesis has to be deterministic
    ///
    /// Automerge object identity comes from the operation that created the object, so two
    /// devices that independently create a map at the same key create *different* maps. On
    /// merge one wins and the other's entire contents become unreachable — not a conflict
    /// to resolve, a silent loss of everything written into the loser.
    ///
    /// That is not hypothetical here. Year documents are created on demand, so two
    /// devices that both schedule something in 2027 while offline each bring a
    /// `blocks-2027` into existence, and merging them would drop one device's blocks
    /// entirely.
    ///
    /// The fix is to make independent creations produce the *same* change: a fixed actor, a
    /// fixed timestamp, and the collections written in a fixed order. The genesis change is
    /// then byte-identical wherever it happens, hashes to the same value, and merging two
    /// independently created documents is a no-op that leaves one set of collections.
    ///
    /// Writes after the genesis use a random actor, as they must — a shared actor
    /// identifier across devices would break Automerge's causality tracking outright.
    #[must_use]
    pub fn new(id: DocId) -> Self {
        let mut doc = AutoCommit::new();
        write_as(&mut doc, ActorId::from(GENESIS_ACTOR));
        for name in id.collections() {
            doc.put_object(ROOT, *name, ObjType::Map)
                .expect("the root of a fresh document accepts a map");
        }
        doc.commit_with(CommitOptions::default().with_time(0).with_message("genesis"));
        write_as(&mut doc, ActorId::random());
        Self { id, doc, revive: BTreeMap::new(), by_word: true, alike: Followers::default() }
    }

    /// Brings in `core`'s deterministic changes after the genesis, where they are not already
    /// here: the second, then one for each map that came later ([`core_later_changes`]).
    ///
    /// The genesis creates the root collections; this one creates the two things that have
    /// to exist exactly once in every store and so must never be created by a device on its
    /// own: the **Inbox**, under [`ProjectId::INBOX`], and the **`series_years`** map that
    /// [`Documents::recurring_years`] reads. It is built the same way as the genesis — fixed
    /// actor, fixed time, fixed content, and depending on nothing but the genesis — so it is
    /// byte-identical wherever it is made, and a store that applies it late gains the same
    /// change a new store starts with.
    ///
    /// Returns whether either was newly applied. Other documents have nothing to apply.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the change.
    pub fn ensure_schema(&mut self) -> Result<bool> {
        self.ensure_later(LATER.len())
    }

    /// [`ensure_schema`](Self::ensure_schema), of the first `maps` of [`LATER`] alone.
    fn ensure_later(&mut self, maps: usize) -> Result<bool> {
        if self.id != DocId::Core {
            return Ok(false);
        }
        let mut applied = false;
        for (hash, bytes) in std::iter::once(core_schema_change()).chain(core_later_changes().iter().take(maps)) {
            if self.doc.get_change_meta_by_hash(hash).is_none() {
                self.doc.load_incremental(bytes)?;
                applied = true;
            }
        }
        Ok(applied)
    }

    /// The highest stored-format version that has written this document, or zero if none
    /// has said: a document from before versions.
    #[must_use]
    pub fn schema_version(&self) -> u32 {
        match self.doc.get(ROOT, "schema") {
            Ok(Some((Value::Scalar(value), _))) => value.as_i64().and_then(|v| u32::try_from(v).ok()).unwrap_or(0),
            _ => 0,
        }
    }

    /// Records that this build's [`SCHEMA_VERSION`] has written the document, unless one as
    /// new or newer already has. A plain value at the root, so two devices writing it at once
    /// create nothing for merge to choose between; whichever wins, the next write by the
    /// newer device raises it again.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn stamp_version(&mut self) -> Result<()> {
        if self.schema_version() < SCHEMA_VERSION {
            self.doc.put(ROOT, "schema", i64::from(SCHEMA_VERSION))?;
        }
        Ok(())
    }

    /// The next Automerge sync message for a peer, if there is anything to say.
    ///
    /// `state` is what this side knows of the peer's view of this document; one is kept per
    /// peer and per document for the length of a sync session.
    ///
    /// # Errors
    ///
    /// If Automerge cannot sync the document.
    pub fn sync_message(&mut self, state: &mut automerge::sync::State) -> Result<Option<Vec<u8>>> {
        use automerge::sync::SyncDoc;
        Ok(self.doc.sync()?.generate_sync_message(state).map(automerge::sync::Message::encode))
    }

    /// Takes in a peer's sync message.
    ///
    /// # Errors
    ///
    /// If the bytes are not a sync message, or carry changes Automerge refuses.
    pub fn receive_sync_message(
        &mut self,
        state: &mut automerge::sync::State,
        bytes: &[u8],
    ) -> Result<()> {
        use automerge::sync::SyncDoc;
        let message = automerge::sync::Message::decode(bytes).map_err(|e| {
            StoreError::Unreadable(format!("a peer sent a sync message that does not read: {e}"))
        })?;
        self.doc.sync()?.receive_sync_message(state, message)?;
        Ok(())
    }

    /// Whether the document holds a change. Asked of the change's own line in the document's graph:
    /// building the change itself again costs as much as opening the document did.
    pub fn has_change(&mut self, hash: &ChangeHash) -> bool {
        self.doc.get_change_meta_by_hash(hash).is_some()
    }

    /// Loads a document from a saved snapshot.
    ///
    /// # Errors
    ///
    /// If the bytes are not a valid Automerge document.
    pub fn load(id: DocId, bytes: &[u8]) -> Result<Self> {
        Ok(Self { id, doc: AutoCommit::load(bytes)?, revive: BTreeMap::new(), by_word: true, alike: Followers::default() })
    }

    /// Which document this is.
    #[must_use]
    pub fn id(&self) -> DocId {
        self.id
    }

    /// The whole document, compacted. This is `save()`, the form stored in `snapshots`
    /// and used for backups — self-describing, and carrying full history.
    pub fn save(&mut self) -> Vec<u8> {
        self.doc.save()
    }

    /// The changes made since the last call, for appending to the `changes` table.
    pub fn save_incremental(&mut self) -> Vec<u8> {
        self.doc.save_incremental()
    }

    /// Applies change chunks, from storage or from a peer.
    ///
    /// # Errors
    ///
    /// If the chunks are malformed.
    pub fn load_incremental(&mut self, bytes: &[u8]) -> Result<()> {
        self.doc.load_incremental(bytes)?;
        Ok(())
    }

    /// Merges another replica of the same document.
    ///
    /// # Errors
    ///
    /// If the documents cannot be merged.
    pub fn merge(&mut self, other: &mut Self) -> Result<()> {
        self.doc.merge(&mut other.doc)?;
        Ok(())
    }

    /// The document itself, for reading its history (`postponed`).
    pub(crate) fn automerge_mut(&mut self) -> &mut AutoCommit {
        &mut self.doc
    }

    /// The individual changes made since `heads`, each with its hash.
    ///
    /// One row per change is what the `changes` table is shaped for, and it is what makes
    /// the table append-only: a change is immutable and identified by its hash, so writing
    /// one twice is a no-op rather than a conflict.
    pub fn changes_since(&mut self, heads: &[ChangeHash]) -> Vec<(ChangeHash, Vec<u8>)> {
        self.doc
            .get_changes(heads)
            .into_iter()
            .map(|change| (change.hash(), change.raw_bytes().to_vec()))
            .collect()
    }

    /// The current heads, against which a read model would detect its own staleness.
    pub fn heads(&mut self) -> Vec<ChangeHash> {
        self.doc.get_heads()
    }

    /// A fork with its own actor, for tests and for simulating a second device.
    #[must_use]
    pub fn fork(&mut self) -> Self {
        let mut doc = self.doc.fork();
        write_as(&mut doc, automerge::ActorId::random());
        Self { id: self.id, doc, revive: BTreeMap::new(), by_word: self.by_word, alike: Followers::default() }
    }

    fn check_domain(&self, domain: Domain) -> Result<()> {
        if self.id.domain() == domain {
            return Ok(());
        }
        Err(StoreError::MalformedDocument {
            doc: self.id.name(),
            detail: format!("does not hold {domain:?} records"),
        })
    }

    /// The collection map at the root, created if this is the first write to it. A map that
    /// came after the genesis is brought in by its own frozen change first, never made here, with those
    /// before it and none after: what is made on it alike ([`Alike`]) is then as every build makes it,
    /// however many maps a later one has.
    fn collection_for_write(&mut self, name: &str) -> Result<ObjId> {
        if let Some(at) = LATER.iter().position(|later| *later == name)
            && self.collection_for_read(name).is_none()
        {
            self.ensure_later(at + 1)?;
        }
        Ok(match self.doc.get(ROOT, name)? {
            Some((Value::Object(ObjType::Map), id)) => id,
            _ => self.doc.put_object(ROOT, name, ObjType::Map)?,
        })
    }

    /// The collection map at the root, if it exists and is a map.
    fn collection_for_read(&self, name: &str) -> Option<ObjId> {
        match self.doc.get(ROOT, name) {
            Ok(Some((Value::Object(ObjType::Map), id))) => Some(id),
            _ => None,
        }
    }

    /// Writes a record, touching only the fields that differ from `before`.
    ///
    /// Pass `None` for `before` when creating. Pass the version the user actually edited
    /// when updating — **not** a freshly read one. The difference is the whole point: only
    /// the fields the user changed get written, so a field someone else changed on another
    /// device survives instead of being reverted by a write that had nothing to say about
    /// it.
    ///
    /// This also gives undo for free, since `put(before, Some(after))` is the exact
    /// inverse of `put(after, Some(before))`.
    ///
    /// # Errors
    ///
    /// If the record does not belong in this document, or Automerge refuses the write.
    pub(crate) fn put<R: Record>(&mut self, record: &R, before: Option<&R>) -> Result<()> {
        self.check_domain(R::DOMAIN)?;
        let collection = self.collection_for_write(R::COLLECTION)?;
        let key = R::key_string(&record.key());
        if R::INLINE {
            // A record written before it was inline is a map at its bare key. Its fields are
            // copied into the inline form as they stand — fields and values this build does
            // not know included — and the map goes, so there is never more than one copy to
            // read. Then only what the edit changed is written over them.
            if let Some((Value::Object(ObjType::Map), old)) = self.doc.get(&collection, key.as_str())? {
                let raw = Raw::read_map(&self.doc, &old);
                raw.write_inline(&mut self.doc, &collection, &format!("{key}/"))?;
                self.doc.delete(&collection, key.as_str())?;
            }
            let mut writer = Writer::inline(&mut self.doc, collection, format!("{key}/"));
            return record.write(&mut writer, before);
        }
        // A record created again as it once stood: its old fields first, then only what the
        // model has otherwise than it reads there, so a value this build reads as nothing, or as
        // a default, stays as it was.
        let mut was = None;
        if let Some(raw) = self.revive.remove(&(R::COLLECTION.to_owned(), key.clone()))
            && !matches!(self.doc.get(&collection, key.as_str())?, Some((Value::Object(ObjType::Map), _)))
        {
            self.write_whole(R::COLLECTION, &collection, &key, &raw, record.text())?;
            if let Some((_, obj)) = self.doc.get(&collection, key.as_str())? {
                was = R::hydrate(&Reader::new(&self.doc, obj), record.key());
            }
        }
        let obj = match self.doc.get(&collection, key.as_str())? {
            Some((Value::Object(ObjType::Map), id)) => id,
            _ => match self.make_alike(R::COLLECTION, &key, record.text(), None)? {
                Some(id) => id,
                None => self.doc.put_object(&collection, key.as_str(), ObjType::Map)?,
            },
        };
        if let Some((field, _)) = record.text() {
            self.text_from_value(R::COLLECTION, &key, &obj, field)?;
            self.retell(&obj, record, before)?;
        }
        let mut writer = Writer::new(&mut self.doc, obj).by_word(self.by_word);
        record.write(&mut writer, was.as_ref().or(before))
    }

    /// Writes the record `raw` was, at `key` of `collection`, where there is none, its `text` begun
    /// as [`make_alike`](Self::make_alike) begins it.
    fn write_whole(&mut self, name: &str, collection: &ObjId, key: &str, raw: &Raw, text: Option<(&str, &str)>) -> Result<()> {
        let now = match (raw, text) {
            (Raw::Map(fields), Some((field, _))) => fields.iter().find_map(|(name, value)| if let (true, Raw::Text(now)) = (name == field, value) { Some(now) } else { None }),
            _ => None,
        };
        self.make_alike(name, key, text, now)?;
        raw.write_into(&mut self.doc, collection, key)
    }

    /// The map of a record that came from somewhere else ([`lumenna_core::external`]), made by the
    /// change every device makes alike, and `text`, the field of it that is one, by another: two
    /// devices that fetch the same thing apart make one record of it, and what is done to it on each
    /// merges. Where the text has become `now` since it was made, that too is written alike, or what two
    /// devices each brought from where the record was would be there twice. None for any other record,
    /// which only one device makes.
    fn make_alike(&mut self, collection: &str, key: &str, text: Option<(&str, &str)>, now: Option<&RawText>) -> Result<Option<ObjId>> {
        // Made again after it went from this document (a meeting moved to another year and back), it
        // is the next of that name.
        for nth in 0.. {
            let Some(mut made) = Alike::new(self.id, collection, key, nth)? else { return Ok(None) };
            if self.has_change(&made.hash) {
                continue;
            }
            self.doc.load_incremental(&made.bytes)?;
            if let Some((field, says)) = text {
                let (_, bytes) = begin_text(&mut made.state, &made.name, &made.map, field, says, self.by_word)?;
                self.doc.load_incremental(&bytes)?;
                if let Some(now) = now.filter(|now| now.says != says)
                    && let Some((_, text)) = made.state.get(&made.map, field)?
                {
                    write_as(&mut made.state, actor_named(&format!("{}\0{field}\0{}\0{says}\0{}", made.name, now.by_word, now.says)));
                    now.write(&mut made.state, &text)?;
                    self.doc.load_incremental(&committed(&mut made.state)?.1)?;
                }
            }
            // Where what it is made on is not here, neither is it.
            let at = self.collection_for_write(collection)?;
            return Ok(match self.doc.get(&at, key)? {
                Some((Value::Object(ObjType::Map), id)) => Some(id),
                _ => None,
            });
        }
        Ok(None)
    }

    /// [`make_alike`](Self::make_alike) for every record of `new` from somewhere else not here yet,
    /// taken in together: one at a time, each with the fields written after it, an import of
    /// thousands takes longer for each it already has.
    fn make_all_alike(&mut self, new: &[MadeNew<'_>]) -> Result<()> {
        let mut bytes = Vec::new();
        for (collection, key, text) in new.iter().filter(|(_, key, _)| is_from_elsewhere(key)) {
            let here = self.collection_for_read(collection).is_some_and(|at| matches!(self.doc.get(&at, key.as_str()), Ok(Some(_))));
            // One written back as it stood is begun by what writes it.
            if here || self.revive.contains_key(&((*collection).to_owned(), key.clone())) {
                continue;
            }
            for nth in 0.. {
                let Some(mut made) = Alike::new(self.id, collection, key, nth)? else { break };
                if self.has_change(&made.hash) {
                    continue;
                }
                bytes.append(&mut made.bytes);
                if let Some((field, says)) = text {
                    bytes.append(&mut begin_text(&mut made.state, &made.name, &made.map, field, says, self.by_word)?.1);
                }
                break;
            }
        }
        if !bytes.is_empty() {
            self.doc.load_incremental(&bytes)?;
        }
        Ok(())
    }

    /// Where `field` of `map`, the record from somewhere else at `key`, is one value, as only its
    /// source set it, makes it the text it is from now on, with what it says: by a change every device
    /// makes alike, or two that each edit it apart would each make one, and one edit would go.
    fn text_from_value(&mut self, collection: &str, key: &str, map: &ObjId, field: &str) -> Result<()> {
        if !is_from_elsewhere(key) {
            return Ok(());
        }
        let Some((Value::Scalar(value), _)) = self.doc.get(map, field)? else { return Ok(()) };
        let Some(says) = value.as_str().map(ToOwned::to_owned) else { return Ok(()) };
        for nth in 0.. {
            let Some(mut made) = Alike::new(self.id, collection, key, nth)? else { return Ok(()) };
            if made.map != *map {
                if self.has_change(&made.hash) {
                    continue;
                }
                return Ok(());
            }
            // Its source may have had it, and given it back, before.
            for again in 1.. {
                let name = format!("{}\0{again}", made.name);
                let (hash, bytes) = begin_text(&mut made.state.fork(), &name, map, field, &says, self.by_word)?;
                if !self.has_change(&hash) {
                    self.doc.delete(map, field)?;
                    self.doc.load_incremental(&bytes)?;
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// Puts what the source of `record` now says of its text into that of the record at `map`, where that
    /// is not what it said of it `before` ([`tell`](Self::tell)), and the edit changes the text at all.
    fn retell<R: Record>(&mut self, map: &ObjId, record: &R, before: Option<&R>) -> Result<bool> {
        let Some(before) = before else { return Ok(false) };
        let Some(now) = lumenna_core::external::retold(before.external(), record.external()) else { return Ok(false) };
        match (before.text(), record.text()) {
            (Some((_, had)), Some((field, has))) => {
                let Some(was) = self.given(before)? else { return Ok(false) };
                let Some((Value::Object(ObjType::Text), text)) = self.doc.get(map, field)? else { return Ok(false) };
                let stood = self.doc.text(&text)?;
                let told = self.tell(map, field, &was, now)?;
                // Said though nothing changes, since what its source says next follows on from it; but where
                // the person had made the change already, what they wrote and what was told are both there.
                if told && had == has {
                    crate::texts::write(&mut self.doc, &text, &stood, self.by_word)?;
                }
                Ok(told)
            }
            _ => Ok(false),
        }
    }

    /// What its source last said the text of `record` is. Where a build before this kept only a hash of
    /// it, whatever that text has been here that matches, if any.
    fn given<R: Record>(&mut self, record: &R) -> Result<Option<String>> {
        let external = record.external();
        if let Some(said) = lumenna_core::external::notes_of(external) {
            return Ok(Some(said.to_owned()));
        }
        // One of the person's own, or whose source says nothing of it.
        if !external.is_some_and(|external| external.said.contains_key("notes")) {
            return Ok(None);
        }
        let gave = |text: &str| lumenna_core::external::gave_notes(external, text);
        let Some((field, had)) = record.text() else { return Ok(None) };
        if gave(had) {
            return Ok(Some(had.to_owned()));
        }
        let Some(text) = self.text_of::<R>(&record.key(), field) else { return Ok(None) };
        let (ObjId::Id(counter, actor, _), Some(root)) = (&text, self.doc.hash_for_opid(&text)) else { return Ok(None) };
        let of_it = automerge::legacy::ObjectId::Id(automerge::legacy::OpId(*counter, actor.clone()));
        let later = self.doc.get_changes(&[root]).into_iter().rev();
        let changed = later.filter(|change| change.decode().operations.iter().any(|op| op.obj == of_it)).map(|change| change.hash());
        for at in changed.chain([root]) {
            let said = self.doc.text_at(&text, [at])?;
            if gave(&said) {
                return Ok(Some(said));
            }
        }
        Ok(None)
    }

    /// What the text of `after` is once its source, which said `was` of it in `before`, is taken in beside
    /// what the person did to it, worked out in this document, a fork to be let go of. `from` is the record
    /// as it stands, where it goes into this document from another year's.
    fn text_once_told<R: Record>(&mut self, after: &R, before: &R, now: &str, was: Option<&str>, from: Option<&Raw>) -> Result<Option<String>> {
        let Some((field, had)) = before.text() else { return Ok(None) };
        let Some(was) = was else {
            // Nobody can say what of it is the person's, so all of it stays.
            return Ok(Some([had, now].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n")));
        };
        if had == was || had == now {
            return Ok(Some(now.to_owned()));
        }
        let key = R::key_string(&after.key());
        let collection = self.collection_for_write(R::COLLECTION)?;
        if let Some(raw) = from {
            self.write_whole(R::COLLECTION, &collection, &key, raw, Some((field, was)))?;
        }
        if let Some((Value::Object(ObjType::Map), map)) = self.doc.get(&collection, key.as_str())?
            && self.tell(&map, field, was, now)?
            && let Some((Value::Object(ObjType::Text), text)) = self.doc.get(&map, field)?
        {
            return Ok(Some(self.doc.text(&text)?));
        }
        Ok(Some(crate::texts::edited(was, had.to_owned(), now)?))
    }

    /// Puts `now` into the text at `field` of `map` as what its source says, which said `was` of it: by
    /// changes every device makes alike, so that two that each hear of it apart put it in once, and beside
    /// what a person did there. False, and nothing done, where what the source said before is not known
    /// here to have been put in so.
    ///
    /// Each thing a source says is a change on the one before, so a word it goes on saying is the same word
    /// still: one the person took out stays out. Where devices were told otherwise apart, what `was` said
    /// is first left alone. **Frozen**, as [`Alike`] is.
    fn tell(&mut self, map: &ObjId, field: &str, was: &str, now: &str) -> Result<bool> {
        let Some(told) = self.told(map, field)? else { return Ok(false) };
        let Some(last) = told.settled(self, was)? else { return Ok(false) };
        told.say(self, &last, now, None)?;
        Ok(true)
    }

    /// Everything the source of the text at `field` of `map` has said of it, where that began with what its
    /// source said.
    fn told(&mut self, map: &ObjId, field: &str) -> Result<Option<Told>> {
        let Some((Value::Object(ObjType::Text), text)) = self.doc.get(map, field)? else { return Ok(None) };
        let Some(root) = self.doc.hash_for_opid(&text) else { return Ok(None) };
        if self.doc.get_change_by_hash(&root).is_none_or(|made| made.timestamp() != 0) {
            return Ok(None);
        }
        let first = self.doc.text_at(&text, [root])?;
        let mut told = Told { doc: self.id, text, by_word: self.by_word, every: [(root, first)].into(), last: vec![root] };
        self.alike.follow(&mut self.doc);
        let mut from = vec![root];
        while let Some(on) = from.pop() {
            for change in self.alike.of.get(&on).into_iter().flatten() {
                if told.every.contains_key(&change.hash) || !change.on.iter().all(|on| told.every.contains_key(on)) {
                    continue;
                }
                let says = self.doc.text_at(&told.text, [change.hash])?;
                if [false, true].iter().any(|by_word| change.by == told.actor(&change.on, *by_word, &says)) {
                    told.last.retain(|last| !change.on.contains(last));
                    told.last.push(change.hash);
                    told.every.insert(change.hash, says);
                    from.push(change.hash);
                }
            }
        }
        Ok(Some(told))
    }

    /// Where what has arrived since `before` has a source say one thing beside another, as two devices that
    /// each had it from there at another time leave it, leaves alone what it said last, as each record has it.
    /// Every device does so alike.
    pub(crate) fn settle_arrived(&mut self, before: &[ChangeHash]) -> Result<()> {
        use automerge::legacy::{Key, ObjectId};
        let notes_said = lumenna_core::external::NOTES_SAID;
        let mut said = std::collections::BTreeSet::new();
        for change in self.doc.get_changes(before) {
            for op in change.decode().operations {
                if let (ObjectId::Id(id), Key::Map(key)) = (op.obj, op.key)
                    && key == notes_said
                {
                    said.insert((id.0, id.1));
                }
            }
        }
        if said.is_empty() {
            return Ok(());
        }
        for name in [Task::COLLECTION, BlockSeries::COLLECTION] {
            let Some(collection) = self.collection_for_read(name) else { continue };
            let keys: Vec<String> = self.doc.keys(&collection).filter(|key| is_from_elsewhere(key)).collect();
            for key in keys {
                let Some((_, map)) = self.doc.get(&collection, key.as_str())? else { continue };
                let Some((_, external)) = self.doc.get(&map, "external")? else { continue };
                let Some((_, ObjId::Id(counter, actor, _))) = self.doc.get(&external, "said")? else { continue };
                if !said.contains(&(counter, actor)) {
                    continue;
                }
                let Some(record) = Reader::new(&self.doc, collection.clone()).map(&key) else { continue };
                let Some(was) = record.map("external").and_then(|external| external.map("said")?.string(notes_said)) else { continue };
                if let Some(told) = self.told(&map, "notes")? {
                    told.settled(self, &was)?;
                }
            }
        }
        Ok(())
    }

    /// What the text at `field` of the record `key` was made with, if it has one.
    fn text_began<R: Record>(&self, key: &R::Key, field: &str) -> Option<String> {
        first_of(&self.doc, &self.text_of::<R>(key, field)?)
    }

    /// The text at `field` of the record `key`.
    fn text_of<R: Record>(&self, key: &R::Key, field: &str) -> Option<ObjId> {
        let collection = self.collection_for_read(R::COLLECTION)?;
        let (_, map) = self.doc.get(&collection, R::key_string(key)).ok()??;
        match self.doc.get(&map, field).ok()?? {
            (Value::Object(ObjType::Text), text) => Some(text),
            _ => None,
        }
    }

    /// The records from somewhere else that were made here once and have gone since, by collection
    /// and key.
    fn gone(&mut self) -> Vec<(&'static str, String)> {
        // Blocks have none: one that is in its document no longer may be in another year's.
        if self.id != DocId::Core {
            return Vec::new();
        }
        // Every change made alike is at time zero, and hardly any other is.
        let alike = self.doc.get_changes(&[]).into_iter().filter(|change| change.timestamp() == 0);
        let keys: std::collections::BTreeSet<String> = alike
            .flat_map(|change| change.decode().operations)
            .filter_map(|op| match op.key {
                automerge::legacy::Key::Map(key) if is_from_elsewhere(&key) => Some(key.to_string()),
                _ => None,
            })
            .collect();
        let mut gone = Vec::new();
        for key in keys {
            for collection in FROM_ELSEWHERE {
                let here = self.collection_for_read(collection).is_some_and(|at| matches!(self.doc.get(&at, key.as_str()), Ok(Some(_))));
                if !here && self.once_had(collection, &key) {
                    gone.push((*collection, key.clone()));
                }
            }
        }
        gone
    }

    /// Makes `gone` here as gone, those this history has never had: the next fetch then knows them as
    /// it did in the history they went from.
    fn take_gone(&mut self, gone: Vec<(&'static str, String)>) -> Result<()> {
        for (collection, key) in gone {
            if self.once_had(collection, &key) || self.make_alike(collection, &key, None, None)?.is_none() {
                continue;
            }
            let at = self.collection_for_write(collection)?;
            self.doc.delete(&at, key.as_str())?;
        }
        Ok(())
    }

    /// Whether the record from somewhere else at `key` of `collection` was ever made here.
    pub(crate) fn once_had(&mut self, collection: &str, key: &str) -> bool {
        matches!(Alike::new(self.id, collection, key, 0), Ok(Some(made)) if self.has_change(&made.hash))
    }

    /// Keeps `raw` to write back first when the record at `collection` and `key` is next created
    /// here, once only.
    pub(crate) fn revive(&mut self, collection: String, key: String, raw: Raw) {
        self.revive.insert((collection, key), raw);
    }

    /// Forgets what [`revive`](Self::revive) kept that was not created after all.
    pub(crate) fn forget_revived(&mut self) {
        self.revive.clear();
    }

    /// What stands of `record` here that this build does not read, at any depth, if anything: a
    /// field it does not name, or a value it reads as nothing or as a default. What an export
    /// carries beside the rest, so an import can write it back.
    pub(crate) fn unknown_of<R: Record>(&self, record: &R) -> Option<Raw> {
        self.raw::<R>(&record.key())?.beyond(&written(record)?.1)
    }

    /// A record's fields as they stand, known or not, or `None` if it is not here or is
    /// inline.
    pub(crate) fn raw<R: Record>(&self, key: &R::Key) -> Option<Raw> {
        self.raw_at(R::COLLECTION, &R::key_string(key))
    }

    /// [`raw`](Self::raw), of the record at `key` in `collection`.
    fn raw_at(&self, collection: &str, key: &str) -> Option<Raw> {
        let collection = self.collection_for_read(collection)?;
        match self.doc.get(&collection, key).ok()?? {
            (Value::Object(ObjType::Map), obj) => Some(Raw::read_map(&self.doc, &obj)),
            _ => None,
        }
    }

    /// Writes a record copied from elsewhere exactly as it was, then `record` over it with
    /// only what differs from `before` — so a move keeps what this build cannot read. `began` is what
    /// its text was made with where it was, so that two devices moving it apart begin it alike.
    ///
    /// # Errors
    ///
    /// If the record does not belong in this document, or Automerge refuses the write.
    pub(crate) fn put_moved<R: Record>(&mut self, raw: &Raw, record: &R, before: &R, began: Option<&str>) -> Result<()> {
        self.check_domain(R::DOMAIN)?;
        let collection = self.collection_for_write(R::COLLECTION)?;
        let text = before.text().map(|(field, _)| field).zip(began);
        self.write_whole(R::COLLECTION, &collection, &R::key_string(&record.key()), raw, text)?;
        self.put(record, Some(before))
    }

    /// Removes a record outright.
    ///
    /// This is *purge*, not delete. Trash and undo are `deleted_at` on the record itself,
    /// which syncs and can be reversed; this is what emptying the trash does, and
    /// nothing else should call it.
    ///
    /// # Errors
    ///
    /// If the record does not belong in this document, or Automerge refuses the write.
    pub(crate) fn purge<R: Record>(&mut self, key: &R::Key) -> Result<()> {
        self.check_domain(R::DOMAIN)?;
        if let Some(collection) = self.collection_for_read(R::COLLECTION) {
            let key = R::key_string(key);
            if self.doc.get(&collection, key.as_str())?.is_some() {
                self.doc.delete(&collection, key.as_str())?;
            }
            if R::INLINE {
                let fields = format!("{key}/");
                let owned: Vec<String> =
                    self.doc.keys(&collection).filter(|k| k.starts_with(&fields)).collect();
                for field in owned {
                    self.doc.delete(&collection, field.as_str())?;
                }
            }
        }
        Ok(())
    }

    /// Reads every record of one kind, skipping any that cannot be understood.
    fn hydrate<R: Record>(&self, skipped: &mut Vec<Skipped>) -> BTreeMap<R::Key, R> {
        let Some(collection) = self.collection_for_read(R::COLLECTION) else {
            return BTreeMap::new();
        };
        let reader = Reader::new(&self.doc, collection.clone());
        // An inline record is every key `<record>/...`; a map at a bare key is either an
        // ordinary record or an inline one written before it was inline. Where both exist the
        // inline form is the newer, since writing it deletes the map.
        let mut keys: Vec<(String, bool)> = Vec::new();
        let mut inline = std::collections::BTreeSet::new();
        for key in reader.keys() {
            match key.split_once('/') {
                Some((record, _)) if R::INLINE => {
                    if inline.insert(record.to_owned()) {
                        keys.push((record.to_owned(), true));
                    }
                }
                _ => keys.push((key, false)),
            }
        }
        keys.retain(|(key, is_inline)| *is_inline || !inline.contains(key));

        let mut out = BTreeMap::new();
        for (key, is_inline) in keys {
            let fields = if is_inline {
                Some(Reader::inline(&self.doc, collection.clone(), format!("{key}/")))
            } else {
                reader.map(&key)
            };
            self.read_one::<R>(&key, fields, &mut out, skipped);
        }
        out
    }

    /// Reads one record from its fields into `out`, or notes it skipped.
    fn read_one<R: Record>(
        &self,
        key: &str,
        fields: Option<Reader<'_, AutoCommit>>,
        out: &mut BTreeMap<R::Key, R>,
        skipped: &mut Vec<Skipped>,
    ) {
        let record = R::parse_key(key).zip(fields).and_then(|(parsed, fields)| R::hydrate(&fields, parsed));
        match record {
            Some(record) => {
                out.insert(record.key(), record);
            }
            None => skipped.push(Skipped { doc: self.id, collection: R::COLLECTION, key: key.to_owned() }),
        }
    }

    /// Reads again the records of one kind that `touched` names, into `out` as it was read
    /// before: each removed, then read as it now stands, if it still exists.
    fn rehydrate<R: Record>(&self, touched: &Touched, out: &mut BTreeMap<R::Key, R>, skipped: &mut Vec<Skipped>) {
        let Some(keys) = touched.get(R::COLLECTION) else { return };
        let Some(keys) = keys else {
            skipped.retain(|s| s.collection != R::COLLECTION);
            *out = self.hydrate::<R>(skipped);
            return;
        };
        let records: std::collections::BTreeSet<&str> = keys
            .iter()
            .map(|key| if R::INLINE { key.split_once('/').map_or(key.as_str(), |(record, _)| record) } else { key })
            .collect();
        let collection = self.collection_for_read(R::COLLECTION);
        let reader = collection.clone().map(|obj| Reader::new(&self.doc, obj));
        for key in records {
            skipped.retain(|s| !(s.collection == R::COLLECTION && s.key == key));
            if let Some(parsed) = R::parse_key(key) {
                out.remove(&parsed);
            }
            let (Some(collection), Some(reader)) = (&collection, &reader) else { continue };
            let prefix = format!("{key}/");
            let fields = if R::INLINE && self.doc.keys(collection).any(|k| k.starts_with(&prefix)) {
                Some(Reader::inline(&self.doc, collection.clone(), prefix))
            } else {
                match reader.map(key) {
                    Some(fields) => Some(fields),
                    // Gone: purged, or never more than a key this build does not read.
                    None if self.doc.get(collection, key).ok().flatten().is_none() => continue,
                    None => None,
                }
            };
            self.read_one::<R>(key, fields, out, skipped);
        }
    }

    /// Brings a part read at `before` (see [`Doc::part`]) up to `after`, reading again only
    /// the records the changes between touched. False when the changes cannot be followed
    /// record by record, and the caller reads the whole document instead.
    pub(crate) fn refresh_part(
        &mut self,
        before: &[ChangeHash],
        after: &[ChangeHash],
        part: &mut Snapshot,
        skipped: &mut Vec<Skipped>,
    ) -> bool {
        let Some(touched) = touched(&self.doc.diff(before, after)) else { return false };
        let s = skipped;
        match self.id.domain() {
            Domain::Core => {
                self.rehydrate::<Task>(&touched, &mut part.tasks, s);
                self.rehydrate::<TaskCompletion>(&touched, &mut part.completions, s);
                self.rehydrate::<Project>(&touched, &mut part.projects, s);
                self.rehydrate::<Label>(&touched, &mut part.labels, s);
                self.rehydrate::<Section>(&touched, &mut part.sections, s);
                self.rehydrate::<SavedFilter>(&touched, &mut part.saved_filters, s);
                self.rehydrate::<Template>(&touched, &mut part.templates, s);
                self.rehydrate::<Calendar>(&touched, &mut part.calendars, s);
                self.rehydrate::<Reminder>(&touched, &mut part.reminders, s);
                self.rehydrate::<ReminderAck>(&touched, &mut part.acks, s);
                if touched.contains_key("settings") {
                    part.settings = self.settings();
                }
            }
            Domain::Devices => self.rehydrate::<Device>(&touched, &mut part.devices, s),
            Domain::Blocks => {
                self.rehydrate::<BlockSeries>(&touched, &mut part.series, s);
                self.rehydrate::<BlockException>(&touched, &mut part.exceptions, s);
                self.rehydrate::<BlockAssignment>(&touched, &mut part.assignments, s);
            }
        }
        true
    }
}

/// What a set of changes touched: by root collection, the keys within it, or `None` for the
/// collection as a whole.
type Touched = BTreeMap<String, Option<std::collections::BTreeSet<String>>>;

/// More patches than this and reading the document whole is the cheaper way.
const PATCHES_FOLLOWED: usize = 20_000;

/// Which collections and records `patches` touched: each patch's path, with the key it puts
/// or deletes, starts at a root collection, then the record's key within it. `None` when a
/// patch is not that shape.
fn touched(patches: &[automerge::Patch]) -> Option<Touched> {
    use automerge::{PatchAction, Prop};
    if patches.len() > PATCHES_FOLLOWED {
        return None;
    }
    let mut touched = Touched::new();
    for patch in patches {
        let mut props = patch.path.iter().map(|(_, prop)| prop);
        let own = match &patch.action {
            PatchAction::PutMap { key, .. } | PatchAction::DeleteMap { key } => Some(Prop::Map(key.clone())),
            PatchAction::Increment { prop, .. } | PatchAction::Conflict { prop } => Some(prop.clone()),
            _ => None,
        };
        let first = props.next().cloned().or_else(|| own.clone());
        let second = props.next().cloned().or(if patch.path.len() == 1 { own } else { None });
        let Some(Prop::Map(collection)) = first else { return None };
        match second {
            None => {
                touched.insert(collection, None);
            }
            Some(Prop::Map(key)) => {
                if let Some(keys) = touched.entry(collection).or_insert_with(|| Some(Default::default())) {
                    keys.insert(key);
                }
            }
            Some(Prop::Seq(_)) => return None,
        }
    }
    Some(touched)
}

/// A record that could not be read, and was left out rather than failing the load.
///
/// Merge can produce documents that make no sense, and loading must tolerate them. But
/// tolerating is not the same as hiding: a task that silently fails to appear is
/// indistinguishable from a task that was deleted, and the user deserves to know which
/// happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// Which document it was in.
    pub doc: DocId,
    /// Which collection.
    pub collection: &'static str,
    /// Its key, as stored.
    pub key: String,
}

/// What hydrating a set of documents had to leave out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HydrationReport {
    /// Records that could not be read.
    pub skipped: Vec<Skipped>,
}

impl HydrationReport {
    /// Whether everything loaded.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.skipped.is_empty()
    }
}

/// The documents currently loaded, and the API for changing them.
///
/// `core` and `devices` are always present. Year documents appear as they are opened, which
/// is what lazy loading means in practice — a watch showing today holds one year, not
/// five.
pub struct Documents {
    core: Doc,
    devices: Doc,
    blocks: BTreeMap<i16, Doc>,
    /// As each [`Doc`]'s, for the years still to be opened.
    pub(crate) by_word: bool,
}

impl Default for Documents {
    fn default() -> Self {
        Self::new()
    }
}

impl Documents {
    /// An empty store: `core` and `devices`, no years yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: Doc::new(DocId::Core),
            devices: Doc::new(DocId::Devices),
            blocks: BTreeMap::new(),
            by_word: true,
        }
    }

    /// Has notes written the way every device in the list follows: a change to how they are kept
    /// waits for the last of them ([`crate::texts`]). To be asked again as the list changes.
    pub(crate) fn note_devices(&mut self) {
        let devices = self.devices.hydrate::<Device>(&mut Vec::new());
        self.by_word = devices.values().all(|device| device.schema >= lumenna_core::model::TEXTS_BY_WORD);
        let by_word = self.by_word;
        for doc in self.iter_mut() {
            doc.by_word = by_word;
        }
    }

    /// The `core` document.
    pub fn core(&mut self) -> &mut Doc {
        &mut self.core
    }

    /// The `devices` document.
    pub fn devices(&mut self) -> &mut Doc {
        &mut self.devices
    }

    /// The `core` document, read-only.
    #[must_use]
    pub fn core_ref(&self) -> &Doc {
        &self.core
    }

    /// Any document by name, unless it is a year not here.
    fn get(&self, id: DocId) -> Option<&Doc> {
        match id {
            DocId::Core => Some(&self.core),
            DocId::Devices => Some(&self.devices),
            DocId::Blocks(year) => self.blocks.get(&year),
        }
    }

    /// Any document by name, creating a year's from its genesis if it is not here yet.
    pub fn get_mut(&mut self, id: DocId) -> &mut Doc {
        match id {
            DocId::Core => &mut self.core,
            DocId::Devices => &mut self.devices,
            DocId::Blocks(year) => self.blocks(year),
        }
    }

    /// One year of blocks, opening an empty one if that year is not loaded.
    pub fn blocks(&mut self, year: i16) -> &mut Doc {
        let by_word = self.by_word;
        self.blocks.entry(year).or_insert_with(|| Doc { by_word, ..Doc::new(DocId::Blocks(year)) })
    }

    /// A copy of every loaded document, as an independent replica.
    ///
    /// Each fork gets its own actor, so the result behaves as a second device that has
    /// already synced everything this one has — which is exactly what pairing produces,
    /// and what a convergence test needs as its starting point.
    pub fn fork(&mut self) -> Self {
        let mut blocks = BTreeMap::new();
        for (year, doc) in &mut self.blocks {
            blocks.insert(*year, doc.fork());
        }
        Self { core: self.core.fork(), devices: self.devices.fork(), blocks, by_word: self.by_word }
    }

    /// Merges another replica of the same store, document by document.
    ///
    /// # Errors
    ///
    /// If any document refuses the merge.
    pub fn merge(&mut self, other: &mut Self) -> Result<()> {
        self.core.merge(&mut other.core)?;
        self.devices.merge(&mut other.devices)?;
        for (year, doc) in &mut other.blocks {
            self.blocks
                .entry(*year)
                .or_insert_with(|| Doc::new(DocId::Blocks(*year)))
                .merge(doc)?;
        }
        Ok(())
    }

    /// Adopts an already-loaded document.
    pub fn insert(&mut self, doc: Doc) {
        let doc = Doc { by_word: self.by_word, ..doc };
        match doc.id() {
            DocId::Core => self.core = doc,
            DocId::Devices => self.devices = doc,
            DocId::Blocks(year) => {
                self.blocks.insert(year, doc);
            }
        }
    }

    /// Every loaded document.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Doc> {
        std::iter::once(&mut self.core)
            .chain(std::iter::once(&mut self.devices))
            .chain(self.blocks.values_mut())
    }

    /// Whether a year is already loaded.
    #[must_use]
    pub fn has_year(&self, year: i16) -> bool {
        self.blocks.contains_key(&year)
    }

    /// Which years are loaded.
    #[must_use]
    pub fn loaded_years(&self) -> Vec<i16> {
        self.blocks.keys().copied().collect()
    }

    /// Materializes everything loaded into the view core queries over.
    ///
    /// The result is **not repaired**. Call [`Snapshot::repair`] before walking the tree or
    /// evaluating dependencies; it is separate because the caller may want to report what
    /// it changed, and because a snapshot taken purely to read one field does not need it.
    #[must_use]
    pub fn snapshot(&self) -> (Snapshot, HydrationReport) {
        let mut report = HydrationReport::default();
        let mut snapshot = Snapshot::default();
        let docs = std::iter::once(&self.core).chain(std::iter::once(&self.devices)).chain(self.blocks.values());
        for doc in docs {
            absorb(&mut snapshot, doc.id(), &doc.part(&mut report.skipped));
        }
        (snapshot, report)
    }
}

impl Doc {
    /// What this document holds, materialized: its part of a snapshot, every other field
    /// empty. The parts never overlap, so a snapshot is each document's part put together
    /// ([`absorb`]), and a part read once serves until its own document moves.
    pub(crate) fn part(&self, s: &mut Vec<Skipped>) -> Snapshot {
        match self.id.domain() {
            Domain::Core => Snapshot {
                tasks: self.hydrate::<Task>(s),
                completions: self.hydrate::<TaskCompletion>(s),
                projects: self.hydrate::<Project>(s),
                labels: self.hydrate::<Label>(s),
                sections: self.hydrate::<Section>(s),
                saved_filters: self.hydrate::<SavedFilter>(s),
                templates: self.hydrate::<Template>(s),
                calendars: self.hydrate::<Calendar>(s),
                reminders: self.hydrate::<Reminder>(s),
                acks: self.hydrate::<ReminderAck>(s),
                settings: self.settings(),
                ..Snapshot::default()
            },
            Domain::Devices => Snapshot { devices: self.hydrate::<Device>(s), ..Snapshot::default() },
            Domain::Blocks => Snapshot {
                series: self.hydrate::<BlockSeries>(s),
                exceptions: self.hydrate::<BlockException>(s),
                assignments: self.hydrate::<BlockAssignment>(s),
                ..Snapshot::default()
            },
        }
    }
}

/// A part of the snapshot as kept between runs (see `Store::snapshot`): its records as lists,
/// since JSON has no map keyed by a pair (an exception's, an acknowledgement's), each map built
/// again by its records' own keys.
#[derive(serde::Serialize)]
struct KeptRef<'a> {
    tasks: Vec<&'a Task>,
    completions: Vec<&'a TaskCompletion>,
    projects: Vec<&'a Project>,
    labels: Vec<&'a Label>,
    sections: Vec<&'a Section>,
    saved_filters: Vec<&'a SavedFilter>,
    templates: Vec<&'a Template>,
    calendars: Vec<&'a Calendar>,
    reminders: Vec<&'a Reminder>,
    acks: Vec<&'a ReminderAck>,
    settings: &'a lumenna_core::model::Settings,
    devices: Vec<&'a Device>,
    series: Vec<&'a BlockSeries>,
    exceptions: Vec<&'a BlockException>,
    assignments: Vec<&'a BlockAssignment>,
}

#[derive(serde::Deserialize)]
struct Kept {
    tasks: Vec<Task>,
    completions: Vec<TaskCompletion>,
    projects: Vec<Project>,
    labels: Vec<Label>,
    #[serde(default)]
    sections: Vec<Section>,
    saved_filters: Vec<SavedFilter>,
    #[serde(default)]
    templates: Vec<Template>,
    #[serde(default)]
    calendars: Vec<Calendar>,
    reminders: Vec<Reminder>,
    acks: Vec<ReminderAck>,
    settings: lumenna_core::model::Settings,
    devices: Vec<Device>,
    series: Vec<BlockSeries>,
    exceptions: Vec<BlockException>,
    assignments: Vec<BlockAssignment>,
}

/// A part of the snapshot (see [`Doc::part`]) as kept between runs.
pub(crate) fn encode_part(part: &Snapshot) -> Vec<u8> {
    let kept = KeptRef {
        tasks: part.tasks.values().collect(),
        completions: part.completions.values().collect(),
        projects: part.projects.values().collect(),
        labels: part.labels.values().collect(),
        sections: part.sections.values().collect(),
        saved_filters: part.saved_filters.values().collect(),
        templates: part.templates.values().collect(),
        calendars: part.calendars.values().collect(),
        reminders: part.reminders.values().collect(),
        acks: part.acks.values().collect(),
        settings: &part.settings,
        devices: part.devices.values().collect(),
        series: part.series.values().collect(),
        exceptions: part.exceptions.values().collect(),
        assignments: part.assignments.values().collect(),
    };
    serde_json::to_vec(&kept).unwrap_or_default()
}

/// A part kept by [`encode_part`], or nothing where it does not read as one.
pub(crate) fn decode_part(bytes: &[u8]) -> Option<Snapshot> {
    fn keyed<R: Record>(records: Vec<R>) -> BTreeMap<R::Key, R> {
        records.into_iter().map(|record| (record.key(), record)).collect()
    }
    let kept: Kept = serde_json::from_slice(bytes).ok()?;
    Some(Snapshot {
        tasks: keyed(kept.tasks),
        completions: keyed(kept.completions),
        projects: keyed(kept.projects),
        labels: keyed(kept.labels),
        sections: keyed(kept.sections),
        saved_filters: keyed(kept.saved_filters),
        templates: keyed(kept.templates),
        calendars: keyed(kept.calendars),
        reminders: keyed(kept.reminders),
        acks: keyed(kept.acks),
        settings: kept.settings,
        devices: keyed(kept.devices),
        series: keyed(kept.series),
        exceptions: keyed(kept.exceptions),
        assignments: keyed(kept.assignments),
        ..Snapshot::default()
    })
}

/// Puts document `id`'s part (see [`Doc::part`]) into `snapshot`.
pub(crate) fn absorb(snapshot: &mut Snapshot, id: DocId, part: &Snapshot) {
    match id.domain() {
        Domain::Core => {
            snapshot.tasks.clone_from(&part.tasks);
            snapshot.completions.clone_from(&part.completions);
            snapshot.projects.clone_from(&part.projects);
            snapshot.labels.clone_from(&part.labels);
            snapshot.sections.clone_from(&part.sections);
            snapshot.saved_filters.clone_from(&part.saved_filters);
            snapshot.templates.clone_from(&part.templates);
            snapshot.calendars.clone_from(&part.calendars);
            snapshot.reminders.clone_from(&part.reminders);
            snapshot.acks.clone_from(&part.acks);
            snapshot.settings.clone_from(&part.settings);
        }
        Domain::Devices => snapshot.devices.clone_from(&part.devices),
        Domain::Blocks => {
            snapshot.series.extend(part.series.iter().map(|(k, v)| (*k, v.clone())));
            snapshot.exceptions.extend(part.exceptions.iter().map(|(k, v)| (*k, v.clone())));
            snapshot.assignments.extend(part.assignments.iter().map(|(k, v)| (*k, v.clone())));
        }
    }
}

impl Doc {
    /// Reads the settings singleton, falling back to defaults for anything unreadable.
    #[must_use]
    pub fn settings(&self) -> Settings {
        self.collection_for_read("settings")
            .map(|obj| read_settings(&Reader::new(&self.doc, obj)))
            .unwrap_or_default()
    }

    /// Writes the settings that differ from `before`.
    ///
    /// # Errors
    ///
    /// If this is not the `core` document, or Automerge refuses the write.
    pub fn put_settings(&mut self, now: &Settings, before: Option<&Settings>) -> Result<()> {
        self.check_domain(Domain::Core)?;
        let obj = self.collection_for_write("settings")?;
        let mut writer = Writer::new(&mut self.doc, obj);
        write_settings(&mut writer, before, now)
    }
}

/// Generates the typed write methods, one pair per record type.
///
/// Typed rather than a public generic `put::<Task>`: the shard a record lands in is not
/// something a caller should have to know, and stating it in the method's own documentation
/// is worth more than the lines this saves.
macro_rules! core_methods {
    ($($put:ident, $purge:ident, $ty:ty, $key:ty, $what:literal;)*) => {
        impl Documents {
            $(
                #[doc = concat!("Creates or updates ", $what, " in `core`.")]
                ///
                /// Pass the version the user edited as `before`, or `None` to create. See
                /// [`Doc::put`] for why that distinction matters.
                ///
                /// # Errors
                ///
                /// If Automerge refuses the write.
                pub fn $put(&mut self, record: &$ty, before: Option<&$ty>) -> Result<()> {
                    self.core.put(record, before)
                }

                #[doc = concat!("Permanently removes ", $what, ". This is emptying the trash, not deleting.")]
                ///
                /// # Errors
                ///
                /// If Automerge refuses the write.
                pub fn $purge(&mut self, key: &$key) -> Result<()> {
                    self.core.purge::<$ty>(key)
                }
            )*
        }
    };
}

use lumenna_core::id::{CalendarId, CompletionId, FilterId, LabelId, ReminderId, SectionId, TaskId, TemplateId};

core_methods! {
    put_task, purge_task, Task, TaskId, "a task";
    put_completion, purge_completion, TaskCompletion, CompletionId, "a completion";
    put_project, purge_project, Project, ProjectId, "a project";
    put_label, purge_label, Label, LabelId, "a label";
    put_section, purge_section, Section, SectionId, "a section";
    put_filter, purge_filter, SavedFilter, FilterId, "a saved filter";
    put_template, purge_template, Template, TemplateId, "a template";
    put_calendar, purge_calendar, Calendar, CalendarId, "a calendar";
    put_reminder, purge_reminder, Reminder, ReminderId, "a reminder";
}

impl Documents {
    /// Creates or updates a reminder acknowledgement in `core`.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn put_ack(&mut self, ack: &ReminderAck, before: Option<&ReminderAck>) -> Result<()> {
        self.core.put(ack, before)
    }

    /// Creates or updates a device in the roster.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn put_device(&mut self, device: &Device, before: Option<&Device>) -> Result<()> {
        self.devices.put(device, before)
    }

    /// Creates or updates a block series, in the year it starts, a one-off's sittings with it.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn put_series(&mut self, s: &BlockSeries, before: Option<&BlockSeries>) -> Result<()> {
        let year = s.start_date.year();
        if s.is_recurring() {
            self.note_recurring_year(year)?;
        }
        match before {
            // A series lives in the year it starts, so a new start year is a new document.
            // Writing only the changed fields there would leave a record missing everything
            // else, so it is written whole and removed from the old year. The old year has to
            // be loaded for that removal to reach the disk, which is why anything editing by
            // identifier loads every year.
            Some(was) if was.start_date.year() != year => {
                let from = was.start_date.year();
                let raw = self.blocks(from).raw::<BlockSeries>(&was.id);
                // With what its source said, where what it says next is to go in beside what the person did.
                let began = match self.blocks(from).given(was)? {
                    Some(said) => Some(said),
                    None => was.text().and_then(|(field, _)| self.blocks(from).text_began::<BlockSeries>(&was.id, field)),
                };
                self.blocks(from).purge::<BlockSeries>(&was.id)?;
                match raw {
                    Some(raw) => self.blocks(year).put_moved(&raw, s, was, began.as_deref())?,
                    None => self.blocks(year).put(s, None)?,
                }
                self.move_sittings(was.id, from, year)
            }
            _ => self.blocks(year).put(s, before),
        }
    }

    /// Takes a one-off block's sittings from one year's document to another's with it: they name
    /// no day, so a sitting is looked for and written in the year its block starts
    /// ([`assignment_year`]). One naming a day stays in that day's year.
    fn move_sittings(&mut self, series: lumenna_core::SeriesId, from: i16, to: i16) -> Result<()> {
        let one_off = lumenna_core::model::BlockRef::OneOff(series);
        let held = self.blocks(from).hydrate::<BlockAssignment>(&mut Vec::new());
        for sitting in held.values().filter(|a| a.block_ref == one_off) {
            let raw = self.blocks(from).raw::<BlockAssignment>(&sitting.id);
            self.blocks(from).purge::<BlockAssignment>(&sitting.id)?;
            match raw {
                Some(raw) => self.blocks(to).put_moved(&raw, sitting, sitting, None)?,
                None => self.blocks(to).put(sitting, None)?,
            }
        }
        Ok(())
    }

    /// Ensures `core` is at its current schema. See [`Doc::ensure_schema`].
    ///
    /// # Errors
    ///
    /// If Automerge refuses the change.
    pub fn ensure_schema(&mut self) -> Result<bool> {
        self.core.ensure_schema()
    }

    /// The years whose document holds at least one recurring series.
    ///
    /// A series lives in the year it starts but recurs into every year after, so
    /// showing a day means loading its own year **and** each of these before it. One-off
    /// blocks never need that, which is why this is an index of recurring years rather than
    /// a reason to load every year there is.
    #[must_use]
    pub fn recurring_years(&self) -> Vec<i16> {
        let Some(obj) = self.core.collection_for_read(SERIES_YEARS) else {
            return Vec::new();
        };
        let reader = Reader::new(&self.core.doc, obj);
        reader
            .keys()
            .into_iter()
            .filter(|k| reader.bool(k) == Some(true))
            .filter_map(|k| k.parse().ok())
            .collect()
    }

    /// Records that `year` holds a recurring series. Only ever adds, and writes nothing
    /// when the year is already there.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn note_recurring_year(&mut self, year: i16) -> Result<()> {
        self.core.ensure_schema()?;
        let Some(obj) = self.core.collection_for_read(SERIES_YEARS) else {
            return Ok(());
        };
        let key = year.to_string();
        if Reader::new(&self.core.doc, obj.clone()).bool(&key) != Some(true) {
            self.core.doc.put(&obj, key.as_str(), true)?;
        }
        Ok(())
    }

    /// Creates or updates an exception, in the year of the occurrence it modifies.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn put_exception(
        &mut self,
        e: &BlockException,
        before: Option<&BlockException>,
    ) -> Result<()> {
        self.blocks(e.original_date.year()).put(e, before)
    }

    /// Creates or updates an assignment, in the year of the block occurrence it is for.
    ///
    /// **`year` is explicit, and has to be.** An assignment to a recurring block names its
    /// occurrence date and could be sharded from that, but
    /// [`BlockRef::OneOff`](lumenna_core::model::BlockRef::OneOff) carries only the series
    /// identifier — deliberately, so that moving a one-off block carries its assignments
    /// with it. The consequence is that the store cannot derive the year without
    /// reading the series, which may live in a document that is not loaded. The caller
    /// knows the block; the store does not.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn put_assignment(
        &mut self,
        year: i16,
        a: &BlockAssignment,
        before: Option<&BlockAssignment>,
    ) -> Result<()> {
        self.blocks(year).put(a, before)
    }

    /// Writes the settings that differ from `before`.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn put_settings(&mut self, now: &Settings, before: Option<&Settings>) -> Result<()> {
        self.core.put_settings(now, before)
    }

    /// Permanently removes a reminder acknowledgement.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn purge_ack(&mut self, key: &(lumenna_core::id::ReminderId, civil::Date)) -> Result<()> {
        self.core.purge::<ReminderAck>(key)
    }

    /// Permanently removes a device from the roster. This is unpairing.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn purge_device(&mut self, key: &lumenna_core::id::NodeId) -> Result<()> {
        self.devices.purge::<Device>(key)
    }

    /// Permanently removes a block series from one year.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn purge_series(&mut self, year: i16, key: &lumenna_core::id::SeriesId) -> Result<()> {
        self.blocks(year).purge::<BlockSeries>(key)
    }

    /// Permanently removes an exception, restoring the occurrence the rule would produce.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn purge_exception(
        &mut self,
        key: &(lumenna_core::id::SeriesId, civil::Date),
    ) -> Result<()> {
        self.blocks(key.1.year()).purge::<BlockException>(key)
    }

    /// Permanently removes an assignment.
    ///
    /// # Errors
    ///
    /// If Automerge refuses the write.
    pub fn purge_assignment(
        &mut self,
        year: i16,
        key: &lumenna_core::id::AssignmentId,
    ) -> Result<()> {
        self.blocks(year).purge::<BlockAssignment>(key)
    }

    /// Applies an [`Edit`] computed by [`lumenna_core::edit`].
    ///
    /// The whole edit or none of it, as far as the in-memory documents are concerned: an
    /// error part-way leaves earlier changes applied, which Automerge has already recorded
    /// as operations and which `Store::write` will persist. That is the honest outcome —
    /// pretending otherwise would mean a rollback mechanism the CRDT does not have — and it
    /// is why the operations in `core::edit` are written so that every change in one edit is
    /// independently valid.
    ///
    /// # Errors
    ///
    /// If any record does not belong in its document, or Automerge refuses a write.
    pub fn apply(&mut self, edit: &Edit) -> Result<()> {
        self.core.make_all_alike(&made_new(edit))?;
        for change in &edit.changes {
            self.apply_change(change)?;
        }
        Ok(())
    }

    /// Has the notes of each record of `edit`, which takes in what a source says, be what they are once
    /// that is put in beside what the person did to them, rather than the source's alone.
    pub(crate) fn beside_the_persons(&mut self, edit: &mut Edit) -> Result<()> {
        use lumenna_core::external::retold;
        // One fork of each document for them all: each costs as much as the document is long.
        let mut forks: BTreeMap<DocId, Doc> = BTreeMap::new();
        for change in &mut edit.changes {
            match change {
                Change::Task(t) => {
                    let (Some(before), Some(after)) = (&t.before, &mut t.after) else { continue };
                    let Some(now) = retold(before.external.as_ref(), after.external.as_ref()) else { continue };
                    let was = self.core.given(before)?;
                    let fork = forks.entry(DocId::Core).or_insert_with(|| self.core.fork());
                    if let Some(notes) = fork.text_once_told(after, before, now, was.as_deref(), None)? {
                        after.notes = notes;
                    }
                }
                Change::Series(t) => {
                    let (Some(before), Some(after)) = (&t.before, &mut t.after) else { continue };
                    let Some(now) = retold(before.external.as_ref(), after.external.as_ref()) else { continue };
                    let (from, to) = (before.start_date.year(), after.start_date.year());
                    let was = self.blocks(from).given(before)?;
                    let raw = if from == to { None } else { self.blocks(from).raw::<BlockSeries>(&before.id) };
                    let fork = forks.entry(DocId::Blocks(to)).or_insert_with(|| self.blocks(to).fork());
                    if let Some(notes) = fork.text_once_told(after, before, now, was.as_deref(), raw.as_ref())? {
                        after.notes = notes;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn apply_change(&mut self, change: &Change) -> Result<()> {
        match change {
            Change::Task(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_task(after, before.as_ref()),
                (Some(before), None) => self.purge_task(&before.id),
                (None, None) => Ok(()),
            },
            Change::Completion(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_completion(after, before.as_ref()),
                (Some(before), None) => self.purge_completion(&before.id),
                (None, None) => Ok(()),
            },
            Change::Project(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_project(after, before.as_ref()),
                (Some(before), None) => self.purge_project(&before.id),
                (None, None) => Ok(()),
            },
            Change::Label(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_label(after, before.as_ref()),
                (Some(before), None) => self.purge_label(&before.id),
                (None, None) => Ok(()),
            },
            Change::Section(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_section(after, before.as_ref()),
                (Some(before), None) => self.purge_section(&before.id),
                (None, None) => Ok(()),
            },
            Change::Filter(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_filter(after, before.as_ref()),
                (Some(before), None) => self.purge_filter(&before.id),
                (None, None) => Ok(()),
            },
            Change::Template(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_template(after, before.as_ref()),
                (Some(before), None) => self.purge_template(&before.id),
                (None, None) => Ok(()),
            },
            Change::Calendar(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_calendar(after, before.as_ref()),
                (Some(before), None) => self.purge_calendar(&before.id),
                (None, None) => Ok(()),
            },
            Change::Reminder(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_reminder(after, before.as_ref()),
                (Some(before), None) => self.purge_reminder(&before.id),
                (None, None) => Ok(()),
            },
            Change::Ack(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_ack(after, before.as_ref()),
                (Some(before), None) => {
                    self.purge_ack(&(before.reminder_id, before.occurrence_date))
                }
                (None, None) => Ok(()),
            },
            Change::Series(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_series(after, before.as_ref()),
                (Some(before), None) => {
                    self.purge_series(before.start_date.year(), &before.id)
                }
                (None, None) => Ok(()),
            },
            Change::Exception(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_exception(after, before.as_ref()),
                (Some(before), None) => {
                    self.purge_exception(&(before.series_id, before.original_date))
                }
                (None, None) => Ok(()),
            },
            Change::Assignment { year, transition } => {
                match (&transition.before, &transition.after) {
                    (before, Some(after)) => self.put_assignment(*year, after, before.as_ref()),
                    (Some(before), None) => self.purge_assignment(*year, &before.id),
                    (None, None) => Ok(()),
                }
            }
            Change::Device(t) => match (&t.before, &t.after) {
                (before, Some(after)) => self.put_device(after, before.as_ref()),
                (Some(before), None) => self.purge_device(&before.node_id),
                (None, None) => Ok(()),
            },
            Change::Settings { before, after } => self.put_settings(after, Some(before)),
        }
    }
}

/// The occurrence date an assignment is for, when it has one.
#[must_use]
pub fn assignment_year(a: &BlockAssignment, series: Option<&BlockSeries>) -> Option<i16> {
    a.block_ref
        .date()
        .map(civil::Date::year)
        .or_else(|| series.map(|s| s.start_date.year()))
}

/// What a generation of the store keeps at each document's root about itself (see
/// [`crate::generation`]): never copied into the next generation, which writes its own.
pub(crate) const GENERATION_KEYS: &[&str] = &["generation", "rebuilt_from", "erased", "postponed"];

/// Whether a record, by its collection and key in it and its fields, goes on into a document
/// written from another: false for what an erasure erased.
pub(crate) type Keep<'a> = &'a dyn Fn(&str, &str, &Raw) -> bool;

impl Doc {
    /// A text value at the root, if there is one.
    pub(crate) fn root_text(&self, key: &str) -> Option<String> {
        match self.doc.get(ROOT, key).ok()?? {
            (Value::Scalar(value), _) => value.as_str().map(str::to_owned),
            _ => None,
        }
    }

    /// Sets a text value at the root.
    pub(crate) fn set_root_text(&mut self, key: &str, value: &str) -> Result<()> {
        self.doc.put(ROOT, key, value)?;
        Ok(())
    }

    /// Every change this document holds, each after those it follows on from.
    pub(crate) fn changes(&mut self) -> Vec<automerge::Change> {
        self.doc.get_changes(&[])
    }

    /// The change that said what this document was rebuilt from, where it was.
    pub(crate) fn rebuild_change(&mut self) -> Option<automerge::Change> {
        let Ok(Some((_, ObjId::Id(counter, actor, _)))) = self.doc.get(ROOT, "rebuilt_from") else { return None };
        let made = |change: &automerge::Change| (change.start_op().get()..=change.max_op()).contains(&counter);
        self.changes().into_iter().find(|change| *change.actor_id() == actor && made(change))
    }

    /// The heads of what this document holds of `seen`: the last that both it and a history with
    /// exactly that had, whatever either has besides.
    pub(crate) fn heads_within(&mut self, seen: &Seen) -> Vec<ChangeHash> {
        let mut heads = std::collections::BTreeSet::new();
        for change in self.changes().iter().filter(|change| seen.holds(change)) {
            for dep in change.deps() {
                heads.remove(dep);
            }
            heads.insert(change.hash());
        }
        heads.into_iter().collect()
    }

    /// This document as it stood at `heads`, as many of them as it holds: as it began when it
    /// holds none of them, which a document the heads were never of does not.
    pub(crate) fn at(&mut self, heads: &[ChangeHash]) -> Result<Self> {
        let known: Vec<ChangeHash> = heads.iter().copied().filter(|head| self.has_change(head)).collect();
        if known.is_empty() {
            let mut fresh = Self::new(self.id);
            fresh.ensure_schema()?;
            return Ok(fresh);
        }
        Ok(Self { id: self.id, doc: self.doc.fork_at(&known)?, revive: BTreeMap::new(), by_word: self.by_word, alike: Followers::default() })
    }

    /// Writes everything this document holds now into `to`, a document of the same kind begun
    /// afresh, leaving out each record `keep` refuses: what a real erasure rebuilds from.
    /// Into the collections and records `to` already has (the genesis's, the Inbox), so
    /// nothing two devices make on their own is made twice. Values a newer build wrote come
    /// across as they stand.
    ///
    /// The maps of records from somewhere else are made first, as every device makes them, so that
    /// what is written is one change on them all; and the notes a source gave that the person may change
    /// too, so that what it gives next is put in there alike ([`tell`](Self::tell)).
    pub(crate) fn copy_into(&mut self, to: &mut Self, keep: Keep<'_>) -> Result<()> {
        let mut from_elsewhere = Vec::new();
        for collection in FROM_ELSEWHERE.iter().chain(&[BlockSeries::COLLECTION]) {
            let entries = self.entries(collection).unwrap_or_default().into_iter();
            from_elsewhere.extend(entries.filter(|(key, raw)| is_from_elsewhere(key) && keep(collection, key, raw)).map(|(key, raw)| {
                let said = raw.at("external").and_then(|external| external.at("said")).and_then(|said| said.text_at(lumenna_core::external::NOTES_SAID));
                let text = said.filter(|_| matches!(raw.at("notes"), Some(Raw::Text(_)))).map(ToOwned::to_owned);
                (*collection, key, text)
            }));
        }
        let begun: Vec<MadeNew<'_>> = from_elsewhere.iter().map(|(collection, key, text)| (*collection, key.clone(), text.as_deref().map(|says| ("notes", says)))).collect();
        to.make_all_alike(&begun)?;
        to.take_gone(self.gone())?;
        for root in self.doc.keys(ROOT) {
            if GENERATION_KEYS.contains(&root.as_str()) {
                continue;
            }
            let Some((value, id)) = self.doc.get(ROOT, root.as_str())? else { continue };
            if !matches!(value, Value::Object(ObjType::Map)) {
                Raw::read(&self.doc, value, &id).write_into(&mut to.doc, &ROOT, &root)?;
                continue;
            }
            let target = to.collection_for_write(&root)?;
            for key in self.doc.keys(&id) {
                let Some((entry, entry_id)) = self.doc.get(&id, key.as_str())? else { continue };
                let mut raw = Raw::read(&self.doc, entry, &entry_id);
                if self.by_word {
                    raw.by_word();
                }
                if keep(&root, &key, &raw) {
                    raw.write_into(&mut to.doc, &target, &key)?;
                }
            }
        }
        Ok(())
    }

    /// What changed in `mine` since `base`, written into this document, another history of the
    /// same records, field by field: a device taking in a newer generation, `generation`, keeps
    /// what it did that the rebuild never saw. Where this document changed a field too, its
    /// value stands, as the newer history's. Each record `gone` does not keep is left alone.
    ///
    /// `apart` says the two histories parted before this device's own rebuild, which `base` is.
    /// It then holds what this device alone had made before it as though both had, so a whole
    /// record this document lacks and nobody erased is written in: one the other device removed
    /// without erasing comes back, and none it never had is lost. A device is not: one
    /// unpaired would be trusted again.
    ///
    /// What this device had `again` after erasing it, the newer history says went, and is made there
    /// anew: what the base had of it was before that.
    ///
    /// Every device taking the same generation in folds into the same history, so what it writes
    /// there is written by changes every device makes alike ([`Maker`]): written with this
    /// device's own actor, a record another device folded too would be two maps, of which merge
    /// keeps one and loses whatever was written into the other, and each field two values, of
    /// which an edit made after on one device would replace only its own.
    pub(crate) fn fold(&mut self, base: &mut Self, mine: &mut Self, gone: &Gone<'_>, again: &Gone<'_>, generation: &str, apart: bool) -> Result<()> {
        let began = base.heads();
        let mut since = mine.doc.get_changes(&began);
        // In one order wherever they are held, which is not the one they arrived in: each after
        // those it follows on from, whose operations are all numbered below its own.
        since.sort_by_key(|change| (change.start_op(), change.hash()));
        let rebuild = self.rebuild_change().map(|change| change.hash());
        let mut maker = Maker::new(self.id, generation, rebuild, began, &since, again.erased);
        let roots: std::collections::BTreeSet<String> = base.doc.keys(ROOT).chain(mine.doc.keys(ROOT)).collect();
        self.take_gone(mine.gone())?;
        for root in roots {
            if GENERATION_KEYS.contains(&root.as_str()) {
                continue;
            }
            let (Some(mut was), Some(now)) = (base.entries(&root), mine.entries(&root)) else { continue };
            was.retain(|key, raw| again.keeps(&root, key, raw));
            if apart && root != Device::COLLECTION {
                let theirs = self.entries(&root).unwrap_or_default();
                // An inline record's fields are keys of their own, `<record>/<field>`.
                let record = |key: &str| key.split_once('/').map_or(key, |(record, _)| record).to_owned();
                let theirs: std::collections::BTreeSet<String> = theirs.keys().map(|key| record(key)).collect();
                was.retain(|key, _| theirs.contains(&record(key)));
            }
            let keys: Vec<&String> = was
                .keys()
                .chain(now.keys())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .filter(|key| {
                    let (b, m) = (was.get(*key), now.get(*key));
                    b != m && m.or(b).is_some_and(|raw| gone.keeps(&root, key, raw))
                })
                .collect();
            if keys.is_empty() {
                continue;
            }
            let Some(target) = maker.map_at(&mut self.doc, &ROOT, &root)? else { continue };
            let from = match mine.doc.get(ROOT, root.as_str())? {
                Some((Value::Object(ObjType::Map), id)) => Some(id),
                _ => None,
            };
            for key in keys {
                let t = self.doc.get(&target, key.as_str())?.map(|(value, id)| Raw::read(&self.doc, value, &id));
                let at = Mine { doc: &mine.doc, obj: from.clone() };
                maker.fold_value(&mut self.doc, &target, key, was.get(key), now.get(key), t.as_ref(), &at)?;
            }
        }
        Ok(())
    }

    /// Every change of this document's made by the genesis actor, as its bytes: the genesis, the
    /// schema changes, and any a newer build adds the same way, which a rebuild or a fold must
    /// carry over as they are rather than make again under an actor of its own.
    pub(crate) fn genesis_changes(&mut self) -> Vec<u8> {
        let actor = ActorId::from(GENESIS_ACTOR);
        self.doc
            .get_changes(&[])
            .iter()
            .filter(|change| *change.actor_id() == actor)
            .flat_map(|change| change.raw_bytes().to_vec())
            .collect()
    }

    /// The keys of the map at the root's `key`, with nothing under them read: none when it is no map.
    pub(crate) fn keys(&self, key: &str) -> Vec<String> {
        match self.doc.get(ROOT, key) {
            Ok(Some((Value::Object(ObjType::Map), id))) => self.doc.keys(&id).collect(),
            _ => Vec::new(),
        }
    }

    /// The entries of the map at the root's `key`, read whole; none when it is no map (an
    /// empty map when there is nothing there).
    pub(crate) fn entries(&self, key: &str) -> Option<BTreeMap<String, Raw>> {
        match self.doc.get(ROOT, key).ok()? {
            None => Some(BTreeMap::new()),
            Some((Value::Object(ObjType::Map), id)) => match Raw::read_map(&self.doc, &id) {
                Raw::Map(fields) => Some(fields.into_iter().collect()),
                _ => None,
            },
            Some(_) => None,
        }
    }
}

/// The collections of the core document that hold records from somewhere else.
const FROM_ELSEWHERE: &[&str] = &["tasks", "projects", SECTIONS, "labels", "completions"];

/// A record from somewhere else to be made: its collection, its key, and the field that is a text with
/// what it begins with.
type MadeNew<'a> = (&'static str, String, Option<(&'a str, &'a str)>);

/// The records of the core document that `edit` makes, each as its collection, its key and its text.
fn made_new(edit: &Edit) -> Vec<MadeNew<'_>> {
    fn made<R: Record>(t: &Transition<R>) -> Option<MadeNew<'_>> {
        let record = t.after.as_ref().filter(|_| t.before.is_none())?;
        Some((R::COLLECTION, R::key_string(&record.key()), record.text()))
    }
    edit.changes
        .iter()
        .filter_map(|change| match change {
            Change::Task(t) => made(t),
            Change::Project(t) => made(t),
            Change::Section(t) => made(t),
            Change::Label(t) => made(t),
            Change::Completion(t) => made(t),
            _ => None,
        })
        .collect()
}

/// Whether `key` names a record that came from somewhere else.
pub(crate) fn is_from_elsewhere(key: &str) -> bool {
    key.parse().is_ok_and(|id| lumenna_core::external::is_derived(&id))
}

/// The change that makes the map of a record that came from somewhere else, the same bytes on every
/// device: made on the document as it is before anything is in it, by an actor of its own, at time
/// zero, with the maps inside it that two devices could each make.
///
/// **Frozen**, as the genesis is. A map a later build has inside such a record is made by a change of
/// its own on this one.
struct Alike {
    /// The document as this change leaves it, with nothing else in it.
    state: AutoCommit,
    /// What its actor is named, and so what a change made on it is named from.
    name: String,
    /// The record's map.
    map: ObjId,
    hash: ChangeHash,
    bytes: Vec<u8>,
}

impl Alike {
    /// The `nth` made at `key` of `collection`; none for a record a device made for itself.
    fn new(doc: DocId, collection: &str, key: &str, nth: u32) -> Result<Option<Self>> {
        if !is_from_elsewhere(key) {
            return Ok(None);
        }
        let mut state = Doc::new(doc);
        let at = state.collection_for_write(collection)?;
        let mut state = state.doc;
        let name = format!("lumenna-external\0{}\0{collection}\0{key}\0{nth}", doc.name());
        write_as(&mut state, actor_named(&name));
        let map = state.put_object(&at, key, ObjType::Map)?;
        for inside in Self::inside(collection) {
            state.put_object(&map, *inside, ObjType::Map)?;
        }
        let (hash, bytes) = committed(&mut state)?;
        Ok(Some(Self { state, name, map, hash, bytes }))
    }

    /// The maps a record of `collection` has inside it, whose keys are written one by one.
    fn inside(collection: &str) -> &'static [&'static str] {
        match collection {
            "tasks" => &["labels", "depends"],
            "series" => &["flags"],
            _ => &[],
        }
    }
}

/// The change that puts the text `says` at `field` of `map`, a record [`Alike`] called `name`, on
/// `state`, the document as that left it: devices told the same words make one text, whose edits
/// merge. **Frozen**, as that is.
fn begin_text(state: &mut AutoCommit, name: &str, map: &ObjId, field: &str, says: &str, by_word: bool) -> Result<(ChangeHash, Vec<u8>)> {
    let by_word = by_word && crate::texts::of_words(says);
    write_as(state, actor_named(&format!("{name}\0{field}\0{by_word}\0{says}")));
    let text = state.put_object(map, field, ObjType::Text)?;
    crate::texts::write(state, &text, says, by_word)?;
    committed(state)
}

/// The changes of a document made at time zero, as all made alike are, by each change they are made on.
#[derive(Default)]
struct Followers {
    /// How far into the document these are of.
    heads: Vec<ChangeHash>,
    of: BTreeMap<ChangeHash, Vec<std::sync::Arc<Follower>>>,
}

struct Follower {
    hash: ChangeHash,
    on: Vec<ChangeHash>,
    by: ActorId,
}

impl Followers {
    /// Takes in what `doc` has come to since this was last asked for.
    fn follow(&mut self, doc: &mut AutoCommit) {
        let heads = doc.get_heads();
        if heads == self.heads {
            return;
        }
        for change in doc.get_changes_meta(&self.heads) {
            if change.timestamp == 0 {
                let follower = std::sync::Arc::new(Follower { hash: change.hash, on: change.deps, by: change.actor.into_owned() });
                for on in &follower.on {
                    self.of.entry(*on).or_default().push(follower.clone());
                }
            }
        }
        self.heads = heads;
    }
}

/// What the source of a text has said of it ([`Doc::tell`]).
struct Told {
    doc: DocId,
    text: ObjId,
    by_word: bool,
    /// Each of its changes, and what the text says at it.
    every: BTreeMap<ChangeHash, String>,
    /// Those none of the others follows.
    last: Vec<ChangeHash>,
}

impl Told {
    /// Who makes the change `on` those that has the text say `says`.
    fn actor(&self, on: &[ChangeHash], by_word: bool, says: &str) -> ActorId {
        let mut on: Vec<String> = on.iter().map(ToString::to_string).collect();
        on.sort_unstable();
        actor_named(&format!("lumenna-told\0{}\0{}\0{}\0{by_word}\0{says}", self.doc.name(), self.text, on.join(" ")))
    }

    /// The last of them where they say `was` between them, or a change on them all that leaves that alone.
    /// None where it never said so.
    fn settled(&self, doc: &mut Doc, was: &str) -> Result<Option<Vec<ChangeHash>>> {
        if doc.doc.text_at(&self.text, &self.last)? == was {
            return Ok(Some(self.last.clone()));
        }
        let Some((of, _)) = self.every.iter().find(|(_, says)| *says == was) else { return Ok(None) };
        Ok(Some(vec![self.say(doc, &self.last, was, Some(*of))?]))
    }

    /// Has the text say `says` by a change on `on` alone, and gives it: with the very words of `of`, one of
    /// those `on` follows that says it, if any.
    fn say(&self, doc: &mut Doc, on: &[ChangeHash], says: &str, of: Option<ChangeHash>) -> Result<ChangeHash> {
        let mut state = doc.doc.fork_at(on)?;
        write_as(&mut state, self.actor(on, self.by_word, says));
        match of {
            Some(of) => crate::texts::leave(&mut state, &self.text, &[of])?,
            None => crate::texts::write(&mut state, &self.text, says, self.by_word)?,
        }
        let (hash, bytes) = committed(&mut state)?;
        doc.doc.load_incremental(&bytes)?;
        Ok(hash)
    }
}

/// What the text `obj` of `doc` was made with.
fn first_of(doc: &AutoCommit, obj: &ObjId) -> Option<String> {
    doc.text_at(obj, [doc.hash_for_opid(obj)?]).ok()
}

/// Commits what `state` was given at time zero, and the change that made.
fn committed(state: &mut AutoCommit) -> Result<(ChangeHash, Vec<u8>)> {
    let made = state.commit_with(CommitOptions::default().with_time(0)).and_then(|hash| state.get_change_by_hash(&hash));
    let change = made.ok_or_else(|| StoreError::Unreadable("a change made alike came to nothing".to_owned()))?;
    Ok((change.hash(), change.raw_bytes().to_vec()))
}

/// Where a value being folded stands in this device's own document: the object holding it
/// there, so its history can be found.
struct Mine<'a> {
    doc: &'a AutoCommit,
    obj: Option<ObjId>,
}

impl Mine<'_> {
    /// The object at `key` within this one.
    fn child(&self, key: &str) -> Self {
        let obj = self.obj.as_ref().and_then(|obj| match self.doc.get(obj, key) {
            Ok(Some((Value::Object(_), id))) => Some(id),
            _ => None,
        });
        Mine { doc: self.doc, obj }
    }
}

/// What writes a fold into the newer history (see [`Doc::fold`]), by changes every device
/// taking the same generation in makes byte for byte alike.
///
/// A change is the same everywhere when its actor, its dependencies, its time and its
/// operations are. So each is made on the document as it stood at a change every device holds
/// alike, by an actor of its own, named from all it depends on and all it writes and used for
/// that one change, at time zero:
///
/// - **A map** is made empty, on the change that made the object it goes into, its actor named
///   from the generation, the document, that object and the key. Two devices folding the same
///   record make the same map.
/// - **A field's value** is written as the chain of values this device's history gave it since
///   the base, each link on the one before (the first on the change that made its map), its
///   actor named from the link before and the value. Two devices whose histories gave the field
///   the same values make the same links, and where one has gone further (a rename the other
///   never heard of) its later links stand on the shared ones and replace them, as the rename
///   replaced the name in the history before.
/// - **A text** is made empty as a map is, then given the chain of texts this device's history
///   gave it, each link the splices from the one before, made to the text the newer history has
///   where that had moved on from what this device's did: devices with the same history make the
///   same links, and two that edited it apart each splice onto the shared links, so their edits
///   merge as any concurrent text edits do, rather than one whole text replacing the other.
/// - **A list** is made whole, its contents in the change and in its actor's name.
///
/// Only where the newer history has written the field since its own rebuild does this
/// device's value go on top with its own actor, as any edit does.
struct Maker<'a> {
    doc: DocId,
    /// What this device had again since it was erased.
    again: &'a crate::generation::Erased,
    generation: String,
    /// The newer history's rebuild, where it began with one.
    rebuild: Option<ChangeHash>,
    /// This device's document where the history below begins.
    began: Vec<ChangeHash>,
    /// The values each field took in this device's history since the base, by the object
    /// holding it there and its key, oldest first.
    history: BTreeMap<(String, String), Vec<automerge::ScalarValue>>,
    /// Each change since the base, oldest first, after those it follows on from, with the objects
    /// it wrote inside: a text's edits are written inside it.
    within: Vec<([Vec<ChangeHash>; 2], std::collections::BTreeSet<String>)>,
    /// The change that made each object this has made.
    made: BTreeMap<ObjId, ChangeHash>,
    /// The maps of records from somewhere else this has made, each with its [`Alike::name`].
    external: BTreeMap<ObjId, String>,
    /// The document as it stood at each change built on.
    states: BTreeMap<ChangeHash, AutoCommit>,
}

impl<'a> Maker<'a> {
    fn new(doc: DocId, generation: &str, rebuild: Option<ChangeHash>, began: Vec<ChangeHash>, since: &[automerge::Change], again: &'a crate::generation::Erased) -> Self {
        let mut history: BTreeMap<(String, String), Vec<automerge::ScalarValue>> = BTreeMap::new();
        let mut within = Vec::new();
        for change in since {
            let mut objects = std::collections::BTreeSet::new();
            for op in change.decode().operations {
                if let (automerge::legacy::OpType::Put(value), automerge::legacy::Key::Map(key)) = (&op.action, &op.key) {
                    history.entry((op.obj.to_string(), key.to_string())).or_default().push(value.clone());
                }
                objects.insert(op.obj.to_string());
            }
            within.push(([change.deps().to_vec(), vec![change.hash()]], objects));
        }
        Self {
            doc,
            again,
            generation: generation.to_owned(),
            rebuild,
            began,
            history,
            within,
            made: BTreeMap::new(),
            external: BTreeMap::new(),
            states: BTreeMap::new(),
        }
    }

    /// One value of a three-way fold: as it was at the base, as this device has it (`at`, its
    /// place in this device's document), and as the newer history has it.
    #[expect(clippy::too_many_arguments, reason = "the three sides of one value, and where it is")]
    fn fold_value(
        &mut self,
        doc: &mut AutoCommit,
        obj: &ObjId,
        key: &str,
        base: Option<&Raw>,
        mine: Option<&Raw>,
        theirs: Option<&Raw>,
        at: &Mine<'_>,
    ) -> Result<()> {
        match (mine, theirs) {
            // Already alike.
            (m, t) if m == t => Ok(()),
            // A record both have: field by field, so a change of one field never undoes another's.
            (Some(Raw::Map(m)), Some(Raw::Map(t))) => {
                let Some((Value::Object(ObjType::Map), id)) = doc.get(obj, key)? else { return Ok(()) };
                let b: BTreeMap<&str, &Raw> = match base {
                    Some(Raw::Map(b)) => b.iter().map(|(k, v)| (k.as_str(), v)).collect(),
                    _ => BTreeMap::new(),
                };
                let m: BTreeMap<&str, &Raw> = m.iter().map(|(k, v)| (k.as_str(), v)).collect();
                let t: BTreeMap<&str, &Raw> = t.iter().map(|(k, v)| (k.as_str(), v)).collect();
                let fields: std::collections::BTreeSet<&str> = b.keys().chain(m.keys()).copied().collect();
                let within = at.child(key);
                for field in fields {
                    let (bf, mf) = (b.get(field).copied(), m.get(field).copied());
                    if bf != mf {
                        self.fold_value(doc, &id, field, bf, mf, t.get(field).copied(), &within)?;
                    }
                }
                Ok(())
            }
            // The newer history left it as it was at the base: this device's change stands.
            (Some(m), t) if t == base => self.write(doc, obj, key, m, at),
            (None, Some(_)) if theirs == base => {
                doc.delete(obj, key)?;
                Ok(())
            }
            // A text both changed holds both edits, as after any merge.
            (Some(Raw::Text(m)), Some(Raw::Text(_))) if base != mine => self.text(doc, obj, key, &m.says, at),
            // Another device wrote in there what this one had too and has changed since.
            (Some(m @ Raw::Scalar(_)), Some(Raw::Scalar(t))) if self.gave(at, key).is_some_and(|gave| gave.contains(t)) => {
                self.write(doc, obj, key, m, at)
            }
            // Both changed it: the newer history's stands.
            _ => Ok(()),
        }
    }

    /// The values this device's history since the base gave `key` of `at`, oldest first.
    fn gave(&self, at: &Mine<'_>, key: &str) -> Option<&Vec<automerge::ScalarValue>> {
        self.history.get(&(at.obj.as_ref()?.to_string(), key.to_owned()))
    }

    /// Writes `raw` at `key` of `obj`: a map into the map already there, field by field, as
    /// [`Raw::write_into`] does, everything as every device writes it.
    fn write(&mut self, doc: &mut AutoCommit, obj: &ObjId, key: &str, raw: &Raw, at: &Mine<'_>) -> Result<()> {
        match raw {
            Raw::Scalar(scalar) => self.put(doc, obj, key, scalar, at),
            Raw::Map(fields) => {
                let Some(target) = self.map_at(doc, obj, key)? else { return Ok(()) };
                let within = at.child(key);
                for (field, value) in fields {
                    self.write(doc, &target, field, value, &within)?;
                }
                Ok(())
            }
            Raw::Text(text) => self.text(doc, obj, key, &text.says, at),
            Raw::List(_) => {
                self.make(doc, obj, key, Some(raw))?;
                Ok(())
            }
        }
    }

    /// Writes `text` at `key` of `obj` as the chain of the texts this device's history gave
    /// it since the base, ending in `text`, into the text already there or one made empty.
    fn text(&mut self, doc: &mut AutoCommit, obj: &ObjId, key: &str, text: &str, at: &Mine<'_>) -> Result<()> {
        // One value there, as only a source set it, makes way for the text, which would be under it.
        if let Some((Value::Scalar(_), _)) = doc.get(obj, key)? {
            doc.delete(obj, key)?;
        }
        // The text of a record from somewhere else begins as every device that fetches it begins it.
        let begun = self.begin_external(doc, obj, key, at)?;
        let there = doc.get(obj, key)?.map(|(value, id)| (matches!(value, Value::Object(ObjType::Text)), id));
        let standing = matches!(there, Some((true, _)));
        let target = match there {
            Some((true, id)) => id,
            _ => match self.make(doc, obj, key, Some(&Raw::Text(RawText { says: String::new(), by_word: false })))? {
                Some(id) => id,
                None => return Ok(()),
            },
        };
        // Each with whether it was kept by words, as this device's history then had it: another
        // device may have gone no further, and is to make the same links as far as it went.
        let mut values: Vec<(String, bool)> = Vec::new();
        let mut was = String::new();
        let mut first = None;
        let rebuilt = match self.rebuild {
            Some(rebuild) => self.stood(doc, rebuild)?.object_type(&target).is_ok(),
            None => false,
        };
        let mut state = self.value_base(doc, &target)?;
        // Or as the newer one was made, which every device finds alike.
        let by_word = crate::texts::has_words(&state, &target);
        let (mut was_by_word, mut now_by_word) = (by_word, by_word);
        if let Some(mine) = at.child(key).obj {
            now_by_word |= crate::texts::has_words(at.doc, &mine);
            was = at.doc.text_at(&mine, &self.began).unwrap_or_default();
            was_by_word |= crate::texts::had_words(at.doc, &mine, &self.began);
            let name = mine.to_string();
            // Two edits made apart meet in no change of their own, so each edit is after what it
            // was made to: a device with only the two gives that as its last.
            for heads in self.within.iter().filter(|(_, objects)| objects.contains(&name)).flat_map(|(heads, _)| heads) {
                if let Ok(then) = at.doc.text_at(&mine, heads)
                    && *values.last().map_or(&was, |(last, _)| last) != then
                {
                    values.push((then, by_word || crate::texts::had_words(at.doc, &mine, heads)));
                }
            }
            // What such a text began with is no edit of this device's, and all it had after is to be
            // written there.
            let same = begun.as_ref().map_or(mine == target, |(id, _)| *id == target);
            if same && !rebuilt && let Some(made) = at.doc.hash_for_opid(&mine) {
                let since = self.within.iter().any(|([_, after], _)| after.contains(&made));
                first = Some((at.doc.text_at(&mine, [made])?, since));
            }
        }
        // Into one made empty here goes what it says, though nothing was done to it since the base.
        if values.last().map_or(&was, |(last, _)| last) != text || (!standing && values.is_empty()) {
            values.push((text.to_owned(), now_by_word));
        }
        if let Some((first, since)) = first {
            let before = std::mem::replace(&mut was, first);
            // Made since the base, it is itself the first of them; before that, what it had become
            // by then is.
            if since {
                values = values.into_iter().skip_while(|(link, _)| *link == was).collect();
            } else if before != was {
                values.insert(0, (before, was_by_word));
            }
        }
        // What this device's edits are to be made to here: what they were made to there, unless
        // the rebuild had the text otherwise.
        let there = if standing { state.text(&target)? } else { was.clone() };
        let mut before = state.get_heads().first().map(ToString::to_string).unwrap_or_default();
        for (link, by_word) in values {
            let link = &crate::texts::edited(&was, link, &there)?;
            let name = format!(
                "lumenna-fold-text\0{}\0{}\0{target}\0{before}\0{}",
                self.generation,
                self.doc.name(),
                Raw::Text(RawText { says: link.clone(), by_word }).to_json()
            );
            let mut next = state.fork();
            write_as(&mut next, actor_named(&name));
            crate::texts::write(&mut next, &target, link, by_word)?;
            // A link that changes nothing, from a text already as it was, is no change at all.
            let Some(hash) = next.commit_with(CommitOptions::default().with_time(0)) else { continue };
            let change = next.get_change_by_hash(&hash).ok_or_else(|| self.cannot(key))?;
            doc.load_incremental(change.raw_bytes())?;
            before = hash.to_string();
            state = next;
        }
        Ok(())
    }

    /// Puts `value` at `key` of `obj` as the chain of the values this device's history gave it
    /// since the base, ending in `value`.
    fn put(&mut self, doc: &mut AutoCommit, obj: &ObjId, key: &str, value: &automerge::ScalarValue, at: &Mine<'_>) -> Result<()> {
        let mut values = self.gave(at, key).cloned().unwrap_or_default();
        if values.last() != Some(value) {
            values.push(value.clone());
        }
        let mut state = self.value_base(doc, obj)?;
        let mut before = state.get_heads().first().map(ToString::to_string).unwrap_or_default();
        for link in &values {
            let name = format!(
                "lumenna-fold-put\0{}\0{}\0{obj}\0{key}\0{before}\0{}",
                self.generation,
                self.doc.name(),
                Raw::Scalar(link.clone()).to_json()
            );
            let mut next = state.fork();
            write_as(&mut next, actor_named(&name));
            next.put(obj, key, link.clone())?;
            // A link giving the value already there (two devices gave it alike) is no change at all.
            if next.pending_ops() == 0 {
                continue;
            }
            let (hash, _) = self.take(doc, &mut next, key)?;
            before = hash.to_string();
            state = next;
        }
        // An edit the newer history made since its rebuild, back to the value it had at the
        // base, stands beside the chain rather than under it; this device's value goes over it.
        let standing = match doc.get(obj, key)? {
            Some((Value::Scalar(standing), _)) => Some(standing.into_owned()),
            _ => None,
        };
        if standing.as_ref() != Some(value) {
            doc.put(obj, key, value.clone())?;
        }
        Ok(())
    }

    /// The map at `key` of `obj`, made if it is not there ([`make`](Self::make)).
    fn map_at(&mut self, doc: &mut AutoCommit, obj: &ObjId, key: &str) -> Result<Option<ObjId>> {
        if let Some((Value::Object(ObjType::Map), id)) = doc.get(obj, key)? {
            return Ok(Some(id));
        }
        self.make(doc, obj, key, None)
    }

    /// Makes an empty map at `key` of `obj`, or `whole` there with everything in it, by the
    /// change every device makes alike, and takes it into `doc`. Returns what stands there
    /// after; nothing where another device had made it there already and it has been taken away
    /// since, which is how the newer history has it.
    fn make(&mut self, doc: &mut AutoCommit, obj: &ObjId, key: &str, whole: Option<&Raw>) -> Result<Option<ObjId>> {
        if whole.is_none()
            && let Some(made) = self.make_external(doc, obj, key)?
        {
            return Ok(made);
        }
        let mut state = self.base(doc, obj)?;
        let mut name = format!("lumenna-fold\0{}\0{}\0{obj}\0{key}", self.generation, self.doc.name());
        if let Some(raw) = whole {
            name.push('\0');
            name.push_str(&raw.to_json().to_string());
        }
        write_as(&mut state, actor_named(&name));
        match whole {
            Some(raw) => raw.write_at(&mut state, obj, key)?,
            None => {
                state.put_object(obj, key, ObjType::Map)?;
            }
        }
        let (hash, held) = self.take(doc, &mut state, key)?;
        if let Some((Value::Object(_), ours)) = state.get(obj, key)? {
            self.made.insert(ours, hash);
            self.states.insert(hash, state);
        }
        if let Some((Value::Object(_), id)) = doc.get(obj, key)? {
            return Ok(Some(id));
        }
        if held {
            return Ok(None);
        }
        // An edit the newer history made since its rebuild stands beside it, as for a value
        // ([`put`](Self::put)): this device's goes over it.
        whole.unwrap_or(&Raw::Map(Vec::new())).write_at(doc, obj, key)?;
        match doc.get(obj, key)? {
            Some((Value::Object(_), id)) => Ok(Some(id)),
            _ => Err(self.cannot(key)),
        }
    }

    /// [`make`](Self::make) for the map of a record that came from somewhere else, which a device
    /// already in the newer history may have fetched into it: by the change that would have made it
    /// there. None for any other.
    fn make_external(&mut self, doc: &mut AutoCommit, obj: &ObjId, key: &str) -> Result<Option<Option<ObjId>>> {
        let collection = self.doc.collections().iter().chain(&LATER).find(|name| {
            matches!(doc.get(ROOT, **name), Ok(Some((Value::Object(ObjType::Map), at))) if at == *obj)
        });
        let Some(collection) = collection else { return Ok(None) };
        let Some(mut made) = Alike::new(self.doc, collection, key, 0)? else { return Ok(None) };
        let held = |doc: &mut AutoCommit, made: &Alike| doc.get_change_meta_by_hash(&made.hash).is_some();
        // One erased there and had again here is the next of that name, as where it is made again.
        if held(doc, &made) && self.again.contains(&format!("{collection}/{key}")) {
            let Some(next) = Alike::new(self.doc, collection, key, 1)? else { return Ok(None) };
            made = next;
        }
        if !held(doc, &made) {
            doc.load_incremental(&made.bytes)?;
        }
        for inside in Alike::inside(collection) {
            if let Some((Value::Object(_), id)) = made.state.get(&made.map, *inside)? {
                self.made.insert(id, made.hash);
            }
        }
        self.external.insert(made.map.clone(), made.name);
        self.made.insert(made.map, made.hash);
        self.states.insert(made.hash, made.state);
        // Nothing where it has been taken away there since.
        Ok(Some(match doc.get(obj, key)? {
            Some((Value::Object(_), id)) => Some(id),
            _ => None,
        }))
    }

    /// Makes the text at `key` of `obj`, where that is the map of a record from somewhere else made
    /// here ([`make_external`](Self::make_external)), as it was made in this device's history: with
    /// what its source said when this device had it first. Which text that is, and what it began with.
    fn begin_external(&mut self, doc: &mut AutoCommit, obj: &ObjId, key: &str, at: &Mine<'_>) -> Result<Option<(ObjId, String)>> {
        let Some(name) = self.external.get(obj).cloned() else { return Ok(None) };
        let Some(mine) = at.child(key).obj else { return Ok(None) };
        let Some(made) = at.doc.hash_for_opid(&mine) else { return Ok(None) };
        let first = at.doc.text_at(&mine, [made])?;
        let by_word = crate::texts::had_words(at.doc, &mine, &[made]);
        let mut state = self.base(doc, obj)?;
        let (hash, bytes) = begin_text(&mut state, &name, obj, key, &first, by_word)?;
        doc.load_incremental(&bytes)?;
        let Some((Value::Object(_), id)) = state.get(obj, key)?.map(|(value, id)| (value.into_owned(), id)) else { return Ok(None) };
        self.made.insert(id.clone(), hash);
        self.states.insert(hash, state);
        Ok(Some((id, first)))
    }

    /// Commits what `state` was given, at time zero, and takes the change into `doc`; and whether
    /// `doc` held it already.
    fn take(&self, doc: &mut AutoCommit, state: &mut AutoCommit, key: &str) -> Result<(ChangeHash, bool)> {
        let hash = state.commit_with(CommitOptions::default().with_time(0)).ok_or_else(|| self.cannot(key))?;
        let change = state.get_change_by_hash(&hash).ok_or_else(|| self.cannot(key))?;
        let held = doc.get_change_meta_by_hash(&hash).is_some();
        doc.load_incremental(change.raw_bytes())?;
        Ok((hash, held))
    }

    fn cannot(&self, key: &str) -> StoreError {
        StoreError::MalformedDocument { doc: self.doc.name(), detail: format!("could not write {key} into the newer history") }
    }

    /// The document as it stood at the change that made `obj`, to build a change on that every
    /// device builds alike: the genesis for the root.
    fn base(&mut self, doc: &mut AutoCommit, obj: &ObjId) -> Result<AutoCommit> {
        let hash = match obj {
            ObjId::Root => Doc::new(self.doc).heads().first().copied(),
            ObjId::Id(..) => match self.made.get(obj) {
                Some(hash) => Some(*hash),
                None => doc.hash_for_opid(obj),
            },
        };
        let Some(hash) = hash else {
            return Err(StoreError::MalformedDocument { doc: self.doc.name(), detail: format!("no change made {obj}") });
        };
        self.stood(doc, hash)
    }

    /// Where a value of `obj` is built on: as [`base`](Self::base), but on the rebuild where that
    /// had `obj`, though the genesis or a change every device makes alike made it. Built before it,
    /// the first link would stand beside the rebuild's own value and not over it, and so would every
    /// device's last.
    fn value_base(&mut self, doc: &mut AutoCommit, obj: &ObjId) -> Result<AutoCommit> {
        if let Some(rebuild) = self.rebuild {
            let state = self.stood(doc, rebuild)?;
            if state.object_type(obj).is_ok() {
                return Ok(state);
            }
        }
        self.base(doc, obj)
    }

    /// The document as it stood at `hash`.
    fn stood(&mut self, doc: &mut AutoCommit, hash: ChangeHash) -> Result<AutoCommit> {
        if let std::collections::btree_map::Entry::Vacant(vacant) = self.states.entry(hash) {
            vacant.insert(doc.fork_at([hash])?);
        }
        Ok(self.states.get_mut(&hash).map(AutoCommit::fork).unwrap_or_default())
    }
}

/// An actor of its own for one change a fold makes, named by everything the change is: the same
/// name on every device, so the same actor.
fn actor_named(name: &str) -> ActorId {
    ActorId::from(uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, name.as_bytes()).as_bytes().as_slice())
}

/// Has `doc` write its changes as `actor` from here on. Automerge would rather choose actors
/// itself, for the authors it signs for; Lumenna gives no author, and a change two devices make
/// apart is the same change only while both can say whose it is.
#[expect(deprecated, reason = "the only way to name the actor a change is made as")]
pub(crate) fn write_as(doc: &mut AutoCommit, actor: ActorId) {
    doc.set_actor(actor).expect("only a document with an author refuses an actor, and none here has one");
}

/// Heads by document, as text kept in a device's local state: a line each, the document's name
/// and then each head, separated by spaces.
#[must_use]
pub fn heads_to_text<'a>(documents: impl IntoIterator<Item = (String, &'a [ChangeHash])>) -> String {
    let mut text = String::new();
    for (name, heads) in documents {
        text.push_str(&name);
        for head in heads {
            text.push(' ');
            text.push_str(&head.to_string());
        }
        text.push('\n');
    }
    text
}

/// What [`heads_to_text`] wrote, by name; a head that does not read is left out.
#[must_use]
pub fn heads_from_text(text: &str) -> Vec<(String, Vec<ChangeHash>)> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split(' ');
            let name = words.next().filter(|name| !name.is_empty())?.to_owned();
            Some((name, words.filter_map(|head| head.parse().ok()).collect()))
        })
        .collect()
}

#[cfg(test)]
impl Doc {
    /// Writes `field` into the record at `collection` and `key`, as a newer build would.
    pub(crate) fn plant(&mut self, collection: &str, key: &str, field: &str, value: &str) {
        let collection = self.collection_for_read(collection).unwrap();
        let Some((Value::Object(ObjType::Map), obj)) = self.doc.get(&collection, key).unwrap() else { panic!("no record {key}") };
        self.doc.put(&obj, field, value).unwrap();
    }

    /// The text at `field` of the record at `collection` and `key`, if it is there.
    pub(crate) fn field(&self, collection: &str, key: &str, field: &str) -> Option<String> {
        let collection = self.collection_for_read(collection)?;
        let Some((Value::Object(ObjType::Map), obj)) = self.doc.get(&collection, key).ok()? else { return None };
        match self.doc.get(&obj, field).ok()?? {
            (Value::Scalar(value), _) => value.as_str().map(str::to_owned),
            _ => None,
        }
    }
}

/// Where the record `change` removes outright is, if it removes one: its document, its
/// collection and its key.
fn removes(change: &Change) -> Option<(DocId, &'static str, String)> {
    fn at<R: Record>(doc: impl Fn(&R) -> DocId, transition: &Transition<R>) -> Option<(DocId, &'static str, String)> {
        let gone = transition.before.as_ref().filter(|_| transition.after.is_none())?;
        Some((doc(gone), R::COLLECTION, R::key_string(&gone.key())))
    }
    match change {
        Change::Task(t) => at(|_| DocId::Core, t),
        Change::Completion(t) => at(|_| DocId::Core, t),
        Change::Project(t) => at(|_| DocId::Core, t),
        Change::Label(t) => at(|_| DocId::Core, t),
        Change::Section(t) => at(|_| DocId::Core, t),
        Change::Filter(t) => at(|_| DocId::Core, t),
        Change::Template(t) => at(|_| DocId::Core, t),
        Change::Calendar(t) => at(|_| DocId::Core, t),
        Change::Reminder(t) => at(|_| DocId::Core, t),
        Change::Series(t) => at(|series| DocId::Blocks(series.start_date.year()), t),
        Change::Assignment { year, transition } => at(|_| DocId::Blocks(*year), transition),
        // Kept a key per field, with no one copy to take, and none of them ever erased by name.
        Change::Exception(_) | Change::Ack(_) | Change::Device(_) => None,
        Change::Settings { .. } => None,
    }
}

/// A record an edit removed, as it stood, for the edit's undo to write back, or one an import
/// creates, as the file has it: what the model holds is written by the edit itself, and this
/// keeps what it does not (fields a newer build wrote).
#[derive(Debug, Clone, PartialEq)]
pub struct Removed {
    doc: DocId,
    collection: String,
    key: String,
    raw: Raw,
}

impl Removed {
    /// Which record it is, as [`Documents::erased_by`] names it.
    pub(crate) fn name(&self) -> String {
        format!("{}/{}", self.collection, self.key)
    }

    /// As JSON, for the undo history.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({ "doc": self.doc.name(), "collection": self.collection, "key": self.key, "raw": self.raw.to_json() })
    }

    /// Read back from [`to_json`](Self::to_json); `None` for what does not read.
    #[must_use]
    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        Some(Self {
            doc: DocId::parse(value.get("doc")?.as_str()?)?,
            collection: value.get("collection")?.as_str()?.to_owned(),
            key: value.get("key")?.as_str()?.to_owned(),
            raw: Raw::from_json(value.get("raw")?)?,
        })
    }
}

impl Documents {
    /// Every record `edit` removes outright, as it stands now: read before the edit is applied.
    /// A record kept a key per field (an exception, an acknowledgement) has no one copy to take,
    /// and is put back from the model alone.
    #[must_use]
    pub fn removed_by(&self, edit: &Edit) -> Vec<Removed> {
        let taken = |(doc, collection, key): (DocId, &str, String)| {
            Some(Removed { doc, collection: collection.to_owned(), raw: self.get(doc)?.raw_at(collection, &key)?, key })
        };
        edit.changes.iter().filter_map(removes).filter_map(taken).collect()
    }

    /// The block `id` names, in whichever year loaded it is.
    pub(crate) fn series(&self, id: lumenna_core::id::SeriesId) -> Option<BlockSeries> {
        self.blocks.values().find_map(|year| {
            let collection = year.collection_for_read(BlockSeries::COLLECTION)?;
            BlockSeries::hydrate(&Reader::new(&year.doc, collection).map(&id.to_string())?, id)
        })
    }

    /// Whether the task, project or section from somewhere else that `id` names was made here once: one
    /// no longer here was deleted from the trash. Not a block: only a real erasure removes one, which
    /// keeps a list, and one can be in no year at all after two devices moved it two ways across a new
    /// year, each taking it out of the year the other put it in. The next fetch has it again.
    pub(crate) fn once_had(&mut self, id: &uuid::Uuid) -> bool {
        let key = id.to_string();
        FROM_ELSEWHERE.iter().any(|collection| self.core.once_had(collection, &key))
    }

    /// Whether the record `name` names, as `<collection>/<key>`, is in a document loaded here.
    pub(crate) fn has(&self, name: &str) -> bool {
        let here = |doc: &Doc| name.split_once('/').is_some_and(|(collection, key)| doc.raw_at(collection, key).is_some());
        here(&self.core) || self.blocks.values().any(here)
    }

    /// Every record `edit` removes outright, as `<collection>/<key>`: what erasing it for good
    /// leaves out of the next generation ([`Store::erase`](crate::Store::erase)).
    #[must_use]
    pub fn erased_by(edit: &Edit) -> Vec<String> {
        edit.changes.iter().filter_map(removes).map(|(_, collection, key)| format!("{collection}/{key}")).collect()
    }

    /// What `edit` does beside removing records outright.
    pub(crate) fn left_of(mut edit: Edit) -> Edit {
        edit.changes.retain(|change| removes(change).is_none());
        edit
    }

    /// Keeps each of `removed` to write back first should its record be created: by the undo or
    /// the import about to be applied. [`forget_revived`](Self::forget_revived) after it.
    pub fn revive(&mut self, removed: Vec<Removed>) {
        for removed in removed {
            self.get_mut(removed.doc).revive(removed.collection, removed.key, removed.raw);
        }
    }

    /// The fields of `record`, in document `doc`, that this build does not name, as an export
    /// carries them so an import can write them back.
    pub(crate) fn unknown_in<R: Record>(&self, doc: DocId, record: &R) -> Option<Removed> {
        let raw = self.get(doc)?.unknown_of(record)?;
        Some(Removed { doc, collection: R::COLLECTION.to_owned(), key: R::key_string(&record.key()), raw })
    }

    /// `records` of an export with what it carried of each beyond them (`unknown`) put back, as
    /// this build reads the two together: another may have named what this one does not, or the
    /// other way about. What is kept in `unknown` of each is then the whole of it, for
    /// [`revive`](Self::revive).
    pub(crate) fn filled<R: Record + Clone>(records: &[R], unknown: &mut [Removed]) -> Vec<R> {
        let mut beside: BTreeMap<String, &mut Removed> =
            unknown.iter_mut().filter(|held| held.collection == R::COLLECTION).map(|held| (held.key.clone(), held)).collect();
        let whole = |record: &R, held: &mut Removed| -> Option<R> {
            let (mut scratch, _) = written(record)?;
            held.raw.write_into(&mut scratch, &ROOT, "record").ok()?;
            let Some((Value::Object(ObjType::Map), obj)) = scratch.get(ROOT, "record").ok()? else { return None };
            let read = R::hydrate(&Reader::new(&scratch, obj.clone()), record.key())?;
            held.raw = Raw::read_map(&scratch, &obj);
            Some(read)
        };
        records
            .iter()
            .map(|record| {
                let held = beside.get_mut(&R::key_string(&record.key()));
                held.and_then(|held| whole(record, held)).unwrap_or_else(|| record.clone())
            })
            .collect()
    }

    /// Forgets whatever [`revive`](Self::revive) kept that was not created after all.
    pub fn forget_revived(&mut self) {
        for doc in self.iter_mut() {
            doc.forget_revived();
        }
    }
}

/// A value as it stands in a document, known to this build or not, to be copied somewhere
/// else whole. Builds of different versions sync for good, so a field one does not know is
/// still another's data, and moving a record must not drop it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Raw {
    Scalar(automerge::ScalarValue),
    Map(Vec<(String, Raw)>),
    List(Vec<Raw>),
    Text(RawText),
}

/// A text, and whether it is kept by words, so that it is copied as it stood.
#[derive(Debug, Clone)]
pub(crate) struct RawText {
    pub(crate) says: String,
    pub(crate) by_word: bool,
}

/// How a text is kept is no part of what it says.
impl PartialEq for RawText {
    fn eq(&self, other: &Self) -> bool {
        self.says == other.says
    }
}

impl RawText {
    fn write<T: Transactable>(&self, doc: &mut T, id: &ObjId) -> Result<()> {
        crate::texts::write(doc, id, &self.says, self.by_word)
    }
}

/// `record` in a document of its own, under `record`, and as it stands there: what this build
/// writes of it.
fn written<R: Record>(record: &R) -> Option<(AutoCommit, Raw)> {
    let mut scratch = AutoCommit::new();
    let obj = scratch.put_object(ROOT, "record", ObjType::Map).ok()?;
    record.write(&mut Writer::new(&mut scratch, obj.clone()), None).ok()?;
    let raw = Raw::read_map(&scratch, &obj);
    Some((scratch, raw))
}

impl Raw {
    /// What of this `known` does not say the same, or `None` when it says it all: within a map
    /// both have, only what differs there.
    fn beyond(self, known: &Self) -> Option<Self> {
        match (self, known) {
            (Self::Map(fields), Self::Map(known)) => {
                let known: BTreeMap<&String, &Self> = known.iter().map(|(key, value)| (key, value)).collect();
                let left: Vec<(String, Self)> = fields
                    .into_iter()
                    .filter_map(|(key, value)| {
                        let left = match known.get(&key) {
                            Some(known) => value.beyond(known),
                            None => Some(value),
                        };
                        left.map(|left| (key, left))
                    })
                    .collect();
                (!left.is_empty()).then_some(Self::Map(left))
            }
            (value, known) => (value != *known).then_some(value),
        }
    }

    /// As JSON, each value tagged with its kind so it reads back exactly as it was.
    pub(crate) fn to_json(&self) -> serde_json::Value {
        use automerge::ScalarValue as S;
        use serde_json::json;
        match self {
            Self::Scalar(scalar) => match scalar {
                S::Str(text) => json!({ "str": text.as_str() }),
                S::Int(n) => json!({ "int": n }),
                S::Uint(n) => json!({ "uint": n }),
                S::F64(n) => json!({ "f64": n }),
                S::Counter(c) => json!({ "counter": i64::from(c) }),
                S::Timestamp(n) => json!({ "timestamp": n }),
                S::Boolean(b) => json!({ "bool": b }),
                S::Bytes(bytes) => json!({ "bytes": bytes }),
                S::Unknown { type_code, bytes } => json!({ "unknown": type_code, "bytes": bytes }),
                S::Null => json!({ "null": true }),
            },
            Self::Text(RawText { says, by_word: false }) => json!({ "text": says }),
            Self::Text(RawText { says, by_word: true }) => json!({ "words": says }),
            Self::List(items) => json!({ "list": items.iter().map(Self::to_json).collect::<Vec<_>>() }),
            Self::Map(fields) => {
                let map: serde_json::Map<String, serde_json::Value> =
                    fields.iter().map(|(key, value)| (key.clone(), value.to_json())).collect();
                json!({ "map": map })
            }
        }
    }

    /// Read back from [`to_json`](Self::to_json); `None` for anything else.
    pub(crate) fn from_json(value: &serde_json::Value) -> Option<Self> {
        use automerge::ScalarValue as S;
        let object = value.as_object()?;
        let bytes = |v: &serde_json::Value| -> Option<Vec<u8>> {
            v.as_array()?.iter().map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok())).collect()
        };
        let (tag, inner) = object.iter().find(|(tag, _)| tag.as_str() != "bytes" || object.len() == 1)?;
        Some(match tag.as_str() {
            "str" => Self::Scalar(S::Str(inner.as_str()?.into())),
            "int" => Self::Scalar(S::Int(inner.as_i64()?)),
            "uint" => Self::Scalar(S::Uint(inner.as_u64()?)),
            "f64" => Self::Scalar(S::F64(inner.as_f64()?)),
            "counter" => Self::Scalar(S::counter(inner.as_i64()?)),
            "timestamp" => Self::Scalar(S::Timestamp(inner.as_i64()?)),
            "bool" => Self::Scalar(S::Boolean(inner.as_bool()?)),
            "bytes" => Self::Scalar(S::Bytes(bytes(inner)?)),
            "unknown" => Self::Scalar(S::Unknown {
                type_code: u8::try_from(inner.as_u64()?).ok()?,
                bytes: bytes(object.get("bytes")?)?,
            }),
            "null" => Self::Scalar(S::Null),
            "text" | "words" => Self::Text(RawText { says: inner.as_str()?.to_owned(), by_word: tag == "words" }),
            "list" => Self::List(inner.as_array()?.iter().map(Self::from_json).collect::<Option<_>>()?),
            "map" => Self::Map(
                inner.as_object()?.iter().map(|(key, v)| Some((key.clone(), Self::from_json(v)?))).collect::<Option<_>>()?,
            ),
            _ => return None,
        })
    }

    pub(crate) fn read_map<D: ReadDoc>(doc: &D, obj: &ObjId) -> Self {
        Self::Map(
            doc.keys(obj)
                .filter_map(|key| doc.get(obj, key.as_str()).ok().flatten().map(|v| (key, v)))
                .map(|(key, (value, id))| (key, Self::read(doc, value, &id)))
                .collect(),
        )
    }

    pub(crate) fn read<D: ReadDoc>(doc: &D, value: Value<'_>, id: &ObjId) -> Self {
        match value {
            Value::Scalar(scalar) => Self::Scalar(scalar.into_owned()),
            Value::Object(ObjType::Text) => Self::Text(RawText { says: doc.text(id).unwrap_or_default(), by_word: crate::texts::has_words(doc, id) }),
            Value::Object(ObjType::List) => Self::List(
                (0..doc.length(id))
                    .filter_map(|i| doc.get(id, i).ok().flatten())
                    .map(|(value, inner)| Self::read(doc, value, &inner))
                    .collect(),
            ),
            Value::Object(_) => Self::read_map(doc, id),
        }
    }

    /// Writes this at `key` of `obj`: a map becomes a map, and so on.
    pub(crate) fn write_at<T: Transactable>(&self, doc: &mut T, obj: &ObjId, key: &str) -> Result<()> {
        match self {
            Self::Scalar(scalar) => {
                doc.put(obj, key, scalar.clone())?;
            }
            Self::Text(text) => {
                let id = doc.put_object(obj, key, ObjType::Text)?;
                text.write(doc, &id)?;
            }
            Self::List(items) => {
                let id = doc.put_object(obj, key, ObjType::List)?;
                for (index, item) in items.iter().enumerate() {
                    item.insert_into(doc, &id, index)?;
                }
            }
            Self::Map(fields) => {
                let id = doc.put_object(obj, key, ObjType::Map)?;
                for (field, value) in fields {
                    value.write_at(doc, &id, field)?;
                }
            }
        }
        Ok(())
    }

    /// Writes this at `key` of `obj` as [`write_at`](Self::write_at) does, but a map into the
    /// map already there, field by field, rather than over it, and a text into the text: one two
    /// devices each make once (a collection, the Inbox) stays the one they share.
    fn write_into(&self, doc: &mut AutoCommit, obj: &ObjId, key: &str) -> Result<()> {
        if let Self::Map(fields) = self
            && let Some((Value::Object(ObjType::Map), existing)) = doc.get(obj, key)?
        {
            for (field, value) in fields {
                value.write_into(doc, &existing, field)?;
            }
            return Ok(());
        }
        if let Self::Text(text) = self
            && let Some((Value::Object(ObjType::Text), existing)) = doc.get(obj, key)?
        {
            return text.write(doc, &existing);
        }
        self.write_at(doc, obj, key)
    }

    /// Has every text in this put in by words, however it was kept.
    fn by_word(&mut self) {
        match self {
            Self::Scalar(_) => {}
            Self::Text(text) => text.by_word = true,
            Self::List(items) => items.iter_mut().for_each(Self::by_word),
            Self::Map(fields) => fields.iter_mut().for_each(|(_, value)| value.by_word()),
        }
    }

    /// What is at `field` of a map, if it is one and has it.
    fn at(&self, field: &str) -> Option<&Self> {
        let Self::Map(fields) = self else { return None };
        fields.iter().find(|(key, _)| key == field).map(|(_, value)| value)
    }

    /// The text at `field` of a map, if it is one and has it.
    pub(crate) fn text_at(&self, field: &str) -> Option<&str> {
        match self.at(field)? {
            Self::Scalar(automerge::ScalarValue::Str(text)) => Some(text.as_str()),
            Self::Text(text) => Some(text.says.as_str()),
            _ => None,
        }
    }

    fn insert_into<T: Transactable>(&self, doc: &mut T, list: &ObjId, index: usize) -> Result<()> {
        match self {
            Self::Scalar(scalar) => {
                doc.insert(list, index, scalar.clone())?;
            }
            Self::Text(text) => {
                let id = doc.insert_object(list, index, ObjType::Text)?;
                text.write(doc, &id)?;
            }
            Self::List(items) => {
                let id = doc.insert_object(list, index, ObjType::List)?;
                for (i, item) in items.iter().enumerate() {
                    item.insert_into(doc, &id, i)?;
                }
            }
            Self::Map(fields) => {
                let id = doc.insert_object(list, index, ObjType::Map)?;
                for (field, value) in fields {
                    value.write_at(doc, &id, field)?;
                }
            }
        }
        Ok(())
    }

    /// Writes a map's fields as keys of `collection` starting with `prefix`, a nested map
    /// as a longer prefix, as inline records are stored. Text is written as a plain string;
    /// a list, which the inline form cannot hold, is left behind.
    fn write_inline(&self, doc: &mut AutoCommit, collection: &ObjId, prefix: &str) -> Result<()> {
        let Self::Map(fields) = self else { return Ok(()) };
        for (field, value) in fields {
            let key = format!("{prefix}{field}");
            match value {
                Self::Scalar(scalar) => {
                    doc.put(collection, key.as_str(), scalar.clone())?;
                }
                Self::Text(text) => {
                    doc.put(collection, key.as_str(), text.says.as_str())?;
                }
                Self::Map(_) => value.write_inline(doc, collection, &format!("{key}."))?,
                Self::List(_) => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn the_changes_every_store_begins_with_are_the_bytes_they_always_were() {
    // One written otherwise is another change to every store there is, whose map merge would then
    // choose between. A map added to `LATER` adds a line here, and changes none.
    let made: Vec<String> = std::iter::once(core_schema_change()).chain(core_later_changes()).map(|(hash, _)| hash.to_string()).collect();
    assert_eq!(
        made,
        [
            "795f6fcf544da422ca1381c81aad7d46373de515fdcbecea496d80fa2915edea",
            "a232c6d899835d9ba0e32b7c74e4fdc11286c19e0ff4e0903260882daf541811",
            "a5e5d145acd72bd32ffed8f1f6950e13bf4b7ced22432d21114df60147601ba3",
            "2dc4fa70ef6d3a3240b1244461a9b7084dd025d48b14161ccc951c71669bddb3",
        ]
    );
}

#[cfg(test)]
mod unknown_fields {
    //! A build syncs with older and newer ones for good, so what it cannot read it must not
    //! drop when it writes.

    use automerge::transaction::Transactable;
    use automerge::{ObjType, ROOT, ReadDoc, Value};
    use jiff::civil::{date, time};
    use lumenna_core::id::NodeId;
    use lumenna_core::model::{BlockKind, BlockSeries, Device, Due, Project, Recurrence, Task};
    use lumenna_core::order::OrderKey;

    use super::{Doc, Documents};
    use crate::records::Record;

    /// The map a non-inline record lives in.
    fn record_map<R: Record>(doc: &Doc, key: &R::Key) -> automerge::ObjId {
        let (_, collection) = doc.doc.get(ROOT, R::COLLECTION).unwrap().unwrap();
        let (_, obj) = doc.doc.get(&collection, R::key_string(key).as_str()).unwrap().unwrap();
        obj
    }

    fn string_at(doc: &Doc, obj: &automerge::ObjId, key: &str) -> Option<String> {
        match doc.doc.get(obj, key).unwrap()? {
            (Value::Scalar(value), _) => value.as_str().map(str::to_owned),
            _ => None,
        }
    }

    #[test]
    fn an_edit_keeps_a_field_this_build_does_not_know() {
        let mut docs = Documents::new();
        let task = Task::new(Project::inbox().id, "essay", OrderKey::middle());
        docs.core().put(&task, None).unwrap();
        let obj = record_map::<Task>(&docs.core, &task.id);
        docs.core.doc.put(&obj, "written_by_a_newer_build", "keep me").unwrap();

        let edited = Task { title: "the essay".to_owned(), ..task.clone() };
        docs.core().put(&edited, Some(&task)).unwrap();
        assert_eq!(string_at(&docs.core, &obj, "written_by_a_newer_build").as_deref(), Some("keep me"));
    }

    #[test]
    fn a_due_date_edited_keeps_a_field_a_newer_build_wrote_inside_it() {
        let mut docs = Documents::new();
        let task = Task { due: Some(Due::on(date(2026, 5, 10))), ..Task::new(Project::inbox().id, "essay", OrderKey::middle()) };
        docs.core().put(&task, None).unwrap();
        let obj = record_map::<Task>(&docs.core, &task.id);
        let Some((Value::Object(ObjType::Map), due)) = docs.core.doc.get(&obj, "due").unwrap() else { panic!("no due map") };
        docs.core.doc.put(&due, "written_by_a_newer_build", "keep me").unwrap();

        let edited = Task { due: Some(Due::on(date(2026, 5, 12))), ..task.clone() };
        docs.core().put(&edited, Some(&task)).unwrap();
        let Some((Value::Object(ObjType::Map), due)) = docs.core.doc.get(&obj, "due").unwrap() else { panic!("no due map") };
        assert_eq!(string_at(&docs.core, &due, "written_by_a_newer_build").as_deref(), Some("keep me"));
        assert_eq!(string_at(&docs.core, &due, "date").as_deref(), Some("2026-05-12"), "the edit itself lands");
    }

    #[test]
    fn a_due_date_edited_keeps_a_field_a_newer_build_wrote_inside_its_recurrence() {
        let mut docs = Documents::new();
        let mut due = Due::on(date(2026, 5, 10));
        due.recurrence = Some(Recurrence { rrule: "FREQ=WEEKLY".to_owned(), from_completion: false });
        let task = Task { due: Some(due.clone()), ..Task::new(Project::inbox().id, "essay", OrderKey::middle()) };
        docs.core().put(&task, None).unwrap();
        let obj = record_map::<Task>(&docs.core, &task.id);
        let recurrence = |docs: &Documents| {
            let Some((Value::Object(ObjType::Map), due)) = docs.core.doc.get(&obj, "due").unwrap() else { panic!("no due map") };
            let Some((Value::Object(ObjType::Map), recurrence)) = docs.core.doc.get(&due, "recurrence").unwrap() else {
                panic!("no recurrence map")
            };
            recurrence
        };
        let inner = recurrence(&docs);
        docs.core.doc.put(&inner, "written_by_a_newer_build", "keep me").unwrap();
        let list = docs.core.doc.put_object(&inner, "a_newer_list", ObjType::List).unwrap();
        docs.core.doc.insert(&list, 0, "first").unwrap();

        let edited = Task { due: Some(Due { date: date(2026, 5, 12), ..due }), ..task.clone() };
        docs.core().put(&edited, Some(&task)).unwrap();
        let inner = recurrence(&docs);
        assert_eq!(string_at(&docs.core, &inner, "written_by_a_newer_build").as_deref(), Some("keep me"));
        let Some((Value::Object(ObjType::List), list)) = docs.core.doc.get(&inner, "a_newer_list").unwrap() else {
            panic!("the list went")
        };
        assert_eq!(docs.core.doc.length(&list), 1);
        assert_eq!(docs.snapshot().0.tasks[&task.id].due, edited.due, "the edit itself lands");
    }

    #[test]
    fn a_recurrence_taken_away_takes_what_a_newer_build_wrote_inside_it() {
        let mut docs = Documents::new();
        let mut due = Due::on(date(2026, 5, 10));
        due.recurrence = Some(Recurrence { rrule: "FREQ=WEEKLY".to_owned(), from_completion: false });
        let task = Task { due: Some(due.clone()), ..Task::new(Project::inbox().id, "essay", OrderKey::middle()) };
        docs.core().put(&task, None).unwrap();
        let obj = record_map::<Task>(&docs.core, &task.id);
        let Some((Value::Object(ObjType::Map), due_map)) = docs.core.doc.get(&obj, "due").unwrap() else { panic!() };
        let Some((Value::Object(ObjType::Map), inner)) = docs.core.doc.get(&due_map, "recurrence").unwrap() else { panic!() };
        docs.core.doc.put(&inner, "written_by_a_newer_build", "goes with it").unwrap();

        let edited = Task { due: Some(Due { recurrence: None, ..due }), ..task.clone() };
        docs.core().put(&edited, Some(&task)).unwrap();
        let Some((Value::Object(ObjType::Map), due_map)) = docs.core.doc.get(&obj, "due").unwrap() else { panic!() };
        assert!(docs.core.doc.get(&due_map, "recurrence").unwrap().is_none());
    }

    #[test]
    fn notes_go_in_word_by_word_once_every_device_listed_follows_that() {
        let mut docs = Documents::new();
        let now = lumenna_core::time::now();
        let device = |schema| Device {
            node_id: lumenna_core::id::NodeId::from_bytes([7; 32]),
            name: "laptop".to_owned(),
            platform: "linux".to_owned(),
            paired_at: now,
            last_seen: now,
            schema,
            accounts: Vec::new(),
        };
        let task = |notes: &str| Task { notes: notes.to_owned(), ..Task::new(Project::inbox().id, "essay", OrderKey::middle()) };
        let by_word = |docs: &Documents, task: &Task| {
            let map = record_map::<Task>(&docs.core, &task.id);
            let Some((_, notes)) = docs.core.doc.get(&map, "notes").unwrap() else { panic!("no notes") };
            crate::texts::has_words(&docs.core.doc, &notes)
        };
        docs.put_device(&device(2), None).unwrap();
        docs.note_devices();
        let first = task("Read the sources.");
        docs.core().put(&first, None).unwrap();
        assert!(!by_word(&docs, &first));

        docs.put_device(&device(3), Some(&device(2))).unwrap();
        docs.note_devices();
        let second = task("Read the sources.");
        docs.core().put(&second, None).unwrap();
        assert!(by_word(&docs, &second));
        let edited = Task { notes: "Read the two sources.".to_owned(), ..first.clone() };
        docs.core().put(&edited, Some(&first)).unwrap();
        assert!(by_word(&docs, &first), "what is added to the older one too");
        assert_eq!(docs.snapshot().0.tasks[&first.id].notes, edited.notes);
    }

    #[test]
    fn a_sitting_keeps_its_seconds_and_an_older_build_changing_its_minutes_stands() {
        let mut docs = Documents::new();
        let series = BlockSeries::one_off("Deep work", BlockKind::Work, date(2027, 4, 1), time(9, 0, 0, 0), 60).unwrap();
        let mut sitting = lumenna_core::model::BlockAssignment::new(
            lumenna_core::model::BlockRef::OneOff(series.id),
            lumenna_core::id::TaskId::new(),
            OrderKey::middle(),
        );
        sitting.set_logged_secs(500);
        docs.put_assignment(2027, &sitting, None).unwrap();
        assert_eq!(docs.snapshot().0.assignments[&sitting.id].logged_secs(), 500);

        // A build from before the seconds logs 12 minutes by hand, writing the minutes alone.
        let obj = record_map::<lumenna_core::model::BlockAssignment>(docs.blocks(2027), &sitting.id);
        docs.blocks(2027).doc.put(&obj, "accumulated_mins", 12_i64).unwrap();
        assert_eq!(docs.snapshot().0.assignments[&sitting.id].logged_secs(), 12 * 60);
    }

    #[test]
    fn a_due_time_taken_away_is_not_brought_back_as_a_field_this_build_does_not_know() {
        let mut docs = Documents::new();
        let mut due = Due::on(date(2026, 5, 10));
        due.time = Some(time(9, 0, 0, 0));
        let task = Task { due: Some(due), ..Task::new(Project::inbox().id, "essay", OrderKey::middle()) };
        docs.core().put(&task, None).unwrap();
        let edited = Task { due: Some(Due::on(date(2026, 5, 10))), ..task.clone() };
        docs.core().put(&edited, Some(&task)).unwrap();
        assert_eq!(docs.snapshot().0.tasks[&task.id].due, edited.due);
    }

    #[test]
    fn a_series_moved_to_another_year_keeps_what_this_build_does_not_know() {
        let mut docs = Documents::new();
        let series = BlockSeries::one_off("Deep work", BlockKind::Work, date(2026, 12, 31), time(9, 0, 0, 0), 60).unwrap();
        docs.put_series(&series, None).unwrap();
        let obj = record_map::<BlockSeries>(docs.blocks(2026), &series.id);
        let year = docs.blocks(2026);
        year.doc.put(&obj, "written_by_a_newer_build", "keep me").unwrap();
        // A kind this build reads as work, which writing back must not turn into one.
        year.doc.put(&obj, "kind", "focus").unwrap();

        let moved = BlockSeries { start_date: date(2027, 1, 4), ..series.clone() };
        docs.put_series(&moved, Some(&series)).unwrap();
        let obj = record_map::<BlockSeries>(docs.blocks(2027), &series.id);
        let next = docs.blocks(2027);
        assert_eq!(string_at(next, &obj, "written_by_a_newer_build").as_deref(), Some("keep me"));
        assert_eq!(string_at(next, &obj, "kind").as_deref(), Some("focus"));
        assert_eq!(string_at(next, &obj, "start_date").as_deref(), Some("2027-01-04"));
    }

    #[test]
    fn a_record_made_inline_keeps_what_this_build_does_not_know() {
        let mut docs = Documents::new();
        let device = Device {
            node_id: NodeId::from_bytes([7; 32]),
            name: "Laptop".to_owned(),
            platform: "linux".to_owned(),
            paired_at: lumenna_core::time::now(),
            last_seen: lumenna_core::time::now(),
            schema: 1,
            accounts: Vec::new(),
        };
        // Written as a map, as before the device list was inline, with a field from elsewhere.
        let devices = docs.devices();
        let (_, collection) = devices.doc.get(ROOT, Device::COLLECTION).unwrap().unwrap();
        let key = Device::key_string(&device.node_id);
        let obj = devices.doc.put_object(&collection, key.as_str(), ObjType::Map).unwrap();
        devices.doc.put(&obj, "name", "Laptop").unwrap();
        devices.doc.put(&obj, "written_by_a_newer_build", "keep me").unwrap();

        let renamed = Device { name: "Work laptop".to_owned(), ..device.clone() };
        docs.put_device(&renamed, Some(&device)).unwrap();
        let devices = docs.devices();
        let kept = format!("{key}/written_by_a_newer_build");
        assert!(matches!(devices.doc.get(&collection, kept.as_str()).unwrap(), Some((Value::Scalar(_), _))));
        assert_eq!(string_at(devices, &collection, &format!("{key}/name")).as_deref(), Some("Work laptop"));
    }

    #[test]
    fn a_document_says_which_version_wrote_it_and_never_goes_down() {
        let mut doc = Doc::new(super::DocId::Core);
        assert_eq!(doc.schema_version(), 0, "a document from before versions says none");
        doc.stamp_version().unwrap();
        assert_eq!(doc.schema_version(), lumenna_core::model::SCHEMA_VERSION);
        // A newer build wrote it: this one leaves that alone.
        doc.doc.put(ROOT, "schema", i64::from(lumenna_core::model::SCHEMA_VERSION) + 1).unwrap();
        doc.stamp_version().unwrap();
        assert_eq!(doc.schema_version(), lumenna_core::model::SCHEMA_VERSION + 1);
    }
}
