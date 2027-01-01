//! Lumenna's screens as a Crux app.
//!
//! What every app decided on its own before — which row is in hand after a change, what is
//! folded, which question an action is asking and what it refused, what to say and when —
//! is decided here once, as a pure function of events: [`update`](crux_core::App::update)
//! changes the [`Model`] and returns effects, and [`view`](crux_core::App::view) reads the
//! model into a [`ViewModel`] each app draws with its own controls.
//!
//! The model is a set of screens ([`Screen`]: a window, an Emacs buffer, a tab), each with its
//! own place, row in hand, folding and question open, over what the device holds alike: the
//! store, the clock, reminders due, syncing. An event goes to one screen ([`Event::On`]; screen
//! 0 without one), and the answers to what it asked come back to that screen.
//!
//! The app holds no store. It knows the store as the snapshot the host last sent
//! ([`host::Watch`]), and every listing is worked out from that snapshot by
//! `lumenna-records`, the same functions `lum` lists with. Every write is an effect
//! ([`host::HostRequest`]) whose answer comes back as an event. What a shell does itself is
//! drawing ([`Effect::Render`]) and saying ([`Effect::Announce`]), each its platform's way.
//!
//! [`update`](crux_core::App::update) only dispatches. [`Model`] and [`Screen`] are `model.rs`; a question and
//! running an action are `asking.rs`; each screen's events, state and view are its own module
//! (`day`, `details`, `typing`, `blockform`, `proposal`, `settings`, `network`, `due`), and the
//! view model is assembled in `view.rs`.


// Every BoltFFI crate calls this once at its root; the other macros expand against it.
boltffi::scaffolding!();

mod asking;
pub mod arrangement;
pub mod blockform;
pub mod braille;
pub mod capitals;
pub mod held;
pub mod keys;
pub mod lines;
pub mod day;
pub mod details;
pub mod devices;
pub mod dialog;
pub mod due;
pub mod glance;
pub mod host;
pub mod hotkeys;
pub mod key_help;
pub mod list;
mod model;
pub mod network;
pub mod outline;
pub mod paint;
pub mod proposal;
pub mod route;
pub mod screen;
pub mod screen_actions;
pub mod settings;
pub mod sketch;
pub mod shell;
pub mod speech;
pub mod typing;
mod view;
pub mod weeks;
pub mod windows;
pub mod words;


use crux_core::render::render;
use crux_core::{App, Command};
use lumenna_records::drawing::Grip;
use lumenna_records::links::{Link, Linked};
use lumenna_records::places::Place;
use lumenna_records::{Action, ActionKind, Answer, Change};
use serde::{Deserialize, Serialize};

pub use blockform::{BlockEvent, BlockFormView};
pub use capitals::Capitals;
pub use held::{ActingOn, HeldView, Side};
pub use shell::ShellEvent;
pub use day::{DayItem, DayKind, DayView};
pub use details::{DetailsEvent, DetailsView};
pub use typing::{LineView, Typing};
pub use host::{Arrival, For, HostAnswer, HostRequest, Importing, Took, Watch, Writing};
pub use list::{Asks, Item, Offered};
pub use proposal::{ProposalEvent, ProposalView};
use settings::open_back;
pub use settings::{Abilities, Background, BackgroundEvent, FilePurpose, Opening, SaveFile, SettingsEvent, SettingsView};
pub use due::{Due, DueEvent, Notice};
pub use network::{DevicesEvent, DevicesView, NetworkAnswer, NetworkRequest, PairEvent};
pub use view::{Asking, ListView, ViewModel};
pub use asking::{ANOTHER_DAY, Open, Purpose};
pub use model::{Model, Screen, ScreenId};
pub use screen_actions::{HomePlace, HomeView, ScreenAction};

/// Something to say, once the shell has moved focus where the view model puts it: said
/// before, it is cut off by the focus change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Announce {
    /// The sentence.
    pub text: String,
    /// Say the day's heading instead — "<day>. <summary>", the day in the shell's own words —
    /// `text` being the summary: what a new day shown says.
    pub heading: bool,
    /// The screen that says it: where focus is about to land.
    pub screen: ScreenId,
    /// Whether it says why something was refused: a letter or a key a row does not offer. A
    /// shell that speaks for itself marks it (`screen::ScreenChange::Refused`).
    #[serde(default)]
    pub refusal: bool,
}

impl crux_core::capability::Operation for Announce {
    type Output = ();
}

pub use effects::Effect;

// The macro writes items of its own beside the enum, undocumented.
#[allow(missing_docs)]
mod effects {
    use crux_core::macros::effect;
    use crux_core::render::RenderOperation;

    use crate::windows::NewWindow;
    use crate::{Announce, Background, HostRequest, NetworkRequest, Notice, Opening, SaveFile, Watch};

    /// What the app asks for.
    #[effect]
    #[derive(Debug)]
    pub enum Effect {
        /// Draw the view model again.
        Render(RenderOperation),
        /// Say something.
        Announce(Announce),
        /// The store as it changes: the host's.
        Watch(Watch),
        /// A write: the host's.
        Host(HostRequest),
        /// Save a file the person keeps: a backup, an export.
        Save(SaveFile),
        /// Reach other devices: the platform's runner answers, when it can.
        Network(NetworkRequest),
        /// Show a notification, as the platform shows one.
        Notify(Notice),
        /// Keep Lumenna running in the background, or stop: the platform's to do.
        Background(Background),
        /// Open something outside Lumenna: a link, a place in the maps.
        Open(Opening),
        /// Open a window beside this one.
        Window(NewWindow),
    }
}

