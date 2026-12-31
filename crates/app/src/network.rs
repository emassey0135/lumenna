//! What reaches other devices: syncing, and pairing a new one.
//!
//! These are asynchronous everywhere — a round waits on the network, a pairing on another
//! device and on the person — so the bridge does not answer them as it answers the store's
//! requests. It hands each to the platform's runner, which answers it when it can: a pairing
//! more than once, as it shows a code, then words to compare, then how it ended.

use crux_core::capability::Operation;
use crux_core::Command;
use crux_core::render::render;
use lumenna_records::{Action, Answer, Change, LumennaError, PairBy, PairingNote, PairingWords};
use lumenna_records::calendar_accounts::CalendarSignIn;
use lumenna_records::fields::{pairing_match, pairing_note};
use lumenna_records::types::DeviceList;
use serde::{Deserialize, Serialize};

use crate::host::HostRequest;
use crate::model::Screen;
use crate::{Effect, Event, Lumenna, host, network_request, network_tell, say};

/// Something asked of the network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkRequest {
    /// Keep this device in sync while the app runs.
    StartSync,
    /// Sync with every paired device now.
    SyncNow,
    /// How syncing is going, as one sentence.
    Status,
    /// Pair with another device.
    Pair {
        /// How the two meet.
        by: PairBy,
        /// What this device is called on the others.
        name: String,
    },
    /// Whether the words shown match on the other device.
    Confirm {
        /// Which words: the number they came with.
        number: u32,
        /// Whether they match.
        matched: bool,
    },
    /// Give up the pairing under way.
    CancelPairing,
    /// Run an action a service has to answer first (`lumenna_records::accounts::needs_network`).
    Act {
        /// The action.
        action: Box<Action>,
        /// What it was answered.
        answer: Answer,
    },
    /// Sign in to a service that keeps calendars, and follow them. Answered as [`Act`](Self::Act) is, after
    /// a [`Browse`](NetworkAnswer::Browse) where that is done in the person's browser.
    SignIn(Box<CalendarSignIn>),
    /// The page of the sign-in under way came back to the app at this address, or was closed with none. Said
    /// back only where nothing waited for it.
    CameBack(Option<String>),
    /// Read the calendars followed here that are due, whether or not there is another device to sync
    /// with. What they changed comes as any change to the store does.
    ReadCalendars,
}

/// What the network answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum NetworkAnswer {
    /// Done, with nothing to say: syncing started, an answer taken.
    Done,
    /// Something to say: a round's report, syncing's status, a failure.
    Said(String),
    /// A pairing waiting to be dialled shows this code.
    Code(String),
    /// The words to compare on both devices.
    Words {
        /// Which question this is, for its answer to name.
        number: u32,
        /// The three words, in order.
        words: Vec<String>,
    },
    /// Something happened while the pairing goes on. Words asked about before it are no longer.
    Note(PairingNote),
    /// The pairing ended: what it made, or why not.
    Paired(Result<String, String>),
    /// The person signs in in their browser: what comes of it is answered once they have.
    Browse {
        /// At this address.
        address: String,
        /// The scheme of the address it comes back to, where that is the app ([`Opening::back`](crate::Opening::back)).
        back: Option<String>,
    },
    /// What the action did, written in the store already, or why not.
    Acted(Box<Result<Change, String>>),
}

impl Operation for NetworkRequest {
    type Output = NetworkAnswer;
}

/// What the person does on the Devices page.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DevicesEvent {
    /// The page is shown: list the devices, and how syncing is going.
    Show,
    /// Sync now.
    SyncNow,
    /// Something done while pairing.
    Pair(PairEvent),
}

/// What the person does while pairing.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PairEvent {
    /// The pairing screen opens, this device's name to start from. A pairing still under way on it is
    /// given up.
    Open(String),
    /// What this device is to be called.
    Name(String),
    /// The other device's code, as typed.
    Code(String),
    /// Look for another device that looks on this network; while waiting, the wait is given up
    /// first.
    Find,
    /// Show a code and wait for a device that has it; while looking, that is given up first.
    Wait,
    /// Go to the device showing the code typed; while looking or waiting, that is given up first.
    Join,
    /// Whether the words of question `number` match, as [`PairingView::number`] had it. Nothing is
    /// done if those are not asked about any more.
    Answer {
        /// Which words.
        number: u32,
        /// Whether they match.
        matched: bool,
    },
    /// Give up: the pairing under way, else the screen.
    Cancel,
}

