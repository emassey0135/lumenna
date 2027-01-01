//! What a shell sends across BoltFFI (Android's, the web's): the app's events that a person's
//! doing makes.
//!
//! The app's [`Event`] also carries what its own effects answer — the store as it arrives, a
//! write's result, the network's word — which never crosses, and BoltFFI cannot leave a variant
//! out. So the shell's events are their own type here. Turning an [`Event`] back into one is an
//! exhaustive match, so a new event is sorted into one or the other where it is added.

use boltffi::data;
use crate::{Abilities, ActingOn, BackgroundEvent, BlockEvent, Capitals, DayMove, DetailsEvent, DevicesEvent, DueEvent, Event, ProposalEvent, SettingsEvent, Side, Typing};
use lumenna_records::drawing::Grip;
use lumenna_records::places::Place;
use lumenna_records::proposals::TimeStyle;
use lumenna_records::Offered;
use lumenna_records::{ActionKind, Answer};

/// Something the person did, or the shell says of itself: as [`Event`], less what the app's
/// own effects answer.
#[data]
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
// Sent once each, by value, across the boundary: boxing the large ones would only add an
// allocation to every event.
#[allow(clippy::large_enum_variant)]
pub enum ShellEvent {
    /// Go to a place.
    Open(Place),
    /// What a window was opened to show (`Turn::windows`), its first event; a place's own text
    /// (`route_id`) is one too.
    Window(String),
    /// Show Home: the places, then what can be done from anywhere. Only a shell that shows one.
    Home,
    /// The person moved to a row.
    Focus(String),
    /// The person moved to a row of a list beside the main one.
    Hold(Side, String),
    /// The filter typed above the list; empty for the place's own query again.
    Filter(String),
    /// Run an action a row offered, in short as the view gave it, on the row it names.
    ActOn(ActingOn, Offered),
    /// `Key` pressed on the row it names: put in hand first, and refused where the row has gone
    /// since it was drawn, rather than run on the row that took its place.
    KeyOn(ActingOn, String),
    /// `Letter` pressed on the row it names, as `KeyOn` a key.
    LetterOn(ActingOn, String),
    /// Run the first of these kinds the row in hand offers.
    Run(Vec<ActionKind>),
    /// A shared key pressed on the row in hand, by its `id` in `keys::SHARED`: what it runs
    /// is the core's, the same everywhere.
    Key(String),
    /// A braille device's letter pressed: runs what that letter runs on the row in hand
    /// (`lumenna_app::braille`), the same on every braille device.
    Letter(String),
    /// Moves the main list's row in hand to the next row, wrapping round, whose name starts with
    /// this letter, passing what is folded away; `landing` rises, and none found says so.
    FindLetter(String),
    /// The answer to the question open.
    Answer(Answer),
    /// Leave the question open unanswered.
    Cancel,
    /// Move through the days.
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
    /// What this shell keeps running in the background, or how turning it on or off went.
    Background(BackgroundEvent),
    /// The clock this shell says times in.
    Clock(TimeStyle),
    /// The clock this device's own `clock` setting says (`Device::clock_setting`), for a shell whose
    /// platform has none to follow: the setting stays among the settings, and this is sent again
    /// once it changes.
    ClockSetting(TimeStyle),
    /// How this shell writes its buttons, headings and questions.
    Capitals(Capitals),
    /// Whether this shell's list shows each task's checkbox, which says whether it is done.
    Checkboxes(bool),
    /// What this shell can do that settings depend on: whether it saves files, keeps a backup folder.
    Abilities(Abilities),
    /// What this shell is called in pairing's sentences ("this computer", "this watch"), and
    /// whether it finds devices on its own network or pairs only by code: for pairing's words.
    PairingAs {
        /// What it is called.
        called: String,
        /// Whether it finds devices nearby by itself.
        nearby: bool,
    },
    /// The moment proposals are made against, `YYYY-MM-DDTHH:MM` local, when the shell's clock
    /// is pinned for tests; none for now.
    PlanFrom(Option<String>),
    /// Add a task from a quick-add line.
    QuickAdd(String),
    /// A way in from outside the app was chosen, by its `id` in `lumenna_records::launch`, or a link
    /// into Lumenna was opened (`lumenna_records::links`), whole as the platform gave it.
    Launch(String),
    /// A file was opened in Lumenna from outside it: from a mail, a folder, a share sheet. It is read
    /// back and asked about before anything is taken in.
    OpenFile {
        /// Its name.
        name: String,
        /// Its contents.
        #[serde(with = "serde_bytes")]
        bytes: Vec<u8>,
    },
    /// A block dragged in the drawing was let go of, as `dragged` had it. One that repeats asks for
    /// which days.
    MoveBlock {
        /// The block, as `DrawnBox::block` names it.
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
}

impl From<ShellEvent> for Event {
    fn from(event: ShellEvent) -> Self {
        match event {
            ShellEvent::Open(place) => Event::Open(place),
            ShellEvent::Window(shows) => Event::Window(shows),
            ShellEvent::Home => Event::Home,
            ShellEvent::Focus(key) => Event::Focus(key),
            ShellEvent::Hold(side, key) => Event::Hold(side, key),
            ShellEvent::Filter(text) => Event::Filter(text),
            ShellEvent::ActOn(on, offered) => Event::ActOn(on, offered),
            ShellEvent::KeyOn(on, id) => Event::KeyOn(on, id),
            ShellEvent::LetterOn(on, letter) => Event::LetterOn(on, letter),
            ShellEvent::Run(kinds) => Event::Run(kinds),
            ShellEvent::Key(id) => Event::Key(id),
            ShellEvent::Letter(letter) => Event::Letter(letter),
            ShellEvent::FindLetter(letter) => Event::FindLetter(letter),
            ShellEvent::Answer(answer) => Event::Answer(answer),
            ShellEvent::Cancel => Event::Cancel,
            ShellEvent::Day(step) => Event::Day(step),
            ShellEvent::RunDay(kinds) => Event::RunDay(kinds),
            ShellEvent::ShowBlock { series, date } => Event::ShowBlock { series, date },
            ShellEvent::Details(event) => Event::Details(event),
            ShellEvent::Typing(event) => Event::Typing(event),
            ShellEvent::Block(event) => Event::Block(event),
            ShellEvent::Proposal(event) => Event::Proposal(event),
            ShellEvent::CloseReminders => Event::CloseReminders,
            ShellEvent::Settings(event) => Event::Settings(event),
            ShellEvent::Devices(event) => Event::Devices(event),
            ShellEvent::Due(event) => Event::Due(event),
            ShellEvent::Background(event) => Event::Background(event),
            ShellEvent::Clock(style) => Event::Clock(style),
            ShellEvent::ClockSetting(style) => Event::ClockSetting(style),
            ShellEvent::Capitals(capitals) => Event::Capitals(capitals),
            ShellEvent::Checkboxes(shown) => Event::Checkboxes(shown),
            ShellEvent::Abilities(abilities) => Event::Abilities(abilities),
            ShellEvent::PairingAs { called, nearby } => Event::PairingAs { called, nearby },
            ShellEvent::PlanFrom(moment) => Event::PlanFrom(moment),
            ShellEvent::QuickAdd(line) => Event::QuickAdd(line),
            ShellEvent::Launch(id) => Event::Launch(id),
            ShellEvent::OpenFile { name, bytes } => Event::OpenFile { name, bytes },
            ShellEvent::MoveBlock { block, grip, start, end } => Event::MoveBlock { block, grip, start, end },
            ShellEvent::CameBack(returned) => Event::CameBack(returned),
            ShellEvent::Undo => Event::Undo,
            ShellEvent::Redo => Event::Redo,
        }
    }
}

impl TryFrom<Event> for ShellEvent {
    type Error = Event;

