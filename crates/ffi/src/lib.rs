//! The Crux app for the Kotlin apps, through BoltFFI: Android's phone and Wear OS, and the
//! Apple apps at their turn.
//!
//! An [`App`] is the app over one profile, run beside its store as the web runs it: the store's
//! middleware from the bridge on a thread of its own, the network's natively on threads. The
//! shell sends what the person did ([`App::send`]) and gets every turn the app leaves — the view
//! model, what to say, files to save, notifications to show — through its [`Shell`], one at a
//! time, in order, from a thread of the app's own.
//!
//! The records cross typed, by BoltFFI's own encoding: no serialisation of ours, so the serde
//! shapes `lum --json` and the RPC surface keep are no concern here.


// Every BoltFFI crate calls this once at its root; the other macros expand against it.
boltffi::scaffolding!();

mod device;
#[cfg(not(feature = "network"))]
mod offline;
#[cfg(feature = "rpc")]
pub mod rpc;
pub mod words;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use boltffi::{data, export};
// Imported, not named by its path: BoltFFI finds another crate's type only so.
use lumenna_app::braille::{self, LetteredMenu};
use lumenna_app::glance::GlanceEntry;
use lumenna_app::keys::KeyGroup;
use crux_core::middleware::Layer;
use lumenna_app::{Effect, Notice, Opening, SaveFile, ViewModel};
#[cfg(feature = "network")]
use lumenna_bridge::network::{Network, NetworkHandle};
#[cfg(not(feature = "network"))]
use offline::{Network, NetworkHandle};
use lumenna_bridge::{Stack, Store, stack};
use lumenna_host::{Lumenna, Reach};
use lumenna_app::lines::{Lines, lines};
use lumenna_app::dialog::DialogShown;
use lumenna_app::route::Route;
use lumenna_app::screen::ScreenView;
use lumenna_app::key_help::{KeyDevice, KeyHelp};
use lumenna_app::speech::{self, Clock, Spoken};
use lumenna_records::assistant::{AssistantEntity, AssistantOperation};
use lumenna_records::automation::{AutomationField, AutomationGiven, AutomationOutput, AutomationWords};
use lumenna_records::controls::{Control, TimerControl};
use lumenna_records::glance::{GlanceWidget, WatchComplication};
use lumenna_records::launch::LaunchShortcut;
use lumenna_records::{Completions, LumennaError, Syntax};

pub use device::{Device, read_file, read_path, save_file};
#[cfg(feature = "network")]
pub use device::{DeviceApps, HookHands, LinkStream};
#[cfg(feature = "network")]
pub use lumenna_host::hooks::{Computer, Hands};
#[cfg(feature = "network")]
pub use lumenna_host::accounts::people_in;
pub use lumenna_app::ShellEvent;
/// Where this device's store lives, by the same rule lum follows, for a shell that finds it
/// before opening it: the Windows app's.
pub use lumenna_host::profile;

/// The event for a way in from outside (`profile::Arguments::launch`): a file by its whole path, read
/// here, or anything the app knows by itself (`ShellEvent::Launch`). For an app linked as Rust.
///
/// # Errors
///
/// Why the file could not be read, as it is said.
pub fn from_outside(launch: String) -> Result<ShellEvent, String> {
    let path = std::path::Path::new(&launch);
    // No launch and no link is a whole path.
    if !path.is_absolute() {
        return Ok(ShellEvent::Launch(launch));
    }
    let name = path.file_name().map_or_else(|| launch.clone(), |name| name.to_string_lossy().into_owned());
    match read_file(launch) {
        Ok(bytes) => Ok(ShellEvent::OpenFile { name, bytes }),
        Err(error) => Err(error.message().to_owned()),
    }
}

/// What the shell's locale writes: a time of day and a date. Saying a day — "Today",
/// "Tomorrow" — and joining a line are the core's.
#[export]
pub trait Locale: Send + Sync {
    /// A time of day as this device writes one: "2:30 PM", or "14:30".
    fn time(&self, hour: i8, minute: i8) -> String;
    /// A date with its weekday and month named, the year too when `with_year`.
    fn date(&self, year: i16, month: i8, day: i8, with_year: bool) -> String;
}

/// The shell's [`Locale`] as the desktop crate's wording reads it.
struct Formatted(Arc<dyn Locale>);