/// A pairing, while its screen is open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pairing {
    /// What this device is to be called.
    pub name: String,
    /// The other device's code, as typed.
    pub theirs: String,
    /// This device's code, while it waits to be dialled.
    pub mine: Option<String>,
    /// Whether a pairing is under way.
    pub running: bool,
    /// Whether the pairing under way looks or waits, so that a code may still be entered instead.
    pub waiting: bool,
    /// Whether it looks on this network, showing no code.
    pub finding: bool,
    /// The words to compare, while they are asked about.
    pub words: Option<Vec<String>>,
    /// Which question about words was asked last.
    pub number: u32,
    /// Whether the person here has said the words match, the other device's answer still to come.
    pub agreed: bool,
    /// What went wrong.
    pub problem: Option<String>,
    /// What last happened that ended nothing, until something else does.
    pub note: Option<PairingNote>,
    /// What was chosen while another way was under way: begun once that has been given up.
    pub then: Option<PairBy>,
    /// How many have been started on this screen, the one under way the last of them.
    pub which: u64,
}

/// The Devices page's state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Devices {
    /// The paired devices, once the host has said.
    pub list: Option<DeviceList>,
    /// How syncing is going, once the network has said.
    pub status: Option<String>,
}

/// The pairing screen as shown.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingView {
    /// What this device is to be called.
    pub name: String,
    /// The other device's code, as typed.
    pub theirs: String,
    /// This device's code, while it waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mine: Option<String>,
    /// Whether a pairing is under way.
    pub running: bool,
    /// Whether it looks or waits, so that a code may be entered instead: not while words are asked
    /// about, or agreed to here.
    pub waiting: bool,
    /// Whether it looks on this network, showing no code.
    #[serde(default)]
    pub finding: bool,
    /// The words to compare, while asked about: the question is the core's words'. They go when they
    /// are answered, and by themselves when the other device's person said no first or it has gone:
    /// a dialog asking about them closes then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<String>>,
    /// Which question about words this is, for [`PairEvent::Answer`]: a new number is a new question,
    /// even of the same words.
    #[serde(default)]
    pub number: u32,
    /// What went wrong.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// What it goes on after or waits for, as `status` says it: a no to the words, more than one
    /// device looking, the other device's answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub going_on: Option<String>,
    /// This device's code as a line, while it waits: "This device's code: 1234-5678".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mine_line: Option<String>,
    /// The question about the words, whole, while asked: what it says, then the words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matching: Option<String>,
    /// Where pairing stands, as one line: what went wrong, else waiting for the other device's
    /// answer, what happened that it goes on after, looking, waiting with the code shown, opening,
    /// connecting, or what it says before anything starts.
    pub status: String,
    /// The question about the words as one line, its title then [`matching`](Self::matching),
    /// for a list that reads it as a row of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
}

impl PairingView {
    /// Its [`status`](Self::status) and [`question`](Self::question), in `words` as cased, `intro`
    /// the words before anything starts as the screen says them.
    pub(crate) fn compose(&mut self, words: &PairingWords, intro: &str) {
        self.status = match (&self.problem, &self.going_on) {
            (Some(problem), _) => problem.clone(),
            (None, Some(going_on)) => going_on.clone(),
            _ if self.finding => words.looking.clone(),
            _ if self.mine.is_some() => words.waiting.clone(),
            _ if self.running && self.waiting => words.opening.clone(),
            _ if self.running => words.connecting.clone(),
            _ => intro.to_owned(),
        };
        self.question = self.matching.as_ref().map(|matching| format!("{} {matching}", words.match_title));
    }
}

/// The Devices page as shown.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevicesView {
    /// Every sentence and button of pairing, in the shell's capitals.
    pub words: PairingWords,
    /// The paired devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<DeviceList>,
    /// How syncing is going.
    pub status: String,
    /// Whether this device keeps in sync now.
    pub syncing: bool,
    /// The pairing screen, while open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing: Option<PairingView>,
    /// Where pairing stands, for a page that shows it as a line: the pairing's `status` while one
    /// is open, else what pairing says before one starts.
    #[serde(default)]
    pub pairing_status: String,
}

impl Pairing {
    /// Whether another way to pair may be gone over to: while it looks or waits, but not once words
    /// are asked about or agreed to, which another device's person may be answering.
    fn may_change(&self) -> bool {
        self.waiting && self.words.is_none() && !self.agreed
    }

