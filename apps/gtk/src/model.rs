//! The app itself (`crates/app`, through `lumenna-ffi`), over this device's store: what the
//! screens draw, and where they send what the person does.
//!
//! What is in hand, what is folded, which question is open and what to say are the app's; a
//! screen draws `view` with `lines` and sends events, and decides none of them. Every turn the
//! app leaves comes in on a thread of the app's own and is handed to GTK's main thread, in
//! order (`window::take`): drawn, then said.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gtk::glib;
use lumenna_app::lines::Lines;
use lumenna_app::words::ThisDevice;
use lumenna_app::{Abilities, Capitals, ViewModel};
use lumenna_ffi::{App, Device, Shell, ShellEvent, Turn};
use lumenna_records::LumennaError;
use lumenna_records::calendar_accounts::ComesBack;
use lumenna_records::maps::Maps;
use lumenna_records::places::Place;

/// One screen of the app over this device's store, and what it last left to draw there.
pub struct Model {
    /// The store, for what runs without the screens: reminders, backups.
    pub device: Arc<Device>,
    app: Rc<App>,
    /// Which of the app's screens this is: 0, the first window's, or one opened beside it.
    pub screen: u32,
    /// Whether its window has closed: an event sent after that would open its screen again.
    closed: Cell<bool>,
    view: RefCell<ViewModel>,
    lines: RefCell<Lines>,
    seq: Cell<u32>,
}

impl Model {
    /// Starts the app over the profile in `directory`, saying in pairing that it runs Linux, and
    /// whether it opens at sign-in (`autostart`).
    pub fn open(directory: &std::path::Path, clock: &crate::clock::Locale, autostart: &crate::autostart::Autostart) -> Result<Self, LumennaError> {
        let device = Arc::new(Device::new(directory.display().to_string())?);
        // Before the app starts, so its settings list them.
        device.run_hooks_by(Arc::new(crate::hooks::Desktop));
        let app = App::new(&device, "linux".to_owned(), Arc::new(clock.formats()), Arc::new(Relay))?;
        let view = app.view();
        let lines = app.lines();
        app.send(ShellEvent::Clock(clock.style()));
        // Title Case, as GNOME writes buttons and menus.
        app.send(ShellEvent::Capitals(Capitals::Title));
        app.send(ShellEvent::PairingAs { called: crate::words().this_device.clone(), nearby: true });
        // A block's place opens in GNOME Maps, else in the browser.
        let kept = crate::device_data::DeviceData::new();
        let (calendars, contacts) = kept.as_ref().map_or((false, false), |kept| (kept.has_calendars(), kept.has_contacts()));
        app.send(ShellEvent::Abilities(Abilities { maps: Maps::Gnome, links: true, calendars, contacts, draws: true, prints: true, browser: ComesBack::ToAPort, ..Abilities::default() }));
        if let Some(kept) = kept {
            kept.follow(&device);
            device.read_apps_with(Arc::new(kept));
        }
        // Opening at sign-in, in the background, and whether it does: the app's setting to offer.
        app.send(autostart.offered());
        app.send(ShellEvent::PlanFrom(crate::clock::pinned_now()));
        Ok(Self { device, app: Rc::new(app), screen: 0, closed: Cell::new(false), view: RefCell::new(view), lines: RefCell::new(lines), seq: Cell::new(0) })
    }

    /// Another screen of the same app, for a window beside this one, on `place`.
    pub fn beside(&self, place: &Place) -> Self {
        thread_local! {
            /// The screens made so far: a number is never used again, so a turn still on its way for a
            /// window that closed is drawn by none.
            static MADE: Cell<u32> = const { Cell::new(0) };
        }
        let screen = MADE.get() + 1;
        MADE.set(screen);
        // A screen opens with the first event on it.
        self.app.send_on(screen, ShellEvent::Open(place.clone()));
        let (view, lines) = (self.app.view_on(screen), self.app.lines_on(screen));
        Self { device: Arc::clone(&self.device), app: Rc::clone(&self.app), screen, closed: Cell::new(false), view: RefCell::new(view), lines: RefCell::new(lines), seq: Cell::new(0) }
    }

