//! The app over this reader's store, and what it last left to draw.
//!
//! Every turn the app leaves comes in on a thread of the app's own and is handed to bread-ui's
//! thread through its `Sender`, in order; the screens read the view again after it, as after
//! everything that happens.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bread_ui::{Ctx, Feedback, FormKey, Item, Notice, ScreenKey, Sender};
use lumenna_app::dialog::DialogShown;
use lumenna_app::lines::Lines;
use lumenna_app::screen::{ScreenChange, ScreenView, said_together};
use lumenna_app::words::{ShellWords, ThisDevice};
use lumenna_app::{Abilities, Capitals, DetailsEvent, HeldView, Side, ViewModel};
use lumenna_ffi::{App, Device, Hands, Shell, ShellEvent, Turn};
use lumenna_records::hooks::{HookAbilities, HookPrograms};
use lumenna_records::proposals::TimeStyle;

/// What this device says it runs, in pairing.
const PLATFORM: &str = "bread";

/// How long what the app says stays on the display, unless a key takes it away first.
pub const MESSAGE_TIME: Duration = Duration::from_secs(4);

/// A list of the app's as a screen shows it, whose row in hand is the app's too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum List {
    /// The place's, the main list.
    Place,
    /// One beside it: Home's places, a reminder list, the devices, the reminders due.
    Side(Side),
}

/// A list's row in hand as this last had it.
#[derive(Default)]
struct Followed {
    /// The count of landings followed; none for a list newly shown, which opens on its row in hand.
    landing: Option<u32>,
    focus: Option<String>,
    /// Whether the person is on a row of this app's own instead, under the list's (Home's Undo).
    own: bool,
}

/// The app, and the turn the screens draw.
pub struct Lumenna {
    pub app: App,
    /// The store, for what runs without the screens: reminders, backups.
    pub device: Arc<Device>,
    relay: Arc<Relay>,
    /// The clock the lines are worded in, and which it is.
    clock: Arc<crate::clock::Clock>,
    style: TimeStyle,
    pub view: ViewModel,
    pub lines: Lines,
    pub described: ScreenView,
    seq: u32,
    /// The list on the screen in front, if it shows one of the app's.
    front: Option<List>,
    /// Each list shown, as its row in hand was last followed.
    followed: HashMap<List, Followed>,
    /// The rows last drawn, by key.
    drawn: RefCell<Vec<String>>,
    /// Every fixed word the screens show, in sentence case.
    pub words: ShellWords,
    /// A place the app showed, over Home: until it is, Home's last place is no move of its own.
    pub awaiting_home: bool,
    /// Whether the place screen is up over Home.
    pub place_shown: bool,
    /// The dialog the reader is asking now, by the core's id: none is asked over it.
    pub asking: Option<String>,
    /// The dialog last answered, until the app closes it: asked again only once refused.
    answered: Option<String>,
    /// The live form asking it, when it is one (`dialogs`).
    pub live: Option<FormKey>,
    /// What the live form's fields hold that the app has not described yet, by control key: the
    /// app's value it changed from, and what it holds now.
    pub held: HashMap<String, (String, String)>,
    /// The first screen over Home, which going Home closes with all above it.
    pub over_home: Option<ScreenKey>,
    /// How many settings screens are up: settings close as the last goes.
    pub settings_open: u32,
    /// Whether the proposal and a reminder list are shown.
    pub proposal_shown: bool,
    pub reminders_shown: bool,
    /// The question about pairing's words last asked, by its number: each is asked once.
    pub words_asked: Option<u32>,
    /// The form asking it, while it is up.
    pub words_form: Option<(u32, FormKey)>,
    /// How many devices screens are up.
    pub devices_open: u32,
    /// Reminders due already shown, by id.
    pub notified: Vec<String>,
    /// The questions a reminder due asked that are not answered yet.
    pub questions: Vec<crate::due::Question>,
    /// How many have been asked.
    pub questions_asked: u32,
    /// What a reminder dismissed at its question will have the app say.
    pub dismissing: Option<String>,
    /// What the app said while another was in front, for when this one next is.
    unsaid: Vec<String>,
    /// When reminders were last looked for.
    pub looked: jiff::Timestamp,
    /// How many times they have been.
    pub looks: u32,
    /// This app's activity, which a reminder's answer brings to the front.
    pub activity: i32,
    /// What was sent, for a test to see: a pairing's answer shows nowhere else.
    #[cfg(test)]
    pub sent: RefCell<Vec<ShellEvent>>,
}