    /// As shown.
    #[must_use]
    pub fn view(&self, words: &PairingWords) -> PairingView {
        let mut view = PairingView {
            name: self.name.clone(),
            theirs: self.theirs.clone(),
            mine: self.mine.clone(),
            running: self.running,
            waiting: self.may_change(),
            finding: self.finding,
            words: self.words.clone(),
            number: self.number,
            problem: self.problem.clone(),
            going_on: if self.agreed {
                Some(words.finishing.clone())
            } else {
                self.note.as_ref().map(|note| pairing_note(words, note, self.finding))
            },
            mine_line: self.mine.as_ref().map(|code| lumenna_records::fields::my_code_line(words, code)),
            matching: self.words.as_ref().map(|three| pairing_match(words, three, self.finding)),
            status: String::new(),
            question: None,
        };
        view.compose(words, &words.intro);
        view
    }
}


/// Gives up the pairing `screen` has under way, if it has one: nobody would be there to answer for it,
/// and a yes meant for another must never be its.
pub(crate) fn give_up(screen: &Screen) -> Command<Effect, Event> {
    match &screen.pairing {
        Some(pairing) if pairing.running => network_tell(NetworkRequest::CancelPairing),
        _ => Command::done(),
    }
}

/// Starts a pairing, the two devices meeting `by`. What comes of it is said with a number of its own,
/// so that nothing one given up still says is taken for the next.
fn start_pairing(pairing: &mut Pairing, by: PairBy, words: &PairingWords) -> Command<Effect, Event> {
    pairing.which += 1;
    let which = pairing.which;
    pairing.problem = None;
    pairing.note = None;
    pairing.running = true;
    pairing.waiting = !matches!(by, PairBy::Join(_));
    pairing.finding = by == PairBy::Find;
    let said = match by {
        PairBy::Find => words.looking.clone(),
        PairBy::Wait => words.opening.clone(),
        PairBy::Join(_) => words.connecting.clone(),
    };
    pairing.then = None;
    let name = pairing.name.trim().to_owned();
    let pair: Command<Effect, Event> = Command::stream_from_shell(NetworkRequest::Pair { by, name }).then_send(move |answer| Event::Pairing(which, answer));
    render().and(say(said)).and(pair)
}

impl Lumenna {
    pub(crate) fn devices(&self, event: DevicesEvent, model: &mut Screen) -> Command<Effect, Event> {
        match event {
            DevicesEvent::Show => {
                model.sync_failed = false;
                model.devices = Some(Devices::default());
                model.devices_held = crate::held::Held::default();
                render().and(host(HostRequest::Devices)).and(network_request(NetworkRequest::Status, Event::SyncStatus))
            }
            DevicesEvent::SyncNow => say(lumenna_records::words::syncing()).and(network_request(NetworkRequest::SyncNow, Event::Synced)),
            DevicesEvent::Pair(event) => self.pair(event, model),
        }
    }

    pub(crate) fn pair(&self, event: PairEvent, model: &mut Screen) -> Command<Effect, Event> {
        if let PairEvent::Open(name) = event {
            let given_up = give_up(model);
            let which = model.pairing.as_ref().map_or(0, |pairing| pairing.which);
            model.pairing = Some(Pairing { name, which, ..Pairing::default() });
            return render().and(given_up);
        }
        let words = model.pairing_words();
        let Some(pairing) = &mut model.pairing else { return Command::done() };
        match event {
            PairEvent::Open(_) => Command::done(),
            PairEvent::Name(name) => {
                pairing.name = name;
                render()
            }
            PairEvent::Code(code) => {
                pairing.theirs = code;
                render()
            }
            PairEvent::Find | PairEvent::Wait => {
                let by = if event == PairEvent::Find { PairBy::Find } else { PairBy::Wait };
                if !pairing.running {
                    return start_pairing(pairing, by, &words);
                }
                // One pairing at a time: the same way again does nothing, and the other gives up
                // the one under way first, as the last one chosen before that is done.
                if pairing.then.is_some() {
                    pairing.then = Some(by);
                } else if pairing.may_change() && pairing.finding != (by == PairBy::Find) {
                    pairing.then = Some(by);
                    return network_tell(NetworkRequest::CancelPairing);
                }
                Command::done()
            }
            PairEvent::Join => {
                // Taken as typed: a code read out in groups and typed with spaces between them is
                // the same code.
                let code: String = pairing.theirs.split_whitespace().collect();
                if code.is_empty() {
                    pairing.problem = Some(words.need_code.clone());
                    return render().and(say(words.need_code));
                }
                if !pairing.running {
                    return start_pairing(pairing, PairBy::Join(code), &words);
                }
                // One pairing at a time: a code entered while looking or waiting gives that up first.
                if pairing.then.is_some() {
                    pairing.then = Some(PairBy::Join(code));
                } else if pairing.may_change() {
                    pairing.then = Some(PairBy::Join(code));
                    return render().and(say(words.switching)).and(network_tell(NetworkRequest::CancelPairing));
                }
                Command::done()
            }
            PairEvent::Answer { number, matched } => {
                if pairing.words.is_none() || number != pairing.number {
                    return Command::done();
                }
                pairing.words = None;
                pairing.agreed = matched;
                let said = if matched { words.finishing } else { words.refusing };
                render().and(say(said)).and(network_tell(NetworkRequest::Confirm { number, matched }))
            }
            PairEvent::Cancel => {
                if pairing.running {
                    // What was to begin once it ended is given up with it.
                    pairing.then = None;
                    return network_tell(NetworkRequest::CancelPairing);
                }
                model.pairing = None;
                render()
            }
        }
    }

