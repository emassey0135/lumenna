//! A profile: the SQLite file and the documents currently loaded from it.
//!
//! This is the startup and write paths, and the two are shorter than the reasoning behind
//! them:
//!
//! **Startup** opens SQLite in WAL mode, loads `core` and `devices` from their snapshot plus
//! any changes after it, and records the highest change rowid as this process's watch
//! cursor. Year documents are *not* loaded — they arrive when a year is viewed, which is
//! what keeps a watch viable, where memory is tight.
//!
//! **Writes** mutate the in-memory document and append the resulting change bytes in one
//! SQLite transaction, so what is on disk can never disagree with what is in memory about
//! whether an edit happened.
//!
//! Nothing here is privileged. The daemon is simply whichever participant happens to be
//! headless, running this same code path as the tray app, and several processes
//! may hold the same file open at once — which is what [`Store::refresh`] is for.

use std::collections::BTreeMap;
use std::path::Path;

use automerge::ChangeHash;
use lumenna_core::ProjectId;
use lumenna_core::model::{Project, Task};
use lumenna_core::snapshot::Snapshot;

use crate::db::{Db, History};
use crate::doc::{Doc, DocId, Documents, HydrationReport, SyncName};
use crate::error::{Result, StoreError};

/// One profile's store.
pub struct Store {
    db: Db,
    docs: Documents,
    /// The heads already written to SQLite, per document. What is in the document but not
    /// in here is what the next write has to append.
    persisted: BTreeMap<DocId, Vec<ChangeHash>>,
    /// The highest change rowid this process has seen. Everything past it is news from
    /// another process, or from a peer.
    cursor: i64,
    data_version: i64,
    /// Set when this process took in another's changes outside [`Store::refresh`] — during
    /// a compaction — so that the next refresh still reports them. A watcher that only ever
    /// hears about changes from `refresh` would otherwise never be told.
    unreported: bool,
    /// The heads each device was last synced at over a direct link — a watch's Bluetooth to
    /// its phone — so the Iroh round can skip it while nothing has changed since. Memory
    /// only: a restart costs one round that finds nothing to send.
    linked: BTreeMap<String, BTreeMap<SyncName, Vec<ChangeHash>>>,
    /// How often each task's due date was moved later, kept as the core document grows.
    postponed: crate::postponed::Postponed,
    /// Those counts, by task, as the snapshot carries them.
    postponements: BTreeMap<lumenna_core::id::TaskId, u32>,
    /// Each loaded document's part of the snapshot, as last materialized.
    hydrated: BTreeMap<DocId, Hydrated>,
    /// Which generation of the store's history the documents are (`crate::generation`):
    /// `None` for the first.
    generation: Option<String>,
    /// The newest generation any sync has offered this device, held aside or not: an erasure
    /// made here meanwhile is newer still, so it is the one every device keeps.
    newest_seen: Option<String>,
    /// The core document's heads when the postponements were last counted: counted again only
    /// once they move.
    tallied: Vec<ChangeHash>,
}

/// Where a synced document of some generation goes ([`Store::route`]).
enum Route {
    /// This device's own.
    Current,
    /// The newer generation held aside.
    Staging,
    /// Nowhere: an older generation.
    Older,
}

/// A newer generation one sync session or exchange is taking in, held aside until it is whole
/// ([`Store::finish_adoption`]). Each session holds its own, so one session never takes in, or
/// throws away, what another is filling, and a session cut short, cancelled or abandoned drops
/// it with itself.
#[derive(Default)]
pub struct Adoption {
    staging: Option<Staging>,
}

impl std::fmt::Debug for Adoption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Adoption").field("generation", &self.staging.as_ref().map(|s| &s.generation)).finish()
    }
}

/// A newer generation on its way in.
struct Staging {
    generation: Option<String>,
    docs: Documents,
    /// The documents a message has arrived for.
    heard: std::collections::BTreeSet<DocId>,
}

/// How often a rebuild is tried before giving up, when another process keeps writing while it
/// is made: each try reads the store again.
const REBUILD_TRIES: usize = 5;

/// What a real erasure did ([`Store::erase`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Erasure {
    /// The generation it began.
    pub generation: String,
    /// How many records it left out.
    pub erased: usize,
}

/// What taking in another device's erasure did ([`Store::finish_adoption`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adopted {
    /// The generation now held.
    pub generation: String,
    /// Whether this device then erased again, for what it had erased itself and the newer
    /// generation had not.
    pub erased_again: bool,
}

/// A document's part of the snapshot, kept as of `heads`.
///
/// Materializing is most of what answering costs (2,000 tasks took 100 ms, and one command
/// asked for it four times: opening, repairs, settings, the query), and a resident app asks
/// on every turn, though nothing changed since the last. Kept per document, so loading a year
/// reads that year alone; when a document moves, Automerge's diff from `heads` says which
/// records changed, and only those are read again. Keyed by heads, not by a count of writes,
/// so nothing that changes a document can forget to say so.
struct Hydrated {
    heads: Vec<ChangeHash>,
    part: Snapshot,
    skipped: Vec<crate::doc::Skipped>,
    /// When this part was last kept on disk for the next process (see [`Store::snapshot`]).
    saved_at: Option<jiff::Timestamp>,
}

/// Which build materialized a part kept on disk: a hash of every source of the model and of
/// hydration (`build.rs`), so a part is used only by a build that reads every record alike.
const HYDRATION_BUILD: &str = env!("LUMENNA_HYDRATION_BUILD");

/// The key the postponements' tally is kept under, beside the documents' parts.
const POSTPONED: &str = "postponed";

/// How often a part a running process follows is kept on disk again, at most: often enough that
/// the next process has little to follow, seldom enough that a write costs no more than it did.
const SAVE_EVERY: jiff::SignedDuration = jiff::SignedDuration::from_secs(60);

/// This device's note of which backups it has looked at are this store's.
const WHOSE_BACKUPS: &str = "whose-backups";