impl Effect {
    /// The same effect, anything it says said on `screen`, any file it saves saved from it, and
    /// anything it asks of the shell answered there.
    fn said_on(self, screen: ScreenId) -> Self {
        match self {
            Effect::Announce(mut request) => {
                request.operation.screen = screen;
                Effect::Announce(request)
            }
            Effect::Save(mut request) => {
                request.operation.screen = screen;
                Effect::Save(request)
            }
            Effect::Background(mut request) => {
                request.operation.screen = screen;
                Effect::Background(request)
            }
            Effect::Open(mut request) => {
                request.operation.screen = screen;
                Effect::Open(request)
            }
            Effect::Window(mut request) => {
                request.operation.screen = screen;
                Effect::Window(request)
            }
            effect => effect,
        }
    }
}

/// Moving through the days.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DayMove {
    /// The day before the one shown.
    Previous,
    /// The day after.
    Next,
    /// Today, which then follows the clock.
    Today,
    /// Today, with now in hand.
    Now,
    /// Ask which day, as a phrase: Go to Day.
    Ask,
}

/// What happens: what the person does, and what the host answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// An event on a screen other than the first. An event without one is screen 0's.
    On(ScreenId, Box<Event>),
    /// What a screen asked for comes back to it, with how many times it had been closed when it asked
    /// (`Screen::closings`): the first is closed and is there still, for another window.
    Back(ScreenId, u64, Box<Event>),
    /// The screen is closed: a window shut, a buffer killed. What it had asked for that comes
    /// back afterwards is dropped. The first, the app's own, stays with nothing open on it, for the
    /// next window that draws it.
    CloseScreen(ScreenId),
    /// The app has started: watch the store.
    Start,
    /// Go to a place.
    Open(Place),
    /// What a window was opened to show (`windows`), its first event; a place's own text is one too.
    Window(String),
    /// Show Home (`ViewModel::home`): the places, then what can be done from anywhere, the
    /// sidebar's row in hand. Only a shell that shows a Home sends it (a braille device); opening
    /// a place leaves it. The same as `Key("home")`.
    Home,
    /// The person moved to a row.
    Focus(String),
    /// The person moved to a row of a list beside the main one: the sidebar, a reminder list,
    /// the devices. A change made there lands there.
    Hold(Side, String),
    /// The filter typed above the list, in place of the place's own query; empty for the
    /// place's own again.
    Filter(String),
    /// Run an action whole: the app's own, and its tests'. A shell hands a row's back in short
    /// with `ActOn`, never whole, so nothing it holds can run against a record as it was.
    Perform(Action),
    /// Run an action a row offered, in short as the view gave it, on the row it names: put in
    /// hand (as `Focus` or `Hold` would) and its action found again there, whole, as the app has
    /// it now. One the row no longer offers says why, and a row gone says so.
    ActOn(ActingOn, list::Offered),
    /// [`Key`](Self::Key) pressed on the row it names: put in hand first, and refused where the row has
    /// gone since it was drawn, rather than run on the row that took its place. What a shell sends
    /// wherever it knows the row a key was pressed on, so it need not say first which is in hand.
    KeyOn(ActingOn, String),
    /// [`Letter`](Self::Letter) pressed on the row it names, as `KeyOn` a key.
    LetterOn(ActingOn, String),
    /// Run the first of these kinds the row in hand offers, for a key that means one thing on
    /// every row: Space is Mark Done, Mark Not Done or Restore. One it offers none of says why,
    /// in the words for the first.
    Run(Vec<ActionKind>),
    /// A key of the shared keyboard table pressed on the row in hand, by its `id` there
    /// ("delete"): it runs what the table says that key runs (`keys::runs`), so the key does
    /// the same on every platform, as [`Run`](Self::Run) would with those kinds.
    Key(String),
    /// A braille device's letter, however that device presses one: each app maps its own presses
    /// onto this and [`FindLetter`](Self::FindLetter). Runs what that letter runs on the row in hand (`braille`), the shared table's
    /// command where the table names one, else the row's action of that kind, else the screen's
    /// own; one that runs nothing here says why. The same letter does the same on every device.
    Letter(String),
    /// Move the main list's row in hand to the next row, in the order shown and wrapping round,
    /// whose name starts with this letter (`braille::first_letter`); folded rows are passed. The
    /// row moves as the app moving it (`landing` rises); with none found, the core says so.
    FindLetter(String),
    /// The answer to the question open.
    Answer(Answer),
    /// Leave the question open unanswered.
    Cancel,
    /// Move through the days, going to the day if another place is shown.
    Day(DayMove),
    /// Run the first of these kinds the day shown offers of its own (Plan the Day, Replan from
    /// Now, …), or say why it has none, whatever row is in hand.
    RunDay(Vec<ActionKind>),
    /// A block's day, the block in hand: where a reminder of it opens.
    ShowBlock {
        /// Its series: a reminder's `target`.
        series: String,
        /// Its day, `YYYY-MM-DD`: a reminder's `occurrence`.
        date: String,
    },
    /// Something done in the details of the task in hand.
    Details(DetailsEvent),
    /// Something done in quick add.
    Typing(Typing),
    /// Something done in the block form.
    Block(BlockEvent),
    /// Something done on a proposal's screen.
    Proposal(ProposalEvent),
    /// Close the list of a task's or block's reminders.
    CloseReminders,
    /// Something done in Settings.
    Settings(SettingsEvent),
    /// Something done on the Devices page, or while pairing.
    Devices(DevicesEvent),
    /// Reminders due: the shell's look, or a button.
    Due(DueEvent),

    /// Syncing started, or why not.
    #[serde(skip)]
    SyncStarted(NetworkAnswer),
    /// A round's report.
    #[serde(skip)]
    Synced(NetworkAnswer),
    /// How syncing is going.
    #[serde(skip)]
    SyncStatus(NetworkAnswer),
    /// What a pairing said, by its number on its screen: only the one under way is heard.
    #[serde(skip)]
    Pairing(u64, NetworkAnswer),
    /// What this shell keeps running in the background, or how turning it on or off went.
    Background(settings::BackgroundEvent),
    /// The clock this shell says times in, for the sentences the core composes whole.
    Clock(lumenna_records::proposals::TimeStyle),
    /// The same, for a shell whose platform has no clock setting to follow, as this device's own
    /// `clock` setting says it (`Lumenna::clock_setting`): the setting stays among the settings.
    ClockSetting(lumenna_records::proposals::TimeStyle),
    /// How this shell writes its buttons, headings and questions.
    Capitals(capitals::Capitals),
    /// Whether this shell's list shows each task's checkbox, which says whether it is done: then
    /// the list's lines (`lines::Lines::list`) leave "completed" to it.
    Checkboxes(bool),
    /// What this shell can do that settings depend on (saving files, a backup folder), said once
    /// as it starts: settings then list only what applies. One never said can do both.
    Abilities(settings::Abilities),
    /// What this shell is called in pairing's sentences ("this computer", "this watch"), and
    /// whether it finds devices on its own network or pairs only by code: for pairing's words.
    PairingAs {
        /// What it is called.
        called: String,
        /// Whether it finds devices nearby by itself.
        nearby: bool,
    },
    /// The moment the day's proposals are made against, `YYYY-MM-DDTHH:MM` in local time: a
    /// shell whose clock is pinned, for tests. None for now.
    PlanFrom(Option<String>),
    /// Add a task from a quick-add line.
    QuickAdd(String),
    /// A way in from outside the app was chosen (`lumenna_records::launch`), by its `id`: the
    /// icon's shortcut, the Dock's menu, a Jump List, a desktop action, a manifest's shortcut.
    /// The app does what it says the same on every platform. Or a link into Lumenna, whole
    /// (`lumenna_records::links`).
    Launch(String),
    /// A file opened in Lumenna from outside it, read back and asked about before it is taken in.
    OpenFile {
        /// Its name.
        name: String,
        /// Its contents.
        #[serde(with = "serde_bytes")]
        bytes: Vec<u8>,
    },
    /// A block dragged in the drawing was let go of, as `dragged` had it.
    MoveBlock {
        /// The block, `<series>@<date>`.
        block: String,
        /// What of it was dragged, which is all that changes.
        grip: Grip,
        /// When it starts by the clock, in minutes from its day's midnight.
        start: u32,
        /// When it ends by the clock, in minutes from the same midnight.
        end: u32,
    },
    /// The page a service is signed in to on (`Opening::back`) came back to the app at this address, or
    /// was closed with none.
    CameBack(Option<String>),
    /// Undo the last change.
    Undo,
    /// Redo what was undone.
    Redo,

    /// The store as it now is.
    #[serde(skip)]
    Arrived(Arrival),
    /// What the host answered to a request that is not a write: devices, settings, reminders
    /// due, a file, an import, a proposal applied.
    #[serde(skip)]
    Answered(HostAnswer),
    /// What a write did, by its number among the screen's (`Screen::under_way` has what it was for).
    #[serde(skip)]
    Wrote(u64, HostAnswer),
    /// A service is to be signed in to in the person's browser, at `address`, which comes back to the app at
    /// one of the scheme `back`, where it does.
    #[serde(skip)]
    Browse {
        /// Where.
        address: String,
        /// How it comes back.
        back: Option<String>,
    },
}

