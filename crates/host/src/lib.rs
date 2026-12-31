//! Lumenna's command surface: every operation once, typed, for every client.
//!
//! [`Lumenna`] is one open store, and its methods are the operations — `add_task(text) ->
//! Change`, `list_tasks(query) -> Rows`, and so on — taking and returning the plain records
//! in [`types`]. Everything a client can do is here, and nothing a client does is anywhere
//! else: no date parsing, no rule about what completing a task does to its subtasks. That is
//! what keeps eleven targets from becoming eleven implementations.
//!
//! # Every client, one definition
//!
//! - **The command line** links this crate and renders what it returns (`apps/cli`).
//! - **The Windows and GTK apps** link it directly.
//! - **The Apple apps, Android, Wear OS, the web and BTSpeak** run the Crux app
//!   (`crates/app`), whose writes the bridge answers with these operations, and reach what
//!   runs without the screens through the device (`crates/ffi`), both over BoltFFI: typed
//!   records, checked by the compiler on both sides. Nothing crosses the boundary as JSON.
//! - **Emacs and the BTSpeak app**, which cannot link Rust, reach it over `lum rpc`, which
//!   serialises these same records. The JSON-RPC layer is an adapter over this crate, not
//!   the definition of the surface.
//!
//! A method added here is on every client that links the crate the next time it builds, and
//! a reshaped record fails to compile everywhere that used the old shape — the drift a second
//! definition would allow cannot happen.
//!
//! # Identifiers
//!
//! Methods take identifiers as text: a whole one, or a prefix long enough to name one record,
//! git-style. Row numbers are a terminal affordance and the CLI resolves them before it
//! calls in; here a bare number is refused rather than mistaken for a prefix.

#[cfg(feature = "sync")]
pub mod accounts;
mod actions_ops;
#[cfg(all(feature = "rpc", any(unix, windows)))]
pub mod claude_desktop;
mod assist;
pub mod day;
mod durability;
mod energy;
mod calendars;
mod events;
mod fields_ops;
#[cfg(feature = "link")]
mod devices;
#[cfg(any(unix, windows))]
pub mod endpoint;
mod history_ops;
mod imports;
#[cfg(feature = "link")]
mod link;
mod links;
#[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
pub mod hooks;
mod organise;
mod places_ops;
mod review_ops;
pub mod profile;
mod planning;
pub mod dayplan;
mod carry;
pub mod replan;
mod whatnow;
pub mod reminders;
#[cfg(all(feature = "rpc", any(unix, windows)))]
pub mod rpc;
mod sections;
mod settings;
#[cfg(feature = "sync")]
mod sync;
mod tasks;
mod templates;
mod text;
pub use text::Completing;

// The records, their actions and their words are a crate of their own, which the app builds
// its view models from without a store; here under the paths they always had.
pub use lumenna_records::{actions, fields, form, history, period, places, types, words};
pub(crate) use lumenna_records::{error, lists, plan, resolve, tree};
#[cfg(all(feature = "rpc", any(unix, windows)))]
pub(crate) use lumenna_records::announced;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use lumenna_core::edit;
use lumenna_core::snapshot::Snapshot;
use lumenna_store::Store;

pub use lumenna_records::{
    unsayable_repeat_note, FieldKind, FormField, PairBy, PairingNote, PairingWords, ProposalWords, block_form, pairing_words, proposal_words, sentence_case,
    task_form,
};
pub use lumenna_records::{TaskHistory, TemplateView, Templates, UrgencyTerm};
#[cfg(feature = "link")]
pub use devices::SyncStands;
pub use links::Followed;
pub use dayplan::{DayPins, DayPlan, DayPlanned, ProposedSitting};
pub use replan::{Replan, ReplanAlternative, ReplanChange, ReplanFloor, ReplanPins, Replanned, TimeStyle};
pub use reminders::{DueReminder, DueReminders, ReminderFiring, ReminderList, ReminderView};
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub use reminders::ReminderLock;
pub use lumenna_records::{QUERY, go_to_day_question, length_question, new_filter_questions, not_offered, Action, ActionKind, Answer, Choice, Choices, Question, Subject};
pub use durability::{DEVICE_KEYS, NOT_ASKED_TO_REPLACE, cloud_warning, folder_backup_due, folder_backup_surplus, folder_backup_words, folder_backups, read_file, write_whole};
pub use places_ops::sidebar;
pub use lumenna_records::{LumennaError, Result};
pub use lumenna_records::{parse_minutes, parse_weight, priorities, BlockDefaults, BlockFields, TaskFields, block_defaults, block_edit, block_fields, day_block_fields, new_block, label_reference, project_reference, sitting_status, task_edit, task_fields};
pub use settings::{parse_every, parse_keep};
#[cfg(feature = "link")]
pub use link::PhoneLink;
#[cfg(feature = "sync")]
pub use sync::{PairingAnswers, PairingStep, SyncListener, SyncLoop};
#[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
pub use sync::{LinkStream, SyncService, pairing_token};
pub use types::*;

