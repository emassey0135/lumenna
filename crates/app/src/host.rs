//! What the app asks of the host: the store as it changes, and every write.
//!
//! These never reach a shell. The bridge hands them to the host (`lumenna-host`), as Crux
//! middleware on a native platform and from the web worker's own loop, and resolves each with
//! the host's answer; the app sees only the answer, as an event. So the app holds no store and
//! calls nothing: what it knows of the store is the snapshot the last answer carried.

use std::sync::Arc;

use crux_core::capability::Operation;
use jiff::ZonedDateTime;
use lumenna_core::snapshot::Snapshot;
use lumenna_records::accounts::AccountList;
use lumenna_records::hooks::HookList;
use lumenna_records::{Action, Answer, Change, LumennaError};

/// The store as it stands, and the moment it was read at.
#[derive(Debug, Clone)]
pub struct Arrival {
    /// The repaired snapshot every listing reads.
    pub snapshot: Arc<Snapshot>,
    /// Now, as the device's clock and zone have it.
    pub now: ZonedDateTime,
}

impl PartialEq for Arrival {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.snapshot, &other.snapshot) && self.now == other.now
    }
}

/// Every change to the store from here on, whoever made it — this app, `lum`, a sync — and a
/// tick each minute so that "now" moves: a stream, answered first with the store as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watch;

impl Operation for Watch {
    type Output = Arrival;
}

/// A write, or a question only the host can answer yet.
#[derive(Debug, Clone, PartialEq)]
pub enum HostRequest {
    /// Run a row's action with the answer to its question (`Lumenna::act`).
    Act {
        /// The action, as the row offered it.
        action: Action,
        /// The answer to its question.
        answer: Answer,
    },
    /// Add a task from a quick-add line.
    AddTask {
        /// The line as typed, a place's own start included.
        text: String,
        /// What a name two records share names in it.
        named: lumenna_core::filter::Named,
    },
    /// Save a task's details: only what changed.
    EditTask {
        /// The task.
        id: String,
        /// What changed.
        edit: lumenna_records::types::TaskEdit,
    },
    /// Add a block from its form.
    AddBlock(lumenna_records::types::NewBlock),
    /// Save what changed in a block's form, to every occurrence or one day's.
    EditBlock {
        /// The series.
        series: String,
        /// What changed.
        edit: lumenna_records::types::BlockEdit,
        /// To which occurrences.
        scope: lumenna_records::types::BlockScope,
    },
    /// Make the changes accepted, by position, out of a proposal.
    Apply {
        /// The proposal, whole, as it came.
        proposal: crate::proposal::Proposal,
        /// The changes accepted, by position.
        accepted: Vec<usize>,
        /// The moment it was proposed against, when the shell pinned it.
        now: Option<String>,
        /// The overrun warnings a Replan answers, dismissed with it.
        firings: Vec<lumenna_records::reminders::ReminderFiring>,
    },
    /// A saved filter, from its two questions.
    AddFilter {
        /// Its name.
        name: String,
        /// Its query.
        query: String,
    },
    /// A hook of this device's, new or changed (`lumenna_records::hooks::HookDraft::finished`).
    KeepHook(Box<lumenna_records::hooks::Hook>),
    /// Every setting, each describing itself, and what else Settings lists.
    Settings,
    /// Apply a setting.
    SetSetting {
        /// The setting.
        key: String,
        /// Its new value.
        value: String,
    },
    /// A backup taken now, as a file to save.
    Backup,
    /// What is there now, in a format, as a file to save.
    Export(lumenna_records::types::ExportFormat),
    /// An event as a calendar file for somebody else (`ActionKind::Share`).
    ShareBlock {
        /// The block, or a day of it (`<series>@<date>`).
        block: String,
        /// Whether its notes go with it.
        notes: bool,
    },
    /// A day, or the `period` holding it, for paper (`lumenna_print`).
    Print {
        /// Which, a day with none.
        period: Option<lumenna_core::period::Period>,
        /// The day.
        day: jiff::civil::Date,
        /// What is made of it.
        kind: lumenna_records::paper::Kind,
        /// The clock its times are in.
        style: lumenna_records::proposals::TimeStyle,
    },
    /// Read a file in, whichever kind it is.
    Import(Importing),
    /// What importing a file opened from outside Lumenna would do, to ask first (`Lumenna::open_file`), its
    /// times in this clock.
    Opened(Importing, lumenna_records::proposals::TimeStyle),
    /// Do what a link into Lumenna asks of the store.
    Follow(lumenna_records::links::Link),
    /// The paired devices, this one first.
    Devices,
    /// What came due after `since` (RFC 3339) until now.
    RemindersDue {
        /// When the shell last looked.
        since: String,
        /// The moment looked at, for tests; now when absent.
        now: Option<String>,
    },
    /// Do what a reminder's button does, for every firing the reminder stands for: all of it one
    /// change (`Lumenna::answer_reminder`).
    AnswerReminder {
        /// The button, `DueButton::id`.
        button: String,
        /// The firings, dealt with by it.
        firings: Vec<lumenna_records::reminders::ReminderFiring>,
    },
    /// Undo the last change made on this device.
    Undo,
    /// Redo the last change undone.
    Redo,
}