impl Store {
    /// Opens the profile at `path`, creating it if it is not there.
    ///
    /// # Errors
    ///
    /// If the file cannot be opened, or a stored document cannot be loaded.
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_db(Db::open(path)?)
    }

    /// An in-memory profile, for tests.
    ///
    /// # Errors
    ///
    /// If the schema cannot be created.
    pub fn open_in_memory() -> Result<Self> {
        Self::from_db(Db::open_in_memory()?)
    }

    fn from_db(db: Db) -> Result<Self> {
        let mut store = Self {
            persisted: BTreeMap::new(),
            cursor: 0,
            data_version: 0,
            db,
            docs: Documents::new(),
            unreported: false,
            linked: BTreeMap::new(),
            postponed: crate::postponed::Postponed::default(),
            postponements: BTreeMap::new(),
            hydrated: BTreeMap::new(),
            generation: None,
            newest_seen: None,
            tallied: Vec::new(),
        };
        store.load()?;
        Ok(store)
    }

    /// Reads the documents from the file afresh: on opening, and when another process has
    /// replaced them with a newer generation, which nothing this process held can follow.
    fn load(&mut self) -> Result<()> {
        let store = self;
        store.cursor = store.db.cursor()?;
        store.data_version = store.db.data_version()?;
        store.generation = store.db.generation()?;
        store.docs = Documents::new();
        store.persisted.clear();
        store.hydrated.clear();
        store.postponed = crate::postponed::Postponed::default();
        store.postponements.clear();
        store.tallied.clear();
        // `core` and `devices` are small and needed on every device; years are not loaded
        // until asked for.
        for id in [DocId::Core, DocId::Devices] {
            let (doc, stored) = store.read_document(id)?;
            store.adopt(doc, stored);
        }
        store.docs.note_devices();
        // The Inbox and the recurring-year index come from a deterministic change (see
        // `Doc::ensure_schema`). A store from before it gets it now — and, once, has its
        // years searched for recurring series the index has never heard of, since until now
        // nothing recorded them.
        if store.docs.ensure_schema()? {
            store.load_all_years()?;
            let (snapshot, _) = store.docs.snapshot();
            for series in snapshot.series.values().filter(|s| s.is_recurring()) {
                store.docs.note_recurring_year(series.start_date.year())?;
            }
        }
        // The postponements' tally as an earlier process kept it, read on from there rather than
        // from the start of the history (see `Store::snapshot`).
        if let Some(kept) = tally_from_disk(&store.db, store.docs.core()) {
            store.postponed = kept;
        }
        // A fresh profile records its genesis now rather than letting the first real edit
        // carry it. Cheap, and it means "the file exists" and "the file holds a store" are
        // the same statement.
        store.persist(None)
    }

    /// Reads a document out of SQLite, or mints a fresh one if the file has never held it.
    ///
    /// A fresh document's genesis is deterministic ([`Doc::new`]), so a device that mints
    /// one for a year another device has already started does not fork the collection —
    /// the two geneses are the same change.
    /// Returns the document and whether the file already held it.
    fn read_document(&self, id: DocId) -> Result<(Doc, bool)> {
        let (snapshot, changes) =
            self.db.consistently(|db| Ok((db.snapshot(id)?, db.changes(id)?)))?;
        let stored = snapshot.is_some() || !changes.is_empty();
        let mut doc = match snapshot {
            Some(bytes) => Doc::load(id, &bytes)?,
            None => Doc::new(id),
        };
        // Every change in one call: Automerge reads a run of chunks and orders them by their
        // dependencies itself, where a call per change paid its setup hundreds of times.
        if !changes.is_empty() {
            doc.load_incremental(&changes.concat())?;
        }
        Ok((doc, stored))
    }

    fn adopt(&mut self, mut doc: Doc, stored: bool) {
        // A document read from the file is by definition already persisted. A freshly
        // minted one is not, genesis included — so it starts with no known heads and the
        // next persist writes everything.
        let heads = if stored { doc.heads() } else { Vec::new() };
        self.persisted.insert(doc.id(), heads);
        self.docs.insert(doc);
    }

    /// The documents, read-only.
    #[must_use]
    pub fn documents(&self) -> &Documents {
        &self.docs
    }

    /// Materializes everything loaded, reading again only the documents that have moved
    /// since the last time (see [`Hydrated`]).
    ///
    /// A document this process has not yet read starts from the part an earlier process kept
    /// on disk, when this build wrote it and the document holds the heads it was read at, and
    /// follows the changes since as it would its own. A part is kept on disk after a whole
    /// reading, after following one from disk, and while followed at most every
    /// [`SAVE_EVERY`]; never with a record it could not read, which a kept part does not carry.
    #[must_use]
    pub fn snapshot(&mut self) -> (Snapshot, HydrationReport) {
        let mut loaded = Vec::new();
        let now = lumenna_core::time::now();
        for doc in self.docs.iter_mut() {
            let (id, heads) = (doc.id(), doc.heads());
            let in_memory = match self.hydrated.get_mut(&id) {
                Some(kept) if kept.heads == heads => Some(false),
                // Moved since: only what the changes touched is read again.
                Some(kept) => doc.refresh_part(&kept.heads, &heads, &mut kept.part, &mut kept.skipped).then(|| {
                    kept.heads.clone_from(&heads);
                    kept.saved_at.is_none_or(|at| now.duration_since(at) >= SAVE_EVERY)
                }),
                None => None,
            };
            let save = in_memory.unwrap_or_else(|| {
                let (part, skipped, saved) = from_disk(&self.db, doc, id, &heads).unwrap_or_else(|| {
                    let mut skipped = Vec::new();
                    (doc.part(&mut skipped), skipped, Vec::new())
                });
                self.hydrated.insert(id, Hydrated { heads: heads.clone(), part, skipped, saved_at: None });
                // Read whole, or brought up to date from disk: kept again, so the next process
                // has nothing to do. Up to date there already: left as it is.
                saved != heads
            });
            if let Some(kept) = self.hydrated.get_mut(&id)
                && save
                && kept.skipped.is_empty()
                && self.db.keep_hydrated(&id.name(), HYDRATION_BUILD, &heads, &crate::doc::encode_part(&kept.part)).is_ok()
            {
                kept.saved_at = Some(now);
                // The postponements' tally reads the core document's history from its start, so
                // it is kept with that document's part, and the next process reads on from it.
                if id == DocId::Core {
                    let tally = (self.postponed.heads(), self.postponed.encode());
                    let _ = self.db.keep_hydrated(POSTPONED, HYDRATION_BUILD, tally.0, &tally.1);
                }
            }
            loaded.push(id);
        }
        self.hydrated.retain(|id, _| loaded.contains(id));
        let mut snapshot = Snapshot::default();
        let mut report = HydrationReport::default();
        for id in loaded {
            let kept = &self.hydrated[&id];
            crate::doc::absorb(&mut snapshot, id, &kept.part);
            report.skipped.extend(kept.skipped.iter().cloned());
        }
        snapshot.postponed.clone_from(&self.postponements);
        (snapshot, report)
    }

    /// Where the store stands, but for the list of devices, as text to keep on this device: what
    /// [`snapshot_at`](Self::snapshot_at) reads back. Only the years loaded are in it.
    #[must_use]
    pub fn standing(&mut self) -> String {
        let docs = self.docs.iter_mut().filter(|doc| doc.id() != DocId::Devices);
        let heads: Vec<_> = docs.map(|doc| (doc.id().name(), doc.heads())).collect();
        crate::doc::heads_to_text(heads.iter().map(|(name, heads)| (name.clone(), heads.as_slice())))
    }

    /// What the store held when it stood at `standing`, of this same generation: a year not in it had
    /// nothing in it yet. None where it was never there, such as before a restore.
    ///
    /// # Errors
    ///
    /// If a document cannot be read back so far.
    pub fn snapshot_at(&mut self, standing: &str) -> Result<Option<Snapshot>> {
        let mut snapshot = Snapshot::default();
        for (name, heads) in crate::doc::heads_from_text(standing) {
            let Some(id) = DocId::parse(&name) else { return Ok(None) };
            if let DocId::Blocks(year) = id {
                self.load_year(year)?;
            }
            let Some(doc) = self.docs.iter_mut().find(|doc| doc.id() == id) else { return Ok(None) };
            if heads.is_empty() || !heads.iter().all(|head| doc.has_change(head)) {
                return Ok(None);
            }
            crate::doc::absorb(&mut snapshot, id, &doc.at(&heads)?.part(&mut Vec::new()));
        }
        Ok(Some(snapshot))
    }

    /// Reads the core document's new changes into how often each task's date was moved later,
    /// when it has moved since it was last read.
    fn tally(&mut self) {
        let heads = self.docs.core().heads();
        if heads == self.tallied {
            return;
        }
        self.tallied = heads;
        self.postponements = postponements(&mut self.docs, &mut self.postponed)
            .into_iter()
            .filter_map(|(task, count)| Some((task.parse().ok()?, count)))
            .collect();
    }

    /// Loads what showing a day in `year` needs: that year's blocks, and every earlier year
    /// holding a series that recurs into it.
    ///
    /// A series lives in the document for the year it **starts**, so a daily routine
    /// begun in 2026 is in `blocks-2026` and nowhere else on 1 January 2027. Loading only
    /// 2027 would make it vanish at New Year. [`Documents::recurring_years`] says which
    /// earlier years hold recurring series, so those load too and years holding only one-off
    /// blocks stay on disk — which keeps the laziness a watch depends on.
    ///
    /// # Errors
    ///
    /// If a document cannot be read.
    pub fn load_year(&mut self, year: i16) -> Result<()> {
        let mut years = vec![year];
        years.extend(self.docs.recurring_years().into_iter().filter(|y| *y < year));
        for year in years {
            if !self.docs.has_year(year) {
                let (doc, stored) = self.read_document(DocId::Blocks(year))?;
                self.adopt(doc, stored);
            }
        }
        Ok(())
    }

    /// Loads every year this file holds.
    ///
    /// Lazy loading is what keeps a watch viable, and most commands want exactly one
    /// year. But anything that has to *find* a block or an assignment by identifier cannot
    /// know which year to open without opening them — so those pay the cost deliberately,
    /// rather than silently failing to find a record that is right there on disk.
    ///
    /// # Errors
    ///
    /// If a stored document cannot be read.
    pub fn load_all_years(&mut self) -> Result<()> {
        for name in self.db.stored_documents()? {
            if let Some(year) = name.strip_prefix("blocks-")
                && let Ok(year) = year.parse::<i16>()
            {
                self.load_year(year)?;
            }
        }
        Ok(())
    }

    /// Runs `edit` against the documents and persists whatever it changed.
    ///
    /// Writing is the only way to reach the documents mutably, which is deliberate: an edit
    /// that never reached SQLite would be lost on exit and, worse, would be invisible to
    /// the other processes sharing this file.
    ///
    /// # Errors
    ///
    /// If `edit` fails, or the changes cannot be written. A failure inside `edit` still
    /// persists whatever it managed to do first — Automerge has already recorded those
    /// operations, and leaving them only in memory would be the more surprising outcome. What
    /// cannot be written is not left here either: it was said to have failed.
    pub fn write<R>(&mut self, edit: impl FnOnce(&mut Documents) -> Result<R>) -> Result<R> {
        let result = edit(&mut self.docs);
        self.persist_or_read_again(None)?;
        result
    }

    /// [`persist`](Self::persist), reading the store afresh when it fails, so what was not
    /// written does not go out with the next write. So too when another process rebuilt the
    /// store for a real erasure ([`StoreError::Rebuilt`]): what this one holds is the history
    /// before, which nothing on disk follows on from, so the write is to be made again over the
    /// new one.
    fn persist_or_read_again(&mut self, history: Option<&History>) -> Result<()> {
        let written = self.persist(history);
        if written.is_err() {
            self.read_again()?;
        }
        written
    }

    /// Lets go of whatever is here and not on disk, for what is.
    fn read_again(&mut self) -> Result<()> {
        self.load()?;
        // Another process's news may be among it.
        self.unreported = true;
        Ok(())
    }

    /// Applies `edit` and what it does to the undo history, all of it or nothing.
    fn write_edit(&mut self, edit: &lumenna_core::edit::Edit, history: Option<&History>) -> Result<()> {
        if let Err(error) = self.docs.apply(edit) {
            self.read_again()?;
            return Err(error);
        }
        self.persist_or_read_again(history)
    }

    /// Appends every loaded document's new changes and what the edit they make does to the undo
    /// history, all in one transaction, then compacts anything that has grown enough to be
    /// worth it.
    fn persist(&mut self, history: Option<&History>) -> Result<()> {
        let mut appending = Vec::new();
        for doc in self.docs.iter_mut() {
            let id = doc.id();
            let known = self.persisted.get(&id).cloned().unwrap_or_default();
            if doc.heads() == known {
                continue;
            }
            // Written to by this build: it says so, on the way to disk, so no write misses it.
            doc.stamp_version()?;
            let heads = doc.heads();
            let changes = doc.changes_since(&known);
            appending.push(crate::db::Appending { doc: id, changes, heads: Some(heads) });
        }
        if appending.is_empty() && history.is_none() {
            // Nothing new, but a store just opened still counts its postponements once.
            self.tally();
            return Ok(());
        }
        let Self { db, docs, persisted, generation, .. } = self;
        db.append_documents(generation.as_deref(), &appending, history, |id, head| docs.get_mut(id).has_change(head))?;
        if appending.iter().any(|appended| appended.doc == DocId::Devices) {
            docs.note_devices();
        }
        let mut compact = Vec::new();
        for appended in appending {
            persisted.insert(appended.doc, appended.heads.unwrap_or_default());
            if db.needs_compaction(appended.doc).unwrap_or(false) {
                compact.push(appended.doc);
            }
        }
        for id in compact {
            // The write is made, whatever becomes of this: a snapshot needs far more room than a
            // change, so on a full disk it fails first. The changes are still there, and the
            // next write tries again.
            let _ = self.compact(id);
        }
        // Deliberately does not touch `cursor` or `data_version`.
        //
        // `PRAGMA data_version` does not move for your own connection's writes, so
        // re-reading it here would record a value that already reflects *another*
        // process's write and make `refresh` skip it. And advancing the cursor past rows
        // this process appended would skip anything another process interleaved between
        // them. The cursor only ever moves in `refresh`, where the rows it passes have
        // actually been applied; re-reading a change already held is a no-op, so lagging
        // costs nothing and skipping would lose an edit.
        self.tally();
        Ok(())
    }

    /// Replaces a document's loose changes with a snapshot of it.
    ///
    /// Happens on its own once a document has accumulated enough changes to make replay
    /// noticeable; this is the same thing on demand, for a caller that would rather pay the
    /// cost at a moment it chooses.
    ///
    /// It discards no operations — an Automerge snapshot carries full history, which is why
    /// a backup uses the same bytes.
    ///
    /// # Errors
    ///
    /// If the write fails, or [`StoreError::Rebuilt`] when another process has rebuilt the store
    /// for a real erasure: saving this one's history over it would bring back what it erased.
    /// This one reads the new history then.
    pub fn compact_document(&mut self, id: DocId) -> Result<()> {
        match self.compact(id) {
            // As for a write: the history held here is the one before, so the new one is read.
            Err(StoreError::Rebuilt) => {
                self.load()?;
                Err(StoreError::Rebuilt)
            }
            compacted => compacted,
        }
    }

    fn compact(&mut self, id: DocId) -> Result<()> {
        let Some(doc) = self.docs.iter_mut().find(|d| d.id() == id) else {
            return Ok(());
        };
        let before = doc.heads();
        // Everything on disk goes into the document before it is saved over the changes:
        // another process may have written since this one last refreshed, or compacted
        // changes this one never saw into the snapshot being replaced. See `Db::compact`.
        let compacted = self.db.compact(self.generation.as_deref(), id, |snapshot, changes| {
            if let Some(bytes) = snapshot {
                doc.load_incremental(&bytes)?;
            }
            for change in &changes {
                doc.load_incremental(change)?;
            }
            Ok((doc.heads(), doc.save()))
        });
        // Whatever it read is held, saved or not.
        let after = doc.heads();
        if after != before {
            self.unreported = true;
            if self.persisted.get(&id) == Some(&before) {
                self.persisted.insert(id, after);
            }
        }
        compacted
    }

    /// Picks up changes written by another process, returning whether anything arrived.
    ///
    /// SQLite has no cross-process notification, so the trigger for calling this comes from
    /// outside — a `-wal` file event, or a one-second timer where file watching is
    /// unreliable. What makes either cheap is that
    /// [`data_version`](Db::data_version) settles in one pragma read whether there is
    /// anything to do.
    ///
    /// # Errors
    ///
    /// If the changes cannot be read or applied.
    pub fn refresh(&mut self) -> Result<bool> {
        let unreported = std::mem::take(&mut self.unreported);
        let version = self.db.data_version()?;
        if version == self.data_version {
            return Ok(unreported);
        }
        self.data_version = version;

        let cursor = self.cursor;
        let Self { db, docs, persisted, generation, .. } = self;
        // One read transaction, so a compaction by another process cannot land between
        // reading the snapshot and reading the changes after the cursor (see
        // `Db::consistently`), nor a real erasure between asking which generation the file
        // holds and reading its changes into the history before.
        let read = db.consistently(|db| {
            if db.generation()? != *generation {
                return Ok(None);
            }
            let mut changed = false;
            for doc in docs.iter_mut() {
                let before = doc.heads();
                // A snapshot whose heads this document lacks was compacted by another
                // process, out of changes that may now be deleted. Its rows are gone, so the
                // cursor will never show them; the snapshot is the only place they remain.
                if let Some(heads) = db.snapshot_heads(doc.id())?
                    && !heads.iter().all(|h| doc.has_change(h))
                    && let Some(bytes) = db.snapshot(doc.id())?
                {
                    doc.load_incremental(&bytes)?;
                }
                let (changes, _) = db.changes_after(doc.id(), cursor)?;
                for change in &changes {
                    doc.load_incremental(change)?;
                }
                let after = doc.heads();
                if after != before {
                    changed = true;
                    // Only when nothing local was waiting to be written: marking an
                    // unwritten local change as persisted would mean it is never written.
                    if persisted.get(&doc.id()) == Some(&before) {
                        persisted.insert(doc.id(), after);
                    }
                }
            }
            Ok(Some((changed, db.cursor()?)))
        })?;
        // Another process took in a real erasure: what this one holds is the history before,
        // which nothing on disk follows on from any more.
        let Some((changed, highest)) = read else {
            self.load()?;
            return Ok(true);
        };
        self.cursor = highest.max(cursor);
        if changed {
            self.docs.note_devices();
            self.tally();
        }
        Ok(changed || unreported)
    }

    /// The whole store as a backup file (see [`crate::backup`]).
    ///
    /// Every year is loaded first — a backup of the years someone happened to look at is not
    /// a backup — and another process's latest changes are taken in, so the file is as
    /// current as the database it came from.
    ///
    /// # Errors
    ///
    /// If a document cannot be read.
    pub fn backup(&mut self) -> Result<Vec<u8>> {
        self.refresh()?;
        self.load_all_years()?;
        let generation = self.generation.clone();
        // The device list stays out: a backup never holds this device's key, so the devices it
        // would bring back could not sync until paired again, and pairing again with any one of
        // them brings the list back. Merged into another store, it would only add devices to
        // trust that nobody compared words with.
        let documents: Vec<(SyncName, Vec<u8>)> = self
            .docs
            .iter_mut()
            .filter(|doc| doc.id() != DocId::Devices)
            .map(|doc| (SyncName::new(doc.id(), generation.as_deref()), doc.save()))
            .collect();
        Ok(crate::backup::encode(&documents))
    }

    /// Writes a backup under `policy`, pruning old ones. See [`crate::backup::write`].
    ///
    /// # Errors
    ///
    /// If a document cannot be read or the file cannot be written.
    pub fn back_up_to(
        &mut self,
        policy: &crate::backup::Policy,
        now: jiff::Timestamp,
    ) -> Result<crate::backup::Written> {
        let bytes = self.backup()?;
        let mut whose = self.whose()?;
        whose.insert(crate::backup::file_name(now), true);
        // Said before it is written, so that one cut short is known for this store's.
        self.set_whose(&whose)?;
        let written = crate::backup::write(policy, &bytes, now, |entry| self.is_ours(policy, &mut whose, entry));
        self.keep_whose(&policy.directory, whose)?;
        written
    }

    /// This store's backups under `policy`, oldest first, passing over another's in a folder
    /// they share.
    ///
    /// # Errors
    ///
    /// If the directory exists but cannot be read.
    pub fn backups(&mut self, policy: &crate::backup::Policy) -> Result<Vec<crate::backup::Entry>> {
        let mut found = crate::backup::list(&policy.directory)?;
        let mut whose = self.whose()?;
        found.retain(|entry| self.is_ours(policy, &mut whose, entry));
        self.keep_whose(&policy.directory, whose)?;
        Ok(found)
    }

    /// Removes this store's backups under `policy`: what a real erasure does with the backups
    /// taken automatically, which hold what it erased. In a folder shared with another store, one
    /// is this store's when it holds any record the store has, or any it erased; anything else
    /// kept there is never touched.
    /// So is one begun and never finished.
    /// Returns how many there could not be read, which are left.
    ///
    /// # Errors
    ///
    /// If the directory exists but cannot be read, or a backup cannot be removed.
    pub fn remove_backups(&mut self, policy: &crate::backup::Policy) -> Result<usize> {
        let mut known: std::collections::BTreeSet<String> = crate::backup::told_by(self.docs.core_ref()).collect();
        known.extend(crate::generation::named(&self.docs));
        let whose = self.whose()?;
        let whole = crate::backup::list(&policy.directory)?.into_iter().map(|entry| (entry.name(), entry.path));
        let begun = crate::backup::interrupted(&policy.directory)?.into_iter().map(|(path, name)| (name, path));
        let mut unread = 0;
        for (name, path) in whole.chain(begun) {
            // One taken for another's before may hold this store's since, as after pairing.
            let ours = if !policy.shared || whose.get(&name) == Some(&true) {
                Some(true)
            } else {
                crate::backup::holds_any(&path, &known)
            };
            match ours {
                Some(true) => std::fs::remove_file(&path)?,
                Some(false) => {}
                None => unread += 1,
            }
        }
        Ok(unread)
    }

    /// Whether the backup `entry` is this store's, read from it once and then remembered.
    fn is_ours(
        &self,
        policy: &crate::backup::Policy,
        whose: &mut std::collections::BTreeMap<String, bool>,
        entry: &crate::backup::Entry,
    ) -> bool {
        !policy.shared || *whose.entry(entry.name()).or_insert_with(|| {
            let known = crate::backup::told_by(self.docs.core_ref()).collect();
            crate::backup::holds_any(&entry.path, &known).unwrap_or(false)
        })
    }

    /// Whether each backup looked at is this store's, by file name: this device's own note.
    fn whose(&self) -> Result<std::collections::BTreeMap<String, bool>> {
        Ok(self.db.local_value(WHOSE_BACKUPS)?.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default())
    }

    /// Keeps `whose`, of those still in `directory`, where it says anything new.
    fn keep_whose(&mut self, directory: &std::path::Path, mut whose: std::collections::BTreeMap<String, bool>) -> Result<()> {
        let begun = crate::backup::interrupted(directory)?;
        whose.retain(|name, _| directory.join(name).exists() || begun.iter().any(|(_, to_be)| to_be == name));
        if whose != self.whose()? {
            self.set_whose(&whose)?;
        }
        Ok(())
    }

    fn set_whose(&mut self, whose: &std::collections::BTreeMap<String, bool>) -> Result<()> {
        self.db.set_local_value(WHOSE_BACKUPS, &serde_json::to_vec(whose).unwrap_or_default())
    }

    /// Takes a backup if the newest under `policy` is older than its interval.
    ///
    /// What every client calls opportunistically — at launch, or on a one-shot command —
    /// since a schedule only exists where something stays running.
    ///
    /// # Errors
    ///
    /// If the directory cannot be read, or a due backup cannot be written.
    pub fn back_up_if_due(
        &mut self,
        policy: &crate::backup::Policy,
        now: jiff::Timestamp,
    ) -> Result<Option<crate::backup::Written>> {
        let mut whose = self.whose()?;
        let due = crate::backup::is_due(policy, now, |entry| self.is_ours(policy, &mut whose, entry))?;
        self.keep_whose(&policy.directory, whose)?;
        if !due {
            return Ok(None);
        }
        self.back_up_to(policy, now).map(Some)
    }

    /// Merges a backup into the store.
    ///
    /// **Merge, never replace.** A backup's documents are Automerge histories, so loading one
    /// into the live store adds whatever changes it holds that the store lacks and leaves
    /// everything else alone. Restoring onto a new device rebuilds the store; restoring onto
    /// one that has moved on since loses nothing it has done. What it cannot do is take back
    /// a later change — a task deleted after the backup stays deleted, because the deletion is
    /// history too. That is the honest limit of restoring into a CRDT.
    ///
    /// # Errors
    ///
    /// If the file is not a readable backup, or a document in it will not load.
    pub fn restore(&mut self, bytes: &[u8]) -> Result<Restored> {
        let mut decoded = crate::backup::decode(bytes)?;
        // An older backup's device list is left out, as backups now leave it out (see
        // `Store::backup`).
        decoded.documents.retain(|(name, _)| name.id != DocId::Devices);
        self.refresh()?;
        // Another generation's history never meets this one's: merged in, a backup from before
        // an erasure would bring back everything it erased.
        if let Some((name, _)) = decoded.documents.iter().find(|(name, _)| name.generation != self.generation) {
            return Err(StoreError::Unreadable(
                if name.generation < self.generation {
                    "That backup was made before deleted things were erased for good, and restoring it would bring them back, so it cannot be restored"
                } else {
                    "That backup was made after another device erased deleted things for good, which this device has not taken in yet; sync with that device first"
                }
                .to_owned(),
            ));
        }
        let mut restored = Restored { unknown: decoded.unknown, ..Restored::default() };
        for (name, _) in &decoded.documents {
            if let DocId::Blocks(year) = name.id {
                self.load_year(year)?;
            }
        }
        self.write(|docs| {
            for (name, data) in &decoded.documents {
                let id = name.id;
                let doc = docs.get_mut(id);
                let before = doc.heads();
                doc.load_incremental(data)?;
                restored.documents += 1;
                if doc.heads() != before {
                    restored.changed += 1;
                }
            }
            // A backup of a store from before the recurring-year index still has routines in
            // it, so the restored series are indexed the same way an old store's are.
            let (snapshot, _) = docs.snapshot();
            for series in snapshot.series.values().filter(|s| s.is_recurring()) {
                docs.note_recurring_year(series.start_date.year())?;
            }
            Ok(())
        })?;
        Ok(restored)
    }

    /// Every record erased from this store for good, as "tasks/<identifier>", for an import to
    /// say which it leaves out.
    #[must_use]
    pub fn erased(&self) -> std::collections::BTreeSet<String> {
        crate::generation::erased(&self.docs)
    }

    /// Writes an export's records into the store (see [`crate::export`]).
    ///
    /// Identifiers are kept, so importing the same file twice changes nothing the second
    /// time, and importing onto the store it came from only puts back what has changed since.
    /// A record that exists here is updated field by field against what is here — the same
    /// rule as every other write — and one that does not is created. Nothing absent from the
    /// file is touched: an export says what *is*, not what should be removed.
    ///
    /// All of it is one step of this device's undo history, `said` being what the step is called
    /// ("Imported tasks.json"): undone, what it created goes and what it changed is put back,
    /// but what has changed since is kept.
    ///
    /// # Errors
    ///
    /// If a document cannot be read or written.
    pub fn import(&mut self, imported: &crate::export::Imported, said: &str) -> Result<Imports> {
        use lumenna_core::edit::{Change, Edit, Transition};
        self.refresh()?;
        self.load_all_years()?;
        let (current, _) = self.docs.snapshot();
        let mut report = Imports::default();
        // One change, like any other a person makes: the whole file is one step to undo.
        let mut changes = Vec::new();
        // What was erased for good stays erased: an export taken before brings none of it back,
        // nor anything of an erased task's.
        let erased = crate::generation::erased(&self.docs);
        let gone = crate::generation::Gone::of(&erased, &self.docs);
        let erased_task = |task: &lumenna_core::id::TaskId| erased.contains(&format!("tasks/{task}"));
        let left = |collection: &str, key: String| erased.contains(&format!("{collection}/{key}"));

        fn tally<T: PartialEq + Clone>(report: &mut Imports, before: Option<&T>, after: &T) -> Option<Box<Transition<T>>> {
            match before {
                Some(before) if before == after => {
                    report.unchanged += 1;
                    return None;
                }
                Some(_) => report.updated += 1,
                None => report.created += 1,
            }
            Some(Box::new(Transition { before: before.cloned(), after: Some(after.clone()) }))
        }

        // What the export held beyond the model of the build that wrote it goes back into each
        // record it creates, and what of that this build reads into each already here.
        let mut unknown = imported.unknown.clone();
        let mut projects = Documents::filled(&imported.projects, &mut unknown);
        let labels = Documents::filled(&imported.labels, &mut unknown);
        let sections = Documents::filled(&imported.sections, &mut unknown);
        let filters = Documents::filled(&imported.filters, &mut unknown);
        let templates = Documents::filled(&imported.templates, &mut unknown);
        let calendars = Documents::filled(&imported.calendars, &mut unknown);
        let mut tasks = Documents::filled(&imported.tasks, &mut unknown);
        adopt_inbox(&mut projects, &mut tasks, &current);
        let completions = Documents::filled(&imported.completions, &mut unknown);
        let all_series = Documents::filled(&imported.series, &mut unknown);
        let reminders = Documents::filled(&imported.reminders, &mut unknown);
        let mut erased_out = 0;
        let mut out = |gone: bool| {
            if gone {
                erased_out += 1;
            }
            gone
        };
        if let Some(settings) = &imported.settings
            && settings != &current.settings
        {
            changes.push(Change::Settings { before: Box::new(current.settings.clone()), after: Box::new(settings.clone()) });
        }
        for p in projects.iter().filter(|p| !out(left("projects", p.id.to_string()))) {
            changes.extend(tally(&mut report, current.projects.get(&p.id), p).map(Change::Project));
        }
        for l in labels.iter().filter(|l| !out(left("labels", l.id.to_string()))) {
            changes.extend(tally(&mut report, current.labels.get(&l.id), l).map(Change::Label));
        }
        for s in sections.iter().filter(|s| !out(left("sections", s.id.to_string()))) {
            changes.extend(tally(&mut report, current.sections.get(&s.id), s).map(Change::Section));
        }
        for f in filters.iter().filter(|f| !out(left("filters", f.id.to_string()))) {
            changes.extend(tally(&mut report, current.saved_filters.get(&f.id), f).map(Change::Filter));
        }
        for t in templates.iter().filter(|t| !out(left("templates", t.id.to_string()))) {
            changes.extend(tally(&mut report, current.templates.get(&t.id), t).map(Change::Template));
        }
        for c in calendars.iter().filter(|c| !out(left("calendars", c.id.to_string()))) {
            changes.extend(tally(&mut report, current.calendars.get(&c.id), c).map(Change::Calendar));
        }
        for t in tasks.iter().filter(|t| !out(erased_task(&t.id))) {
            changes.extend(tally(&mut report, current.tasks.get(&t.id), t).map(Change::Task));
        }
        for c in completions.iter().filter(|c| !out(left("completions", c.id.to_string()) || erased_task(&c.task_id))) {
            changes.extend(tally(&mut report, current.completions.get(&c.id), c).map(Change::Completion));
        }
        for s in all_series.iter().filter(|s| !out(left("series", s.id.to_string()))) {
            changes.extend(tally(&mut report, current.series.get(&s.id), s).map(Change::Series));
        }
        for e in &imported.exceptions {
            changes.extend(tally(&mut report, current.exceptions.get(&(e.series_id, e.original_date)), e).map(Change::Exception));
        }
        for a in imported.assignments.iter().filter(|a| !out(left("assignments", a.id.to_string()) || erased_task(&a.task_id))) {
            // A one-off block's assignment lives in its series' year, and the series is in
            // the file or in the store; with neither there is no telling which document it
            // belongs to, and guessing would leave a fragment in the wrong one.
            let series = all_series
                .iter()
                .find(|s| s.id == a.block_ref.series_id())
                .or_else(|| current.series.get(&a.block_ref.series_id()));
            let Some(year) = crate::doc::assignment_year(a, series) else {
                report.skipped += 1;
                continue;
            };
            changes.extend(tally(&mut report, current.assignments.get(&a.id), a).map(|transition| Change::Assignment { year, transition }));
        }
        for r in reminders.iter().filter(|r| !out(!gone.keeps_reminder(r))) {
            changes.extend(tally(&mut report, current.reminders.get(&r.id), r).map(Change::Reminder));
        }
        let edit = Edit { description: said.to_owned(), changes };
        // The history keeps what the file held beyond the model too, for a redo, but only of what
        // is created: nothing of a record left out, which may have been erased.
        let created = Documents::erased_by(&edit.clone().inverse());
        let created: std::collections::BTreeSet<String> = created.into_iter().collect();
        unknown.retain(|held| created.contains(&held.name()));
        self.record(&edit, unknown)?;
        report.erased = erased_out;
        report.skipped += erased_out;
        Ok(report)
    }

    /// This device's secret key, minted the first time anything asks.
    ///
    /// It lives in the store, so every process using the store *is* the same device. It is
    /// local state and never syncs, never appears in a backup, and is never typed.
    /// `fresh` supplies a new key if there is none yet; store does not generate keys itself
    /// because which kind of key is the transport's business.
    ///
    /// # Errors
    ///
    /// If the local state cannot be read or written, or holds something that is not a key.
    pub fn device_secret(&mut self, fresh: impl FnOnce() -> [u8; 32]) -> Result<[u8; 32]> {
        const KEY: &str = "device_secret_key";
        let stored = match self.db.local_value(KEY)? {
            Some(value) => value,
            None => self.db.local_value_or_insert(KEY, &fresh())?,
        };
        stored.try_into().map_err(|_| {
            StoreError::Unreadable("this device's stored key is damaged".to_owned())
        })
    }

    /// Which generation of the store's history this device holds (`crate::generation`):
    /// `None` for the first, from before any erasure.
    #[must_use]
    pub fn generation(&self) -> Option<&str> {
        self.generation.as_deref()
    }

    /// Every document this store holds or has loaded, named with its generation, for a sync
    /// session to offer a peer.
    ///
    /// # Errors
    ///
    /// If the stored documents cannot be listed.
    pub fn sync_documents(&self) -> Result<Vec<SyncName>> {
        let mut ids: Vec<DocId> = self
            .db
            .stored_documents()?
            .iter()
            .filter_map(|name| DocId::parse(name))
            .chain([DocId::Core, DocId::Devices])
            .chain(self.docs.loaded_years().into_iter().map(DocId::Blocks))
            .collect();
        ids.sort();
        ids.dedup();
        Ok(ids.into_iter().map(|id| SyncName::new(id, self.generation())).collect())
    }

    /// Where a document of `generation` goes: this device's, the newer generation `adoption`
    /// holds aside (begun now if this is the first word of it), or nowhere, for an older one,
    /// whose history must never reach this one's.
    fn route(&mut self, generation: &Option<String>, adoption: &mut Adoption) -> Route {
        if *generation == self.generation {
            return Route::Current;
        }
        if *generation < self.generation {
            return Route::Older;
        }
        if *generation > self.newest_seen {
            self.newest_seen.clone_from(generation);
        }
        match &adoption.staging {
            Some(staging) if staging.generation == *generation => Route::Staging,
            Some(staging) if staging.generation > *generation => Route::Older,
            _ => {
                adoption.staging = Some(Staging {
                    generation: generation.clone(),
                    docs: Documents::new(),
                    heard: std::collections::BTreeSet::new(),
                });
                Route::Staging
            }
        }
    }

    /// The next sync message for one document, loading it first if it is a year not yet
    /// opened; for a newer generation's, from what `adoption` holds aside. Nothing for a
    /// document of an older generation.
    ///
    /// # Errors
    ///
    /// If the document cannot be read.
    pub fn sync_message(
        &mut self,
        name: &SyncName,
        state: &mut automerge::sync::State,
        adoption: &mut Adoption,
    ) -> Result<Option<Vec<u8>>> {
        match self.route(&name.generation, adoption) {
            Route::Current => {
                self.open_for_sync(name.id)?;
                self.docs.get_mut(name.id).sync_message(state)
            }
            Route::Staging => adoption.staging.as_mut().map_or(Ok(None), |s| s.docs.get_mut(name.id).sync_message(state)),
            Route::Older => Ok(None),
        }
    }

    /// Takes in a peer's sync message for one document and persists what it brought, so
    /// every other process on the device sees it through the ordinary change path. A
    /// newer generation's is held aside in `adoption` until
    /// [`finish_adoption`](Self::finish_adoption); an older one's is left alone.
    ///
    /// Returns whether the document changed.
    ///
    /// # Errors
    ///
    /// If the message does not read, or the document cannot be read or written.
    pub fn receive_sync_message(
        &mut self,
        name: &SyncName,
        state: &mut automerge::sync::State,
        adoption: &mut Adoption,
        bytes: &[u8],
    ) -> Result<bool> {
        let id = name.id;
        match self.route(&name.generation, adoption) {
            Route::Current => {
                self.open_for_sync(id)?;
                self.write(|docs| {
                    let doc = docs.get_mut(id);
                    let before = doc.heads();
                    doc.receive_sync_message(state, bytes)?;
                    settled(doc, &before)
                })
            }
            Route::Staging => {
                let Some(staging) = adoption.staging.as_mut() else { return Ok(false) };
                staging.heard.insert(id);
                let doc = staging.docs.get_mut(id);
                let before = doc.heads();
                doc.receive_sync_message(state, bytes)?;
                Ok(doc.heads() != before)
            }
            Route::Older => Ok(false),
        }
    }

    /// Takes in the newer generation a peer synced to this device into `adoption`, once whole:
    /// what this device changed that it lacks is written into it (`crate::generation`) and it
    /// replaces this device's documents. Where this device had erased anything it had not, that
    /// generation is begun again without it, all in one step: cut short anywhere, this device
    /// still holds its own as it was.
    ///
    /// Whole means every document of that generation among `agreed` (the documents the two
    /// sides named) has been heard from, and its `core` says it is that generation. Nothing
    /// otherwise, nor when no newer generation arrived: a sync cut short, which the next one
    /// finishes.
    ///
    /// # Errors
    ///
    /// If a document cannot be read or written, or the store kept changing meanwhile
    /// ([`StoreError::Busy`]).
    pub fn finish_adoption<'a>(
        &mut self,
        adoption: Adoption,
        agreed: impl IntoIterator<Item = &'a SyncName>,
    ) -> Result<Option<Adopted>> {
        let Some(mut staging) = adoption.staging else { return Ok(None) };
        let Some(generation) = staging.generation.clone() else { return Ok(None) };
        let whole = agreed
            .into_iter()
            .filter(|name| name.generation == staging.generation)
            .all(|name| staging.heard.contains(&name.id));
        if !whole || crate::generation::of(&staging.docs).as_deref() != Some(generation.as_str()) {
            return Ok(None);
        }
        for _ in 0..REBUILD_TRIES {
            let seen = self.db.sequence()?;
            self.refresh()?;
            self.load_all_years()?;
            // Another process here took it in, or one newer, meanwhile.
            if self.generation.as_deref() > Some(generation.as_str()) {
                return Ok(None);
            }
            if self.generation.as_deref() == Some(generation.as_str()) {
                self.write(|docs| {
                    for doc in staging.docs.iter_mut() {
                        let here = docs.get_mut(doc.id());
                        let before = here.heads();
                        here.merge(doc)?;
                        settled(here, &before)?;
                    }
                    Ok(())
                })?;
                return Ok(None);
            }
            let began = self.began()?;
            let from = self.generation.clone();
            // Each try folds into what was received, never into what a try before it folded.
            let mut newer = staging.docs.fork();
            crate::generation::fold_in(&mut newer, &mut self.docs, &began)?;
            newer.note_devices();
            let more = crate::generation::More::lacking(&newer, &self.docs);
            let erased_again = !more.is_empty();
            let (mut now, now_is) = if erased_again {
                // Said to be rebuilt from what was received: what this device folded in, no
                // other with that generation has.
                let received = staging.docs.iter_mut().map(|doc| (doc.id(), doc.heads())).collect();
                let minted = self.mint_after(Some(&generation));
                let postponed = postponements(&mut newer, &mut crate::postponed::Postponed::default());
                (begun_again(&mut newer, &minted, &more, postponed, Some(&received))?, minted)
            } else {
                (newer, generation.clone())
            };
            if self.replace(&mut now, &now_is, from.as_deref(), seen)? {
                return Ok(Some(Adopted { generation: now_is, erased_again }));
            }
        }
        Err(StoreError::Busy)
    }

    /// Erases for good: every document begun again as a new generation holding what it holds
    /// now, less the records `erased` names (`<collection>/<key>`, see
    /// [`Documents::erased_by`]) and everything erased before. Nothing has to be removed first,
    /// and nothing should be: a device that takes the new generation in keeps what it changed
    /// itself by what the two histories shared, which a change it never heard of leaves it
    /// without. The history before goes from this device, its undo history with it; every other
    /// device takes the new generation in as it next syncs with one that has it.
    ///
    /// Made again from what is on disk when another process writes while it is made, since
    /// replacing the documents then would lose that write.
    ///
    /// # Errors
    ///
    /// If a document cannot be read or written, or the store kept changing meanwhile
    /// ([`StoreError::Busy`]).
    pub fn erase(&mut self, erased: impl IntoIterator<Item = String>) -> Result<Erasure> {
        let erased: crate::generation::Erased = erased.into_iter().collect();
        for _ in 0..REBUILD_TRIES {
            let seen = self.db.sequence()?;
            self.refresh()?;
            self.load_all_years()?;
            let before = crate::generation::erased(&self.docs);
            let postponed = self.postponements.iter().map(|(task, count)| (task.to_string(), *count)).collect();
            let from = self.generation.clone();
            let generation = self.mint_after(from.as_deref());
            let more = crate::generation::More::erased(&self.docs, &erased);
            let mut fresh = begun_again(&mut self.docs, &generation, &more, postponed, None)?;
            if self.replace(&mut fresh, &generation, from.as_deref(), seen)? {
                return Ok(Erasure { generation, erased: erased.difference(&before).count() });
            }
        }
        Err(StoreError::Busy)
    }

    /// [`erase`](Self::erase), of every record `edits` remove outright; whatever else they
    /// change is written after, in the new history.
    ///
    /// # Errors
    ///
    /// As [`erase`](Self::erase), or if what is left of the edits cannot be written.
    pub fn erase_all(&mut self, edits: Vec<lumenna_core::edit::Edit>) -> Result<Erasure> {
        let done = self.erase(edits.iter().flat_map(Documents::erased_by))?;
        for edit in edits {
            let rest = Documents::left_of(edit);
            if !rest.changes.is_empty() {
                self.apply(&rest)?;
            }
        }
        Ok(done)
    }

    /// A new generation, after `generation` and after any a sync has offered this device.
    fn mint_after(&self, generation: Option<&str>) -> String {
        crate::generation::mint(self.newest_seen.as_deref().max(generation))
    }

    /// Where this device's generation began, by document.
    fn began(&self) -> Result<BTreeMap<DocId, Vec<ChangeHash>>> {
        let text = self.db.local_value(crate::db::GENERATION_BEGAN)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        Ok(crate::doc::heads_from_text(&text.unwrap_or_default())
            .into_iter()
            .filter_map(|(name, heads)| Some((DocId::parse(&name)?, heads)))
            .collect())
    }

    /// Makes `docs`, generation `generation`, the store's, on disk and here, when the file
    /// still holds generation `from` and nothing has been appended since `sequence`
    /// ([`Db::replace_generation`]); false, and nothing done, otherwise.
    fn replace(&mut self, docs: &mut Documents, generation: &str, from: Option<&str>, sequence: i64) -> Result<bool> {
        let mut saved = Vec::new();
        for doc in docs.iter_mut() {
            doc.stamp_version()?;
            let heads = doc.heads();
            saved.push((doc.id(), heads, doc.save()));
        }
        let began = crate::doc::heads_to_text(saved.iter().map(|(id, heads, _)| (id.name(), heads.as_slice())));
        #[cfg(test)]
        tests::around_replacing(true);
        if !self.db.replace_generation(from, sequence, generation, &saved, &began)? {
            return Ok(false);
        }
        #[cfg(test)]
        tests::around_replacing(false);
        self.generation = Some(generation.to_owned());
        self.persisted = saved.iter().map(|(id, heads, _)| (*id, heads.clone())).collect();
        self.docs = std::mem::take(docs);
        self.docs.note_devices();
        self.hydrated.clear();
        self.postponed = crate::postponed::Postponed::default();
        self.tallied.clear();
        self.linked.clear();
        // Everything up to here went into what was just written. What another process has
        // appended since has a number past it, and is news.
        self.cursor = sequence;
        self.unreported = true;
        self.tally();
        Ok(true)
    }

    fn open_for_sync(&mut self, id: DocId) -> Result<()> {
        if let DocId::Blocks(year) = id {
            self.load_year(year)?;
        }
        Ok(())
    }

    /// Records how an attempt to sync with a peer went.
    ///
    /// # Errors
    ///
    /// If the local state cannot be written.
    pub fn record_peer(&mut self, node_id: &str, error: Option<&str>) -> Result<()> {
        self.db.record_peer(node_id, jiff::Timestamp::now().as_millisecond(), error)
    }

    /// How syncing with each peer last went.
    ///
    /// # Errors
    ///
    /// If the local state cannot be read.
    pub fn peers(&self) -> Result<Vec<crate::db::PeerStatus>> {
        self.db.peers()
    }

    /// Applies an [`Edit`] the user made, and saves it to this device's undo history.
    ///
    /// Everything a person does goes through here; what the app does on their behalf — folding
    /// a legacy Inbox, restoring a backup — goes through [`Store::apply`] or as the changes it is,
    /// and is not theirs to undo.
    ///
    /// # Errors
    ///
    /// If the edit cannot be applied, or it or the history cannot be written; nothing is then. Nor is
    /// anything where it changes what a source that is only read says
    /// ([`lumenna_core::external::refused`]).
    pub fn apply_recorded(&mut self, edit: &lumenna_core::edit::Edit) -> Result<()> {
        if let Some(refused) = lumenna_core::external::refused(edit, |id| self.docs.series(id)) {
            return Err(refused.into());
        }
        // What it removes outright, as it stands, before it goes: its undo writes it back.
        let removed = self.docs.removed_by(edit);
        self.record(edit, removed)
    }

    /// [`apply_recorded`](Self::apply_recorded), `held` being the records it removes or creates
    /// that hold more than this build's model names, as they stood or are to stand: whichever
    /// way the step is taken, one it creates is written with all of it.
    fn record(&mut self, edit: &lumenna_core::edit::Edit, held: Vec<crate::doc::Removed>) -> Result<()> {
        if edit.is_empty() {
            return self.apply(edit);
        }
        let recorded = Self::entry(edit, &held)?;
        self.docs.revive(held);
        let written = self.write_edit(edit, Some(&recorded));
        self.docs.forget_revived();
        written
    }

    fn entry(edit: &lumenna_core::edit::Edit, held: &[crate::doc::Removed]) -> Result<History> {
        let text = crate::undo::save(edit, held)
            .map_err(|e| StoreError::Io(format!("could not save the undo history: {e}")))?;
        Ok(History::Recorded {
            format: crate::undo::FORMAT,
            edit: text,
            at_ms: jiff::Timestamp::now().as_millisecond(),
            depth: crate::undo::DEPTH,
        })
    }

    /// Writes `first`, which a person did, then takes in each thing `next` makes of the store as the one
    /// before left it, all in one write, with what `step` makes of the store at the end, given what was
    /// taken in, as the entry on their undo history: what taking it back is, where that is not only its
    /// other side. Returns the entry.
    ///
    /// # Errors
    ///
    /// If an edit cannot be applied, `step` fails, or nothing can be written. Nothing is, then.
    pub fn take_in_recorded<F: FnOnce(&Snapshot) -> lumenna_core::external::Fetched>(
        &mut self,
        first: &lumenna_core::edit::Edit,
        next: impl IntoIterator<Item = F>,
        now: jiff::Timestamp,
        step: impl FnOnce(&Snapshot, &lumenna_core::edit::Edit) -> std::result::Result<lumenna_core::edit::Edit, lumenna_core::edit::EditError>,
    ) -> Result<lumenna_core::edit::Edit> {
        self.refresh()?;
        self.load_all_years()?;
        let erased = crate::generation::erased(&self.docs);
        let applied = self.docs.apply(first).and_then(|()| {
            let mut taken = lumenna_core::edit::Edit::nothing();
            for next in next {
                let fetched = next(&self.snapshot().0);
                let anew = erased.contains(&format!("calendars/{}", fetched.source.id));
                let edit = self.as_taken_in(&fetched, anew, now)?;
                self.docs.apply(&edit)?;
                taken.changes.extend(edit.changes);
            }
            let step = step(&self.snapshot().0, &taken)?;
            Ok((Self::entry(&step, &[])?, step))
        });
        let (entry, step) = match applied {
            Ok(applied) => applied,
            Err(error) => {
                self.read_again()?;
                return Err(error);
            }
        };
        self.persist_or_read_again(Some(&entry))?;
        Ok(step)
    }

    /// Undoes the newest edit on this device's history. See [`crate::undo`].
    ///
    /// # Errors
    ///
    /// If the documents cannot be read or written.
    pub fn undo(&mut self) -> Result<crate::undo::Step> {
        self.take_step(crate::undo::Direction::Undo)
    }

    /// Redoes the edit most recently undone.
    ///
    /// # Errors
    ///
    /// If the documents cannot be read or written.
    pub fn redo(&mut self) -> Result<crate::undo::Step> {
        self.take_step(crate::undo::Direction::Redo)
    }

    /// How many edits can be undone, and how many redone.
    ///
    /// # Errors
    ///
    /// If the history cannot be read.
    pub fn undo_depths(&self) -> Result<(usize, usize)> {
        self.db.undo_depths()
    }

    fn take_step(&mut self, direction: crate::undo::Direction) -> Result<crate::undo::Step> {
        use crate::undo::{Direction, Step};
        let redo = direction == Direction::Redo;
        for _ in 0..REBUILD_TRIES {
            // Rebased against everything, so a record in a year not yet opened is still found.
            self.refresh()?;
            self.load_all_years()?;

            let Some((seq, format, text)) = self.db.next_undo(redo)? else {
                return Ok(Step::Nothing);
            };
            let Some((edit, removed)) = crate::undo::read(format, &text) else {
                self.db.drop_undo(seq)?;
                return Ok(Step::Unreadable);
            };

            let (snapshot, _) = self.docs.snapshot();
            let reverted = crate::undo::rebase(&edit, direction, &snapshot);
            // What this creates again, that the edit removed or an import brought, is written
            // back as it stood first.
            self.docs.revive(removed);
            let applied = self.write_edit(&reverted.applied, Some(&History::Moved { seq, redo }));
            self.docs.forget_revived();
            match applied {
                Ok(()) => return Ok(Step::Done(reverted)),
                // Another process undid that one meanwhile: the one before it is next.
                Err(StoreError::Busy) => {}
                Err(error) => return Err(error),
            }
        }
        Err(StoreError::Busy)
    }

    /// Brings in what a source holds ([`lumenna_core::external`]), and says what that changed. It is
    /// nothing the person did, so it is not in the undo history.
    ///
    /// # Errors
    ///
    /// If the documents cannot be read or written.
    pub fn take_in(&mut self, fetched: &lumenna_core::external::Fetched, now: jiff::Timestamp) -> Result<lumenna_core::edit::Edit> {
        let edit = self.taking_in(fetched, now)?;
        if !edit.is_empty() {
            self.apply(&edit)?;
        }
        Ok(edit)
    }

    /// What [`take_in`](Self::take_in) would do, nothing written: for what the person brings in
    /// themselves, which is theirs to undo.
    ///
    /// # Errors
    ///
    /// If the documents cannot be read.
    pub fn taking_in(&mut self, fetched: &lumenna_core::external::Fetched, now: jiff::Timestamp) -> Result<lumenna_core::edit::Edit> {
        // What is fetched is compared with what stands now: fetching it took a while.
        self.refresh()?;
        // A block is found whichever year it was last in.
        self.load_all_years()?;
        self.as_taken_in(fetched, false, now)
    }

    /// The edit taking `fetched` in is, whatever its source had that was erased here staying so, but
    /// where the person has asked for that source `anew`: it was erased with everything it gave.
    fn as_taken_in(&mut self, fetched: &lumenna_core::external::Fetched, anew: bool, now: jiff::Timestamp) -> Result<lumenna_core::edit::Edit> {
        let (snapshot, _) = self.snapshot();
        let erased = if anew { crate::generation::Erased::new() } else { crate::generation::erased(&self.docs) };
        let erased: std::collections::BTreeSet<&str> = erased.iter().filter_map(|name| Some(name.split_once('/')?.1)).collect();
        let mut purged = std::collections::BTreeSet::new();
        for id in lumenna_core::external::missing(&snapshot, fetched) {
            if erased.contains(id.to_string().as_str()) || self.docs.once_had(&id) {
                purged.insert(id);
            }
        }
        let mut edit = lumenna_core::external::take_in(&snapshot, fetched, &purged, now);
        self.docs.beside_the_persons(&mut edit)?;
        Ok(edit)
    }

    /// Applies an [`Edit`] and persists it.
    ///
    /// # Errors
    ///
    /// If the edit cannot be applied, or the changes cannot be written.
    pub fn apply(&mut self, edit: &lumenna_core::edit::Edit) -> Result<()> {
        self.write(|docs| docs.apply(edit))
    }

    /// Every loaded document's heads: a value that changes whenever anything is written,
    /// whoever wrote it.
    ///
    /// [`refresh`](Self::refresh) only reports what *other* connections wrote, because
    /// `data_version` does not move for this one's own writes. Something that shares this
    /// connection and needs to notice those too — the sync loop in an app, which must send a
    /// local edit on — compares this instead.
    #[must_use]
    pub fn version(&mut self) -> Vec<automerge::ChangeHash> {
        self.docs.iter_mut().flat_map(|doc| doc.heads()).collect()
    }

    /// Whether this device has set the local flag `key`: state of its own, never synced.
    ///
    /// # Errors
    ///
    /// If the read fails.
    pub fn local_flag(&self, key: &str) -> Result<bool> {
        Ok(self.db.local_value(key)?.is_some())
    }

    /// Sets the local flag `key`, and says whether this set it: of two processes setting it at once,
    /// one is told so.
    ///
    /// # Errors
    ///
    /// If the write fails.
    pub fn set_local_flag(&mut self, key: &str) -> Result<bool> {
        self.db.insert_local_value(key, b"1")
    }

    /// A value of this device's own, never synced, if set.
    ///
    /// # Errors
    ///
    /// If the read fails.
    pub fn local_value(&self, key: &str) -> Result<Option<Vec<u8>>> {
        self.db.local_value(key)
    }

    /// Sets a value of this device's own, replacing what was there.
    ///
    /// # Errors
    ///
    /// If the write fails.
    pub fn set_local_value(&mut self, key: &str, value: &[u8]) -> Result<()> {
        self.db.set_local_value(key, value)
    }

    /// Every value of this device's own whose key begins with `prefix`, by key.
    ///
    /// # Errors
    ///
    /// If the read fails.
    pub fn local_values(&self, prefix: &str) -> Result<Vec<(String, Vec<u8>)>> {
        self.db.local_values(prefix)
    }

    /// Sets a value of this device's own where it still is `was` (none: where there is none), and says
    /// whether it was, so that of two processes one alone does it.
    ///
    /// # Errors
    ///
    /// If the write fails.
    pub fn replace_local_value(&mut self, key: &str, was: Option<&[u8]>, value: &[u8]) -> Result<bool> {
        self.db.replace_local_value(key, was, value)
    }

    /// Takes a value of this device's own away.
    ///
    /// # Errors
    ///
    /// If the write fails.
    pub fn remove_local_value(&mut self, key: &str) -> Result<()> {
        self.db.remove_local_value(key)
    }

    /// Each document synced and its heads, as this device has them: a year not loaded, from
    /// the heads kept as it was last written (`Db::kept_heads`), so asking loads nothing; only a
    /// year whose heads were never kept, or were written since by a build that keeps none, is
    /// loaded, once, and its heads kept from then on.
    ///
    /// # Errors
    ///
    /// If a document cannot be read.
    pub fn sync_heads(&mut self) -> Result<Vec<(SyncName, Vec<automerge::ChangeHash>)>> {
        let mut heads = Vec::new();
        for name in self.sync_documents()? {
            heads.push((name.clone(), self.heads_of(name.id)?));
        }
        Ok(heads)
    }

    /// Whether `id` is in memory: `core` and `devices` always are, a year once opened.
    fn is_loaded(&self, id: DocId) -> bool {
        match id {
            DocId::Blocks(year) => self.docs.has_year(year),
            DocId::Core | DocId::Devices => true,
        }
    }

    /// One document's heads, as [`sync_heads`](Self::sync_heads) finds them.
    fn heads_of(&mut self, id: DocId) -> Result<Vec<automerge::ChangeHash>> {
        if !self.is_loaded(id)
            && let Some(kept) = self.db.kept_heads(id)?
        {
            return Ok(kept);
        }
        let was_loaded = self.is_loaded(id);
        self.open_for_sync(id)?;
        let doc = self.docs.get_mut(id);
        let heads = doc.heads();
        // Read whole from the file just now, so it holds everything there: worth keeping.
        if !was_loaded {
            self.db.note_heads(id, &heads, |head| doc.has_change(head))?;
        }
        Ok(heads)
    }

    /// Document `name`'s changes that are not among `heads` or before them, each as its bytes:
    /// what a device that has `heads` lacks. None of another generation's. A year not loaded
    /// whose kept heads are `heads` has nothing to give, and is not loaded to say so.
    ///
    /// # Errors
    ///
    /// If the document cannot be read.
    pub fn changes_since(&mut self, name: &SyncName, heads: &[automerge::ChangeHash]) -> Result<Vec<Vec<u8>>> {
        if name.generation != self.generation {
            return Ok(Vec::new());
        }
        if !self.is_loaded(name.id) && self.db.kept_heads(name.id)?.is_some_and(|kept| kept == heads) {
            return Ok(Vec::new());
        }
        self.open_for_sync(name.id)?;
        Ok(self.docs.get_mut(name.id).changes_since(heads).into_iter().map(|(_, bytes)| bytes).collect())
    }

    /// Takes in changes to document `name` that came from another device, whatever this device
    /// already has. Returns whether the document changed. Another generation's changes are
    /// left alone: an older one's history must never reach this one's, and a newer one comes
    /// whole, by a sync, not as changes.
    ///
    /// # Errors
    ///
    /// If a change does not read, or the document cannot be read or written.
    pub fn take_changes(&mut self, name: &SyncName, changes: &[Vec<u8>]) -> Result<bool> {
        if name.generation != self.generation {
            return Ok(false);
        }
        let id = name.id;
        self.open_for_sync(id)?;
        self.write(|docs| {
            let doc = docs.get_mut(id);
            let before = doc.heads();
            for change in changes {
                doc.load_incremental(change)?;
            }
            settled(doc, &before)
        })
    }

    /// Notes that `node_id` was just synced over a direct link and has every document at
    /// `heads`: those the two agreed on, not those the store has by now, which an edit made
    /// since would be among.
    pub fn note_linked(&mut self, node_id: &str, heads: BTreeMap<SyncName, Vec<ChangeHash>>) {
        self.linked.insert(node_id.to_owned(), heads);
    }

    /// Whether `node_id` was synced over a direct link and nothing has changed here since:
    /// an Iroh round would have nothing to send it.
    pub fn linked_and_unchanged(&mut self, node_id: &str) -> bool {
        self.linked.contains_key(node_id)
            && self.sync_heads().is_ok_and(|heads| self.linked.get(node_id) == Some(&heads.into_iter().collect()))
    }

    /// A number that moves when another connection commits to the store, and for nothing
    /// else: SQLite's `data_version`, which this connection's own writes leave alone.
    ///
    /// Unlike [`refresh`](Self::refresh)'s answer, no other call can use it up, and unlike
    /// [`version`](Self::version), this connection's own edits do not move it.
    ///
    /// # Errors
    ///
    /// If SQLite cannot be asked.
    pub fn outside_version(&self) -> Result<i64> {
        self.db.data_version()
    }

    /// This process's watch cursor: the highest change rowid it has seen.
    #[must_use]
    pub fn cursor(&self) -> i64 {
        self.cursor
    }

    /// The underlying file, for callers that need to ask it something directly.
    #[must_use]
    pub fn db(&self) -> &Db {
        &self.db
    }
}

