//! The device's store, for what runs without the app's screens: reminders' alarms and their
//! receivers, a resident service giving reminders (BTSpeak's), a background sync, the watch's
//! link to its phone, backups. The [`App`] runs over
//! the same [`Device`], so the two share one connection and one sync service.
//!
//! Each method is the host's operation of the same name, typed through BoltFFI. Those after
//! the services are what the instrumented tests seed and check the store with; the screens go
//! through the app.
//!
//! [`App`]: crate::App

use std::sync::{Arc, Mutex, PoisonError};

use boltffi::export;
use lumenna_host::{Lumenna, PhoneLink, ReminderLock};
#[cfg(feature = "network")]
use lumenna_host::Reach;
use lumenna_records::proposals::{DayPins, DayPlan, Replan, ReplanChange, ReplanPins, TimeStyle};
use lumenna_app::glance::GlanceEntry;
use lumenna_app::typing::{Line, LineView};
use lumenna_records::assistant::{Argument, Assisted};
#[cfg(feature = "network")]
use lumenna_host::hooks::{Hands, HookService};
#[cfg(feature = "network")]
use lumenna_records::hooks::{HookAbilities, HookApp};
use lumenna_records::automation::{Automated, AutomationChoice, AutomationGiven};
use lumenna_records::controls::TimerControl;
use lumenna_records::energy::EnergyToday;
use lumenna_records::search::SearchDocument;
use lumenna_records::reminders::{DueReminder, DueReminders, ReminderFiring};
use lumenna_records::{
    BackupDone, Change, DeviceList, Filters, LumennaError, MoveTarget, NewBlock, Plan, Rows, SettingList, TaskEdit,
    TaskShown, Timer,
};
#[cfg(feature = "network")]
use lumenna_records::{LinkSynced, SyncReport, SyncStatus};
#[cfg(feature = "network")]
use lumenna_records::device::{DeviceCalendar, DevicePerson, DeviceReminder};

/// Writes a file the person saves (an export, a backup) whole or not at all: beside it first, then
/// moved into its place, so a full disk leaves the file it replaces as it was. For a path the app
/// may write beside; what a platform hands over some other way (Android's documents) is its own to
/// write. The error is the sentence to say, `could_not_save`'s.
///
/// # Errors
///
/// If the file cannot be written.
#[export]
pub fn save_file(path: String, bytes: Vec<u8>) -> Result<(), LumennaError> {
    let path = std::path::Path::new(&path);
    lumenna_host::write_whole(path, &bytes).map_err(|error| {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
        LumennaError::new(lumenna_app::words::could_not_save(&name, &format!("{error}.")))
    })
}

/// Reads a file the person chose to read in, or that another app opened Lumenna with: none far too big to
/// be of any use, which would take all the memory there is. The error is the sentence to say,
/// `could_not_read`'s.
///
/// # Errors
///
/// If the file cannot be read, or is too big.
#[export]
pub fn read_file(path: String) -> Result<Vec<u8>, LumennaError> {
    read_path(std::path::Path::new(&path))
}

/// [`read_file`], for the apps linked as Rust: a path may hold what is not text.
///
/// # Errors
///
/// As [`read_file`]'s.
pub fn read_path(path: &std::path::Path) -> Result<Vec<u8>, LumennaError> {
    lumenna_host::read_file(path).map_err(|error| {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
        LumennaError::new(lumenna_app::words::could_not_read(&name, &lumenna_records::words::capitalised(&format!("{error}."))))
    })
}

/// A stream of bytes to another device, which the platform carries: the watch's link to its phone.
#[cfg(feature = "network")]
#[export]
pub trait LinkStream: Send + Sync {
    /// Up to `max` bytes, waiting for some; empty once the stream has ended.
    fn read(&self, max: u32) -> Vec<u8>;
    /// Writes all of `bytes`; false if the stream has closed.
    fn write(&self, bytes: Vec<u8>) -> bool;
    /// Done writing.
    fn finish(&self);
}

/// A [`LinkStream`] of the platform's, as the host reads one.
#[cfg(feature = "network")]
struct Carried(Arc<dyn LinkStream>);

#[cfg(feature = "network")]
impl lumenna_host::LinkStream for Carried {
    fn read(&self, max: u32) -> Vec<u8> {
        self.0.read(max)
    }