impl speech::Formats for Formatted {
    fn time(&self, hour: i8, minute: i8) -> String {
        self.0.time(hour, minute)
    }

    fn date(&self, year: i16, month: i8, day: i8, with_year: bool) -> String {
        self.0.date(year, month, day, with_year)
    }
}

/// What the app left for one screen: what to draw, and what to say once focus is where the
/// view puts it.
#[data]
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// The screen it is for: 0, a shell's first, unless it opened others (`App::send_on`).
    pub screen: u32,
    /// What to draw.
    pub view: ViewModel,
    /// The view's lines, in this device's clock.
    pub lines: Lines,
    /// What is on the screen and what changed since the turn before, for a shell that speaks
    /// for itself (`lumenna_app::screen`). Whole with every turn, so one need not ask.
    pub described: ScreenView,
    /// What to say, in order.
    pub said: Vec<String>,
    /// Files to save where the person keeps them: a backup, an export.
    pub files: Vec<SaveFile>,
    /// Notifications to show, as the platform shows them.
    pub notices: Vec<Notice>,
    /// Keep Lumenna running in the background, or stop: what the person chose in Settings, for
    /// the shell to do and answer with `BackgroundEvent`.
    pub background: Option<bool>,
    /// What to open outside Lumenna, as the person asked: a meeting's link, a place in the maps.
    pub opening: Vec<Opening>,
    /// Windows to open beside the one that asked, each over a new screen whose first event this is
    /// (`ShellEvent::Window`). Only a shell that opens them is given any (`Abilities::windows`).
    pub windows: Vec<String>,
    /// Counted, from one: each turn draws over the one before.
    pub seq: u32,
}

/// The shell, as the app reaches it.
#[export]
pub trait Shell: Send + Sync {
    /// A turn: draw it, then say it. Called from a thread of the app's own, one turn at a time,
    /// in order.
    fn turn(&self, turn: Turn);
}

/// The app over one profile.
#[export]
pub struct App {
    lumenna: Arc<Lumenna>,
    stack: Arc<Stack<Network>>,
    store: Store,
    network: NetworkHandle,
    outbox: Mutex<mpsc::Sender<Vec<Effect>>>,
    /// What the app has left that the shell has not been handed yet, in batches.
    unsent: Arc<AtomicUsize>,
    /// How this device says times and days.
    clock: Arc<Spoken<Formatted>>,
    /// What this device says it runs, in pairing.
    #[cfg_attr(not(feature = "rpc"), allow(dead_code))]
    platform: String,
}

#[export]
impl App {
    /// Starts the app over `device`'s store: it watches the store, and every turn goes to
    /// `shell`. `platform` is what this device says it runs, in pairing.
    ///
    /// # Errors
    ///
    /// If a thread of the app's cannot be started.
    pub fn new(device: &Device, platform: String, locale: Arc<dyn Locale>, shell: Arc<dyn Shell>) -> Result<App, LumennaError> {
        let lumenna = Arc::clone(&device.lumenna);
        let (store, worker) = Store::new(Arc::clone(&lumenna));
        spawn("lumenna-store", move || futures::executor::block_on(worker.run()))?;
        let network = Network::new(Arc::clone(&lumenna), store.clone(), Reach::Internet, platform.clone());
        let handle = network.handle();
        let stack = Arc::new(stack(&store, network));
        let (outbox, delivering) = mpsc::channel();
        let drawing = Arc::downgrade(&stack);
        let unsent = Arc::new(AtomicUsize::new(0));
        let handed = Arc::clone(&unsent);
        let clock = Arc::new(Spoken(Formatted(locale)));
        let saying = Arc::clone(&clock);
        spawn("lumenna-shell", move || deliver(&delivering, &drawing, &*shell, &handed, &*saying))?;
        let app = App { lumenna, stack, store, network: handle, outbox: Mutex::new(outbox), unsent, clock, platform };
        app.update(lumenna_app::Event::Start);
        Ok(app)
    }

    /// Runs what the person did, on screen 0. Its turns reach the shell as every turn does.
    pub fn send(&self, event: ShellEvent) {
        self.update(event.into());
    }

    /// Runs what the person did on screen `screen`: a window, an Emacs buffer. A screen opens
    /// with the first event on it, over the store as the others have it.
    pub fn send_on(&self, screen: u32, event: ShellEvent) {
        self.update(lumenna_app::Event::On(screen, Box::new(event.into())));
    }

