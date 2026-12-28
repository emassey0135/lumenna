//! Replan from Now and Plan the Day: the core's proposal for the day, said in full, then made
//! as the person checks it.
//!
//! Each change starts checked. A change made alone can leave the day crowded, so after a
//! partial apply the host proposes again around what was left, and that is what is shown next;
//! the screen closes once nothing is left to propose. A refusal (the day moved since) is kept
//! on the screen, which asks for a new proposal with the same pins. Replan from Now's other
//! options each ask again with their pins, shown in place.

use crux_core::Command;
use crux_core::render::render;
use lumenna_records::LumennaError;
use lumenna_records::proposals::{DayPins, DayPlan, Replan, ReplanPins, TimeStyle};
use lumenna_records::{ActionKind, ProposalWords, proposal_words};
use serde::{Deserialize, Serialize};

use crate::host::{Arrival, For, HostRequest};
use crate::model::Screen;
use crate::{Effect, Event, Lumenna, say, write};

/// What the person does on a proposal's screen.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProposalEvent {
    /// Check or uncheck the change at this position.
    Check {
        /// Which change.
        index: u32,
        /// Whether it is to be made.
        on: bool,
    },
    /// Make the changes checked.
    Apply,
    /// Take the other option at this position instead: Replan from Now's alone.
    Take(u32),
    /// Close the screen.
    Close,
    /// Open Replan from Now over whatever is shown. An overrun warning's button is
    /// `DueEvent::Replan`, which goes to today and dismisses the warning once something is
    /// replanned; this one dismisses nothing.
    Replan,
}

/// Which proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Replan from Now.
    Replan,
    /// Plan the Day, for a day (ISO).
    PlanDay(String),
}

/// A proposal, either kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proposal {
    /// Replan from Now's.
    Replan(Replan),
    /// Plan the Day's.
    Day(DayPlan),
}

/// The pins a proposal is asked for with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pins {
    /// Replan from Now's.
    Replan(ReplanPins),
    /// Plan the Day's.
    Day(DayPins),
}

/// What applying made, and the proposal for the day as it now is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// What was made, as said.
    pub announcement: String,
    /// Anything else worth saying.
    pub notices: Vec<String>,
    /// What is proposed next.
    pub next: Proposal,
}

impl Proposal {
    /// What it says on showing: the whole proposal in a sentence or two.
    #[must_use]
    pub fn spoken(&self) -> String {
        let (announcement, notices) = match self {
            Self::Replan(r) => (&r.announcement, &r.notices),
            Self::Day(d) => (&d.announcement, &d.notices),
        };
        lumenna_records::words::spoken(announcement, notices)
    }

    /// How many changes it proposes.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Replan(r) => r.changes.len(),
            Self::Day(d) => d.sittings.len(),
        }
    }

    /// Whether it proposes nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The pins it was proposed with.
    #[must_use]
    pub fn pins(&self) -> Pins {
        match self {
            Self::Replan(r) => Pins::Replan(r.pins.clone()),
            Self::Day(d) => Pins::Day(d.pins.clone()),
        }
    }
}

/// A proposal's screen, open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    /// Which.
    pub kind: Kind,
    /// What is proposed, once the host has said.
    pub proposal: Option<Proposal>,
    /// Which changes are checked.
    pub checked: Vec<bool>,
    /// Why the last apply was refused.
    pub refusal: Option<String>,
    /// Counted: a new proposal is a new list, whose first check box takes focus.
    pub shown: u32,
    /// Waiting: for its first proposal, or for the host to apply this one.
    pub busy: bool,
    /// The write applying it went out as, until it is answered.
    pub applying: Option<u64>,
    /// Whether anything was made since the screen opened.
    pub made: bool,
}

impl Sheet {
    /// The screen for `kind`, waiting for its first proposal.
    #[must_use]
    pub fn new(kind: Kind) -> Self {
        Self { kind, proposal: None, checked: Vec::new(), refusal: None, shown: 0, busy: true, applying: None, made: false }
    }

    /// Shows `proposal`: every change checked.
    pub fn show(&mut self, proposal: Proposal) {
        self.checked = vec![true; proposal.len()];
        self.proposal = Some(proposal);
        self.shown += 1;
        self.busy = false;
    }
}

/// One change, as its line says it.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeView {
    /// The change, as a sentence in the clock asked for.
    pub sentence: String,
    /// Why, for a sitting: its suggestion's sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Whether it is to be made.
    pub checked: bool,
    /// Whether it is to be made, said: "checked", "not checked".
    pub state: String,
    /// Its line, the change then whether it is to be made: "Gym moves to 6:00 PM, checked".
    pub line: String,
    /// What a check box says as it changes: what a change is called, then its state: "Change,
    /// not checked".
    pub toggled: String,
    /// Its line, then why where it says: the whole row for a list that reads one line per row
    /// and has nowhere else to put the reason. "Write report at 9:00 AM, checked. Suggested
    /// because overdue."
    pub read: String,
}