/// Folds an Inbox of a file's own, from a store older than the one every device shares, into
/// that one before the file is written: folded after, as another change, its tasks would all have
/// changed since, and undoing the import would keep them.
fn adopt_inbox(projects: &mut [Project], tasks: &mut [Task], current: &Snapshot) {
    use lumenna_core::edit::Change;
    if !projects.iter().any(|p| p.is_inbox && p.id != ProjectId::INBOX) {
        return;
    }
    let mut file = Snapshot {
        projects: projects.iter().map(|p| (p.id, p.clone())).collect(),
        tasks: tasks.iter().map(|t| (t.id, t.clone())).collect(),
        ..Snapshot::default()
    };
    file.projects.extend(current.projects.get(&ProjectId::INBOX).map(|inbox| (inbox.id, inbox.clone())));
    for change in lumenna_core::edit::adopt_inbox(&file).changes {
        match change {
            Change::Task(t) => file.tasks.extend(t.after.map(|task| (task.id, task))),
            Change::Project(p) => file.projects.extend(p.after.map(|project| (project.id, project))),
            _ => {}
        }
    }
    projects.iter_mut().filter(|p| p.id != ProjectId::INBOX).for_each(|p| *p = file.projects[&p.id].clone());
    tasks.iter_mut().for_each(|t| *t = file.tasks[&t.id].clone());
}