/// The app.
#[derive(Debug, Default)]
pub struct Lumenna;


pub(crate) fn say(text: impl Into<String>) -> Command<Effect, Event> {
    let text = text.into();
    if text.is_empty() {
        return Command::done();
    }
    Command::notify_shell(Announce { text, heading: false, screen: 0, refusal: false }).into()
}

/// Said when a line comes from outside while another is being typed.
const QUICK_ADD_OPEN: &str = "Quick add is open already. Add that task or close it, then try again.";

/// [`say`], saying why something was refused: a shell that speaks for itself marks it.
pub(crate) fn refused(text: impl Into<String>) -> Command<Effect, Event> {
    let text = text.into();
    if text.is_empty() {
        return Command::done();
    }
    Command::notify_shell(Announce { text, heading: false, screen: 0, refusal: true }).into()
}

pub(crate) fn host(request: HostRequest) -> Command<Effect, Event> {
    Command::request_from_shell(request).then_send(Event::Answered)
}

/// A write, numbered among the screen's so that its answer goes to what waits on it alone, and
/// kept under way until then with what it is for.
pub(crate) fn write(model: &mut Screen, request: HostRequest, what: For) -> (u64, Command<Effect, Event>) {
    model.writes += 1;
    let number = model.writes;
    model.under_way.push(Writing { number, what });
    (number, Command::request_from_shell(request).then_send(move |answer| Event::Wrote(number, answer)))
}

/// [`write`], for what a service has to answer first: the network's to run. The store comes by itself.
pub(crate) fn write_online(model: &mut Screen, request: NetworkRequest, what: For) -> (u64, Command<Effect, Event>) {
    model.writes += 1;
    let number = model.writes;
    model.under_way.push(Writing { number, what });
    let answered = move |answer| {
        let result = match answer {
            NetworkAnswer::Browse { address, back } => return Event::Browse { address, back },
            NetworkAnswer::Acted(result) => *result,
            NetworkAnswer::Said(why) => Err(why),
            _ => Err("the network did not answer".to_owned()),
        };
        Event::Wrote(number, HostAnswer::Wrote(Box::new(result.map_err(lumenna_records::LumennaError::new)), None))
    };
    (number, Command::stream_from_shell(request).then_send(answered))
}

/// A request of the network, its answer sent as `then`.
pub(crate) fn network_request(request: NetworkRequest, then: fn(NetworkAnswer) -> Event) -> Command<Effect, Event> {
    Command::request_from_shell(request).then_send(then)
}

/// Something told the network that needs no answer: the words' answer, giving up, reading the calendars.
pub(crate) fn network_tell(request: NetworkRequest) -> Command<Effect, Event> {
    Command::request_from_shell(request).then_send(|_| Event::Pairing(0, NetworkAnswer::Done))
}

/// What a change says: its sentence, then anything else worth saying.
pub(crate) fn spoken(change: &Change) -> String {
    lumenna_records::words::spoken(&change.announcement, &change.notices)
}