    pub(crate) fn pairing(&self, which: u64, answer: NetworkAnswer, model: &mut Screen) -> Command<Effect, Event> {
        let words = model.pairing_words();
        let Some(pairing) = model.pairing.as_mut().filter(|pairing| pairing.running && pairing.which == which) else {
            return Command::done();
        };
        match answer {
            NetworkAnswer::Done | NetworkAnswer::Said(_) | NetworkAnswer::Browse { .. } | NetworkAnswer::Acted(_) => Command::done(),
            NetworkAnswer::Code(code) => {
                pairing.mine = Some(code);
                render().and(say(words.waiting))
            }
            NetworkAnswer::Words { number, words: three } => {
                pairing.note = None;
                pairing.number = number;
                pairing.words = Some(three);
                render()
            }
            NetworkAnswer::Note(note) => {
                pairing.agreed = false;
                pairing.words = None;
                // That the words differ was said as the person answered.
                let said = match note {
                    PairingNote::Refused if pairing.finding => words.still_looking,
                    PairingNote::Refused => words.still_waiting,
                    _ => pairing_note(&words, &note, pairing.finding),
                };
                pairing.note = Some(note);
                render().and(say(said))
            }
            NetworkAnswer::Paired(Ok(said)) => {
                model.pairing = None;
                model.sync_failed = false;
                render().and(say(said)).and(host(HostRequest::Devices))
            }
            NetworkAnswer::Paired(Err(why)) => {
                pairing.running = false;
                pairing.finding = false;
                pairing.agreed = false;
                pairing.note = None;
                pairing.mine = None;
                pairing.words = None;
                if let Some(next) = pairing.then.take() {
                    return start_pairing(pairing, next, &words);
                }
                pairing.problem = Some(why.clone());
                render().and(say(why))
            }
        }
    }

    pub(crate) fn sync_started(&self, answer: NetworkAnswer, model: &mut Screen) -> Command<Effect, Event> {
        match answer {
        // Asked again when the person next shows the devices or pairs one, not at every refresh.
        NetworkAnswer::Said(why) => {
            model.sync_asked = false;
            model.sync_failed = true;
            say(lumenna_records::words::sync_not_started(&why))
        }
        _ => {
            model.syncing = true;
            if model.devices.is_some() {
                return render().and(network_request(NetworkRequest::Status, Event::SyncStatus));
            }
            render()
        }
    }
    }

    pub(crate) fn synced(&self, answer: NetworkAnswer) -> Command<Effect, Event> {
        let said = match answer {
            NetworkAnswer::Said(said) => said,
            _ => String::new(),
        };
        say(said).and(host(HostRequest::Devices))
    }

    pub(crate) fn sync_status(&self, answer: NetworkAnswer, model: &mut Screen) -> Command<Effect, Event> {
        if let (NetworkAnswer::Said(status), Some(devices)) = (answer, &mut model.devices) {
            devices.status = Some(status);
        }
        render()
    }

    pub(crate) fn devices_listed(&self, result: Result<lumenna_records::types::DeviceList, LumennaError>, model: &mut Screen) -> Command<Effect, Event> {
        let Ok(list) = result else { return Command::done() };
        // Another device paired: keep in sync with it while the app runs.
        let start = !model.sync_asked && !model.sync_failed && list.devices.iter().any(|d| !d.this_device);
        if let Some(devices) = &mut model.devices {
            devices.list = Some(list);
        }
        if start {
            model.sync_asked = true;
            return render().and(network_request(NetworkRequest::StartSync, Event::SyncStarted));
        }
        render()
    }
}