/// What [`Store::restore`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Restored {
    /// How many documents the backup held that this version could read.
    pub documents: usize,
    /// How many of them brought in anything the store did not already have.
    pub changed: usize,
    /// Documents of a kind this version does not know, left out.
    pub unknown: Vec<String>,
}

/// What [`Store::import`] did, in records.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Imports {
    /// Records the store did not have.
    pub created: usize,
    /// Records it had, now changed to match the file.
    pub updated: usize,
    /// Records already exactly as the file has them.
    pub unchanged: usize,
    /// Records left out: assignments whose block is in neither the file nor the store, and
    /// the records counted in [`erased`](Self::erased).
    pub skipped: usize,
    /// Of those, records erased for good here, or belonging to a task that was, which an
    /// export taken before the erasure still holds: importing it must not bring them back.
    pub erased: usize,
}

/// The part of `doc`'s snapshot an earlier process kept on disk, brought up to `heads`: the
/// part, what it could not read, and the heads it was kept at. Nothing when this build
/// did not write it, the document lacks the heads it was read at (a store made afresh in its
/// place), it does not read, or the changes since cannot be followed record by record.
fn from_disk(
    db: &Db,
    doc: &mut Doc,
    id: DocId,
    heads: &[ChangeHash],
) -> Option<(Snapshot, Vec<crate::doc::Skipped>, Vec<ChangeHash>)> {
    let (build, saved, bytes) = db.hydrated(&id.name()).ok()??;
    if build != HYDRATION_BUILD || !saved.iter().all(|head| doc.has_change(head)) {
        return None;
    }
    let mut part = crate::doc::decode_part(&bytes)?;
    let mut skipped = Vec::new();
    if saved != heads && !doc.refresh_part(&saved, heads, &mut part, &mut skipped) {
        return None;
    }
    Some((part, skipped, saved))
}