impl Event {
    /// The row or list it names as what it is done to.
    fn on(&self) -> Option<&ActingOn> {
        match self {
            Event::ActOn(on, _) | Event::KeyOn(on, _) | Event::LetterOn(on, _) => Some(on),
            _ => None,
        }
    }

    /// The screen it is for, and the event itself.
    fn addressed(self) -> (ScreenId, Event) {
        match self {
            Event::On(screen, event) | Event::Back(screen, _, event) => (screen, event.addressed().1),
            event => (0, event),
        }
    }

    /// What every screen takes in alike: the store, the clock and the capitals the shell says
    /// things in, the moment proposals are made against.
    fn is_everyones(&self) -> bool {
        matches!(
            self,
            Event::Arrived(_) | Event::Clock(_) | Event::ClockSetting(_) | Event::Capitals(_) | Event::Checkboxes(_) | Event::PairingAs { .. } | Event::PlanFrom(_) | Event::Abilities(_)
        )
    }

    /// Whether it answers what one screen asked for itself, rather than for the device: a sync, a reminder
    /// found or the setting to go on in the background is for whichever window there is.
    fn is_its_screens(&self) -> bool {
        match self {
            Event::Answered(answer) => !matches!(answer, HostAnswer::Found(..)),
            Event::Wrote(..) | Event::Browse { .. } | Event::Pairing(..) => true,
            _ => false,
        }
    }

    /// The store an answer carries, as it was left.
    fn store(self) -> Option<Arrival> {
        match self {
            Event::Answered(answer) | Event::Wrote(_, answer) => match answer {
                HostAnswer::Wrote(_, store)
                | HostAnswer::Found(_, store)
                | HostAnswer::Imported(_, store)
                | HostAnswer::Followed(_, _, store)
                | HostAnswer::Applied(_, store) => store,
                HostAnswer::Devices(_) | HostAnswer::Listed(_) | HostAnswer::Saved(_) => None,
            },
            _ => None,
        }
    }

    /// Whether the person did it, rather than the store, the network or the shell's own clock.
    fn is_the_persons(&self) -> bool {
        !matches!(
            self,
            Event::Start
                | Event::Arrived(_)
                | Event::Answered(_)
                | Event::Wrote(..)
                | Event::Browse { .. }
                | Event::CameBack(_)
                | Event::SyncStarted(_)
                | Event::Synced(_)
                | Event::SyncStatus(_)
                | Event::Pairing(..)
                | Event::Background(_)
                | Event::Clock(_)
                | Event::ClockSetting(_)
                | Event::Capitals(_)
                | Event::Checkboxes(_)
                | Event::Abilities(_)
                | Event::PairingAs { .. }
                | Event::PlanFrom(_)
                | Event::Due(DueEvent::Look { .. } | DueEvent::LookBack)
        )
    }
}

/// Every screen's view, by screen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Views(pub std::collections::BTreeMap<ScreenId, ViewModel>);

impl Views {
    /// What screen `screen` shows; nothing, before it is opened or once it is closed.
    #[must_use]
    pub fn screen(mut self, screen: ScreenId) -> ViewModel {
        self.0.remove(&screen).unwrap_or_default()
    }

    /// What screen `screen` shows, built alone: `view` is the core's view (`Core::view`, a
    /// stack's), which builds only that screen's while it runs on this thread, so a shell drawing
    /// one screen of several does not pay for every other's.
    pub fn one(screen: ScreenId, view: impl FnOnce() -> Views) -> ViewModel {
        struct Alone;
        impl Drop for Alone {
            fn drop(&mut self) {
                ONE.set(None);
            }
        }
        ONE.set(Some(screen));
        let _alone = Alone;
        view().screen(screen)
    }
}

/// What screen `screen` shows drawn, for a client whose canvas is text (`sketch`); none where what is shown
/// is not drawn. Drawn whatever the client says it draws, and whatever the person's setting, since they
/// opened it. `view` is as for [`Views::one`].
pub fn drawing_of(screen: ScreenId, view: impl FnOnce() -> Views) -> Option<lumenna_records::drawing::Drawing> {
    struct Drawn;
    impl Drop for Drawn {
        fn drop(&mut self) {
            DRAWN.set(false);
        }
    }
    DRAWN.set(true);
    let _drawn = Drawn;
    Views::one(screen, view).drawing
}

thread_local! {
    /// Whether a view is being built on this thread for what it draws (`drawing_of`).
    pub(crate) static DRAWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The one screen a view is being built for on this thread (`Views::one`), if it is one.
    static ONE: std::cell::Cell<Option<ScreenId>> = const { std::cell::Cell::new(None) };
}

impl App for Lumenna {
    type Event = Event;
    type Model = Model;
    type ViewModel = Views;
    type Effect = Effect;

    fn update(&self, event: Event, model: &mut Model) -> Command<Effect, Event> {
        let closings = if let Event::Back(_, closings, _) = &event { Some(*closings) } else { None };
        let (screen, event) = event.addressed();
        if event.is_everyones() {
            let screens: Vec<ScreenId> = model.screens.keys().copied().collect();
            return Command::all(screens.into_iter().map(|screen| self.on(screen, event.clone(), model)));
        }
        if let Event::CloseScreen(closed) = event {
            let given_up = model.close(closed).map_or_else(Command::done, |screen| network::give_up(&screen));
            return render().and(given_up);
        }
        // A screen opens with the person's first event on it; an answer for one closed since goes nowhere, but
        // the store it carries is everyone's, and what was asked for the device the first screen takes.
        let closed = match model.screens.get(&screen) {
            None => !event.is_the_persons(),
            Some(open) => closings.is_some_and(|then| then != open.closings),
        };
        match event {
            event if closed && event.is_its_screens() => event.store().map_or_else(Command::done, |store| self.update(Event::Arrived(store), model)),
            event if closed => self.on(0, event, model),
            event => self.on(screen, event, model),
        }
    }