impl Lumenna {
    /// Opens the store in `directory` and starts the app over it; its turns wait until the
    /// screens are up to take them ([`Lumenna::attach`]).
    pub fn open(directory: &Path, activity: i32) -> Result<Self, String> {
        let device = Arc::new(Device::new(directory.display().to_string()).map_err(|e| e.to_string())?);
        let relay = Arc::new(Relay::default());
        let clock = Arc::new(crate::clock::Clock::default());
        let style = crate::clock::setting(&device);
        clock.set(style);
        // Before the app starts, so its settings list them. They run whatever is in front, as reminders do.
        device.run_hooks_by(Arc::new(Hooks(Arc::clone(&relay))));
        let app = App::new(&device, PLATFORM.to_owned(), clock.clone(), relay.clone()).map_err(|e| e.to_string())?;
        // Sentence case, as the readers' own menus write theirs: a capital costs a cell.
        let capitals = Capitals::Sentence;
        let words = lumenna_app::words::shell_words(capitals, ThisDevice::BrailleReader);
        app.send(ShellEvent::ClockSetting(style));
        app.send(ShellEvent::Capitals(capitals));
        app.send(ShellEvent::PairingAs { called: words.this_device.clone(), nearby: true });
        // It saves and picks files in the reader's own storages, keeps backups in a folder there, and
        // has its About on Home.
        app.send(ShellEvent::Abilities(Abilities { files: true, backup_folder: true, own_about: true, ..Abilities::default() }));
        let view = app.view();
        let lines = app.lines();
        let described = app.screen_view();
        Ok(Self {
            app,
            device,
            relay,
            clock,
            style,
            view,
            lines,
            described,
            seq: 0,
            front: None,
            followed: HashMap::new(),
            drawn: RefCell::default(),
            words,
            awaiting_home: true,
            place_shown: false,
            asking: None,
            answered: None,
            live: None,
            held: HashMap::new(),
            over_home: None,
            settings_open: 0,
            proposal_shown: false,
            reminders_shown: false,
            words_asked: None,
            words_form: None,
            devices_open: 0,
            notified: Vec::new(),
            questions: Vec::new(),
            questions_asked: 0,
            dismissing: None,
            unsaid: Vec::new(),
            looked: jiff::Timestamp::now(),
            looks: 0,
            activity,
            #[cfg(test)]
            sent: RefCell::default(),
        })
    }

    /// The screens are up: turns go to them from now on, those already left first.
    pub fn attach(&mut self, sender: Sender<Lumenna>) {
        let waiting = {
            let mut relay = self.relay.0.lock().unwrap_or_else(PoisonError::into_inner);
            relay.sender = Some(sender);
            std::mem::take(&mut relay.waiting)
        };
        for then in waiting {
            self.relay.give(then);
        }
    }

    /// Sends what the person did.
    pub fn send(&self, event: ShellEvent) {
        #[cfg(test)]
        self.sent.borrow_mut().push(event.clone());
        self.app.send(event);
    }

    /// Takes a turn, unless a later one is already in: the screens read the view again after it.
    pub fn take(&mut self, turn: Turn, ui: &mut Ctx<Lumenna>) {
        if turn.seq <= self.seq {
            return;
        }
        self.seq = turn.seq;
        crate::log::log(format!(
            "turn {} home={} place={:?} asking={:?} dialog={:?} changes={:?} said={:?}",
            turn.seq,
            turn.view.home.is_some(),
            turn.view.place,
            turn.view.asking.as_ref().map(|a| (a.number, format!("{:?}", a.question).chars().take(40).collect::<String>())),
            turn.described.dialog.as_ref().map(|d| (d.id.clone(), d.controls.len())),
            turn.described.changes.len(),
            turn.said
        ));
        let refused = turn.view.refusals != self.view.refusals;
        let settings = self.view.settings.is_none() && turn.view.settings.is_some();
        self.view = turn.view;
        self.lines = turn.lines;
        self.described = turn.described;
        if self.described.dialog.is_none() && self.view.focus.is_none() && self.view.details.is_some() {
            // The task whose form was open last, moved out of the list since: shown nowhere on a
            // reader, so no command of the menu's is about it.
            self.send(ShellEvent::Details(DetailsEvent::Close));
        }
        self.follow(ui);
        self.follow_clock();
        crate::opened::follow(self, ui);
        if settings && self.settings_open == 0 {
            // Opened by the app: by its letter on Home.
            crate::settings::open(self, ui);
        }
        crate::devices::ask_words(self, ui);
        crate::due::notify(self, ui);
        if let Some(on) = turn.background {
            crate::background::chosen(self, ui, on);
        }
        for file in turn.files {
            crate::files::save(ui, file);
        }
        // The firmware has no browser and no maps to give an address to: what it is, in the viewer,
        // to be read a letter at a time and typed on a device that has.
        for opening in turn.opening {
            ui.document(opening.unopened);
        }
        self.land(ui);
        let reasons: Vec<String> = self
            .described
            .changes
            .iter()
            .filter_map(|change| match change {
                ScreenChange::Refused { reason, said: false } => Some(reason.clone()),
                _ => None,
            })
            .collect();
        // A reminder due is asked, or its summary shown, as a notification (`due::notify`): not said
        // a second time over it.
        let given: Vec<&str> = turn.notices.iter().map(|notice| notice.text.as_str()).collect();
        let mut said: Vec<String> = turn.said.into_iter().filter(|text| !given.contains(&text.as_str())).chain(reasons).collect();
        if !ui.foreground() {
            // Nothing is said or shown over the app in front, a reminder due apart: kept until
            // Lumenna is, each sentence once. That a reminder was dismissed, at its question over
            // that app, is no news by then.
            said.retain(|text| self.dismissing.as_ref() != Some(text) && !self.unsaid.contains(text));
            self.unsaid.append(&mut said);
        }
        let asking = self.asking.is_some();
        self.ask(ui, refused);
        self.tell(ui, &said, asking);
    }