    /// Closes screen `screen`: what it asked for that comes back afterwards goes nowhere. The first (0) is the
    /// app's own, and stays: with nothing open on it, for a new window that is to draw it.
    pub fn close_screen(&self, screen: u32) {
        self.update(lumenna_app::Event::CloseScreen(screen));
    }

    /// What to draw now.
    pub fn view(&self) -> ViewModel {
        self.view_on(0)
    }

    /// What screen `screen` shows now.
    pub fn view_on(&self, screen: u32) -> ViewModel {
        lumenna_app::Views::one(screen, || self.stack.view())
    }

    /// The lines of what to draw now, in this device's clock.
    pub fn lines(&self) -> Lines {
        self.lines_on(0)
    }

    /// The lines of what screen `screen` shows now, in this device's clock.
    pub fn lines_on(&self, screen: u32) -> Lines {
        lines(&self.view_on(screen), &*self.clock)
    }

    /// What is on the screen now, for a shell that speaks for itself: as `Turn::described`, with
    /// no changes, since nothing is being compared.
    pub fn screen_view(&self) -> ScreenView {
        let view = self.view();
        lumenna_app::screen::screen_view(Some(&view), &view, &lines(&view, &*self.clock), &[])
    }

    /// The task form for the task the details of screen `screen` show, as its controls in tab
    /// order, for a shell that opens it itself; none while no task is shown.
    pub fn task_form_on(&self, screen: u32) -> Option<DialogShown> {
        let view = self.view_on(screen);
        lumenna_app::dialog::task_form(&view, &lines(&view, &*self.clock))
    }

    /// Settings page `page` (`SettingsPage::id`) of screen `screen`, as its controls in tab order,
    /// while settings are open there; none otherwise, or for a page this device does not list.
    pub fn settings_page_on(&self, screen: u32, page: String) -> Option<DialogShown> {
        lumenna_app::dialog::settings_page(&self.view_on(screen), &page)
    }

    /// `device`'s key help over what screen `screen` shows (`key_help::key_help`), in sentence
    /// case where `sentence`: its own keys, Home's places, the screen's commands and what the rows
    /// shown offer, each by the keys that press it there.
    pub fn key_help_on(&self, screen: u32, device: KeyDevice, sentence: bool) -> KeyHelp {
        let capitals = if sentence { lumenna_app::Capitals::Sentence } else { lumenna_app::Capitals::Title };
        lumenna_app::key_help::key_help(device, &self.view_on(screen), capitals)
    }

    /// The menu bar of a braille device over what screen `screen` shows (`braille_menu_bar` of its
    /// place, or of Home), holding only what applies now, under the names it has there
    /// (`braille::offered_now`): the row in hand put in hand first, as for a key.
    pub fn braille_menu_bar_on(&self, screen: u32, sentence: bool) -> Vec<LetteredMenu> {
        let view = self.view_on(screen);
        let home = view.home.is_some();
        let bar = braille::menu_bar(view.place.as_ref().filter(|_| !home), home, sentence);
        braille::offered_now(bar, &view)
    }

    /// `bar` (`braille_menu_bar`, `braille_menu_bar_on_row`) holding only what applies now on what
    /// screen `screen` shows, under the names it has there (`braille::offered_now`): for a device
    /// whose bar has the row's own menu first, or that shows a page of its own over the app's place.
    pub fn braille_offered_now(&self, screen: u32, bar: Vec<LetteredMenu>) -> Vec<LetteredMenu> {
        braille::offered_now(bar, &self.view_on(screen))
    }

    /// `braille_offered_now` while the task's details are in front (`braille::offered_in_details`):
    /// the commands are that task's, each sent as `KeyOn(ActingOn::Details, id)`.
    pub fn braille_offered_in_details(&self, screen: u32, bar: Vec<LetteredMenu>) -> Vec<LetteredMenu> {
        braille::offered_in_details(bar, &self.view_on(screen))
    }