    fn view(&self, model: &Model) -> Views {
        let one = ONE.get();
        Views(
            model
                .screens
                .iter()
                .filter(|(id, _)| one.is_none_or(|one| one == **id))
                .map(|(id, screen)| (*id, view::view(screen)))
                .collect(),
        )
    }
}

impl Lumenna {
    /// What a launch shortcut does (`lumenna_records::launch`): New Task opens quick add over
    /// the tasks, Today the day, What Should I Work On? the day with its question asked. One
    /// this build does not know does nothing.
    pub(crate) fn launch(&self, id: &str, model: &mut Screen) -> Command<Effect, Event> {
        if lumenna_records::links::is_signed_in(id) {
            return self.came_back(Some(id.to_owned()));
        }
        if lumenna_records::links::is_link(id) {
            return match lumenna_records::links::read(id) {
                Ok(link) => self.follow(link, model),
                Err(error) => refused(error.message()),
            };
        }
        self.launched(id, model).unwrap_or_else(|why| render().and(refused(why)))
    }

    /// Hands on where the page of a sign-in came back to, and says so where nothing waited for it.
    fn came_back(&self, returned: Option<String>) -> Command<Effect, Event> {
        Command::new(|told| async move {
            if let NetworkAnswer::Said(why) = told.request_from_shell(NetworkRequest::CameBack(returned)).await {
                told.notify_shell(Announce { text: why, heading: false, screen: 0, refusal: true });
            }
        })
    }

    /// Opens what the core's launch `id` names, or says why it could not.
    fn launched(&self, id: &str, model: &mut Screen) -> Result<Command<Effect, Event>, String> {
        model.open = None;
        model.went += 1;
        Ok(match id {
            "new-task" => {
                model.go(Place::Tasks);
                render().and(self.typing(Typing::Open, model))
            }
            "what-now" => {
                model.go(Place::Today);
                let actions = model.day_view().map(|day| day.actions).unwrap_or_default();
                render().and(self.run_among(&actions, &[ActionKind::WhatNow], lumenna_records::Subject::Day, model))
            }
            // Today, its check-in asked: from Home, a menu, a widget, a control or a notification.
            "energy-today" => {
                model.go(Place::Today);
                let actions = model.day_view().map(|day| day.actions).unwrap_or_default();
                render().and(self.run_among(&actions, &[ActionKind::CheckIn], lumenna_records::Subject::Day, model))
            }
            // A search result chosen (`lumenna_records::search`): what it names, opened.
            other => match other.split_once(':') {
                Some(("task", id)) => {
                    if !model.reveal(id) {
                        return Err(lumenna_records::no_longer_here());
                    }
                    render().and(self.details(DetailsEvent::Show(id.to_owned()), model))
                }
                // The Blocks list names a block's row by its series and first day. A calendar's event is
                // in its calendar's, or if it is over on the day it was.
                Some(("block", series)) => {
                    let of = model.store.as_ref().and_then(|store| {
                        let series = store.snapshot.series.get(&series.parse().ok()?).filter(|series| series.deleted_at.is_none())?;
                        Some((Place::calendar(lumenna_core::calendars::of(&store.snapshot, series)?), series.start_date.to_string()))
                    });
                    if let Some((place, starts)) = of {
                        model.go(place);
                        let row = model.rows().and_then(|rows| rows.shown.into_iter().map(|(key, _)| key).find(|key| list::record_of(key) == series));
                        return Ok(match row {
                            Some(row) => {
                                model.hold(&row);
                                render()
                            }
                            None => self.show_block(series, &starts, model),
                        });
                    }
                    model.go(Place::Blocks);
                    let row = model.rows().and_then(|rows| rows.shown.into_iter().map(|(key, _)| key).find(|key| list::record_of(key) == series));
                    let Some(row) = row else { return Err(lumenna_records::no_longer_here()) };
                    model.hold(&row);
                    render()
                }
                // A place, as `Place::id` names it, or by a name an older build kept.
                _ => match Place::of_id(other) {
                    Some(place) => {
                        self.found_place(place, model)?;
                        render()
                    }
                    None => return Err(lumenna_records::no_longer_here()),
                },
            },
        })
    }

    /// Does what a link asks: opening something is the app's, the rest the store's.
    fn follow(&self, link: Link, model: &mut Screen) -> Command<Effect, Event> {
        match &link.what {
            Linked::Open { launch, text } => {
                let opened = match text {
                    Some(text) if launch == "new-task" => self.start_line(text.split_whitespace().collect::<Vec<_>>().join(" "), model),
                    _ => self.launched(launch, model),
                };
                opened.unwrap_or_else(|why| render().and(refused(why)))
            }
            // A page can open a web app's address with nothing asked: the person adds it, not the page.
            Linked::Add { lines, token } if cfg!(target_family = "wasm") && token.is_empty() => match lines.as_slice() {
                [line] => self.start_line(line.clone(), model).unwrap_or_else(refused),
                _ => refused("A link that adds several tasks needs this device's link token, which is in Lumenna's settings, under General."),
            },
            Linked::Add { .. } | Linked::Run { .. } => host(HostRequest::Follow(link)),
        }
    }

    /// Opens quick add, as the New Task shortcut does, on a line begun already.
    /// One being typed is never replaced: what was to be added is refused, to be sent again.
    fn start_line(&self, text: String, model: &mut Screen) -> Result<Command<Effect, Event>, String> {
        if model.line.is_some() {
            return Err(QUICK_ADD_OPEN.to_owned());
        }
        let opened = self.launched("new-task", model)?;
        let cursor = u32::try_from(text.len()).unwrap_or(u32::MAX);
        Ok(opened.and(self.typing(Typing::Text { text, cursor }, model)))
    }

    /// Opens `place` as the store has it now, or says that its record has gone, staying where the
    /// person is. Before the store has come it is taken as it is named, and found as that arrives.
    fn open_place(&self, place: Place, model: &mut Screen) -> Command<Effect, Event> {
        self.found_place(place, model).map_or_else(refused, |()| render())
    }