    fn write(&self, bytes: Vec<u8>) -> bool {
        self.0.write(bytes)
    }

    fn finish(&self) {
        self.0.finish();
    }
}

/// The platform's own keychain, where only the app's language can reach it: Android's Keystore.
#[cfg(feature = "network")]
#[export]
pub trait AccountsKey: Send + Sync {
    /// The 32 bytes this device's accounts are sealed with, the same each time: made and kept the
    /// first time it is asked, and none where the keychain cannot be asked now.
    fn key(&self) -> Option<Vec<u8>>;
}

/// What this device's own apps hold, which the platform hands over once the person lets it: called off
/// whatever thread draws, and waited for. Each is none where they have not; `may_ask` is whether they are
/// there to be asked.
#[cfg(feature = "network")]
#[export]
pub trait DeviceApps: Send + Sync {
    /// Its calendars, with what each holds between two moments, in milliseconds since 1970.
    fn calendars(&self, from: i64, to: i64, may_ask: bool) -> Option<Vec<DeviceCalendar>>;
    /// The people in its contacts who have a birthday or an anniversary.
    fn people(&self, may_ask: bool) -> Option<Vec<DevicePerson>>;
    /// What Apple's Reminders holds.
    fn reminders(&self, may_ask: bool) -> Option<Vec<DeviceReminder>>;
}

/// [`DeviceApps`] of the platform's, as the host reads them.
#[cfg(feature = "network")]
struct HandedOver(Arc<dyn DeviceApps>);

#[cfg(feature = "network")]
impl lumenna_host::accounts::DeviceData for HandedOver {
    fn calendars(&self, from: jiff::Timestamp, to: jiff::Timestamp, may_ask: bool) -> Option<Vec<DeviceCalendar>> {
        self.0.calendars(from.as_millisecond(), to.as_millisecond(), may_ask)
    }

    fn people(&self, may_ask: bool) -> Option<Vec<DevicePerson>> {
        self.0.people(may_ask)
    }

    fn reminders(&self, may_ask: bool) -> Option<Vec<DeviceReminder>> {
        self.0.reminders(may_ask)
    }
}

/// What only the platform can do for this device's hooks (`lumenna_host::hooks::Hands`): called off whatever
/// thread draws, and waited for. Each that does something says why it could not, or nothing.
#[cfg(feature = "network")]
#[export]
pub trait HookHands: Send + Sync {
    /// What hooks can do here.
    fn abilities(&self) -> HookAbilities;
    /// The apps a message can be sent to, where one can.
    fn apps(&self) -> Vec<HookApp>;
    /// A hook was added or changed: a platform that wakes the app for them looks again
    /// ([`Device::look_for_hooks`]), off this thread, since when to be woken may be sooner.
    fn changed(&self);
    /// Shows a notification that says `text`.
    fn notify(&self, text: String) -> Option<String>;
    /// Runs the script `line` begins with, of those the person put where this app may run them, with the
    /// rest of it as its arguments and `input` on its standard input. Asked only where `HookPrograms::Scripts`.
    fn script(&self, line: Vec<String>, input: String) -> Option<String>;
    /// Runs the shortcut called `name` with `input`. Asked only where `shortcuts`, and programs are not `Any`.
    fn shortcut(&self, name: String, input: String) -> Option<String>;
    /// Sends `message` to the app `package`, with what is `told`, each by its name. Asked only where `apps`.
    fn message(&self, package: String, message: String, told: Vec<AutomationGiven>) -> Option<String>;
}

/// [`HookHands`] of the platform's, as the host has them.
#[cfg(feature = "network")]
struct Handed(Arc<dyn HookHands>);

#[cfg(feature = "network")]
impl Hands for Handed {
    fn abilities(&self) -> HookAbilities {
        self.0.abilities()
    }

    fn apps(&self) -> Vec<HookApp> {
        self.0.apps()
    }

    fn changed(&self) {
        self.0.changed();
    }

    fn notify(&self, text: &str) -> Option<String> {
        self.0.notify(text.to_owned())
    }

    fn script(&self, line: Vec<String>, input: String) -> Option<String> {
        self.0.script(line, input)
    }

    fn shortcut(&self, name: String, input: String) -> Option<String> {
        self.0.shortcut(name, input)
    }