    /// What the screens open when the app last ended are now, from the texts [`route_id`] gave, the
    /// first opened first: each place under its name now, up to the first whose record has gone. A
    /// platform that ends an app in the background (Android) opens each in turn, a place with
    /// `Open` and a task with `Details(Show)`, neither of which says anything or moves focus as a
    /// launch does. A store that cannot be read opens none, and the app says why itself.
    pub fn reopened(&self, routes: Vec<String>) -> Vec<Route> {
        self.lumenna.snapshot().map(|(snapshot, _)| lumenna_app::route::reopened(&routes, &snapshot)).unwrap_or_default()
    }

    /// What a widget, complication or tile shows for the next `hours` (at most two days),
    /// worded in this device's clock: the moment now, then one wherever that changes, each
    /// whole, for the platform's widget system to be handed as a timeline.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn glance(&self, hours: u32) -> Result<Vec<GlanceEntry>, LumennaError> {
        Ok(self.lumenna.glance(hours)?.into_iter().map(|moment| lumenna_app::glance::worded(moment, &*self.clock)).collect())
    }
}

impl Drop for App {
    /// What keeps the store open is the network's here; the rest ends as the app does.
    fn drop(&mut self) {
        self.network.close();
    }
}

impl App {
    /// Whether syncing may run now, as `in_front` was last told: what a shell linked as Rust is
    /// tested by, without a network.
    #[must_use]
    pub fn may_sync(&self) -> bool {
        self.network.may_sync()
    }

    fn update(&self, event: lumenna_app::Event) {
        let outbox = self.outbox.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let counting = Arc::clone(&self.unsent);
        // Counted before the app runs, so the app is never still between its answer and the
        // batch it leaves reaching the outbox.
        self.unsent.fetch_add(1, Ordering::SeqCst);
        lumenna_bridge::update(&self.store, &self.stack, event, move |effects| {
            counting.fetch_add(1, Ordering::SeqCst);
            if outbox.send(effects).is_err() {
                counting.fetch_sub(1, Ordering::SeqCst);
            }
        });
        self.unsent.fetch_sub(1, Ordering::SeqCst);
    }
}

#[export]
impl App {
    /// What screen `screen` shows drawn, where it shows a day, a week, a month, a quarter or a year, for a
    /// client that shows it in text (`lumenna_app::sketch`).
    #[cfg(feature = "rpc")]
    pub(crate) fn drawing_on(&self, screen: u32) -> Option<lumenna_records::drawing::Drawing> {
        lumenna_app::drawing_of(screen, || self.stack.view())
    }

    /// Whether the app is still: nothing with the store, and every turn handed to the shell.
    /// A shell's tests wait on it, as a person waits for the screen to settle; a pairing or a
    /// sync under way does not count, since those wait on other devices.
    pub fn is_still(&self) -> bool {
        self.store.busy().is_still() && self.unsent.load(Ordering::SeqCst) == 0
    }

    /// Takes in what changed elsewhere — another process, a sync — or a new minute. The shell
    /// calls this on a timer while it is in front, and when told the store changed.
    pub fn tick(&self) {
        self.store.tick();
    }

    /// What could go at `cursor` (UTF-8 bytes) in a line of `syntax` the shell has open outside
    /// the app's own quick add: a filter. At keystroke rate, so straight from the store.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn complete(&self, text: String, cursor: u32, syntax: Syntax) -> Result<Completions, LumennaError> {
        self.lumenna.complete_text(&text, cursor, syntax)
    }

    /// The app came to the front, or left it: syncing runs only while it is in front. A shell whose
    /// app always runs, and goes on syncing behind the others (a braille reader's `background`
    /// setting), says it is in front still.
    pub fn in_front(&self, in_front: bool) {
        self.network.in_front(in_front);
    }
}

#[cfg(feature = "rpc")]
#[export]
impl App {
    /// Serves the command surface at the profile's address whenever this device's sync runs
    /// here, as the daemon would, so Emacs and the BTSpeak app reach a resident app: `app` is
    /// what a client is told is answering ("Lumenna for Mac"), `device_name` what a pairing
    /// asked for over it calls this device.
    pub fn serve_commands(&self, app: String, device_name: String) {
        let apps = Arc::new(rpc::Apps { platform: self.platform.clone(), keeps_in_sync: None });
        self.network.serve(lumenna_bridge::network::Serving { app, device_name, apps: Some(apps) });
    }
}