    fn found_place(&self, place: Place, model: &mut Screen) -> Result<(), String> {
        let found = match &model.store {
            Some(store) => place.found(&store.snapshot),
            None => Ok(place),
        };
        model.go(found.map_err(|error| error.message().to_owned())?);
        Ok(())
    }

    /// What the command `id` of the shared table does (`keys::what_runs`): a row's action, the
    /// day's, or the app's own; one that is the shell's does nothing here.
    fn command(&self, id: &str, model: &mut Screen) -> Command<Effect, Event> {
        use lumenna_records::places::SidebarGroup;
        let new_in = |group: SidebarGroup| lumenna_records::actions::heading(group).into_iter().next();
        match id {
            // From any place: today, its question asked, as the launch shortcut does.
            "what-now" => return self.launch("what-now", model),
            "energy-today" => return self.launch("energy-today", model),
            // The timer as it is, said on request, its countdown among it: never a live region.
            "time-left" => {
                let Some(store) = &model.store else { return Command::done() };
                return match lumenna_records::controls::timer_now(&store.snapshot, &store.now) {
                    Ok(timer) => say(timer.announcement),
                    Err(error) => refused(error.to_string()),
                };
            }
            "home" => return self.home(model),
            "projects" => return self.home_group(SidebarGroup::Projects, model),
            "labels" => return self.home_group(SidebarGroup::Labels, model),
            "filters" => return self.home_group(SidebarGroup::Filters, model),
            "calendars" => return self.home_group(SidebarGroup::Calendars, model),
            "new-project-inside" => {
                return model.new_inside_shown().map_or_else(
                    || refused(lumenna_records::not_offered(ActionKind::NewInside, lumenna_records::Subject::Project, false)),
                    |action| self.perform(action, model),
                );
            }
            "new-section" => {
                return model.new_section_shown().map_or_else(
                    || refused(lumenna_records::not_offered(ActionKind::New, lumenna_records::Subject::Section, false)),
                    |action| self.perform(action, model),
                );
            }
            // Enter on a place opens it, wherever the places are listed (the sidebar, Home); on a
            // heading it folds or unfolds what is under it.
            "open" if model.acting == Some(Side::Sidebar) => return self.open_held_place(model),
            _ => {}
        }
        match keys::what_runs(id) {
            keys::Runs::Row(kinds) => self.run(kinds.to_vec(), model),
            keys::Runs::Day(kinds) => {
                let actions = model.day_view().map(|day| day.actions).unwrap_or_default();
                self.run_among(&actions, kinds, lumenna_records::Subject::Day, model)
            }
            keys::Runs::Shell => Command::done(),
            keys::Runs::App => match id {
                "new-task" => self.typing(Typing::Open, model),
                // On the day shown, or into the Blocks list; from anywhere else, on today, which
                // it goes to.
                "new-block" => {
                    if model.home || !matches!(model.place(), Place::Today | Place::Blocks) {
                        model.go(Place::Today);
                        model.went += 1;
                    }
                    self.block(BlockEvent::New { start: None, minutes: None }, model)
                }
                "new-project" => new_in(SidebarGroup::Projects).map_or_else(Command::done, |action| self.perform(action, model)),
                "new-label" => new_in(SidebarGroup::Labels).map_or_else(Command::done, |action| self.perform(action, model)),
                "new-filter" => new_in(SidebarGroup::Filters).map_or_else(Command::done, |action| self.perform(action, model)),
                "new-calendar" => new_in(SidebarGroup::Calendars).map_or_else(Command::done, |action| self.perform(action, model)),
                "new-from-template" => {
                    let place = (!model.home).then(|| model.place());
                    self.perform(lumenna_records::templates::new_from(place.as_ref()), model)
                }
                "sync-now" => self.devices(DevicesEvent::SyncNow, model),
                "settings" => self.settings(SettingsEvent::Open, model),
                "back-up" => self.settings(SettingsEvent::Backup, model),
                "undo" => write(model, HostRequest::Undo, For::Nothing).1,
                "redo" => write(model, HostRequest::Redo, For::Nothing).1,
                "save-task" => self.details(DetailsEvent::Save, model),
                "previous-day" | "next-day" | "go-to-now" if model.period_shown().is_some() => {
                    model.went += 1;
                    match id {
                        "previous-day" => model.move_period(false),
                        "next-day" => model.move_period(true),
                        _ => model.show_period(model.period(), None),
                    }
                }
                "previous-day" | "next-day" | "go-to-now" => {
                    model.went += 1;
                    let step = match id {
                        "previous-day" => DayMove::Previous,
                        "next-day" => DayMove::Next,
                        _ => DayMove::Now,
                    };
                    self.day_move(step, model)
                }
                "go-to-day" => self.day_move(DayMove::Ask, model),
                "new-window" if model.abilities.windows => windows::ask(model.as_window()),
                "print" => self.print(model),
                go => {
                    if let Some((_, period)) = weeks::SHOWS.iter().find(|(id, _)| *id == go) {
                        model.went += 1;
                        return model.turn_period(*period);
                    }
                    let place = match go {
                        "go-today" => Place::Today,
                        "go-tasks" => Place::Tasks,
                        "go-blocks" => Place::Blocks,
                        "go-trash" => Place::Trash,
                        "go-history" => Place::History,
                        "go-upcoming" => Place::Upcoming,
                        "go-weeks" => Place::Weeks,
                        "go-review" => Place::Review,
                        "go-report" => Place::Report,
                        "go-ahead" => Place::Ahead,
                        _ => return Command::done(),
                    };
                    model.open = None;
                    model.go(place);
                    model.went += 1;
                    render()
                }
            },
        }
    }