    fn message(&self, package: String, message: String, told: Vec<(String, String)>) -> Option<String> {
        self.0.message(package, message, told.into_iter().map(|(name, text)| AutomationGiven { name, text }).collect())
    }
}

/// This device's store, opened.
#[export]
pub struct Device {
    pub(crate) lumenna: Arc<Lumenna>,
    /// The right to give this device's reminders, while this process holds it.
    reminders: Mutex<Option<Arc<ReminderLock>>>,
    /// The Apple Watch's exchange with its phone, on either side of it.
    link: Arc<PhoneLink>,
    /// This device's hooks, while this process runs them or waits its turn to.
    #[cfg(feature = "network")]
    hooks: Mutex<Option<HookService>>,
    /// This device kept in sync from here, by a process with no screens: BTSpeak's service.
    #[cfg(feature = "rpc")]
    syncing: Mutex<Option<Syncing>>,
}

/// The sync service a process with no screens runs, and the command surface it serves while
/// it holds the endpoint, as the daemon does.
#[cfg(feature = "rpc")]
struct Syncing {
    service: Arc<lumenna_host::SyncService>,
    commands: Arc<lumenna_host::rpc::CommandServer>,
}

/// The braille readers' own, linked as Rust: no other platform keeps its background setting here.
impl Device {
    /// Whether this app goes on syncing behind the others: its `background` setting
    /// (`BackgroundKind::ReaderSync`), on until it is turned off.
    #[must_use]
    pub fn syncs_behind(&self) -> bool {
        self.lumenna.syncs_behind()
    }

    /// Keeps whether this app goes on syncing behind the others.
    ///
    /// # Errors
    ///
    /// If it cannot be written: what was kept stands.
    pub fn set_syncs_behind(&self, on: bool) -> Result<(), LumennaError> {
        self.lumenna.set_syncs_behind(on)
    }
}

/// An app linked as Rust gives the host's own trait, whose default is what a computer does by itself.
#[cfg(feature = "network")]
impl Device {
    /// Runs this device's hooks with `hands`, until [`Device::stop_hooks`]: from now if no other process
    /// does, else when it stops. Before the app starts, so its settings list them.
    pub fn run_hooks_by(&self, hands: Arc<dyn Hands>) {
        self.lumenna.run_hooks_with(hands);
        self.start_hooks();
    }
}

impl Device {
    fn opened(lumenna: Arc<Lumenna>) -> Device {
        Device {
            link: PhoneLink::new(Arc::clone(&lumenna)),
            lumenna,
            reminders: Mutex::new(None),
            #[cfg(feature = "network")]
            hooks: Mutex::new(None),
            #[cfg(feature = "rpc")]
            syncing: Mutex::new(None),
        }
    }

    /// The device over a store already open: a client's own connection, served over RPC.
    #[cfg(feature = "rpc")]
    pub(crate) fn over(lumenna: Arc<Lumenna>) -> Device {
        Device::opened(lumenna)
    }
}

#[export]
impl Device {
    /// Opens the profile in `directory`, creating it on the first run.
    ///
    /// # Errors
    ///
    /// If the profile cannot be opened.
    pub fn new(directory: String) -> Result<Device, LumennaError> {
        Ok(Device::opened(Lumenna::open(&directory)?))
    }

    // The services.

    /// What fires before `until` (RFC 3339), for a system that schedules its own alarms.
    pub fn upcoming_reminders(&self, until: String) -> Result<DueReminders, LumennaError> {
        self.lumenna.upcoming_reminders(until)
    }

    /// The system holds every reminder until `until` but those `left` out, past the most it takes
    /// or refused by it: said by one that keeps what it is handed (iOS, watchOS), for
    /// `reminders_missed` to know what it never gave.
    pub fn reminders_handed_over(&self, until: String, left: Vec<DueReminder>) -> Result<(), LumennaError> {
        self.lumenna.reminders_handed_over(until, left)
    }

    /// What came due after `since` until `now` (RFC 3339; now when none).
    pub fn reminders_due(&self, since: String, now: Option<String>) -> Result<DueReminders, LumennaError> {
        self.lumenna.reminders_due(since, now)
    }

    /// Of the firings a platform still shows, those to take away: dealt with on another device,
    /// their task done, their timer stopped, or more than a day old.
    pub fn reminders_dealt_with(&self, shown: Vec<ReminderFiring>, now: Option<String>) -> Result<Vec<ReminderFiring>, LumennaError> {
        self.lumenna.reminders_dealt_with(shown, now)
    }