/// `docs` begun again as `generation` ([`crate::generation::rebuild`]), its tally of `postponed`
/// without the tasks `more` says went.
fn begun_again(
    docs: &mut Documents,
    generation: &str,
    more: &crate::generation::More,
    mut postponed: BTreeMap<String, u32>,
    heads: Option<&BTreeMap<DocId, Vec<ChangeHash>>>,
) -> Result<Documents> {
    postponed.retain(|task, _| !more.gone.contains(&format!("tasks/{task}")));
    crate::generation::rebuild(docs, generation, more, &postponed, heads)
}

/// How often each task's date was put off, by `docs`, counted on from `tally`.
fn postponements(docs: &mut Documents, tally: &mut crate::postponed::Postponed) -> BTreeMap<String, u32> {
    let mut counts = tally.update(docs.core().automerge_mut());
    // What the history before this generation counted, which it no longer holds.
    for (task, before) in crate::generation::postponed_before(docs) {
        *counts.entry(task).or_default() += before;
    }
    counts
}

/// The postponements' tally an earlier process kept, when this build wrote it and the core
/// document holds the heads it read to.
fn tally_from_disk(db: &Db, core: &mut Doc) -> Option<crate::postponed::Postponed> {
    let (build, saved, bytes) = db.hydrated(POSTPONED).ok()??;
    let tally = crate::postponed::Postponed::decode(&bytes)?;
    (build == HYDRATION_BUILD && tally.heads() == saved && saved.iter().all(|head| core.has_change(head))).then_some(tally)
}