/// The version of the shapes in [`types`], as `--json` and `lum rpc` carry them: a
/// compatibility contract. Bumped when a shape changes in a way a reader could not survive.
pub const CONTRACT: u32 = 1;

/// What begins the key of what came of each of this device's hooks, among the store's local values.
pub(crate) const HOOK_LOG: &str = "hook-log:";

/// One open store, and everything that can be done with it.
///
/// Safe to share between threads: each operation takes the store for as long as it runs.
pub struct Lumenna {
    // Shared, so that a sync endpoint can work on the same connection the operations do:
    // what it brings in is visible at once, and what they write it can see to send on.
    store: Arc<Mutex<Store>>,
    directory: PathBuf,
    // The native service, if one is running; a browser runs its loop itself.
    #[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
    sync: sync::SyncState,
    /// The documents' heads after the last operation, so a repair is looked for only when
    /// something came in from outside: an operation's own writes cannot make a loop.
    looked: Mutex<Option<Vec<lumenna_store::ChangeHash>>>,
    /// Repairs made and not yet said, for the next record that can carry a notice.
    unsaid: Mutex<Vec<String>>,
    /// Set by an operation that merged another store's changes in — a restore, an import —
    /// which can make a loop, so the repair is looked for straight after it.
    merged: std::sync::atomic::AtomicBool,
    /// The store's generation as last seen, so what follows an erasure is done once
    /// (`follow_erasure`).
    generation_seen: Mutex<Option<String>>,
    /// What gives the key accounts are sealed with, where the app's own language keeps it
    /// ([`keep_accounts_with`](Self::keep_accounts_with)).
    #[cfg(feature = "sync")]
    accounts_key: Arc<Mutex<Option<accounts::Given>>>,
    /// What hands over what this device's own apps hold ([`read_device_with`](Self::read_device_with)).
    #[cfg(feature = "sync")]
    device_data: Arc<Mutex<Option<Arc<dyn accounts::DeviceData>>>>,
    /// What does for hooks what only the platform can ([`run_hooks_with`](Self::run_hooks_with)).
    #[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
    hands: Arc<Mutex<Option<Arc<dyn hooks::Hands>>>>,
    /// When its hooks were lately set off, to tell one that sets itself off.
    #[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
    lately: hooks::Lately,
    /// Tells a sign-in waiting for the person's browser that it is given up.
    #[cfg(feature = "sync")]
    signing_in: Arc<tokio::sync::Notify>,
    /// Tells it where its page came back to, for one that comes back to the app.
    #[cfg(feature = "sync")]
    coming_back: Arc<Mutex<Option<accounts::ComingBack>>>,
}

impl Lumenna {
    /// Opens the profile in `directory`, creating it if this is the first run.
    ///
    /// Does not take a backup: call [`back_up_if_due`](Self::back_up_if_due) at launch,
    /// where a failure can be said.
    ///
    /// # Errors
    ///
    /// If the directory cannot be created or the store cannot be opened.
    pub fn open(directory: &str) -> Result<Arc<Self>> {
        Self::open_at(Path::new(directory)).map(Arc::new)
    }