    /// What came due since this device last gave reminders, for a process that gives them as
    /// they come (BTSpeak's service): it takes the right to give them, one process at a time,
    /// and keeps it until [`Device::let_go_of_reminders`]. While another process has it,
    /// nothing is given and `elsewhere` says so, so ask again soon.
    pub fn deliver_reminders(&self, now: Option<String>) -> Result<DueReminders, LumennaError> {
        let mut held = self.reminders.lock().unwrap_or_else(PoisonError::into_inner);
        if held.is_none() {
            *held = self.lumenna.take_reminders()?;
        }
        match held.as_ref() {
            Some(lock) => self.lumenna.deliver_reminders(Arc::clone(lock), now),
            None => Ok(DueReminders::elsewhere()),
        }
    }

    /// Lets go of the right to give reminders, for another process to take.
    pub fn let_go_of_reminders(&self) {
        *self.reminders.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// What was missed while nothing ran, `shown` being what the platform showed (`key@occurrence`).
    pub fn reminders_missed(&self, shown: Vec<String>, kept: bool) -> Result<DueReminders, LumennaError> {
        self.lumenna.reminders_missed(shown, kept)
    }

    /// Does what a reminder's button does (`button` a `DueButton`'s id: `dismiss`, `snooze`,
    /// `carry`, `stop` or `low`), for the firings the notification stands for: more than one for a
    /// summary of what was missed. The reminder is dealt with on every device, whichever it is,
    /// and all of it is one change, which one undo takes back. What it answers is what to say.
    /// Replan opens a screen of the app's instead (`DueEvent::ReplanFiring`).
    ///
    /// # Errors
    ///
    /// If what the button does cannot be done: then nothing changes, and the reminder is due yet.
    pub fn answer_reminder(&self, button: String, firings: Vec<ReminderFiring>) -> Result<Change, LumennaError> {
        self.lumenna.answer_reminder(&button, &firings)
    }

    /// Takes the automatic backup if one is due, saying where it went.
    pub fn back_up_if_due(&self) -> Result<Option<String>, LumennaError> {
        self.lumenna.back_up_if_due()
    }

    /// Takes a backup now, into this device's backups.
    pub fn backup(&self) -> Result<BackupDone, LumennaError> {
        self.lumenna.backup(None)
    }

    /// Starts an exchange with the phone, from an Apple Watch: the first message to send.
    /// Whatever exchange was under way is dropped, here and, on reading this, on the phone.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn link_start(&self) -> Result<Vec<u8>, LumennaError> {
        self.link.start()
    }

    /// Takes the phone's reply to the last message sent, on an Apple Watch, and gives the next
    /// message to send, or nothing when the two stores agree.
    ///
    /// # Errors
    ///
    /// If the reply does not read, or the store refuses what it brought.
    pub fn link_take(&self, reply: Vec<u8>) -> Result<Option<Vec<u8>>, LumennaError> {
        self.link.take(reply)
    }

    /// Answers a message from the Apple Watch, on its phone: takes in what it brought, and
    /// gives the reply to send back.
    ///
    /// # Errors
    ///
    /// If the message does not read, or the store refuses what it brought.
    pub fn link_answer(&self, message: Vec<u8>) -> Result<Vec<u8>, LumennaError> {
        self.link.answer(message)
    }