/// The keyboard commands every desktop app shares (`lumenna_app::keys`), grouped as their
/// menus are, for a keyboard on Android: each command's keys and its name, in sentence case,
/// so Android binds and lists the keys Windows, GTK and the web do.
#[export]
pub fn keyboard_shortcuts() -> Vec<KeyGroup> {
    lumenna_app::keys::grouped(true)
}

/// Every operation an assistant can do (`lumenna_records::assistant`), each with its names,
/// description, category, parameters and what it does to the store: what Siri's and
/// Shortcuts' App Intents and Gemini's App Functions are declared from and checked against, so
/// they offer what `lum mcp` does, in the same words. Run one with `Device::assist`.
#[export]
pub fn assistant_operations() -> Vec<AssistantOperation> {
    lumenna_records::assistant::operations()
}

/// Every record an assistant hands back and takes (`lumenna_records::assistant::entities`): its
/// name, its fields' titles and what opens one, which App Intents' entities are declared from and
/// checked against.
#[export]
pub fn assistant_entities() -> Vec<AssistantEntity> {
    lumenna_records::assistant::entities()
}

/// The operations another app can set up once and run unattended (`lumenna_records::automation`):
/// Tasker's actions. Every assistant operation but one that asks first, since nobody is there to
/// answer, or one only a proposal just made can fill. Run one with `Device::automate`.
#[export]
pub fn automation_operations() -> Vec<AssistantOperation> {
    lumenna_records::automation::operations()
}

/// What the screen setting up such an action says, beside the operations' own words, of
/// whichever app runs it.
#[export]
pub fn automation_words() -> AutomationWords {
    lumenna_records::automation::words()
}

/// The same, naming the app that asked for the setup and will run the action (`caller`, the
/// name the platform gives it: on Android the calling package's label), in its consent and its
/// variables, so the platform words none of it; empty when it cannot say which app it is.
#[export]
pub fn automation_words_for(caller: String) -> AutomationWords {
    lumenna_records::automation::words_for(Some(&caller))
}

/// The fields that screen asks for the operation `id`: each parameter's label, hint, and the
/// button beside it offering its choices (`Device::automation_choices`).
#[export]
pub fn automation_fields(id: String) -> Vec<AutomationField> {
    lumenna_records::automation::fields(&id)
}

/// The variables the operation `id` gives back when it runs, for the app running it to list.
#[export]
pub fn automation_outputs(id: String) -> Vec<AutomationOutput> {
    lumenna_records::automation::outputs(&id)
}

/// Why what was given to the operation `id` cannot be saved, to show beside Save: something it
/// needs is left empty, or a value that holds no variable is not what its parameter takes. None
/// when it can.
#[export]
pub fn automation_check(id: String, given: Vec<AutomationGiven>) -> Option<String> {
    lumenna_records::automation::check(&id, given).err().map(|refused| refused.message().to_owned())
}

/// The line that sums up an action set up, each value as the person chose it (a task's title),
/// in sentence case where `sentence` is set.
#[export]
pub fn automation_summary(id: String, shown: Vec<AutomationGiven>, sentence: bool) -> String {
    lumenna_records::automation::summary(&id, shown, sentence)
}

/// The link that opens what `launch` does (`lumenna_records::links`), for a widget, which opens its app
/// by one; the app hands it back as `ShellEvent::Launch`.
#[export]
#[must_use]
pub fn launch_link(launch: String) -> String {
    lumenna_records::links::opening(&launch)
}

/// The link that opens quick add on what another app shared, its `title`, `text` and web `address`
/// (`lumenna_records::links`), empty for what the platform gave none of.
#[export]
#[must_use]
pub fn capture_link(title: String, text: String, address: String) -> String {
    lumenna_records::links::capture_link(&title, &text, &address)
}

/// The quick-add line made of what another app shared, for a share menu's own form, which cannot open
/// its app (iOS's).
#[export]
#[must_use]
pub fn captured_line(title: String, text: String, address: String) -> String {
    lumenna_records::links::captured_line(&title, &text, &address)
}

/// What a link opens, as a launch has it, for a platform whose screens follow where a launch goes: none
/// for one that adds, runs or starts a line. The link itself still goes to the app whole.
#[export]
#[must_use]
pub fn link_launch(link: String) -> Option<String> {
    lumenna_records::links::launched(&link)
}