/// A proposal's screen as shown.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalView {
    /// Which: `replan` or `plan_day`.
    pub kind: ActionKind,
    /// Every word of the screen, the core's.
    pub words: ProposalWords,
    /// Whether a proposal has come yet.
    pub ready: bool,
    /// Its title, then the whole proposal, as one line to read as it opens.
    pub heading: String,
    /// The whole proposal in a sentence or two.
    pub announcement: String,
    /// Each change.
    pub changes: Vec<ChangeView>,
    /// What does not fit anywhere.
    pub unfit: Vec<String>,
    /// Each of [`unfit`](Self::unfit) as a row of its own, said with what it is: "Does not fit:
    /// Laundry".
    pub unfit_lines: Vec<String>,
    /// The button that makes what is checked, with what becomes of a change left unchecked, as one
    /// row for a list that reads a line each: "Make the changes checked. One left unchecked is
    /// proposed around".
    pub apply_line: String,
    /// Other ways to replan, each its sentence.
    pub others: Vec<String>,
    /// Why the last apply was refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
    /// Counted: a new proposal is a new list.
    pub shown: u32,
    /// Something on its way: the buttons wait.
    pub busy: bool,
}

/// The screen as shown.
#[must_use]
pub fn view(screen: &Sheet) -> ProposalView {
    let kind = match screen.kind {
        Kind::Replan => ActionKind::Replan,
        Kind::PlanDay(_) => ActionKind::PlanDay,
    };
    let checked = |at: usize| screen.checked.get(at).copied().unwrap_or(true);
    let (announcement, changes, unfit, others) = match &screen.proposal {
        None => (String::new(), Vec::new(), Vec::new(), Vec::new()),
        Some(p @ Proposal::Replan(r)) => (
            p.spoken(),
            r.changes.iter().enumerate().map(|(at, c)| ChangeView { sentence: c.sentence.clone(), reason: None, checked: checked(at), state: lumenna_records::words::checked(checked(at)), line: String::new(), toggled: String::new(), read: String::new() }).collect(),
            r.unplaceable.clone(),
            r.alternatives.iter().map(|a| a.sentence.clone()).collect(),
        ),
        Some(p @ Proposal::Day(d)) => (
            p.spoken(),
            d.sittings
                .iter()
                .enumerate()
                .map(|(at, s)| ChangeView { sentence: s.sentence.clone(), reason: s.reason.clone(), checked: checked(at), state: lumenna_records::words::checked(checked(at)), line: String::new(), toggled: String::new(), read: String::new() })
                .collect(),
            d.unfit.clone(),
            Vec::new(),
        ),
    };
    ProposalView {
        kind,
        words: proposal_words(kind),
        ready: screen.proposal.is_some(),
        heading: String::new(),
        announcement,
        changes,
        unfit,
        unfit_lines: Vec::new(),
        apply_line: String::new(),
        others,
        refusal: screen.refusal.clone(),
        shown: screen.shown,
        busy: screen.busy,
    }
}

/// The clock a proposal is asked for in, until a shell says.
#[must_use]
pub const fn default_style() -> TimeStyle {
    TimeStyle::TwentyFourHour
}

impl Lumenna {
    /// Opens a proposal's screen and asks for its first proposal.
    pub(crate) fn propose(&self, kind: Kind, model: &mut Screen) -> Command<Effect, Event> {
        model.proposal = Some(Sheet::new(kind));
        model.proposal_made = false;
        self.repropose(None, model)
    }

    /// Proposes the open screen's day again with `pins`, from the store as it is: shown and
    /// said in place, or why not.
    pub(crate) fn repropose(&self, pins: Option<Pins>, model: &mut Screen) -> Command<Effect, Event> {
        let style = model.style.unwrap_or(default_style());
        let from = planned_from(model);
        let (Some(store), Some(screen)) = (&model.store, &mut model.proposal) else { return Command::done() };
        let now = from.unwrap_or_else(|| store.now.clone());
        let proposed = match (&screen.kind, pins) {
            (Kind::Replan, pins) => {
                let pins = match pins {
                    Some(Pins::Replan(pins)) => pins,
                    _ => lumenna_records::proposals::ReplanPins::default(),
                };
                lumenna_records::replan::propose(&store.snapshot, style, pins, &now, true).map(Proposal::Replan)
            }
            (Kind::PlanDay(date), pins) => {
                let pins = match pins {
                    Some(Pins::Day(pins)) => pins,
                    _ => lumenna_records::proposals::DayPins::default(),
                };
                lumenna_records::dayplan::propose(&store.snapshot, Some(date), style, &pins, &now).map(Proposal::Day)
            }
        };
        match proposed {
            Ok(proposal) => {
                let said = proposal.spoken();
                screen.show(proposal);
                render().and(say(said))
            }
            Err(error) => {
                screen.busy = false;
                screen.refusal = Some(error.message().to_owned());
                render().and(say(error.message()))
            }
        }
    }