    /// What the other side of the watch's link may lack, on either side: every change since the
    /// last exchange settled, for the system to deliver when the two are next in reach
    /// (`transferUserInfo`), with no reply. Nothing when there is nothing new.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn link_parcel(&self) -> Result<Option<Vec<u8>>, LumennaError> {
        self.link.parcel()
    }

    /// Takes in a parcel the other side of the watch's link handed on. Returns whether anything
    /// here changed.
    ///
    /// # Errors
    ///
    /// If the parcel does not read, or the store refuses what it brought.
    pub fn link_unparcel(&self, parcel: Vec<u8>) -> Result<bool, LumennaError> {
        self.link.unparcel(parcel)
    }

    /// Whether anything came in over the watch's link since this was last asked: it arrived on
    /// this device's own connection, which `outside_version` does not count, and the app ticks
    /// to take it in.
    pub fn link_took_in(&self) -> bool {
        self.link.took_in()
    }

    /// The store's heads as one word, which moves for every write, this device's app's own
    /// included: the watch sends what it wrote to its phone when it moves.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn heads(&self) -> Result<String, LumennaError> {
        self.lumenna.heads()
    }

    /// Runs an assistant's operation (`lumenna_records::assistant`) by its identifier: what
    /// Siri, Shortcuts and Gemini do, every one through here as `lum mcp`'s are, so no
    /// assistant can do what another cannot. One that asks first refuses without `confirm`,
    /// in the core's question.
    pub fn assist(&self, operation: String, arguments: Vec<Argument>) -> Result<Assisted, LumennaError> {
        self.lumenna.assist(&operation, arguments)
    }

    /// Runs an action another app set up (`lumenna_records::automation`): the operation `id`,
    /// each value given as text, answered as that app's variables. Never one that asks first.
    ///
    /// # Errors
    ///
    /// If the operation may not run unattended, a value is not what its parameter takes, or the
    /// operation refuses.
    pub fn automate(&self, operation: String, given: Vec<AutomationGiven>) -> Result<Automated, LumennaError> {
        self.lumenna.automate(&operation, given)
    }

    /// What the parameter `name` of the operation `id` can be given, offered by the button beside
    /// its line on the screen setting up an action.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn automation_choices(&self, operation: String, name: String) -> Result<Vec<AutomationChoice>, LumennaError> {
        self.lumenna.automation_choices(&operation, &name)
    }

    /// What a widget, complication or tile shows for the next `hours`, worded in `locale`'s
    /// clock, as [`App::glance`](crate::App::glance) does: for what draws one without the app's
    /// screens running (a widget provider, a background refresh).
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn glance(&self, hours: u32, locale: Arc<dyn crate::Locale>) -> Result<Vec<GlanceEntry>, LumennaError> {
        let clock = lumenna_app::speech::Spoken(crate::Formatted(locale));
        Ok(self.lumenna.glance(hours)?.into_iter().map(|moment| lumenna_app::glance::worded(moment, &clock)).collect())
    }

    /// What the timer's control shows now (`lumenna_records::controls`): Control Center's, a
    /// Quick Settings tile, a watch's.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn timer_control(&self) -> Result<TimerControl, LumennaError> {
        self.lumenna.timer_control(None)
    }

    /// The timer's control pressed: stops the timer running, else starts on what to work on now,
    /// else says why there is nothing to start. Undone as any change is.
    ///
    /// # Errors
    ///
    /// If the store cannot be read or written.
    pub fn toggle_timer(&self) -> Result<Change, LumennaError> {
        self.lumenna.toggle_timer(None)
    }

    /// How the person's energy is today, said from outside the app (a notification's I'm Low
    /// Today, a widget, a control, a watch): `low`, `usual` or `high`, for today alone. Said
    /// back with what planning makes of it. Undone as any change is.
    ///
    /// # Errors
    ///
    /// If `level` is none of those, or the store cannot be written.
    pub fn check_in_energy(&self, level: String) -> Result<Change, LumennaError> {
        self.lumenna.check_in_energy(&level, None)
    }

    /// How the day's energy stands today, as a glance or a control shows it.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn energy_today(&self) -> Result<EnergyToday, LumennaError> {
        self.lumenna.energy_today()
    }

    /// Everything a platform's search keeps an index of (Spotlight's indexed entities,
    /// Android's AppSearch), each opened by its `launch` through `ShellEvent::Launch`.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn search_documents(&self) -> Result<Vec<SearchDocument>, LumennaError> {
        self.lumenna.search_documents()
    }

    /// What a platform's search finds for `text`, most fitting first.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn search_results(&self, text: String) -> Result<Vec<SearchDocument>, LumennaError> {
        self.lumenna.search_results(&text)
    }

    /// The search documents of the tasks `ids` names, in that order, done and trashed ones too:
    /// each carries what a platform's entity for a task holds (`SearchDocument::task`), so the
    /// tasks a listing names become entities in one call (App Intents' `TaskEntity`, Android's
    /// AppSearch), never one call a task.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn task_documents(&self, ids: Vec<String>) -> Result<Vec<SearchDocument>, LumennaError> {
        self.lumenna.task_documents(&ids)
    }

    /// A quick-add line read back, as the app's own is, for a form with no app behind it: the share
    /// sheet's.
    pub fn read_line(&self, text: String, style: TimeStyle) -> Result<LineView, LumennaError> {
        let (snapshot, _) = self.lumenna.snapshot()?;
        let cursor = u32::try_from(text.len()).unwrap_or(u32::MAX);
        Ok(LineView::of(&Line { text, cursor, ..Line::default() }, &snapshot, &jiff::ZonedDateTime::now(), style))
    }

    // What the tests seed and check the store with.

    /// Adds a task from a quick-add line.
    pub fn add_task(&self, text: String) -> Result<Change, LumennaError> {
        self.lumenna.add_task(&text)
    }

    /// Changes a task, sending only what changed.
    pub fn edit_task(&self, id: String, edit: TaskEdit) -> Result<Change, LumennaError> {
        self.lumenna.edit_task(&id, edit)
    }

    /// Moves a task under another, to a project, or to the top.
    pub fn move_task(&self, id: String, to: MoveTarget) -> Result<Change, LumennaError> {
        self.lumenna.move_task(&id, to)
    }

    /// Puts a task in the trash.
    pub fn trash_task(&self, id: String) -> Result<Change, LumennaError> {
        self.lumenna.trash_task(&id)
    }

    /// The tasks a query finds.
    pub fn list_tasks(&self, query: String) -> Result<Rows, LumennaError> {
        self.lumenna.list_tasks(&query)
    }

    /// One task, whole.
    pub fn show_task(&self, id: String) -> Result<TaskShown, LumennaError> {
        self.lumenna.show_task(&id)
    }

    /// Adds a project, under `parent` if given.
    pub fn add_project(&self, name: String, parent: Option<String>) -> Result<Change, LumennaError> {
        self.lumenna.add_project(&name, parent)
    }

    /// Archives a project.
    pub fn archive_project(&self, name: String) -> Result<Change, LumennaError> {
        self.lumenna.archive_project(&name)
    }

    /// Every project, as a tree.
    pub fn list_projects(&self) -> Result<Rows, LumennaError> {
        self.lumenna.list_projects()
    }

    /// Adds a label.
    pub fn add_label(&self, name: String) -> Result<Change, LumennaError> {
        self.lumenna.add_label(&name)
    }

    /// Every label.
    pub fn list_labels(&self) -> Result<Rows, LumennaError> {
        self.lumenna.list_labels()
    }

    /// The saved filters.
    pub fn list_filters(&self) -> Result<Filters, LumennaError> {
        self.lumenna.list_filters()
    }

    /// Adds a block.
    pub fn add_block(&self, block: NewBlock) -> Result<Change, LumennaError> {
        self.lumenna.add_block(block)
    }

    /// Every block series.
    pub fn list_blocks(&self) -> Result<Rows, LumennaError> {
        self.lumenna.list_blocks()
    }

    /// A day's plan: today, or a day as it is said.
    pub fn plan(&self, date: Option<String>) -> Result<Plan, LumennaError> {
        self.lumenna.plan(date)
    }

    /// When a new block on `date` starts unless the person says otherwise.
    pub fn new_block_start(&self, date: Option<String>) -> Result<String, LumennaError> {
        self.lumenna.new_block_start(date)
    }

    /// The day typed in a line, `YYYY-MM-DD`, for the picker beside it to show; none where it says
    /// none. The time typed in one is `time_typed`.
    pub fn day_typed(&self, text: String) -> Result<Option<String>, LumennaError> {
        self.lumenna.day_typed(&text)
    }

    /// Puts a task in a block's occurrence, for `minutes` if given.
    pub fn assign(&self, task: String, block: String, date: Option<String>, minutes: Option<u32>) -> Result<Change, LumennaError> {
        self.lumenna.assign(&task, &block, date, minutes)
    }

    /// Pauses a sitting's timer, keeping what it logged: the Pause of a Live Activity, an ongoing
    /// notification or a watch's ongoing activity, as `TimerControl::timer`'s sitting.
    pub fn pause_timer(&self, assignment: String) -> Result<Timer, LumennaError> {
        self.lumenna.pause_timer(&assignment)
    }

    /// Stops a sitting's timer, logging `minutes` if given.
    pub fn stop_timer(&self, assignment: String, minutes: Option<u32>) -> Result<Timer, LumennaError> {
        self.lumenna.stop_timer(&assignment, minutes)
    }

    /// Adds a reminder to a task or block, as a phrase the core reads.
    pub fn add_reminder_saying(&self, target: String, phrase: String) -> Result<Change, LumennaError> {
        self.lumenna.add_reminder_saying(target, phrase)
    }

    /// Every setting, or one by its key.
    pub fn settings(&self, key: Option<String>) -> Result<SettingList, LumennaError> {
        self.lumenna.settings(key)
    }

    /// The clock this device's own `clock` setting says, for a shell whose platform has none to
    /// follow (`ShellEvent::ClockSetting`); none while it was never set.
    pub fn clock_setting(&self) -> Option<TimeStyle> {
        self.lumenna.clock_setting()
    }

    /// Changes a setting.
    pub fn set_setting(&self, key: String, value: String) -> Result<Change, LumennaError> {
        self.lumenna.set_setting(&key, &value)
    }

    /// The paired devices.
    pub fn devices(&self) -> Result<DeviceList, LumennaError> {
        self.lumenna.devices()
    }

    /// The rest of today worked out again, against `now` if given.
    pub fn replan(&self, style: TimeStyle, pins: ReplanPins, now: Option<String>) -> Result<Replan, LumennaError> {
        self.lumenna.replan(style, pins, now)
    }

    /// Makes the changes `accepted` of a replan, against `now` if given: the change made.
    ///
    /// # Errors
    ///
    /// If the day no longer matches the proposal, or the store refuses the change.
    pub fn apply_replan(&self, proposal: Replan, accepted: Vec<ReplanChange>, now: Option<String>) -> Result<Change, LumennaError> {
        self.lumenna.apply_replan(proposal, accepted, now).map(|replanned| replanned.change)
    }

    /// A whole day's plan, proposed.
    pub fn propose_day_plan(&self, date: Option<String>, style: TimeStyle, pins: DayPins, now: Option<String>) -> Result<DayPlan, LumennaError> {
        self.lumenna.propose_day_plan(date, style, pins, now)
    }
}