/// The ways into Lumenna from outside it (`lumenna_records::launch`): the icon's shortcuts,
/// the Dock's menu, a Jump List. A platform lists these in this order and these words, and
/// hands the one chosen back as `ShellEvent::Launch`.
#[export]
pub fn launch_shortcuts() -> Vec<LaunchShortcut> {
    lumenna_records::launch::launch_shortcuts()
}

/// The widgets every platform offers (`lumenna_records::glance::widgets`): each one's name and
/// description in the widget picker, and the parts of a glance it shows, in order.
#[export]
pub fn glance_widgets() -> Vec<GlanceWidget> {
    lumenna_records::glance::widgets()
}

/// A screen as text, for a platform to keep while the app is not running and hand back to
/// `App::reopened`.
#[export]
pub fn route_id(route: Route) -> String {
    route.id()
}

/// Whether a window opened to show `shows` (`Turn::windows`) keeps a row in hand, whose details a shell
/// that shows them only once they are opened opens too, where it is a task's (`ViewModel::details`).
#[export]
pub fn window_keeps_row(shows: String) -> bool {
    lumenna_app::windows::keeps_row(&shows)
}

/// The complications a watch offers of the glance (`lumenna_records::glance::watch_complications`):
/// Now, whose line is `GlanceEntry::headline`, and Timer, whose line is `glance_timer_line`.
#[export]
pub fn watch_complications() -> Vec<WatchComplication> {
    lumenna_records::glance::watch_complications()
}

/// The controls every platform that has them offers (`lumenna_records::controls`): Control
/// Center's, Quick Settings tiles, a watch's. The timer's state is `Device::timer_control`, a press
/// `Device::toggle_timer`; New Task is its launch shortcut.
#[export]
pub fn controls() -> Vec<Control> {
    lumenna_records::controls::controls()
}

/// The glance of a day with nothing in it, worded in `locale`'s clock: what a widget shows
/// before a glance has been written for it, the app not yet opened, so that is the core's words
/// too (`lumenna_records::glance::empty`).
#[export]
pub fn glance_empty(locale: Arc<dyn Locale>) -> GlanceEntry {
    lumenna_app::glance::empty(&Spoken(Formatted(locale)))
}

/// What an app or a widget says when its store would not open, the error's own sentence after
/// it (`lumenna_records::words::store_unopened`); an empty `reason` leaves it out.
#[export]
pub fn store_unopened(reason: String) -> String {
    lumenna_records::words::store_unopened(&reason)
}

/// A glance (`App::glance`, `Device::glance`) as the file an app hands its widgets, which run
/// apart from it: on Apple's platforms, written into the App Group container. JSON in the
/// entries' own shape, so the file and the records cannot drift apart.
#[export]
pub fn glance_file(entries: Vec<GlanceEntry>) -> String {
    serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_owned())
}

/// The glance in a file `glance_file` wrote, for a widget that links the core.
///
/// # Errors
///
/// If `contents` is not a glance: a file cut short, or written by a build whose glance was
/// shaped otherwise.
#[export]
pub fn glance_from_file(contents: String) -> Result<Vec<GlanceEntry>, LumennaError> {
    serde_json::from_str(&contents).map_err(|error| LumennaError::new(error.to_string()))
}

/// The timer's control (`Device::timer_control`) as the file an app hands a control that cannot
/// reach its store: the Mac's direct download, whose Control Center control is sandboxed away from
/// it. JSON in the record's own shape, as the glance's file is.
#[export]
pub fn timer_control_file(control: TimerControl) -> String {
    serde_json::to_string(&control).unwrap_or_default()
}

/// The timer's control in a file `timer_control_file` wrote.
///
/// # Errors
///
/// If `contents` is not one: a file cut short, or written by a build whose control was shaped
/// otherwise.
#[export]
pub fn timer_control_from_file(contents: String) -> Result<TimerControl, LumennaError> {
    serde_json::from_str(&contents).map_err(|error| LumennaError::new(error.to_string()))
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> Result<(), LumennaError> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(run)
        .map(|_| ())
        .map_err(|error| LumennaError::new(error.to_string()))
}

/// What a batch left one screen, each as [`Turn`] has it.
#[derive(Default)]
struct Left {
    /// What it heard: whether each is a heading, and its words.
    heard: Vec<(bool, String)>,
    files: Vec<SaveFile>,
    notices: Vec<Notice>,
    /// Keeping Lumenna running in the background, as last asked.
    background: Option<bool>,
    /// What of `heard` was a refusal.
    refusals: Vec<String>,
    opening: Vec<Opening>,
    windows: Vec<String>,
}