    /// Home with the heading `group` in hand and unfolded: how a device without a sidebar reaches
    /// the projects, the labels and the saved filters from anywhere.
    fn home_group(&self, group: lumenna_records::places::SidebarGroup, model: &mut Screen) -> Command<Effect, Event> {
        let key = lumenna_records::places::SidebarEntry::key_of(&lumenna_records::places::SidebarKind::Group(group));
        model.sidebar_folded.remove(&key);
        let keys = model.side_keys(Side::Sidebar);
        model.sidebar_held.hold(&key, &keys);
        self.home(model)
    }

    /// Home, its places' row in hand the sidebar's.
    fn home(&self, model: &mut Screen) -> Command<Effect, Event> {
        model.open = None;
        model.home = true;
        model.acting = Some(Side::Sidebar);
        let keys = model.side_keys(Side::Sidebar);
        if model.sidebar_held.key.is_none() {
            model.sidebar_held.key = keys.first().cloned();
        } else {
            model.sidebar_held.settle(&keys);
        }
        // Focus lands on Home's row in hand as it opens.
        model.sidebar_held.landing += 1;
        render()
    }

    /// The sidebar's row in hand opened: a place goes there, a heading folds or unfolds.
    fn open_held_place(&self, model: &mut Screen) -> Command<Effect, Event> {
        use lumenna_records::places::SidebarKind;
        let held = model.sidebar_held.key.clone();
        let place = model.store.as_ref().and_then(|store| {
            lumenna_records::places::sidebar(&store.snapshot, &store.now)
                .into_iter()
                .find(|entry| Some(&entry.key) == held.as_ref())
                .map(|entry| entry.kind)
        });
        match place {
            Some(SidebarKind::Place(place)) => {
                model.open = None;
                model.go(place);
                render()
            }
            Some(SidebarKind::Group(_)) => self.run(vec![ActionKind::Expand, ActionKind::Collapse], model),
            None => refused(lumenna_records::no_longer_here()),
        }
    }

    /// `event` on screen `id`: what it asks for comes back to the same screen, and what it
    /// says is that screen's to say. What the device holds alike goes to every other screen.
    fn on(&self, id: ScreenId, event: Event, model: &mut Model) -> Command<Effect, Event> {
        let screen = model.screen(id);
        let closings = screen.closings;
        let command = self.turn(event, screen);
        model.share(id);
        command
            .map_event(move |event| Event::Back(id, closings, Box::new(event)))
            .map_effect(move |effect| effect.said_on(id))
    }

    /// `event` on one screen.
    fn turn(&self, event: Event, model: &mut Screen) -> Command<Effect, Event> {
        // What is done to a row it names puts the row in hand first, as the person moving there would.
        let on = event.on().cloned();
        let first = match &on {
            Some(ActingOn::Row(key)) => self.turn(Event::Focus(key.clone()), model),
            Some(ActingOn::Held(side, key)) => self.turn(Event::Hold(*side, key.clone()), model),
            _ => Command::done(),
        };
        // Where focus goes is the app's to say; the shell moves it only when this moves. Not when
        // the person reports moving, or a late answer would pull them back; always after a
        // write, whose rows a shell redraws.
        let (before, spot) = (model.focus.clone(), model.spot.clone());
        let place = model.place.clone();
        let reported = matches!(event, Event::Focus(_));
        let wrote = matches!(event, Event::Wrote(..) | Event::Answered(HostAnswer::Imported(..) | HostAnswer::Followed(..)));
        // The store answers off the shell's thread, so the person can move on before a write's
        // answer comes back: then the row they moved to stays in hand, not the one the write
        // would have put there.
        let moved_since = wrote && model.moves > model.acted_at;
        // A side list is where a change lands while the person goes on acting from it — a row's
        // action, the question it asks, its answer — and anything else they do hands landing
        // back to the main list.
        match &event {
            _ if matches!(on, Some(ActingOn::Row(_) | ActingOn::ScreenAction)) => {}
            _ if matches!(on, Some(ActingOn::Reminders)) => model.acting = Some(Side::Reminders),
            _ if let Some(ActingOn::Held(side, _)) = &on => model.acting = Some(*side),
            Event::Hold(side, _) => model.acting = Some(*side),
            // A reminder's button acts from the reminders due: what takes its place lands there.
            Event::Due(DueEvent::Press { id, .. }) => {
                model.acting = Some(Side::Due);
                let keys = model.side_keys(Side::Due);
                model.due_held.hold(id, &keys);
            }
            // With a reminder list open, its keys stay its own.
            Event::Undo | Event::Redo if model.reminders.is_some() => {}
            Event::Perform(_) | Event::Answer(_) | Event::Cancel | Event::Run(_) | Event::Key(_) | Event::Letter(_) => {}
            other if other.is_the_persons() => model.acting = None,
            _ => {}
        }
        // What the person does sets where a later answer leaves the row in hand; their own moves,
        // and what the store, the network and the shell's clock say (its look for reminders
        // among them), do not.
        match &event {
            Event::Focus(_) => model.moves += 1,
            Event::Hold(..) => {}
            other if other.is_the_persons() => model.acted_at = model.moves,
            _ => {}
        }
        // What the side list acted from held before a write, for telling what the write made.
        let side_before = model.acting.filter(|_| wrote).map(|side| model.side_keys(side));
        let command = first.and(self.dispatch(event, model));
        // The person's own row put back is where focus is already: nothing lands.
        let put_back = moved_since && model.place == place && before.is_some();
        if put_back {
            (model.focus, model.spot) = (before.clone(), spot);
            model.settle();
        }
        model.settle_sides(wrote, side_before.as_deref());
        // A question newly open, or asking something new, takes the next number.
        if let Some(open) = &mut model.open
            && open.number == 0
        {
            model.questions += 1;
            open.number = model.questions;
        }
        // A change made in a side list lands there; the main list's row moves on quietly.
        if !reported && !put_back && model.acting.is_none() && (wrote || model.focus != before) {
            model.landing += 1;
        }
        command
    }