/// What reaches other devices, where this build has a network: not the Apple Watch's.
#[cfg(feature = "network")]
#[export]
impl Device {
    /// Keeps what this device signs in with sealed with `key`'s, which is asked only once there is
    /// something to seal or open.
    pub fn keep_accounts_with(&self, key: Arc<dyn AccountsKey>) {
        self.lumenna.keep_accounts_with(move || key.key());
    }

    /// Has `hands` do for this device's hooks what only the platform can: before the app starts, so its
    /// settings list them. [`Device::start_hooks`] or [`Device::look_for_hooks`] then runs them.
    pub fn run_hooks_with(&self, hands: Arc<dyn HookHands>) {
        self.lumenna.run_hooks_with(Arc::new(Handed(hands)));
    }

    /// Runs this device's hooks until [`Device::stop_hooks`]: from now if no other process does, else once
    /// it stops. Asked again meanwhile, it changes nothing.
    pub fn start_hooks(&self) {
        let mut hooks = self.hooks.lock().unwrap_or_else(PoisonError::into_inner);
        if hooks.is_none() {
            *hooks = Some(self.lumenna.start_hooks());
        }
    }

    /// Stops running this device's hooks from here, once what one is doing is done, or in a few seconds: for an
    /// app that is closing.
    pub fn stop_hooks(&self) {
        let running = self.hooks.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(running) = running {
            running.stop();
        }
    }