/// Hands the shell a turn for whatever the app has left, until the app is gone: one per screen
/// that has something new, a view it has not drawn or something to say or save. What arrived
/// together goes as one turn, so a burst of answers draws each screen once.
///
/// It holds the app only while it draws: an app the shell has let go of ends with its store's
/// thread and this one, and nothing more is drawn.
fn deliver(outbox: &mpsc::Receiver<Vec<Effect>>, stack: &Weak<Stack<Network>>, shell: &dyn Shell, unsent: &AtomicUsize, clock: &dyn Clock) {
    let mut seq = 0;
    // What each screen was last handed, so one a batch left as it was is not drawn again.
    let mut drawn: BTreeMap<u32, ViewModel> = BTreeMap::new();
    while let Ok(first) = outbox.recv() {
        let mut effects = first;
        let mut batches = 1;
        while let Ok(more) = outbox.try_recv() {
            effects.extend(more);
            batches += 1;
        }
        let Some(app) = stack.upgrade() else { return };
        let mut views = app.view().0;
        drop(app);
        drawn.retain(|screen, _| views.contains_key(screen));
        let mut left: BTreeMap<u32, Left> = BTreeMap::new();
        let mut draw = false;
        for effect in effects {
            match effect {
                Effect::Render(_) => draw = true,
                Effect::Announce(request) => {
                    let said = request.operation;
                    let entry = left.entry(said.screen).or_default();
                    if said.refusal {
                        entry.refusals.push(said.text.clone());
                    }
                    entry.heard.push((said.heading, said.text));
                }
                Effect::Save(request) => left.entry(request.operation.screen).or_default().files.push(request.operation),
                // The device's, shown once: with the first screen's turn.
                Effect::Notify(request) => {
                    let first = views.keys().next().copied().unwrap_or(0);
                    left.entry(first).or_default().notices.push(request.operation);
                }
                Effect::Background(request) => left.entry(request.operation.screen).or_default().background = Some(request.operation.on),
                Effect::Open(request) => left.entry(request.operation.screen).or_default().opening.push(request.operation),
                Effect::Window(request) => left.entry(request.operation.screen).or_default().windows.push(request.operation.shows),
                Effect::Watch(_) | Effect::Host(_) | Effect::Network(_) => {}
            }
        }
        if draw {
            for (screen, view) in &views {
                if drawn.get(screen) != Some(view) {
                    left.entry(*screen).or_default();
                }
            }
        }
        // What a window that has closed meanwhile had asked for goes nowhere, as its answers do.
        left.retain(|screen, left| views.contains_key(screen) || !left.notices.is_empty());
        for (screen, Left { heard, files, notices, background, refusals, opening, windows }) in left {
            let view = views.remove(&screen).unwrap_or_default();
            // "<day>. <summary>", for a day newly shown.
            let said = heard
                .into_iter()
                .map(|(heading, text)| match (&view.day, heading) {
                    (Some(day), true) => speech::summary(&day.date, &text, clock),
                    _ => text,
                })
                .collect();
            seq += 1;
            let lines = lines(&view, clock);
            let described = lumenna_app::screen::screen_view(drawn.get(&screen), &view, &lines, &refusals);
            drawn.insert(screen, view.clone());
            shell.turn(Turn { screen, lines, described, view, said, files, notices, background, opening, windows, seq });
        }
        // Handed on: the shell counts it from here until it is drawn.
        unsent.fetch_sub(batches, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use lumenna_app::glance::worded;
    use lumenna_records::glance::GlanceMoment;

    use super::*;

    struct TwentyFour;

    impl Clock for TwentyFour {
        fn time(&self, clock: &str) -> String {
            clock.to_owned()
        }

        fn day(&self, iso: &str) -> String {
            iso.to_owned()
        }
    }

    struct Plain;

    impl Locale for Plain {
        fn time(&self, hour: i8, minute: i8) -> String {
            format!("{hour:02}:{minute:02}")
        }

        fn date(&self, year: i16, month: i8, day: i8, _with_year: bool) -> String {
            format!("{year}-{month:02}-{day:02}")
        }
    }

    struct Quiet;

    impl Shell for Quiet {
        fn turn(&self, _turn: Turn) {}
    }

    #[test]
    fn dropping_an_app_releases_its_shell_its_locale_and_its_store() {
        let directory = std::env::temp_dir().join(format!("lumenna-ffi-drop-{}", std::process::id()));
        let device = Device::new(directory.to_str().unwrap().to_owned()).unwrap();
        let (locale, shell) = (Arc::new(Plain), Arc::new(Quiet));
        let (locale_held, shell_held, store_held) = (Arc::downgrade(&locale), Arc::downgrade(&shell), Arc::downgrade(&device.lumenna));
        let app = App::new(&device, "test".to_owned(), locale, shell).unwrap();
        app.send(ShellEvent::QuickAdd("Buy milk".to_owned()));
        drop(app);
        drop(device);
        let started = std::time::Instant::now();
        let held = || (shell_held.strong_count(), locale_held.strong_count(), store_held.strong_count());
        while held() != (0, 0, 0) {
            assert!(started.elapsed() < std::time::Duration::from_secs(10), "still held: {:?}", held());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // What was sent before it went is in the store.
        let device = Device::new(directory.to_str().unwrap().to_owned()).unwrap();
        assert_eq!(device.lumenna.list_tasks("").unwrap().rows.len(), 1);
        drop(device);
        let _ = std::fs::remove_dir_all(&directory);
    }

    /// Holds its first turn until let go of, and keeps which screens it was handed.
    struct Slow(std::sync::Mutex<mpsc::Receiver<()>>, std::sync::Mutex<Vec<u32>>);

    impl Shell for Slow {
        fn turn(&self, turn: Turn) {
            let mut turns = self.1.lock().unwrap();
            turns.push(turn.screen);
            let first = turns.len() == 1;
            drop(turns);
            if first {
                self.0.lock().unwrap().recv().unwrap();
            }
        }
    }

    #[test]
    fn what_a_closed_window_had_been_told_draws_nothing() {
        let directory = std::env::temp_dir().join(format!("lumenna-ffi-closed-{}", std::process::id()));
        let device = Device::new(directory.to_str().unwrap().to_owned()).unwrap();
        let (go, held) = mpsc::channel();
        let shell = Arc::new(Slow(std::sync::Mutex::new(held), std::sync::Mutex::default()));
        let app = App::new(&device, "test".to_owned(), Arc::new(Plain), shell.clone()).unwrap();
        let until = |done: &dyn Fn() -> bool| {
            let started = std::time::Instant::now();
            while !done() {
                assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", shell.1.lock().unwrap());
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        app.send(ShellEvent::Open(lumenna_records::places::Place::Tasks));
        until(&|| !shell.1.lock().unwrap().is_empty());
        app.send_on(1, ShellEvent::KeyOn(lumenna_app::ActingOn::Row("gone".to_owned()), "open".to_owned()));
        app.close_screen(1);
        go.send(()).unwrap();
        until(&|| app.is_still());
        let handed = shell.1.lock().unwrap().clone();
        assert!(!handed.contains(&1), "{handed:?}");
        drop((app, device));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_timer_control_file_reads_back_as_the_control_written() {
        let control = TimerControl {
            running: true,
            detail: "Essay".to_owned(),
            action: "Stop Timer".to_owned(),
            action_sentence: "Stop timer".to_owned(),
            enabled: true,
            timer: None,
        };
        assert_eq!(timer_control_from_file(timer_control_file(control.clone())).unwrap(), control);
        assert!(timer_control_from_file("{\"running\":tr".to_owned()).is_err());
    }

    #[test]
    fn a_glance_file_reads_back_as_the_entries_written() {
        let moment = GlanceMoment {
            at: "2026-10-25T09:30:00Z".to_owned(),
            date: "2026-10-25".to_owned(),
            all_day: vec!["Holiday".to_owned()],
            current: None,
            next: None,
            timer: None,
            tasks: Vec::new(),
            due: 2,
            overdue: 1,
            blocks_left: 0,
            energy: String::new(),
        };
        let entries = vec![worded(moment, &TwentyFour)];
        assert_eq!(glance_from_file(glance_file(entries.clone())).unwrap(), entries);
        assert!(glance_from_file("[{\"cut".to_owned()).is_err());
    }
}