    /// Takes in what another process or a sync wrote since last asked, and says whether
    /// anything did.
    ///
    /// Every operation does this first, so an answer is never staler than the last change
    /// on disk; a client calls it on its own to learn that it should redraw.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn refresh(&self) -> Result<bool> {
        Ok(self.store().refresh()?)
    }

    /// Takes in what another process wrote, and returns a number that moves whenever another
    /// process — `lum`, the daemon — has written since, and for nothing else.
    ///
    /// This, not [`refresh`](Self::refresh), is how an app learns `lum` wrote. `refresh` says
    /// whether *that call* took anything in, and every operation refreshes first, as does the
    /// app's own sync loop each tick: whichever call comes first after `lum` writes is the one
    /// told, and a once-a-second check of `refresh` misses the change whenever another call
    /// got there first. No call can use this up.
    ///
    /// It is for an app that already redraws for its own edits as it makes them, and hears of
    /// a sync's arrivals from its `SyncService`: what is left to notice is another process. A
    /// version that also moved for the app's own edits would redraw everything a second time
    /// a moment later.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn outside_version(&self) -> Result<i64> {
        let mut store = self.store();
        store.refresh()?;
        Ok(store.outside_version()?)
    }

    /// The store's heads as one word, which moves for every write, this connection's own
    /// included: for something sharing the connection that must notice those too, as the watch
    /// does to send what it wrote to its phone. [`outside_version`](Self::outside_version)
    /// moves only for other connections'.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn heads(&self) -> Result<String> {
        self.with(|store| Ok(store.version().iter().map(ToString::to_string).collect::<Vec<_>>().join(" ")))
    }

    /// The profile directory.
    #[must_use]
    pub fn directory(&self) -> String {
        self.directory.display().to_string()
    }
}

impl Lumenna {
    /// Opens the profile in `directory`, creating it if this is the first run.
    ///
    /// # Errors
    ///
    /// If the directory cannot be created or the store cannot be opened.
    pub fn open_at(directory: &Path) -> Result<Self> {
        // A browser's store is a file in OPFS's pool, named by its path, with no directory
        // to make.
        if !cfg!(all(target_family = "wasm", target_os = "unknown")) {
            std::fs::create_dir_all(directory)?;
        }
        let mut store = Store::open(&directory.join("lumenna.sqlite"))?;
        // Every store has exactly one Inbox, and the store creates it under the same
        // identifier everywhere. A store from before that minted its own, which is
        // folded into the shared one here, once.
        let adopt = edit::adopt_inbox(&repaired(&mut store));
        // One session alone has a browser's store open, so what the last left is over: a tab closed
        // had no chance to take it away, and there is no endpoint's lock to tell by.
        #[cfg(all(feature = "sync", target_family = "wasm", target_os = "unknown"))]
        {
            store.remove_local_value(devices::CONNECTED)?;
        }
        if !adopt.is_empty() {
            store.apply(&adopt)?;
        }
        let lumenna = Self::over(Arc::new(Mutex::new(store)), directory.to_path_buf());
        // A device that took a new build says so in the device list, for the others to see.
        // Failing to is no reason not to open.
        #[cfg(feature = "sync")]
        let _ = lumenna.note_own_version().and_then(|()| lumenna.note_own_accounts());
        Ok(lumenna)
    }

    fn over(store: Arc<Mutex<Store>>, directory: PathBuf) -> Self {
        Self {
            store,
            directory,
            #[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
            sync: sync::SyncState::default(),
            looked: Mutex::new(None),
            unsaid: Mutex::new(Vec::new()),
            merged: std::sync::atomic::AtomicBool::new(false),
            generation_seen: Mutex::new(None),
            #[cfg(feature = "sync")]
            accounts_key: Arc::default(),
            #[cfg(feature = "sync")]
            device_data: Arc::default(),
            #[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
            hands: Arc::default(),
            #[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
            lately: Arc::default(),
            #[cfg(feature = "sync")]
            signing_in: Arc::default(),
            #[cfg(feature = "sync")]
            coming_back: Arc::default(),
        }
    }