    /// What the app said while another was in front, said now that this one is.
    pub fn say_unsaid(&mut self, ui: &mut Ctx<Lumenna>) {
        let said = std::mem::take(&mut self.unsaid);
        self.tell(ui, &said, false);
    }

    /// Says what the app said, `asking` being whether a dialog was asked before it did.
    fn tell(&self, ui: &mut Ctx<Lumenna>, said: &[String], asking: bool) {
        let said = said_together(&said.iter().map(String::as_str).collect::<Vec<_>>());
        if said.is_empty() {
            return;
        }
        // On the display for a while, as the readers' own messages are, unless a dialog now asks:
        // then it is said ahead of it, and the dialog keeps the display. A live form keeps the
        // display while it asks, and is said first (the refusal is among its lines).
        crate::log::log(format!("said asking_before={asking} asking_now={:?} live={:?}", self.asking, self.live));
        if self.live.is_some() {
            ui.say_after(said);
        } else if !asking && self.asking.is_some() {
            ui.say(said);
        } else {
            ui.message(said, Some(MESSAGE_TIME));
        }
    }

    /// The clock setting followed as it changes, while settings are open: what is shown is worded
    /// again in it.
    fn follow_clock(&mut self) {
        if self.view.settings.is_none() {
            return;
        }
        let style = crate::clock::setting(&self.device);
        if style != self.style {
            self.style = style;
            self.clock.set(style);
            self.send(ShellEvent::ClockSetting(style));
        }
    }

    /// The screen of `list` came to the front: its row in hand is `at`, else the app's.
    pub fn show(&mut self, ui: &mut Ctx<Lumenna>, list: List, at: Option<String>) {
        self.front = Some(list);
        if let Some(key) = at {
            let landing = self.held(list).landing;
            *self.followed.entry(list).or_default() = Followed { landing: Some(landing), focus: Some(key.clone()), own: false };
            ui.land(key);
        } else {
            self.land(ui);
        }
    }

    /// The screen of `list` closed: opened again, it opens on the row in hand.
    pub fn left(&mut self, list: List) {
        self.followed.remove(&list);
    }

    /// The person moved to the row `key` of `list`, or to one of this app's own under it (none).
    pub fn moved(&mut self, list: List, key: Option<&str>) {
        let followed = self.followed.entry(list).or_default();
        followed.own = key.is_none();
        let Some(key) = key.map(str::to_owned) else { return };
        followed.focus = Some(key.clone());
        self.send(match list {
            List::Place => ShellEvent::Focus(key),
            List::Side(side) => ShellEvent::Hold(side, key),
        });
    }

    /// The rows of the screen in front, as they are drawn.
    pub fn drawing(&self, items: &[Item<Lumenna>]) {
        *self.drawn.borrow_mut() = items.iter().map(|item| item.key.clone()).collect();
    }

    /// `list`'s row in hand, as the app has it.
    fn held(&self, list: List) -> HeldView {
        match list {
            List::Place => HeldView { focus: self.view.focus.clone(), landing: self.view.landing },
            List::Side(Side::Sidebar) => self.view.sidebar_held.clone(),
            List::Side(Side::Reminders) => self.view.reminders_held.clone(),
            List::Side(Side::Devices) => self.view.devices_held.clone(),
            List::Side(Side::Due) => self.view.due_held.clone(),
        }
    }