/// Whether anything has come to `doc` since it was at `before`, from another device, once what that leaves
/// beside what was here is put right.
fn settled(doc: &mut crate::doc::Doc, before: &[ChangeHash]) -> Result<bool> {
    if doc.heads() == before {
        return Ok(false);
    }
    doc.settle_arrived(before)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use lumenna_core::ProjectId;
    use lumenna_core::edit::{create_task, purge_task};
    use lumenna_core::model::Task;
    use lumenna_core::order::OrderKey;

    use super::*;

    type Meanwhile = Box<dyn FnMut(bool)>;

    thread_local! {
        static MEANWHILE: std::cell::RefCell<Option<Meanwhile>> = const { std::cell::RefCell::new(None) };
    }

    /// Does what a test asked for at the moment another process could act: just before a
    /// generation replaces another (`true`), and just after (`false`).
    pub(super) fn around_replacing(before: bool) {
        let doing = MEANWHILE.with(|meanwhile| meanwhile.borrow_mut().take());
        if let Some(mut doing) = doing {
            doing(before);
            MEANWHILE.with(|meanwhile| *meanwhile.borrow_mut() = Some(doing));
        }
    }

    fn meanwhile<T>(doing: impl FnMut(bool) + 'static, work: impl FnOnce() -> T) -> T {
        MEANWHILE.with(|meanwhile| *meanwhile.borrow_mut() = Some(Box::new(doing)));
        let done = work();
        MEANWHILE.with(|meanwhile| *meanwhile.borrow_mut() = None);
        done
    }

    fn add(store: &mut Store, title: &str) -> Task {
        let task = Task::new(ProjectId::INBOX, title, OrderKey::middle());
        store.apply_recorded(&create_task(task.clone())).unwrap();
        task
    }

    fn rename(store: &mut Store, task: &Task, title: &str) {
        store.refresh().unwrap();
        let before = store.snapshot().0.tasks[&task.id].clone();
        let after = Task { title: title.to_owned(), ..before.clone() };
        store.write(|docs| docs.put_task(&after, Some(&before))).unwrap();
    }

    fn erase(store: &mut Store, task: &Task) {
        let edit = purge_task(&store.snapshot().0, task.id).unwrap();
        store.erase(crate::doc::Documents::erased_by(&edit)).unwrap();
    }

    /// Pairs `store` with a device whose build takes notes in by character.
    fn pair_an_older(store: &mut Store) {
        let now = lumenna_core::time::now();
        let older = lumenna_core::model::Device {
            node_id: lumenna_core::id::NodeId::from_bytes([7; 32]),
            name: "laptop".to_owned(),
            platform: "linux".to_owned(),
            paired_at: now,
            last_seen: now,
            schema: lumenna_core::model::TEXTS_BY_WORD - 1,
            accounts: Vec::new(),
        };
        store.write(|docs| docs.put_device(&older, None)).unwrap();
    }

    #[test]
    fn an_older_device_still_listed_is_written_for_when_two_devices_erase_at_once() {
        let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
        for store in [&mut a, &mut b] {
            let secret = add(store, "secret");
            erase(store, &secret);
        }
        pair_an_older(&mut a);
        let task = add(&mut a, "essay");
        let before = a.snapshot().0.tasks[&task.id].clone();
        let after = Task { notes: "Read the sources.".to_owned(), ..before.clone() };
        a.apply_recorded(&lumenna_core::edit::update_task(before, after)).unwrap();
        let (a_adopting, documents) = send(&mut b, &mut a);
        a.finish_adoption(a_adopting, &documents).unwrap();
        let (b_adopting, documents) = send(&mut a, &mut b);
        b.finish_adoption(b_adopting, &documents).unwrap();
        for store in [&mut a, &mut b] {
            assert!(!store.docs.by_word);
            let raw = store.docs.core_ref().raw::<Task>(&task.id).unwrap().to_json();
            assert_eq!(raw["map"]["notes"], serde_json::json!({ "text": "Read the sources." }));
        }
    }

    #[test]
    fn an_older_device_still_listed_is_written_for_after_the_history_begins_again() {
        let mut store = Store::open_in_memory().unwrap();
        pair_an_older(&mut store);
        assert!(!store.docs.by_word);
        let secret = add(&mut store, "secret");
        erase(&mut store, &secret);
        assert!(!store.docs.by_word, "that device takes the new history in, and reads notes by character");
    }

    fn titles(store: &mut Store) -> Vec<String> {
        store.refresh().unwrap();
        let mut titles: Vec<String> = store.snapshot().0.tasks.into_values().map(|t| t.title).collect();
        titles.sort();
        titles
    }

    /// What `from` sends `to`, as a session does, up to where `to` takes a newer generation in.
    fn send(from: &mut Store, to: &mut Store) -> (Adoption, Vec<SyncName>) {
        let names: Vec<_> = from.sync_documents().unwrap().into_iter().chain(to.sync_documents().unwrap()).collect();
        let newest = names.iter().map(|name| name.generation.clone()).max().unwrap();
        let mut documents: Vec<_> = names.into_iter().filter(|name| name.generation == newest).collect();
        documents.sort();
        documents.dedup();
        let (mut here, mut there) = (Adoption::default(), Adoption::default());
        for name in &documents {
            let (mut to_there, mut to_here) = (automerge::sync::State::new(), automerge::sync::State::new());
            loop {
                let said = from.sync_message(name, &mut to_there, &mut here).unwrap();
                let answered = to.sync_message(name, &mut to_here, &mut there).unwrap();
                if said.is_none() && answered.is_none() {
                    break;
                }
                if let Some(said) = said {
                    to.receive_sync_message(name, &mut to_here, &mut there, &said).unwrap();
                }
                if let Some(answered) = answered {
                    from.receive_sync_message(name, &mut to_there, &mut here, &answered).unwrap();
                }
            }
        }
        from.finish_adoption(here, &documents).unwrap();
        (there, documents)
    }

    fn sync(a: &mut Store, b: &mut Store) {
        let (adoption, documents) = send(a, b);
        b.finish_adoption(adoption, &documents).unwrap();
    }

    #[test]
    fn a_write_between_replacement_and_return_is_seen_by_the_rebuilding_process() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profile.sqlite");
        let mut store = Store::open(&path).unwrap();
        let (first, second) = (add(&mut store, "the first secret"), add(&mut store, "the second secret"));
        let beside = path.clone();
        let writing = move |before| {
            if !before {
                add(&mut Store::open(&beside).unwrap(), "written meanwhile");
            }
        };
        meanwhile(writing, || erase(&mut store, &first));
        assert_eq!(titles(&mut store), ["the second secret", "written meanwhile"]);
        erase(&mut store, &second);
        assert_eq!(titles(&mut Store::open(&path).unwrap()), ["written meanwhile"]);
    }

    #[test]
    fn retrying_adoption_keeps_a_rename_that_invalidated_the_first_attempt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profile.sqlite");
        let (mut phone, mut laptop) = (Store::open_in_memory().unwrap(), Store::open(&path).unwrap());
        let (secret, essay) = (add(&mut phone, "the secret"), add(&mut phone, "Outline"));
        sync(&mut phone, &mut laptop);
        rename(&mut laptop, &essay, "Draft");
        erase(&mut phone, &secret);
        let (adoption, documents) = send(&mut phone, &mut laptop);
        let (beside, mut done) = (path.clone(), false);
        let renaming = move |before| {
            if before && !std::mem::replace(&mut done, true) {
                rename(&mut Store::open(&beside).unwrap(), &essay, "Final");
            }
        };
        let adopted = meanwhile(renaming, || laptop.finish_adoption(adoption, &documents)).unwrap();
        assert!(adopted.is_some());
        assert_eq!(titles(&mut laptop), ["Final"]);
        sync(&mut phone, &mut laptop);
        for store in [&mut phone, &mut laptop, &mut Store::open(&path).unwrap()] {
            assert_eq!(titles(store), ["Final"]);
        }
    }

    #[test]
    fn an_interrupted_adoption_never_reinstates_a_locally_erased_task() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profile.sqlite");
        let (mut phone, mut laptop) = (Store::open_in_memory().unwrap(), Store::open(&path).unwrap());
        let (first, second) = (add(&mut phone, "the first secret"), add(&mut phone, "the second secret"));
        add(&mut phone, "the groceries");
        sync(&mut phone, &mut laptop);
        erase(&mut laptop, &first);
        erase(&mut phone, &second);
        let (adoption, documents) = send(&mut phone, &mut laptop);
        // Another process writing at every try, as the last of a full disk or a killed app would
        // also leave it: nothing is taken in, and nothing half taken in.
        let (beside, mut count) = (path.clone(), 0);
        let writing = move |before| {
            if before {
                count += 1;
                add(&mut Store::open(&beside).unwrap(), &format!("written at try {count}"));
            }
        };
        assert!(matches!(meanwhile(writing, || laptop.finish_adoption(adoption, &documents)), Err(StoreError::Busy)));
        drop(laptop);
        let mut laptop = Store::open(&path).unwrap();
        assert!(!titles(&mut laptop).contains(&"the first secret".to_owned()));
        for _ in 0..2 {
            sync(&mut phone, &mut laptop);
        }
        for store in [&mut phone, &mut laptop] {
            let titles = titles(store);
            assert!(titles.iter().all(|title| !title.contains("secret")), "{titles:?}");
            assert!(titles.contains(&"the groceries".to_owned()), "{titles:?}");
        }
    }

    /// Leaves out of `store`'s documents what a build from before it was said would not say.
    fn as_an_older_build_says_it(store: &mut Store) {
        store
            .write(|docs| {
                for doc in docs.iter_mut() {
                    let text = doc.root_text("rebuilt_from").unwrap();
                    let mut said: serde_json::Value = serde_json::from_str(&text).unwrap();
                    assert!(said.as_object_mut().unwrap().remove("seen").is_some());
                    doc.set_root_text("rebuilt_from", &said.to_string())?;
                }
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn an_older_builds_generation_which_does_not_say_what_it_had_seen_is_still_taken_in() {
        // The two heads agree, so the older build's own account is enough.
        let (mut phone, mut laptop) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
        let (secret, essay) = (add(&mut phone, "the secret"), add(&mut phone, "the essay"));
        sync(&mut phone, &mut laptop);
        rename(&mut laptop, &essay, "the essay, renamed");
        erase(&mut phone, &secret);
        as_an_older_build_says_it(&mut phone);
        for _ in 0..2 {
            sync(&mut phone, &mut laptop);
        }
        for store in [&mut phone, &mut laptop] {
            assert_eq!(titles(store), ["the essay, renamed"]);
        }
    }

    #[test]
    fn what_an_older_build_reads_of_a_generation_is_as_it_was_and_the_rest_is_beside_it() {
        let mut phone = Store::open_in_memory().unwrap();
        let secret = add(&mut phone, "the secret");
        let heads: Vec<String> = phone.docs.core().heads().iter().map(ToString::to_string).collect();
        erase(&mut phone, &secret);
        let said: serde_json::Value = serde_json::from_str(&phone.docs.core().root_text("rebuilt_from").unwrap()).unwrap();
        assert_eq!(said["generation"], serde_json::Value::Null);
        assert_eq!(said["heads"], serde_json::json!(heads));
        assert!(said["seen"].is_string());
    }

    #[test]
    fn a_rebuild_on_an_older_builds_names_what_both_had_and_nothing_it_cannot_know() {
        for older_first in [true, false] {
            let mut stores = [Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap()];
            let [phone, laptop, tablet] = &mut stores;
            let (first, second) = (add(phone, "the first secret"), add(phone, "the second secret"));
            let essay = add(phone, "the essay");
            sync(phone, laptop);
            sync(phone, tablet);
            // The tablet misses both.
            add(tablet, "from the tablet");
            erase(phone, &first);
            if older_first {
                as_an_older_build_says_it(phone);
            }
            sync(phone, laptop);
            erase(laptop, &second);
            if !older_first {
                as_an_older_build_says_it(laptop);
            }
            sync(laptop, phone);
            rename(phone, &essay, "the essay, renamed");
            add(phone, "the post");
            for _ in 0..2 {
                sync(phone, laptop);
                sync(phone, tablet);
                sync(laptop, tablet);
            }
            for store in &mut stores {
                assert_eq!(titles(store), ["from the tablet", "the essay, renamed", "the post"], "older first: {older_first}");
            }
        }
    }

    #[test]
    fn an_erasure_after_a_generation_from_tomorrow_finishes_without_waiting_for_the_clock() {
        let mut store = Store::open_in_memory().unwrap();
        let secret = add(&mut store, "the secret");
        let tomorrow = u128::try_from(jiff::Timestamp::now().as_millisecond() + 86_400_000).unwrap();
        let theirs = uuid::Uuid::from_u128((tomorrow << 80) | (0x7 << 76) | (0b10 << 62)).to_string();
        // Heard of from a device whose clock is a day ahead, and not yet taken in.
        let core = SyncName { id: DocId::Core, generation: Some(theirs.clone()) };
        let _ = store.sync_message(&core, &mut automerge::sync::State::new(), &mut Adoption::default());
        erase(&mut store, &secret);
        assert!(store.generation() > Some(theirs.as_str()), "{:?}", store.generation());
    }

    #[test]
    fn undoing_an_erase_brings_back_what_a_newer_build_wrote_on_the_task() {
        let mut store = Store::open_in_memory().unwrap();
        let task = Task::new(ProjectId::INBOX, "essay", OrderKey::middle());
        store.apply_recorded(&create_task(task.clone())).unwrap();
        let key = task.id.to_string();
        store.docs.core().plant("tasks", &key, "written_by_a_newer_build", "keep me");

        let (snapshot, _) = store.snapshot();
        store.apply_recorded(&purge_task(&snapshot, task.id).unwrap()).unwrap();
        assert!(store.snapshot().0.tasks.is_empty(), "erased");
        assert!(matches!(store.undo().unwrap(), crate::undo::Step::Done(_)));

        assert_eq!(store.snapshot().0.tasks.get(&task.id).map(|t| t.title.as_str()), Some("essay"));
        assert_eq!(store.docs.core().field("tasks", &key, "written_by_a_newer_build").as_deref(), Some("keep me"));
    }

    #[test]
    fn a_json_export_carries_what_a_newer_build_wrote_into_the_store_it_is_imported_into() {
        let mut store = Store::open_in_memory().unwrap();
        let task = Task::new(ProjectId::INBOX, "essay", OrderKey::middle());
        store.apply_recorded(&create_task(task.clone())).unwrap();
        let key = task.id.to_string();
        store.docs.core().plant("tasks", &key, "written_by_a_newer_build", "keep me");

        let (snapshot, _) = store.snapshot();
        let json = crate::export::export_json_keeping(&snapshot, jiff::Timestamp::now(), store.documents());
        assert!(json.contains("written_by_a_newer_build"), "{json}");
        let mut elsewhere = Store::open_in_memory().unwrap();
        elsewhere.import(&crate::export::parse_json(&json).unwrap(), "Imported").unwrap();
        assert_eq!(elsewhere.snapshot().0.tasks.get(&task.id).map(|t| t.title.as_str()), Some("essay"));
        assert_eq!(elsewhere.docs.core().field("tasks", &key, "written_by_a_newer_build").as_deref(), Some("keep me"));
        // What the model holds is written over it, as it is anywhere else.
        assert_eq!(elsewhere.docs.core().field("tasks", &key, "title").as_deref(), Some("essay"));
    }

    #[test]
    fn values_this_build_cannot_read_come_back_with_an_undo_and_go_with_an_export() {
        let mut store = Store::open_in_memory().unwrap();
        let task = Task::new(ProjectId::INBOX, "essay", OrderKey::middle());
        store.apply_recorded(&create_task(task.clone())).unwrap();
        let start = jiff::civil::date(2026, 5, 6);
        let kind = lumenna_core::model::BlockKind::Work;
        let block = lumenna_core::model::BlockSeries::one_off("Rest", kind, start, jiff::civil::time(9, 0, 0, 0), 60).unwrap();
        store.write(|docs| docs.put_series(&block, None)).unwrap();
        let (task_key, block_key) = (task.id.to_string(), block.id.to_string());
        store.docs.core().plant("tasks", &task_key, "energy", "boundless");
        store.docs.blocks(2026).plant("series", &block_key, "kind", "siesta");
        let held = |store: &mut Store| {
            let energy = store.docs.core().field("tasks", &task_key, "energy");
            (energy, store.docs.blocks(2026).field("series", &block_key, "kind"))
        };
        let as_written = (Some("boundless".to_owned()), Some("siesta".to_owned()));

        let (snapshot, _) = store.snapshot();
        let json = crate::export::export_json_keeping(&snapshot, jiff::Timestamp::now(), store.documents());
        let mut elsewhere = Store::open_in_memory().unwrap();
        elsewhere.import(&crate::export::parse_json(&json).unwrap(), "Imported").unwrap();
        assert_eq!(held(&mut elsewhere), as_written, "imported");
        elsewhere.undo().unwrap();
        assert_eq!(held(&mut elsewhere), (None, None));
        elsewhere.redo().unwrap();
        assert_eq!(held(&mut elsewhere), as_written, "imported again by a redo");

        let removed = lumenna_core::edit::Transition { before: snapshot.series.get(&block.id).cloned(), after: None };
        let no_block = lumenna_core::edit::Edit {
            description: "Removed Rest".to_owned(),
            changes: vec![lumenna_core::edit::Change::Series(Box::new(removed))],
        };
        for edit in [purge_task(&snapshot, task.id).unwrap(), no_block] {
            store.apply_recorded(&edit).unwrap();
            assert!(matches!(store.undo().unwrap(), crate::undo::Step::Done(_)));
        }
        assert_eq!(held(&mut store), as_written, "undone");
    }

    #[test]
    fn an_import_keeps_nothing_of_an_erased_task_in_its_undo() {
        let mut store = Store::open_in_memory().unwrap();
        let (secret, essay) = (add(&mut store, "the secret"), add(&mut store, "the essay"));
        store.docs.core().plant("tasks", &secret.id.to_string(), "mood", "furious");
        let (snapshot, _) = store.snapshot();
        let json = crate::export::export_json_keeping(&snapshot, jiff::Timestamp::now(), store.documents());
        assert!(json.contains("furious"));
        erase(&mut store, &secret);
        rename(&mut store, &essay, "renamed since");
        store.import(&crate::export::parse_json(&json).unwrap(), "Imported").unwrap();
        let (_, _, entry) = store.db.next_undo(false).unwrap().unwrap();
        assert!(entry.contains("Imported") && entry.contains("the essay"));
        assert!(!entry.contains("furious") && !entry.contains("the secret"), "{entry}");
    }

    #[test]
    fn an_older_builds_export_gives_what_only_this_build_names_to_records_new_and_already_here() {
        let mut store = Store::open_in_memory().unwrap();
        let mut task = Task::new(ProjectId::INBOX, "essay", OrderKey::middle());
        task.energy = Some(lumenna_core::energy::Energy::High);
        store.apply_recorded(&create_task(task.clone())).unwrap();
        // As a build from before energy writes it: what it could not name is beside the rest.
        let (snapshot, _) = store.snapshot();
        let json = crate::export::export_json(&snapshot, jiff::Timestamp::now());
        let mut file: serde_json::Value = serde_json::from_str(&json).unwrap();
        let energy = file["tasks"][0].as_object_mut().unwrap().remove("energy").unwrap();
        file["unknown"] = serde_json::json!([{
            "doc": "core", "collection": "tasks", "key": task.id.to_string(), "raw": { "map": { "energy": { "str": energy } } },
        }]);
        let exported = crate::export::parse_json(&file.to_string()).unwrap();

        let mut elsewhere = Store::open_in_memory().unwrap();
        for store in [&mut store, &mut elsewhere] {
            store.import(&exported, "Imported").unwrap();
            assert_eq!(store.snapshot().0.tasks[&task.id].energy, task.energy);
        }
        assert_eq!(elsewhere.import(&exported, "Imported").unwrap().updated, 0, "the same again changes nothing");
    }

    #[test]
    fn a_json_export_keeps_a_newer_field_inside_a_due_dates_recurrence() {
        use automerge::ReadDoc;
        use automerge::transaction::Transactable;
        let mut store = Store::open_in_memory().unwrap();
        let mut task = Task::new(ProjectId::INBOX, "water the plants", OrderKey::middle());
        let recurrence = lumenna_core::model::Recurrence { rrule: "FREQ=DAILY".to_owned(), from_completion: false };
        task.due = Some(lumenna_core::model::Due { recurrence: Some(recurrence), ..lumenna_core::model::Due::on(jiff::civil::date(2026, 5, 6)) });
        store.apply_recorded(&create_task(task.clone())).unwrap();
        let path = ["tasks", &task.id.to_string(), "due", "recurrence"];
        let inside = |store: &mut Store| {
            let doc = store.docs.core().automerge_mut();
            path.iter().fold(automerge::ROOT, |obj, key| doc.get(&obj, *key).unwrap().unwrap().1)
        };
        let recurrence = inside(&mut store);
        store.docs.core().automerge_mut().put(&recurrence, "skips", "bank holidays").unwrap();

        let (snapshot, _) = store.snapshot();
        let json = crate::export::export_json_keeping(&snapshot, jiff::Timestamp::now(), store.documents());
        let mut elsewhere = Store::open_in_memory().unwrap();
        elsewhere.import(&crate::export::parse_json(&json).unwrap(), "Imported").unwrap();
        assert_eq!(elsewhere.snapshot().0.tasks[&task.id], task);
        let recurrence = inside(&mut elsewhere);
        let kept = elsewhere.docs.core().automerge_mut().get(&recurrence, "skips").unwrap();
        assert_eq!(kept.and_then(|(value, _)| value.as_str().map(str::to_owned)).as_deref(), Some("bank holidays"));
    }

    #[test]
    fn an_undo_entry_of_the_format_before_still_reads() {
        let task = Task::new(ProjectId::INBOX, "essay", OrderKey::middle());
        let old = serde_json::to_string(&create_task(task)).unwrap();
        let (edit, removed) = crate::undo::read(1, &old).unwrap();
        assert_eq!(edit.description, "Added essay");
        assert!(removed.is_empty());
    }
}