    /// Runs this device's hooks for what has happened since they were last run, for a platform that wakes the
    /// app rather than let it stay running (Android), and says when the clock next has something for one, in
    /// milliseconds since 1970: when to be woken again.
    ///
    /// # Errors
    ///
    /// If the store cannot be read or written.
    pub fn look_for_hooks(&self) -> Result<Option<i64>, LumennaError> {
        Ok(self.lumenna.look_once_for_hooks()?.map(|next| next.as_millisecond()))
    }

    /// Reads what this device's own apps hold through `apps`: its calendars, its contacts' birthdays.
    pub fn read_apps_with(&self, apps: Arc<dyn DeviceApps>) {
        self.lumenna.read_device_with(HandedOver(apps));
        // Nobody said so of what changed while this was not running.
        self.apps_changed();
    }

    /// Says that what this device's own apps hold is otherwise than it was, as the platform says it is:
    /// the app reads it again soon.
    pub fn apps_changed(&self) {
        // Read within the hour all the same.
        let _ = self.lumenna.device_changed();
    }

    /// A round with every paired device now: on the sync service the app started, if it runs.
    /// The calendars due to be read are read after, for a platform that wakes the app only for this.
    pub fn sync_now(&self) -> Result<SyncReport, LumennaError> {
        let report = self.lumenna.sync_now(Reach::Internet);
        // Why one could not be is said where the calendars are listed.
        let _ = self.lumenna.update_calendars_now();
        report
    }