    pub(crate) fn proposal(&self, event: ProposalEvent, model: &mut Screen) -> Command<Effect, Event> {
        if event == ProposalEvent::Replan {
            return self.propose(Kind::Replan, model);
        }
        let Some(screen) = &mut model.proposal else { return Command::done() };
        match event {
            ProposalEvent::Check { index, on } => {
                if let Some(checked) = screen.checked.get_mut(index as usize) {
                    *checked = on;
                }
                render()
            }
            ProposalEvent::Apply => {
                let Some(proposal) = screen.proposal.clone() else { return Command::done() };
                if screen.busy {
                    return Command::done();
                }
                screen.busy = true;
                let accepted = screen.checked.iter().enumerate().filter(|(_, on)| **on).map(|(at, _)| at).collect();
                let now = model.plan_from.clone();
                let (number, sent) = write(model, HostRequest::Apply { proposal, accepted, now }, For::Proposal(None));
                if let Some(screen) = &mut model.proposal {
                    screen.applying = Some(number);
                }
                render().and(sent)
            }
            ProposalEvent::Take(index) => {
                let Some(Proposal::Replan(replan)) = &screen.proposal else { return Command::done() };
                let Some(other) = replan.alternatives.get(index as usize) else { return Command::done() };
                let pins = Some(Pins::Replan(other.pins.clone()));
                screen.refusal = None;
                self.repropose(pins, model)
            }
            ProposalEvent::Close => {
                let applying = screen.applying;
                model.proposal_made = screen.made;
                model.proposal = None;
                // One still being applied dismisses the warning it was opened from once it has.
                if let Some(writing) = model.under_way.iter_mut().find(|writing| Some(writing.number) == applying) {
                    writing.what = For::Proposal(model.replanning.take());
                }
                render().and(self.replanned(model))
            }
            ProposalEvent::Replan => Command::done(),
        }
    }

    pub(crate) fn applied(&self, number: u64, result: Result<Applied, LumennaError>, store: Option<Arrival>, model: &mut Screen) -> Command<Effect, Event> {
        if let Some(store) = store {
            model.take(store);
            model.settle();
        }
        let what = model.answered(number);
        let Some(screen) = model.proposal.as_mut().filter(|screen| screen.applying == Some(number)) else {
            // Its screen was closed meanwhile, another's perhaps open since: said all the same.
            return match result {
                Ok(applied) => {
                    let dealt = match what {
                        For::Proposal(Some(warning)) => self.dealt_by_replanning(warning, model),
                        _ => Command::done(),
                    };
                    render().and(say(lumenna_records::words::spoken(&applied.announcement, &applied.notices))).and(dealt)
                }
                Err(error) => render().and(say(error.message())),
            };
        };
        screen.applying = None;
        match result {
            Ok(applied) => {
                screen.made = true;
                screen.refusal = None;
                let said = lumenna_records::words::spoken(&applied.announcement, &applied.notices);
                // Nothing left to propose: the screen closes, saying what was made.
                if applied.next.is_empty() {
                    model.proposal_made = true;
                    model.proposal = None;
                    return render().and(say(said)).and(self.replanned(model));
                }
                screen.show(applied.next);
                render().and(say(said))
            }
            // The day moved since: why is kept here, and the day as it now is proposed.
            Err(error) => {
                screen.refusal = Some(error.message().to_owned());
                let pins = screen.proposal.as_ref().map(Proposal::pins);
                let said = say(error.message());
                render().and(said).and(self.repropose(pins, model))
            }
        }
    }
}

/// The moment the shell pinned proposals to (`Event::PlanFrom`), in this device's zone.
fn planned_from(model: &Screen) -> Option<jiff::ZonedDateTime> {
    let moment = model.plan_from.as_deref()?.parse::<jiff::civil::DateTime>().ok()?;
    moment.to_zoned_datetime(jiff::tz::TimeZone::system()).ok()
}

/// The lines a proposal's screen reads, composed once its words are in the shell's capitals: its
/// heading, and each change's line and what its check box says as it changes.
pub(crate) fn compose(view: &mut ProposalView) {
    view.heading = [view.words.title.as_str(), view.announcement.as_str()]
        .iter()
        .map(|part| part.trim().trim_end_matches('.'))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(". ");
    if !view.announcement.trim().is_empty() && view.announcement.trim_end().ends_with('.') {
        view.heading.push('.');
    }
    for change in &mut view.changes {
        change.line = format!("{}, {}", change.sentence, change.state);
        change.toggled = format!("{}, {}", view.words.item, change.state);
        change.read = match change.reason.as_deref().map(str::trim).filter(|reason| !reason.is_empty()) {
            Some(reason) => format!("{}. {reason}", change.line),
            None => change.line.clone(),
        };
    }
    view.unfit_lines = view.unfit.iter().map(|line| format!("{}: {line}", view.words.unfit)).collect();
    view.apply_line = crate::screen::prompt(&[view.words.apply.as_str(), view.words.hint.as_str()]);
}