    /// Puts the reader on the row in hand of the list in front, where the app moved it (its count of
    /// landings rose): a list under another screen is followed once it is in front again. On a row of
    /// this app's own the person stays, unless what they did there put another of the list's in hand.
    fn land(&mut self, ui: &mut Ctx<Lumenna>) {
        let Some(list) = self.front else { return };
        let held = self.held(list);
        let followed = self.followed.entry(list).or_default();
        if followed.landing == Some(held.landing) {
            return;
        }
        let stays = followed.own && followed.focus == held.focus;
        followed.landing = Some(held.landing);
        followed.focus.clone_from(&held.focus);
        let Some(key) = held.focus.filter(|_| !stays) else { return };
        let key = if list == List::Side(Side::Devices) { crate::devices::row_key(&key) } else { key };
        if !self.drawn.borrow().contains(&key) {
            // bread-ui puts the cursor only on a row drawn already: again once this one is.
            let key = key.clone();
            ui.sender().send(move |lumenna: &mut Lumenna, ui| {
                if lumenna.front == Some(list) {
                    ui.land(key);
                }
            });
        }
        ui.land(key);
    }

    /// The app's own moves between Home and a place: a place Home opened is shown over it.
    fn follow(&mut self, ui: &mut Ctx<Lumenna>) {
        if self.view.home.is_some() {
            self.awaiting_home = false;
        } else if !self.awaiting_home && !self.place_shown && self.view.place.is_some() {
            self.place_shown = true;
            self.push(ui, crate::place::PlaceScreen);
        }
    }

    /// What the app has open that the reader asks: its dialog, once (again only once `refused`).
    /// A task's form asked for is the app's dialog too, the app showing the task as it asks.
    fn ask(&mut self, ui: &mut Ctx<Lumenna>, refused: bool) {
        let Some(dialog) = self.described.dialog.clone() else {
            // The app closed it: whatever the reader was asking of it is moot (a live form closes
            // itself, as it no longer stands).
            self.answered = None;
            self.asking = None;
            self.live = None;
            return;
        };
        // Asking this one already. Another (a new question) is asked even if the reader's last dialog
        // never answered: Exit can leave one without a word.
        if self.asking.as_deref() == Some(dialog.id.as_str()) {
            return;
        }
        if self.answered.as_deref() == Some(dialog.id.as_str()) && !refused {
            return;
        }
        self.answered = None;
        crate::dialogs::ask(self, ui, dialog);
    }

    /// The reader's dialog for `dialog` was answered or left.
    pub fn answered(&mut self, dialog: &DialogShown) {
        self.asking = None;
        self.live = None;
        self.answered = Some(dialog.id.clone());
    }

    /// Shows `screen` over the others.
    pub fn push(&mut self, ui: &mut Ctx<Lumenna>, screen: impl bread_ui::Screen<Lumenna> + 'static) {
        crate::devices::covered(self, ui);
        let key = ui.push(screen);
        // Until it says which list it shows, as it comes to the front.
        self.front = None;
        crate::log::log(format!("push {key:?} over_home={:?}", self.over_home));
        if self.over_home.is_none() {
            self.over_home = Some(key);
        }
    }

    /// A screen closed: the first over Home no longer is.
    pub fn closed_screen(&mut self, ui: &Ctx<Lumenna>) {
        crate::log::log(format!("closed {:?} over_home={:?}", ui.this(), self.over_home));
        if ui.this().is_some() && ui.this() == self.over_home {
            self.over_home = None;
        }
    }
}

/// The app's turns and what a hook shows, from their own threads onto bread-ui's, in order; kept until the
/// screens are up.
#[derive(Default)]
struct Relay(Mutex<Relaying>);

#[derive(Default)]
struct Relaying {
    sender: Option<Sender<Lumenna>>,
    waiting: Vec<Then>,
}

/// Something for bread-ui's thread to do.
type Then = Box<dyn FnOnce(&mut Lumenna, &mut Ctx<Lumenna>) + Send>;

impl Relay {
    fn give(&self, then: Then) {
        let mut relay = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match &relay.sender {
            Some(sender) => sender.send(then),
            None => relay.waiting.push(then),
        }
    }
}

/// What this reader's hooks are given to act with: a notification of the reader's own, over whatever is in
/// front, and the scripts the person put on it.
struct Hooks(Arc<Relay>);

impl Hands for Hooks {
    fn abilities(&self) -> HookAbilities {
        HookAbilities { runs: true, programs: HookPrograms::Any, shortcuts: false, apps: false }
    }

    fn notify(&self, text: &str) -> Option<String> {
        let text = text.to_owned();
        self.0.give(Box::new(move |_, ui| ui.toast(Notice::new(text).sound(Feedback::Code(3)).log())));
        None
    }
}

impl Shell for Relay {
    fn turn(&self, turn: Turn) {
        self.give(Box::new(move |lumenna, ui| lumenna.take(turn, ui)));
    }
}