    /// The shell's event an [`Event`] is, or the event back when it is one of the app's own.
    fn try_from(event: Event) -> Result<Self, Event> {
        Ok(match event {
            Event::Open(place) => ShellEvent::Open(place),
            Event::Window(shows) => ShellEvent::Window(shows),
            Event::Home => ShellEvent::Home,
            Event::Focus(key) => ShellEvent::Focus(key),
            Event::Hold(side, key) => ShellEvent::Hold(side, key),
            Event::Filter(text) => ShellEvent::Filter(text),
            Event::ActOn(on, offered) => ShellEvent::ActOn(on, offered),
            Event::KeyOn(on, id) => ShellEvent::KeyOn(on, id),
            Event::LetterOn(on, letter) => ShellEvent::LetterOn(on, letter),
            Event::Run(kinds) => ShellEvent::Run(kinds),
            Event::Key(id) => ShellEvent::Key(id),
            Event::Letter(letter) => ShellEvent::Letter(letter),
            Event::FindLetter(letter) => ShellEvent::FindLetter(letter),
            Event::Answer(answer) => ShellEvent::Answer(answer),
            Event::Cancel => ShellEvent::Cancel,
            Event::Day(step) => ShellEvent::Day(step),
            Event::RunDay(kinds) => ShellEvent::RunDay(kinds),
            Event::ShowBlock { series, date } => ShellEvent::ShowBlock { series, date },
            Event::Details(event) => ShellEvent::Details(event),
            Event::Typing(event) => ShellEvent::Typing(event),
            Event::Block(event) => ShellEvent::Block(event),
            Event::Proposal(event) => ShellEvent::Proposal(event),
            Event::CloseReminders => ShellEvent::CloseReminders,
            Event::Settings(event) => ShellEvent::Settings(event),
            Event::Devices(event) => ShellEvent::Devices(event),
            Event::Due(event) => ShellEvent::Due(event),
            Event::Background(event) => ShellEvent::Background(event),
            Event::Clock(style) => ShellEvent::Clock(style),
            Event::ClockSetting(style) => ShellEvent::ClockSetting(style),
            Event::Capitals(capitals) => ShellEvent::Capitals(capitals),
            Event::Checkboxes(shown) => ShellEvent::Checkboxes(shown),
            Event::Abilities(abilities) => ShellEvent::Abilities(abilities),
            Event::PairingAs { called, nearby } => ShellEvent::PairingAs { called, nearby },
            Event::PlanFrom(moment) => ShellEvent::PlanFrom(moment),
            Event::QuickAdd(line) => ShellEvent::QuickAdd(line),
            Event::Launch(id) => ShellEvent::Launch(id),
            Event::OpenFile { name, bytes } => ShellEvent::OpenFile { name, bytes },
            Event::MoveBlock { block, grip, start, end } => ShellEvent::MoveBlock { block, grip, start, end },
            Event::CameBack(returned) => ShellEvent::CameBack(returned),
            Event::Undo => ShellEvent::Undo,
            Event::Redo => ShellEvent::Redo,
            // A shell's events are screen 0's for now; another screen is the app's own to address.
            // Start is the app's own too, sent once as it is made: a second would watch twice.
            Event::Start
            | Event::On(..)
            | Event::Back(..)
            | Event::CloseScreen(_)
            | Event::SyncStarted(_)
            | Event::Synced(_)
            | Event::SyncStatus(_)
            | Event::Pairing(..)
            | Event::Arrived(_)
            | Event::Answered(_)
            | Event::Wrote(..)
            | Event::Browse { .. }
            // A whole action is the app's own to run; a shell names a row's in short.
            | Event::Perform(_) => return Err(event),
        })
    }
}