    /// How syncing is going, and the devices.
    pub fn sync_status(&self) -> Result<SyncStatus, LumennaError> {
        self.lumenna.sync_status()
    }

    /// Syncs with the device at the other end of `stream`, introducing the two the first time.
    pub fn sync_over_link(&self, stream: Arc<dyn LinkStream>, device_name: String, platform: String) -> Result<LinkSynced, LumennaError> {
        self.lumenna.sync_over_link(Arc::new(Carried(stream)), &device_name, &platform)
    }
}

/// Keeping this device in sync from a process with no screens, as the daemon does: BTSpeak's
/// background service, which gives reminders too.
#[cfg(feature = "rpc")]
#[export]
impl Device {
    /// Keeps this device in sync until [`Device::stop_syncing`]: holds its endpoint, or waits its
    /// turn while another process holds it and takes over when that one stops, and while it
    /// holds it serves the command surface at the profile's address, so a round asked anywhere
    /// else on the device runs here. `process` is what a client is told is answering,
    /// `device_name` what a pairing asked for over it calls this device, and `platform` what
    /// this device says it runs. Whether this process holds the endpoint now; asking again
    /// while it keeps in sync changes nothing.
    ///
    /// # Errors
    ///
    /// If the endpoint cannot be opened.
    pub fn keep_in_sync(&self, process: String, device_name: String, platform: String) -> Result<bool, LumennaError> {
        let mut syncing = self.syncing.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(syncing) = syncing.as_ref() {
            return Ok(syncing.service.is_running());
        }
        let service = self.lumenna.start_sync(Reach::Internet, Arc::new(Quietly))?;
        let apps = Arc::new(crate::rpc::Apps { platform: platform.clone(), keeps_in_sync: None });
        let commands = self.lumenna.serve_commands(Arc::clone(&service), process, device_name, platform, Some(apps));
        let holding = service.is_running();
        *syncing = Some(Syncing { service, commands });
        Ok(holding)
    }

    /// Stops keeping this device in sync from here: gives up the profile's address, then the
    /// endpoint, for another process to take.
    pub fn stop_syncing(&self) {
        let syncing = self.syncing.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(syncing) = syncing {
            syncing.commands.stop();
            syncing.service.stop();
        }
    }
}

/// What arrives is not said: a process with no screens has nothing to redraw.
#[cfg(feature = "rpc")]
struct Quietly;

#[cfg(feature = "rpc")]
impl lumenna_host::SyncListener for Quietly {
    fn changed(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own.
    fn scratch(name: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
        std::env::temp_dir().join(format!("lumenna-ffi-{name}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn a_file_that_could_not_be_saved_is_said_by_its_name_and_why() {
        let folder = scratch("save");
        let file = folder.join("Tasks.json").display().to_string();
        let refused = save_file(file.clone(), b"{}".to_vec()).unwrap_err();
        assert!(refused.message().starts_with("Lumenna could not save Tasks.json. "), "{refused:?}");
        std::fs::create_dir_all(&folder).unwrap();
        save_file(file.clone(), b"{}".to_vec()).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"{}");
        std::fs::remove_dir_all(&folder).ok();
    }

    #[test]
    fn a_device_let_go_of_closes_its_store_whatever_it_did() {
        // What a widget relies on: nothing of the store outlives the device it opened, so no file
        // in the group stays open while it is suspended.
        let directory = scratch("dropped");
        let device = Device::new(directory.display().to_string()).unwrap();
        let added = device.add_task("Pay the rent today".to_owned()).unwrap();
        device.assist("list_tasks".to_owned(), Vec::new()).unwrap();
        device.heads().unwrap();
        let store = Arc::downgrade(&device.lumenna);
        drop(device);
        assert!(store.upgrade().is_none(), "the store outlived its device after {}", added.announcement);
        std::fs::remove_dir_all(&directory).ok();
    }
}