    /// The same store on the same connection, for the sync loop, which outlives the call that
    /// starts it. What it could not say, this one finds and says: what an erasure left to do is
    /// recorded in the store once done.
    #[cfg(feature = "sync")]
    fn beside(&self) -> Self {
        Self {
            accounts_key: Arc::clone(&self.accounts_key),
            device_data: Arc::clone(&self.device_data),
            #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
            hands: Arc::clone(&self.hands),
            #[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
            lately: Arc::clone(&self.lately),
            signing_in: Arc::clone(&self.signing_in),
            coming_back: Arc::clone(&self.coming_back),
            ..Self::over(self.shared(), self.directory.clone())
        }
    }

    /// The store itself, for the parts of a client that are not operations on it — the sync
    /// endpoint, which drives Automerge's protocol directly.
    ///
    /// Held for as long as the guard lives, and every method here takes it too: drop it
    /// before calling one.
    pub fn store(&self) -> MutexGuard<'_, Store> {
        // A panic mid-operation leaves nothing half-written that the next one cannot read:
        // the store commits whole changes or none.
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The store as the sync crate takes it, on the same connection.
    #[cfg(feature = "sync")]
    fn shared(&self) -> lumenna_sync::SharedStore {
        Arc::clone(&self.store)
    }

    /// The store as it stands, repaired and every year loaded, with the documents' heads it
    /// was read at: what the app works from, and what tells it whether the store has moved
    /// since. Takes in what another process wrote first, as every operation does.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn snapshot(&self) -> Result<(Snapshot, Vec<lumenna_store::ChangeHash>)> {
        self.with(|store| {
            store.load_all_years()?;
            Ok((repaired(store), store.version()))
        })
    }

    /// The profile directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.directory
    }

    /// The store's file.
    #[must_use]
    pub fn store_path(&self) -> PathBuf {
        self.directory.join("lumenna.sqlite")
    }

    /// Runs one operation against a fresh view of the store.
    fn with<T>(&self, operation: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        let mut store = self.store();
        // Another process may have written since, and answering from a stale document would
        // be a wrong answer rather than a slow one.
        store.refresh()?;
        self.follow_erasure(&mut store);
        self.write_repairs(&mut store)?;
        let result = operation(&mut store);
        if self.merged.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.write_repairs(&mut store)?;
        } else {
            *self.looked.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(store.version());
        }
        // An erasure the operation made, or took in from a sync, is followed now, not at the
        // next operation.
        self.follow_erasure(&mut store);
        result
    }

    /// Marks the operation running as one that merged changes in from elsewhere.
    pub(crate) fn merged(&self) {
        self.merged.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// As [`with`](Self::with), and says any repair made since on the record it returns.
    fn told<T: Announced>(&self, operation: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        let mut record = self.with(operation)?;
        let unsaid = std::mem::take(&mut *self.unsaid.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        record.notices_mut().extend(unsaid);
        Ok(record)
    }

    /// Writes down any repair a merge made necessary, once, keeping what to say about it.
    fn write_repairs(&self, store: &mut Store) -> Result<()> {
        let version = store.version();
        let mut looked = self.looked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if looked.as_ref() == Some(&version) {
            return Ok(());
        }
        let (snapshot, _) = store.snapshot();
        let (repair, said) = edit::repair(&snapshot);
        if !repair.is_empty() {
            store.apply(&repair)?;
            self.unsaid.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend(said);
        }
        *looked = Some(store.version());
        Ok(())
    }
}

/// Refuses a blank name: nothing could be listed, said or typed to reach it. `what` is how the
/// refusal names what it is ("a block needs a name").
pub(crate) fn named(kind: &str, what: &str, name: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(LumennaError::new(format!("a {kind} needs {what}")));
    }
    Ok(())
}

/// The repaired snapshot every query runs against.
#[must_use]
pub fn repaired(store: &mut Store) -> Snapshot {
    let (mut snapshot, _) = store.snapshot();
    // Merge can produce cycles and dangling references that no single device ever
    // wrote. Repairing on read means every query can assume a tree.
    snapshot.repair();
    // One hidden is as good as not there, for every listing, plan, reminder and glance.
    lumenna_core::calendars::leave_out_hidden(&mut snapshot);
    snapshot
}