/// A file being imported, and what the person has said of it so far.
#[derive(Debug, Clone, PartialEq)]
pub struct Importing {
    /// Its name.
    pub name: String,
    /// Its contents, held while it is asked about.
    pub bytes: Arc<Vec<u8>>,
    /// Each answer picked, in order (`lumenna_records::types::ImportQuestion`).
    pub answers: Vec<String>,
    /// Whether it was opened from outside Lumenna: the one block it makes is then shown.
    pub opened: bool,
}

/// What came of an import.
#[derive(Debug, Clone, PartialEq)]
pub enum Took {
    /// It is done, and this is said.
    Said(String),
    /// It is done, and this is said and this block shown, "<series>@<day>".
    Shows(String, String),
    /// Nothing yet: whether to go ahead is asked first.
    Confirms(Importing, lumenna_records::Question),
    /// Nothing yet: this has to be answered first.
    Asks(Importing, lumenna_records::types::ImportQuestion),
}

/// What Settings lists.
#[derive(Debug, Clone, PartialEq)]
pub struct Listing {
    /// Every setting.
    pub settings: lumenna_records::types::SettingList,
    /// What this device signs in with, none where it signs in to nothing by itself (the Apple Watch).
    pub accounts: Option<AccountList>,
    /// Its hooks, none where no hooks run.
    pub hooks: Option<HookList>,
}

/// What the host answered.
#[derive(Debug, Clone)]
pub enum HostAnswer {
    /// A write: what it did, and the store just after it, so the app moves focus to what it
    /// made against the list that holds it.
    Wrote(Box<Result<Change, LumennaError>>, Option<Arrival>),
    /// The paired devices.
    Devices(Result<lumenna_records::types::DeviceList, LumennaError>),
    /// What came due, and the store as it was read then.
    Found(Result<lumenna_records::reminders::DueReminders, LumennaError>, Option<Arrival>),
    /// What Settings lists.
    Listed(Box<Result<Listing, LumennaError>>),
    /// A file to save, and what to say about it.
    Saved(Box<Result<(crate::SaveFile, String), LumennaError>>),
    /// What an import did, or has to ask first, and the store just after it.
    Imported(Box<Result<Took, LumennaError>>, Option<Arrival>),
    /// What came of a link followed, as said; the address its app asked to have opened then; and the
    /// store just after it.
    Followed(Box<Result<String, LumennaError>>, Option<String>, Option<Arrival>),
    /// What applying a proposal made, and the store just after it.
    Applied(Box<Result<crate::proposal::Applied, LumennaError>>, Option<Arrival>),
}

impl Operation for HostRequest {
    type Output = HostAnswer;
}

/// A write under way (`Screen::under_way`): its answer comes back by its number (`Event::Wrote`),
/// so only what was sent with it is closed, cleared or refused: the answer to Mark Done never
/// closes a question opened since, nor takes the quick-add line typed meanwhile.
#[derive(Debug, Clone, PartialEq)]
pub struct Writing {
    /// Its number among the screen's writes, from one.
    pub number: u64,
    /// What it is for.
    pub what: For,
}

/// What a write was sent for.
#[derive(Debug, Clone, PartialEq)]
// A few at a time, in the model: the size of the largest is no cost worth a box.
#[allow(clippy::large_enum_variant)]
pub enum For {
    /// Nothing waits on it: Undo, a firing the list never held dismissed.
    Nothing,
    /// The question it answers as it is then (`Open::writing` is its number), or the action it
    /// runs unasked: where a place it renamed or made is now comes from it.
    Act(crate::asking::Open),
    /// The quick-add line, as sent (`Screen::adding` is its number while that line is still open).
    QuickAdd(String),
    /// A task's details, its fields as sent: typing since is kept.
    Details {
        /// The task.
        task: String,
        /// The fields as sent.
        fields: lumenna_records::TaskFields,
    },
    /// A setting, and the value sent.
    Setting {
        /// Its key.
        key: String,
        /// The value.
        value: String,
    },
    /// The block form (`Form::saving` is its number).
    Block,
    /// A reminder due, by `Due::id`: it leaves the list once this is answered, and stays if it
    /// failed.
    Due(String),
    /// A proposal applied (`Sheet::applying` is its number while its screen is open).
    Proposal,
}


impl PartialEq for HostAnswer {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Wrote(a, x), Self::Wrote(b, y)) => a == b && x == y,
            (Self::Applied(a, x), Self::Applied(b, y)) => a == b && x == y,
            (Self::Listed(a), Self::Listed(b)) => a == b,
            (Self::Saved(a), Self::Saved(b)) => a == b,
            (Self::Imported(a, x), Self::Imported(b, y)) => a == b && x == y,
            (Self::Followed(a, x, s), Self::Followed(b, y, t)) => a == b && x == y && s == t,
            (Self::Devices(a), Self::Devices(b)) => a == b,
            (Self::Found(a, x), Self::Found(b, y)) => a == b && x == y,
            _ => false,
        }
    }
}