    /// Its window is gone, and the screen with whatever was open there.
    pub fn close(&self) {
        self.closed.set(true);
        self.app.close_screen(self.screen);
        self.view.replace(ViewModel::default());
        self.lines.replace(Lines::default());
    }

    /// Whether its window has gone.
    pub fn is_closed(&self) -> bool {
        self.closed.get()
    }

    /// Sends what the person did.
    pub fn send(&self, event: ShellEvent) {
        if !self.closed.get() {
            self.app.send_on(self.screen, event);
        }
    }

    /// What to draw: the view model as the last turn left it.
    pub fn view(&self) -> std::cell::Ref<'_, ViewModel> {
        self.view.borrow()
    }

    /// The view's lines, in this desktop's clock.
    pub fn lines(&self) -> std::cell::Ref<'_, Lines> {
        self.lines.borrow()
    }

    /// The view as the app holds it this moment, ahead of any turn still on its way: for what
    /// must not act on a turn made before the person's last answer.
    pub fn current(&self) -> (ViewModel, Lines) {
        (self.app.view_on(self.screen), self.app.lines_on(self.screen))
    }

    /// Whether the app is still: nothing with the store, and every turn handed over.
    pub fn is_still(&self) -> bool {
        self.app.is_still()
    }

    /// Serves the command surface at the profile's address whenever this device's sync runs
    /// here, as the daemon would, so Emacs and the BTSpeak app reach the resident app.
    pub fn serve_commands(&self) {
        let name = lumenna_app::words::device_named(&glib::host_name(), ThisDevice::Computer);
        self.app.serve_commands(lumenna_app::words::lumenna_for("Linux"), name);
    }

    /// Takes the automatic backup if one is due, off the main thread, and says so only if it
    /// failed.
    pub fn back_up_if_due(&self) {
        let device = Arc::clone(&self.device);
        std::thread::spawn(move || {
            if let Err(error) = device.back_up_if_due() {
                let said = lumenna_records::words::backup_failed(error.message());
                glib::MainContext::default().invoke(move || {
                    if let Some(app) = crate::window::app() {
                        app.say(&said);
                    }
                });
            }
        });
    }

    /// Takes a backup now, off the main thread, and hands what it did to `done` back on it:
    /// a backup saves every document whole, too long for the window to wait on.
    pub fn back_up(&self, done: impl FnOnce(Result<lumenna_records::BackupDone, LumennaError>) + 'static) {
        let device = Arc::clone(&self.device);
        glib::spawn_future_local(crate::windows::kept(async move { done(crate::off_main(move || device.backup()).await) }));
    }

    /// Whether the app keeps the device in sync: it does only while in front.
    pub fn in_front(&self, in_front: bool) {
        self.app.in_front(in_front);
    }

    /// Takes in a change made elsewhere, or a new minute.
    pub fn tick(&self) {
        self.app.tick();
    }

    /// What could go at `cursor` (UTF-8 bytes) in a line of `syntax` outside the app's own
    /// quick add: the filter. At keystroke rate, so straight from the store.
    pub fn complete(&self, text: String, cursor: u32, syntax: lumenna_records::Syntax) -> Result<lumenna_records::Completions, LumennaError> {
        self.app.complete(text, cursor, syntax)
    }

    /// Takes a turn, unless a later one is already in: whether to draw it.
    pub fn take(&self, turn: &Turn) -> bool {
        if turn.seq <= self.seq.get() {
            return false;
        }
        self.seq.set(turn.seq);
        *self.view.borrow_mut() = turn.view.clone();
        *self.lines.borrow_mut() = turn.lines.clone();
        true
    }

    /// What running one of a row's actions sends: the action in short, and the row it is on,
    /// which the app puts in hand and runs its own of.
    pub fn act_on(&self, on: lumenna_app::ActingOn, offered: lumenna_app::Offered) {
        self.send(ShellEvent::ActOn(on, offered));
    }
}

/// The app's turns, from its own thread onto GTK's main one, in order.
struct Relay;

impl Shell for Relay {
    fn turn(&self, turn: Turn) {
        glib::MainContext::default().invoke(move || crate::window::take(turn));
    }
}
