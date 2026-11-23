//! The app over this reader's store, and what it last left to draw.
//!
//! Every turn the app leaves comes in on a thread of the app's own and is handed to bread-ui's
//! thread through its `Sender`, in order; the screens read the view again after it, as after
//! everything that happens.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use bread_ui::{Ctx, Sender};
use lumenna_app::lines::Lines;
use lumenna_app::screen::ScreenView;
use lumenna_app::words::{ShellWords, ThisDevice};
use lumenna_app::{Capitals, ViewModel};
use lumenna_ffi::{App, Device, Shell, ShellEvent, Turn};
use lumenna_records::proposals::TimeStyle;

/// What this device says it runs, in pairing.
const PLATFORM: &str = "bread";

/// The app, and the turn the screens draw.
pub struct Lumenna {
    pub app: App,
    /// The store, for what runs without the screens: reminders, backups.
    #[allow(dead_code)]
    pub device: Arc<Device>,
    relay: Arc<Relay>,
    pub view: ViewModel,
    pub lines: Lines,
    pub described: ScreenView,
    seq: u32,
    /// The view's `landing` last followed: the app moved the row in hand when it rises.
    landing: u32,
    /// Every fixed word the screens show, in sentence case.
    pub words: ShellWords,
    /// A place the app showed, over Home: until it is, Home's last place is no move of its own.
    pub awaiting_home: bool,
    /// Whether the place screen is up over Home.
    pub place_shown: bool,
}

impl Lumenna {
    /// Opens the store in `directory` and starts the app over it; its turns wait until the
    /// screens are up to take them ([`Lumenna::attach`]).
    pub fn open(directory: &Path) -> Result<Self, String> {
        let device = Arc::new(Device::new(directory.display().to_string()).map_err(|e| e.to_string())?);
        let relay = Arc::new(Relay::default());
        let clock = crate::clock::Clock { style: TimeStyle::TwelveHour };
        let app = App::new(&device, PLATFORM.to_owned(), Arc::new(clock), relay.clone()).map_err(|e| e.to_string())?;
        // Sentence case, as the readers' own menus write theirs: a capital costs a cell.
        let capitals = Capitals::Sentence;
        let words = lumenna_app::words::shell_words(capitals, ThisDevice::Device);
        app.send(ShellEvent::Clock(TimeStyle::TwelveHour));
        app.send(ShellEvent::Capitals(capitals));
        app.send(ShellEvent::PairingAs { called: words.this_device.clone(), nearby: true });
        app.send(ShellEvent::PlanFrom(None));
        let view = app.view();
        let lines = app.lines();
        let described = app.screen_view();
        Ok(Self { app, device, relay, view, lines, described, seq: 0, landing: 0, words, awaiting_home: true, place_shown: false })
    }

    /// The screens are up: turns go to them from now on, those already left first.
    pub fn attach(&mut self, sender: Sender<Lumenna>) {
        let waiting = {
            let mut relay = self.relay.0.lock().unwrap_or_else(PoisonError::into_inner);
            relay.sender = Some(sender);
            std::mem::take(&mut relay.waiting)
        };
        for turn in waiting {
            self.relay.deliver(turn);
        }
    }

    /// Sends what the person did.
    pub fn send(&self, event: ShellEvent) {
        self.app.send(event);
    }

    /// Takes a turn, unless a later one is already in: the screens read the view again after it.
    pub fn take(&mut self, turn: Turn, ui: &mut Ctx<Lumenna>) {
        if turn.seq <= self.seq {
            return;
        }
        self.seq = turn.seq;
        self.view = turn.view;
        self.lines = turn.lines;
        self.described = turn.described;
        self.follow(ui);
        if self.view.landing != self.landing {
            self.landing = self.view.landing;
            if let Some(key) = self.held() {
                ui.land(key);
            }
        }
        if !turn.said.is_empty() {
            ui.say_after(turn.said.join(" "));
        }
    }

    /// The row in hand on the screen shown: Home's is the sidebar's.
    fn held(&self) -> Option<String> {
        if self.view.home.is_some() { self.view.sidebar_held.focus.clone() } else { self.view.focus.clone() }
    }

    /// The app's own moves between Home and a place: a place Home opened is shown over it.
    fn follow(&mut self, ui: &mut Ctx<Lumenna>) {
        if self.view.home.is_some() {
            self.awaiting_home = false;
        } else if !self.awaiting_home && !self.place_shown && self.view.place.is_some() {
            self.place_shown = true;
            ui.push(crate::place::PlaceScreen);
        }
    }
}

/// The app's turns, from its own thread onto bread-ui's, in order; kept until the screens are up.
#[derive(Default)]
struct Relay(Mutex<Relaying>);

#[derive(Default)]
struct Relaying {
    sender: Option<Sender<Lumenna>>,
    waiting: Vec<Turn>,
}

impl Relay {
    fn deliver(&self, turn: Turn) {
        let mut relay = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match &relay.sender {
            Some(sender) => sender.send(move |lumenna: &mut Lumenna, ui| lumenna.take(turn, ui)),
            None => relay.waiting.push(turn),
        }
    }
}

impl Shell for Relay {
    fn turn(&self, turn: Turn) {
        self.deliver(turn);
    }
}