    fn dispatch(&self, event: Event, model: &mut Screen) -> Command<Effect, Event> {
        match event {
            // Taken apart before a screen's turn.
            Event::On(..) | Event::Back(..) | Event::CloseScreen(_) => Command::done(),
            // Once: a second would watch the store twice.
            Event::Start if model.watching => Command::done(),
            Event::Start => {
                model.watching = true;
                Command::stream_from_shell(Watch).then_send(Event::Arrived).and(host(HostRequest::Devices))
            }
            Event::Arrived(store) => self.arrived(store, model),
            Event::Open(place) => {
                model.open = None;
                self.open_place(place, model)
            }
            Event::Window(shows) => model.show_window(&shows),
            Event::Launch(id) => self.launch(&id, model),
            Event::OpenFile { name, bytes } => {
                model.open = None;
                let file = Importing { name, bytes: std::sync::Arc::new(bytes), answers: Vec::new(), opened: true };
                render().and(host(HostRequest::Opened(file, model.style.unwrap_or(proposal::default_style()))))
            }
            Event::Home => self.home(model),
            Event::Focus(key) => {
                model.hold(&key);
                model.details.shown = None;
                render()
            }
            Event::Hold(side, key) => {
                let keys = model.side_keys(side);
                model.held_mut(side).hold(&key, &keys);
                render()
            }
            Event::Filter(text) => self.filter(text, model),
            Event::Perform(action) => self.perform(action, model),
            Event::Run(kinds) => self.run(kinds, model),
            Event::Key(id) => self.command(&id, model),
            Event::Letter(letter) => self.letter(&letter, braille::RowPressed::InHand, model),
            Event::FindLetter(letter) => self.find_letter(&letter, model),
            Event::ActOn(on, offered) => self.act_on(&on, &offered, model),
            Event::KeyOn(on, id) => self.key_on(&on, &id, model),
            Event::LetterOn(on, letter) => self.letter_on(&on, &letter, model),
            Event::Answer(answer) => self.answer(answer, model),
            Event::Cancel => {
                model.open = None;
                render()
            }
            Event::Day(step) => self.day_move(step, model),
            Event::RunDay(kinds) => {
                let actions = model.day_view().map(|day| day.actions).unwrap_or_default();
                self.run_among(&actions, &kinds, lumenna_records::Subject::Day, model)
            }
            Event::ShowBlock { series, date } => self.show_block(&series, &date, model),
            Event::Details(event) => self.details(event, model),
            Event::Typing(event) => self.typing(event, model),
            Event::Block(event) => self.block(event, model),
            Event::Proposal(event) => self.proposal(event, model),
            Event::Settings(event) => self.settings(event, model),
            Event::Devices(event) => self.devices(event, model),
            Event::Due(event) => self.due(event, model),
            Event::SyncStarted(answer) => self.sync_started(answer, model),
            Event::Synced(answer) => self.synced(answer),
            Event::SyncStatus(answer) => self.sync_status(answer, model),
            Event::Pairing(which, answer) => self.pairing(which, answer, model),
            Event::Answered(HostAnswer::Devices(result)) => self.devices_listed(result, model),
            Event::Answered(HostAnswer::Found(result, store)) => self.found(result, store, model),
            Event::Answered(HostAnswer::Listed(result)) => self.listed(*result, model),
            Event::Answered(HostAnswer::Saved(result)) => self.saved(*result, model.abilities.prints),
            Event::Answered(HostAnswer::Imported(result, store)) => self.imported(*result, store, model),
            Event::Answered(HostAnswer::Followed(result, back, store)) => self.imported(result.map(crate::host::Took::Said), store, model).and(open_back(back)),
            Event::CloseReminders => {
                model.reminders = None;
                render()
            }
            Event::PlanFrom(moment) => {
                model.plan_from = moment;
                Command::done()
            }
            Event::Background(event) => self.background(event, model),
            Event::Clock(style) => {
                model.style = Some(style);
                model.own_clock = true;
                Command::done()
            }
            Event::ClockSetting(style) => {
                model.style = Some(style);
                model.own_clock = false;
                // The lines and what is composed whole are drawn again in it.
                render()
            }
            Event::Checkboxes(shown) => {
                model.checkboxes = shown;
                render()
            }
            Event::Abilities(abilities) => {
                model.abilities = abilities;
                render()
            }
            Event::Capitals(capitals) => {
                model.capitals = capitals;
                render()
            }
            Event::PairingAs { called, nearby } => {
                model.pairing_as = Some((called, nearby));
                render()
            }
            Event::QuickAdd(text) => {
                // Add pressed twice adds one task: the line is on its way already.
                if model.sending(|what| *what == For::QuickAdd(text.clone())) {
                    return Command::done();
                }
                model.add_refused = None;
                let named = model.line.as_ref().map_or_else(|| model.named_here(), |line| line.named);
                let (number, sent) = write(model, HostRequest::AddTask { text: text.clone(), named }, For::QuickAdd(text));
                model.adding = Some(number);
                sent
            }
            Event::MoveBlock { block, grip, start, end } => self.move_block(&block, grip, start, end, model),
            Event::Undo => write(model, HostRequest::Undo, For::Nothing).1,
            Event::Redo => write(model, HostRequest::Redo, For::Nothing).1,
            Event::CameBack(returned) => self.came_back(returned),
            Event::Browse { address, back } => {
                let unopened = lumenna_records::calendar_accounts::NOT_OPENED.to_owned();
                Command::notify_shell(Opening { addresses: vec![address], unopened, back, screen: 0 }).into()
            }
            Event::Wrote(number, HostAnswer::Wrote(result, store)) => self.wrote(number, *result, store, model),
            Event::Wrote(number, HostAnswer::Applied(result, store)) => self.applied(number, *result, store, model),
            // Every write goes out with `write`, so its answer is one of those; anything else is a read's.
            Event::Wrote(_, answer) => self.dispatch(Event::Answered(answer), model),
            // None is asked for as a read.
            Event::Answered(HostAnswer::Wrote(..) | HostAnswer::Applied(..)) => Command::done(),
        }
    }
}
