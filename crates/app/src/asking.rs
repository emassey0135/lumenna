//! The question open, and running a row's action: what it asks, what an answer does, what a
//! write leaves in hand and where it leads.

use crux_core::Command;
use crux_core::render::render;
use lumenna_records::calendar_accounts::CalendarSignIn;
use lumenna_records::hooks::{self, HookDraft};
use lumenna_records::places::Place;
use lumenna_records::{Action, ActionKind, Answer, Change, Choices, LumennaError, Offered, Question, Subject, not_offered, resolve, templates};

use crate::braille::RowPressed;
use crate::host::{Arrival, For, HostRequest, Importing};
use crate::model::Screen;
use crate::network::NetworkRequest;
use crate::{BlockEvent, Effect, Event, Lumenna, Opening, blockform, host, network_request, network_tell, proposal, refused, say, spoken, write};

/// What a question open is for.
#[derive(Debug, Clone, PartialEq)]
// One at a time, in the model: the size of the largest is no cost worth a box.
#[allow(clippy::large_enum_variant)]
pub enum Purpose {
    /// A row's action asking before it runs.
    Action(Action),
    /// Which day to go to.
    GoToDay,
    /// A new saved filter: its name first, then its query.
    NewFilter(Option<String>),
    /// Which occurrences of a repeating block a change is for, before its form opens: the
    /// block, and its day as it is said ("Tomorrow"). With an edit, dragged, it is made at once,
    /// with no form.
    EditWhich(lumenna_records::types::PlanBlock, String, Option<Box<lumenna_records::types::BlockEdit>>),
    /// Which day's blocks a pick is to offer, its Another Day chosen: the action picking.
    PickDay(Action),
    /// Which day what a template picked holds begins, asked where something in it has a day: New
    /// from Template, and that question.
    TemplateDay(Action, Question),
    /// Which template to rename or delete, New from Template's last choice.
    ManageTemplates,
    /// Which of a row's actions of one kind a braille letter runs: Stop Waiting, on a task waiting
    /// on several.
    Which(Vec<Action>),
    /// What a column of a file being imported is, or which way round its dates are: the file, with
    /// the answers so far, and the question. Nothing is written until the last is answered.
    Import(Importing, String),
    /// Whether to import a file opened from outside Lumenna, and the question, which reads it back.
    OpenFile(Importing, Question),
    /// The next thing signing in to a calendar service asks, one at a time: what was answered so far.
    SignIn(CalendarSignIn),
    /// The next thing setting up a hook asks, one at a time.
    Hook(Box<HookDraft>),
    /// Which hook to try, change or delete.
    ManageHooks,
    /// What to print, with this day in hand.
    Print(jiff::civil::Date),
}

impl Lumenna {
    /// Print: which day, week or month, what is shown first, and whether as braille.
    pub(crate) fn print(&self, model: &mut Screen) -> Command<Effect, Event> {
        let Some(today) = model.store.as_ref().map(|store| store.now.date()) else { return Command::done() };
        let shown = model.period_shown();
        let day = match model.place() {
            _ if shown.is_some() => model.period_day_in_hand(),
            Place::Today if !model.home => model.day,
            _ => None,
        };
        let day = day.unwrap_or(today);
        let store = model.store.as_ref().expect("it was there");
        let mut open = Open::new(Purpose::Print(day));
        open.choices = Some(lumenna_records::paper::choices(&store.snapshot, shown, day, today));
        model.open = Some(open);
        render()
    }
}

/// What a pick's Another Day is picked by: Put in a Block's, offering a further day's blocks.
pub const ANOTHER_DAY: &str = "another-day";


/// A question open.
#[derive(Debug, Clone, PartialEq)]
pub struct Open {
    /// What it is for.
    pub purpose: Purpose,
    /// What a pick offers, once the host has said.
    pub choices: Option<Choices>,
    /// Why the last answer was refused: the question stays open with it.
    pub refusal: Option<String>,
    /// What was picked, for a pick that asks a second question once one is: how long a
    /// sitting is meant to take.
    pub picked: Option<String>,
    /// The answer last given, a line typed or a choice's identifier: where a place renamed or
    /// made is to be found.
    pub answered: Option<String>,
    /// The write the answer went out as, until it is answered: only that write's answer closes
    /// the question, or keeps it open with why.
    pub writing: Option<u64>,
    /// Which question this is among those the screen has asked, from one; none until it is shown.
    pub number: u32,
    /// The line last typed in answer, kept for the field when the answer is refused.
    pub typed: Option<String>,
}


impl Open {
    pub(crate) fn new(purpose: Purpose) -> Self {
        Self { purpose, choices: None, refusal: None, picked: None, answered: None, writing: None, number: 0, typed: None }
    }

    /// Whether the line it asks for is a secret.
    pub(crate) fn asks_a_secret(&self) -> bool {
        match &self.purpose {
            Purpose::SignIn(signing) => signing.asks_a_secret(),
            _ => self.action().is_some_and(lumenna_records::accounts::asks_a_secret),
        }
    }

    /// The action asking, if it is one.
    pub(crate) fn action(&self) -> Option<&Action> {
        match &self.purpose {
            Purpose::Action(action) | Purpose::PickDay(action) | Purpose::TemplateDay(action, _) => Some(action),
            Purpose::GoToDay | Purpose::EditWhich(..) | Purpose::NewFilter(_) | Purpose::Which(_) | Purpose::Import(..) | Purpose::OpenFile(..) | Purpose::ManageTemplates | Purpose::SignIn(_) | Purpose::Hook(_) | Purpose::ManageHooks | Purpose::Print(_) => None,
        }
    }

    /// The field picked of a project's Fields, which is then asked what it says.
    pub(crate) fn picked_field(&self) -> Option<&lumenna_records::Choice> {
        self.action().filter(|action| action.kind == ActionKind::Fields)?;
        self.choices.as_ref()?.choices.iter().find(|choice| Some(&choice.id) == self.picked.as_ref())
    }

    /// What to ask now, a question of the app's own in sentence case where `sentence`.
    pub(crate) fn question(&self, sentence: bool) -> Question {
        match &self.purpose {
            Purpose::Action(_) if let Some(field) = self.picked_field() => lumenna_records::custom::field_question(field),
            Purpose::Action(_) if self.picked.is_some() => lumenna_records::length_question(),
            Purpose::Action(action) => action.question.clone(),
            Purpose::GoToDay | Purpose::PickDay(_) => lumenna_records::go_to_day_question(),
            Purpose::TemplateDay(_, question) | Purpose::OpenFile(_, question) => question.clone(),
            Purpose::ManageTemplates => templates::manage_question(),
            Purpose::Print(_) => lumenna_records::paper::question(),
            Purpose::SignIn(signing) => signing.question().expect("one is asked only while something is left to ask"),
            Purpose::Hook(draft) => draft.question().expect("one is asked only while something is left to ask"),
            Purpose::ManageHooks => hooks::manage_question(),
            Purpose::NewFilter(name) => {
                let mut steps = lumenna_records::new_filter_questions();
                if name.is_some() { steps.swap_remove(1) } else { steps.swap_remove(0) }
            }
            Purpose::EditWhich(block, day, _) => lumenna_records::fields::edit_which_question(&block.title, day, sentence),
            Purpose::Import(_, title) => Question::Pick { title: title.clone(), length: None, yes: lumenna_records::words::go_on() },
            Purpose::Which(actions) => Question::Choose {
                title: lumenna_records::words::which(),
                message: String::new(),
                answers: actions
                    .iter()
                    .enumerate()
                    .map(|(at, action)| lumenna_records::Choice {
                        id: at.to_string(),
                        title: if sentence && !action.sentence.is_empty() { action.sentence.clone() } else { action.title.clone() },
                        ..lumenna_records::Choice::default()
                    })
                    .collect(),
            },
        }
    }
}


/// Where a place made, renamed or changed is now, from the question that did it, or the action
/// that did it unasked: what the person goes on to, whichever place was shown. The place shown
/// follows its own record by itself (`Screen::take`), a deleted one to the tasks.
fn after_place(open: &Open, change: &Change, store: &Arrival) -> Option<Place> {
    let named = |place: fn(String) -> Place, id: &str| place(id.to_owned()).found(&store.snapshot).ok();
    let project = |id| Place::Project { id, name: String::new() };
    let label = |id| Place::Label { id, name: String::new() };
    let filter = |id| Place::Filter { id, name: String::new(), query: String::new() };
    let calendar = |id| Place::Calendar { id, name: String::new() };
    match &open.purpose {
        Purpose::NewFilter(Some(_)) => named(filter, change.affected.filters.first()?),
        Purpose::Action(action) | Purpose::TemplateDay(action, _) => match (action.subject, action.kind) {
            (Subject::Project, ActionKind::New | ActionKind::NewInside | ActionKind::Duplicate) | (Subject::Template, ActionKind::NewFromTemplate) => {
                named(project, change.affected.projects.first()?)
            }
            (Subject::Label, ActionKind::New) => named(label, change.affected.labels.first()?),
            (Subject::Calendar, ActionKind::New) => named(calendar, change.affected.calendars.first()?),
            (Subject::Calendar, ActionKind::Rename) => named(calendar, &action.target),
            (Subject::Project, ActionKind::Rename) => named(project, &action.target),
            (Subject::Label, ActionKind::Rename) => named(label, &action.target),
            (Subject::Filter, ActionKind::Rename | ActionKind::ChangeQuery) => named(filter, &action.target),
            // The one kept: the one picked, or of two of one name whichever is older.
            (Subject::Label, ActionKind::MergeInto) => {
                open.answered.as_deref().and_then(|id| named(label, id)).or_else(|| named(label, &action.target))
            }
            (Subject::Project, ActionKind::MergeInto) => {
                open.answered.as_deref().and_then(|id| named(project, id)).or_else(|| named(project, &action.target))
            }
            _ => None,
        },
        _ => None,
    }
}

/// Sends `action`, `answer`ed, to be done, and says what is asked of a service while that takes its time.
fn act(model: &mut Screen, action: Action, answer: Answer, asked: Open) -> (u64, Command<Effect, Event>) {
    if !lumenna_records::accounts::needs_network(&action) {
        return write(model, HostRequest::Act { action, answer }, For::Act(asked));
    }
    let said = say(lumenna_records::accounts::asking(&action));
    let (number, sent) = crate::write_online(model, NetworkRequest::Act { action: Box::new(action), answer }, For::Act(asked));
    (number, sent.and(said))
}

/// Asks the store for the event `block` as a file to share, its question closed.
fn share(block: String, notes: bool, model: &mut Screen) -> Command<Effect, Event> {
    model.open = None;
    render().and(host(HostRequest::ShareBlock { block, notes }))
}

impl Lumenna {
    pub(crate) fn perform(&self, action: Action, model: &mut Screen) -> Command<Effect, Event> {
        match action.kind {
            // The hooks are this device's, which the host lists beside the settings: not in the store.
            ActionKind::New | ActionKind::Edit | ActionKind::ManageHooks if action.subject == Subject::Hook => {
                let Some(hooks) = model.settings.as_ref().and_then(|settings| settings.hooks.as_ref()) else {
                    return refused(lumenna_records::no_longer_here());
                };
                if action.kind == ActionKind::ManageHooks {
                    let choices = hooks.choices();
                    let said = choices.announcement.clone();
                    model.open = Some(Open { choices: Some(choices), ..Open::new(Purpose::ManageHooks) });
                    return render().and(say(said));
                }
                let Some(draft) = hooks.draft(&action.target) else { return refused(lumenna_records::no_longer_here()) };
                return self.ask_of_hook(draft, model);
            }
            // A sidebar row folds in the sidebar: its key, not a row of the list.
            ActionKind::Expand | ActionKind::Collapse if action.target.starts_with("place:") || action.target.starts_with("group:") => {
                let expand = action.kind == ActionKind::Expand;
                if expand {
                    model.sidebar_folded.remove(&action.target);
                } else {
                    model.sidebar_folded.insert(action.target.clone());
                }
                let said = lumenna_records::words::folded_said(expand);
                return render().and(say(said));
            }
            // Opening a project the review lists is the app's: it goes there.
            ActionKind::OpenProject => {
                let place = Place::Project { id: action.target, name: String::new() };
                let Some(place) = model.store.as_ref().and_then(|store| place.found(&store.snapshot).ok()) else {
                    return refused(lumenna_records::no_longer_here());
                };
                model.open = None;
                model.go(place);
                return render();
            }
            // A window is the shell's to open, over a screen that begins on what this says.
            ActionKind::OpenWindow => {
                model.open = None;
                return render().and(crate::windows::ask(action.target));
            }
            // Opening something outside Lumenna is the shell's, which is handed what to try.
            ActionKind::OpenPlace | ActionKind::Join => {
                let given = action.other.unwrap_or_default();
                let opening = if action.kind == ActionKind::OpenPlace {
                    Opening {
                        addresses: lumenna_records::maps::map_links(&given, model.abilities.maps),
                        unopened: lumenna_records::maps::no_map(&given),
                        back: None,
                        screen: 0,
                    }
                } else if let Some(address) = lumenna_core::outside::address(&given) {
                    Opening { unopened: lumenna_records::maps::no_opener(&given), addresses: vec![address], back: None, screen: 0 }
                } else {
                    return refused(lumenna_records::maps::unopened(&given));
                };
                model.open = None;
                let open: Command<Effect, Event> = Command::notify_shell(opening).into();
                return render().and(open);
            }
            // Shared, it is a file the store makes and the shell hands over: nothing is written.
            ActionKind::Share if action.question == Question::Immediate => return share(action.target, false, model),
            // Folding is the app's: nothing stored changes.
            ActionKind::Expand | ActionKind::Collapse => {
                let expand = action.kind == ActionKind::Expand;
                if expand {
                    model.folded.remove(&action.target);
                } else {
                    model.folded.insert(action.target.clone());
                }
                let said = lumenna_records::words::folded_said(expand);
                model.focus = Some(action.target);
                model.settle();
                return render().and(say(said));
            }
            // Moving to a day is the app's: a block on its day, put in hand, or the day itself.
            ActionKind::ShowDay => {
                model.open = None;
                if let Some((series, date)) = action.target.split_once('@') {
                    return self.show_block(series, date, model);
                }
                // A week or a month, of a quarter or a year.
                if let Some((period, day)) = lumenna_records::period::opened(&action.target) {
                    let day = model.period_day_in_hand().filter(|held| *held >= day).unwrap_or(day);
                    return model.show_period(period, Some(day));
                }
                let Some(store) = &model.store else { return Command::done() };
                let today = store.now.date();
                return match action.target.parse::<jiff::civil::Date>() {
                    Ok(day) => model.show_day((day != today).then_some(day)),
                    Err(_) => Command::done(),
                };
            }
            _ => {}
        }
        // The block form is the app's: changing a block, and a new one in free time.
        if action.question == Question::Form {
            match (action.subject, action.kind) {
                (Subject::Block, ActionKind::Edit) => return self.edit_block(&action, model),
                (Subject::Series, ActionKind::Edit) => return self.series_form(&action.target, model),
                // A saved filter's form is two questions, its name then its query.
                (Subject::Filter, ActionKind::New) => {
                    model.open = Some(Open::new(Purpose::NewFilter(None)));
                    return render();
                }
                // A task's or block's reminders, a list of the app's.
                (_, ActionKind::Reminders) => {
                    model.reminders = Some(action.target.clone());
                    model.reminders_held = crate::held::Held::default();
                    // A key pressed there is the list's from the start, an empty one's too.
                    model.acting = Some(crate::Side::Reminders);
                    // Its name is the list's own; what else it says (a task with no due date
                    // takes a moment of its own) is said as it opens.
                    let notices = model
                        .store
                        .as_ref()
                        .and_then(|store| lumenna_records::reminders::reminders_of(&store.snapshot, &action.target).ok())
                        .map(|list| list.notices)
                        .unwrap_or_default();
                    return if notices.is_empty() { render() } else { render().and(say(notices.join(" "))) };
                }
                // The day's two proposals are the app's screens over the host's proposing.
                (Subject::Day, ActionKind::Replan) => return self.propose(proposal::Kind::Replan, model),
                (Subject::Day, ActionKind::PlanDay) => return self.propose(proposal::Kind::PlanDay(action.target.clone()), model),
                (Subject::FreeTime, ActionKind::AddBlock) => {
                    let minutes = model.day_view().and_then(|view| {
                        view.items.into_iter().find(|i| i.actions.iter().any(|a| a.kind == action.kind && a.target == action.target))?.free
                    });
                    let start = action.other.clone().or_else(|| minutes.as_ref().map(|f| f.start.clone()));
                    return self.block(BlockEvent::New { start, minutes: minutes.map(|f| f.minutes) }, model);
                }
                _ => {}
            }
        }
        match &action.question {
            Question::Immediate => {
                let unasked = Open::new(Purpose::Action(action.clone()));
                act(model, action, Answer::Yes, unasked).1
            }
            Question::Pick { .. } => {
                let Some(store) = &model.store else { return Command::done() };
                let offered = if action.kind == ActionKind::SignIn {
                    Ok(lumenna_records::calendar_accounts::services(model.abilities.browser))
                } else {
                    lumenna_records::choices::offered(&store.snapshot, &action, &store.now)
                };
                match offered {
                    // Nothing to pick: the question never opens, and why is all that is said.
                    Ok(choices) if choices.choices.is_empty() => say(choices.announcement),
                    Ok(choices) => {
                        let said = choices.announcement.clone();
                        let mut open = Open::new(Purpose::Action(action));
                        open.choices = Some(choices);
                        model.open = Some(open);
                        render().and(say(said))
                    }
                    Err(error) => say(error.message()),
                }
            }
            Question::Form | Question::Confirm { .. } | Question::Text { .. } | Question::Choose { .. } => {
                // A task's form is its details' (`dialog::question`): they show the task as it is
                // asked for, so no shell has to show it first.
                if action.question == Question::Form && action.subject == Subject::Task && matches!(action.kind, ActionKind::Edit | ActionKind::EditTask) {
                    model.details.shown = Some(action.target.clone());
                }
                model.open = Some(Open::new(Purpose::Action(action)));
                render()
            }
        }
    }

    /// Asks the next thing `draft` needs, or keeps the hook once there is nothing left, that question open
    /// until it is kept.
    fn ask_of_hook(&self, draft: HookDraft, model: &mut Screen) -> Command<Effect, Event> {
        let Some(store) = &model.store else { return Command::done() };
        if draft.question().is_none() {
            let hook = match draft.finished() {
                Ok(hook) => hook,
                Err(error) => return refused(error.message()),
            };
            let Some(open) = &mut model.open else { return Command::done() };
            let asked = open.clone();
            let (number, sent) = write(model, HostRequest::KeepHook(Box::new(hook)), For::Act(asked));
            if let Some(open) = &mut model.open {
                open.writing = Some(number);
            }
            return sent;
        }
        match draft.choices(&store.snapshot, &store.now) {
            Ok(choices) => {
                let said = choices.as_ref().map(|choices| choices.announcement.clone());
                model.open = Some(Open { choices, ..Open::new(Purpose::Hook(Box::new(draft))) });
                said.map_or_else(render, |said| render().and(say(said)))
            }
            Err(error) => refused(error.message()),
        }
    }

    pub(crate) fn pick_from(&self, day: &str, model: &mut Screen) -> Command<Effect, Event> {
        let Some(store) = &model.store else { return Command::done() };
        let Some(open) = &mut model.open else { return Command::done() };
        let Some(task) = open.action().filter(|action| action.kind == ActionKind::PutInBlock).map(|action| action.target.clone()) else {
            return Command::done();
        };
        match lumenna_records::choices::blocks_for(&store.snapshot, Some(&task), Some(day), Some(1), &store.now) {
            Ok(choices) => {
                let said = choices.announcement.clone();
                open.refusal = None;
                open.choices = Some(choices);
                // Back to the pick, which now offers that day's blocks: a question of its own
                // again, so a shell that has answered the day's asks it.
                if let Purpose::PickDay(action) = &open.purpose {
                    open.purpose = Purpose::Action(action.clone());
                }
                open.number = 0;
                open.typed = None;
                render().and(say(said))
            }
            // A day that does not read stays a question, with why.
            Err(error) => {
                open.refusal = Some(error.message().to_owned());
                model.refusals += 1;
                render()
            }
        }
    }

    pub(crate) fn answer(&self, answer: Answer, model: &mut Screen) -> Command<Effect, Event> {
        let Some(open) = &mut model.open else { return Command::done() };
        // Answered already, and what it asked for not back yet: pressed twice, it is sent once.
        if open.writing.is_some() {
            return Command::done();
        }
        if let Answer::Text { text } = &answer {
            open.typed = (!open.asks_a_secret()).then(|| text.clone());
        }
        // What was wrong with the last answer is gone with a new one: a refusal from here on is
        // this answer's, so a shell asks again only when it comes.
        open.refusal = None;
        match open.purpose.clone() {
            Purpose::GoToDay => {
                let Answer::Text { text } = answer else { return Command::done() };
                let Some(store) = &model.store else { return Command::done() };
                match lumenna_records::resolve::date(Some(&text), &store.now, store.snapshot.settings.week_start) {
                    Ok(date) => {
                        let today = date == store.now.date();
                        model.went += 1;
                        match model.period_shown() {
                            Some(period) => model.show_period(period, Some(date)),
                            None => model.show_day((!today).then_some(date)),
                        }
                    }
                    Err(error) => {
                        open.refusal = Some(error.message().to_owned());
                        model.refusals += 1;
                        render()
                    }
                }
            }
            Purpose::NewFilter(None) => {
                let Answer::Text { text } = answer else { return Command::done() };
                if text.trim().is_empty() {
                    open.refusal = Some(lumenna_records::words::filter_needs_name());
                    model.refusals += 1;
                    return render();
                }
                *open = Open::new(Purpose::NewFilter(Some(text.trim().to_owned())));
                render()
            }
            Purpose::NewFilter(Some(name)) => {
                let Answer::Text { text } = answer else { return Command::done() };
                open.answered = Some(text.clone());
                let asked = open.clone();
                let (number, sent) = write(model, HostRequest::AddFilter { name, query: text }, For::Act(asked));
                if let Some(open) = &mut model.open {
                    open.writing = Some(number);
                }
                sent
            }
            Purpose::EditWhich(block, _, Some(edit)) => {
                let Answer::Picked { id, .. } = answer else { return Command::done() };
                model.open = None;
                let scope = match block.id.split_once('@') {
                    Some((_, date)) if id == "day" => lumenna_records::types::BlockScope::Occurrence { date: date.to_owned() },
                    _ => lumenna_records::types::BlockScope::Series,
                };
                write(model, HostRequest::EditBlock { series: block.series, edit: *edit, scope }, For::Block).1.and(render())
            }
            Purpose::EditWhich(block, _, None) => {
                let Answer::Picked { id, .. } = answer else { return Command::done() };
                model.open = None;
                if id == "day" {
                    let date = block.id.split('@').nth(1).unwrap_or_default().to_owned();
                    let form = blockform::Form::change(
                        blockform::Purpose::Occurrence { series: block.series.clone(), date },
                        block.title.clone(),
                        lumenna_records::fields::BlockFormScope::Day,
                        lumenna_records::day_block_fields(block),
                        None,
                    );
                    model.block_form = Some(match &model.store {
                        Some(store) => form.without_its_sources(&store.snapshot),
                        None => form,
                    });
                    render()
                } else {
                    self.series_form(&block.series, model)
                }
            }
            Purpose::Which(actions) => {
                let Answer::Picked { id, .. } = answer else { return Command::done() };
                let Some(action) = id.parse::<usize>().ok().and_then(|at| actions.get(at)).cloned() else { return Command::done() };
                model.open = None;
                self.perform(action, model)
            }
            Purpose::Import(mut file, _) => {
                let Answer::Picked { id, .. } = answer else { return Command::done() };
                model.open = None;
                file.answers.push(id);
                render().and(host(HostRequest::Import(file)))
            }
            Purpose::Print(day) => {
                let Answer::Picked { id, .. } = answer else { return Command::done() };
                let Some((period, kind)) = lumenna_records::paper::chosen(&id) else { return Command::done() };
                model.open = None;
                let style = model.style.unwrap_or(crate::proposal::default_style());
                render().and(host(HostRequest::Print { period, day, kind, style }))
            }
            Purpose::OpenFile(file, _) => {
                if answer != Answer::Yes {
                    return Command::done();
                }
                model.open = None;
                render().and(host(HostRequest::Import(file)))
            }
            // Another day, as a phrase: the pick offers that day's blocks.
            Purpose::PickDay(_) => {
                let Answer::Text { text } = answer else { return Command::done() };
                self.pick_from(&text, model)
            }
            Purpose::Action(_) if matches!(&answer, Answer::Picked { id, .. } if id == ANOTHER_DAY) => {
                open.purpose = Purpose::PickDay(open.action().cloned().expect("an action's pick"));
                open.refusal = None;
                open.number = 0;
                open.typed = None;
                render()
            }
            Purpose::Action(action) if action.kind == ActionKind::SignIn => {
                let Answer::Picked { id, .. } = answer else { return Command::done() };
                let Ok(signing) = CalendarSignIn::to(&id) else { return Command::done() };
                let signing = CalendarSignIn { comes_back: model.abilities.browser, ..signing };
                *open = Open::new(Purpose::SignIn(signing));
                render()
            }
            // The person is in their browser from here on, for as long as they take: nothing here waits.
            Purpose::SignIn(signing) if matches!(answer, Answer::Yes) => {
                let signing = signing.agreed();
                let said = say(signing.asking());
                let asked = open.clone();
                model.open = None;
                render().and(crate::write_online(model, NetworkRequest::SignIn(Box::new(signing)), For::Act(asked)).1).and(said)
            }
            Purpose::SignIn(signing) => {
                let Answer::Text { text } = answer else { return Command::done() };
                let signing = match signing.answered(&text) {
                    Ok(signing) => signing,
                    Err(error) => {
                        open.refusal = Some(error.message().to_owned());
                        model.refusals += 1;
                        return render();
                    }
                };
                if signing.question().is_some() {
                    *open = Open::new(Purpose::SignIn(signing));
                    return render();
                }
                // The password stays the question until the service has taken it.
                let asked = open.clone();
                let said = say(signing.asking());
                let (number, sent) = crate::write_online(model, NetworkRequest::SignIn(Box::new(signing)), For::Act(asked));
                if let Some(open) = &mut model.open {
                    open.writing = Some(number);
                }
                sent.and(said)
            }
            Purpose::Action(action) if action.kind == ActionKind::Share => {
                let Answer::Picked { id, .. } = answer else { return Command::done() };
                share(action.target, id == lumenna_records::actions::WITH_NOTES, model)
            }
            Purpose::Hook(draft) => {
                let Some(store) = &model.store else { return Command::done() };
                match draft.answered(&answer, &store.snapshot) {
                    Ok(draft) => self.ask_of_hook(draft, model),
                    Err(error) => {
                        open.refusal = Some(error.message().to_owned());
                        model.refusals += 1;
                        render()
                    }
                }
            }
            Purpose::ManageHooks => {
                let Answer::Picked { id, .. } = answer else { return Command::done() };
                let hooks = model.settings.as_ref().and_then(|settings| settings.hooks.as_ref());
                let Some(hook) = hooks.and_then(|hooks| hooks.hooks.iter().find(|hook| hook.hook.id == id)) else {
                    model.open = None;
                    return render().and(refused(lumenna_records::no_longer_here()));
                };
                *open = Open::new(Purpose::Which(hook.actions.clone()));
                render()
            }
            Purpose::ManageTemplates => {
                let Answer::Picked { id, .. } = answer else { return Command::done() };
                let Some(store) = &model.store else { return Command::done() };
                match resolve::template(&store.snapshot, &id) {
                    Ok(template) => {
                        *open = Open::new(Purpose::Which(lumenna_records::actions::template(template)));
                        render()
                    }
                    Err(error) => {
                        open.refusal = Some(error.message().to_owned());
                        model.refusals += 1;
                        render()
                    }
                }
            }
            Purpose::Action(action) if action.kind == ActionKind::NewFromTemplate && matches!(&answer, Answer::Picked { id, .. } if id == templates::MANAGE) => {
                let Some(store) = &model.store else { return Command::done() };
                let choices = templates::all(&store.snapshot);
                let said = choices.announcement.clone();
                *open = Open { choices: Some(choices), ..Open::new(Purpose::ManageTemplates) };
                render().and(say(said))
            }
            // The day it begins is asked once a template with a day in it is picked, and both go
            // together: today, or the day shown, filled in.
            Purpose::Action(action)
                if action.kind == ActionKind::NewFromTemplate
                    && let Answer::Picked { id, length: None } = &answer
                    && let Some(template) = model.store.as_ref().and_then(|store| resolve::template(&store.snapshot, id).ok())
                    && templates::is_dated(template) =>
            {
                let day = model.day.filter(|_| model.place() == Place::Today).map_or_else(|| "today".to_owned(), |day| day.to_string());
                let question = templates::day_question(&template.name, &day);
                model.open = Some(Open { picked: Some(id.clone()), ..Open::new(Purpose::TemplateDay(action, question)) });
                render()
            }
            // A template of the name typed is replaced only once the person says so.
            Purpose::Action(action)
                if action.kind == ActionKind::SaveAsTemplate
                    && let Answer::Text { text } = &answer
                    && let Some(used) = model.store.as_ref().and_then(|store| lumenna_core::template::named(&store.snapshot, text.trim())) =>
            {
                *open = Open::new(Purpose::Action(templates::replacing(action, &used.name)));
                render()
            }
            Purpose::Action(action) | Purpose::TemplateDay(action, _) => {
                // A pick that asks how long: the length is asked once one is picked, and both
                // go together.
                if let (Question::Pick { length: Some(_), .. }, Answer::Picked { id, length: None }, None) =
                    (&action.question, &answer, &open.picked)
                {
                    open.picked = Some(id.clone());
                    open.refusal = None;
                    // How long is a question of its own.
                    open.number = 0;
                    open.typed = None;
                    return render();
                }
                open.answered = match &answer {
                    Answer::Text { text } => Some(text.trim().to_owned()),
                    Answer::Picked { id, .. } => Some(id.clone()),
                    Answer::Yes => None,
                };
                let answer = match (&open.picked, answer) {
                    (Some(id), Answer::Text { text }) => Answer::Picked { id: id.clone(), length: Some(text) },
                    (_, answer) => answer,
                };
                let asked = open.clone();
                let (number, sent) = act(model, action, answer, asked);
                if let Some(open) = &mut model.open {
                    open.writing = Some(number);
                }
                sent
            }
        }
    }

    /// What the write `number` did. Only what was sent with it takes its answer: the question it
    /// answered, the quick-add line, the details' save, the setting, the block form, the reminder
    /// dealt with. Whatever was opened or typed since stays as it is.
    pub(crate) fn wrote(&self, number: u64, result: Result<Change, LumennaError>, store: Option<Arrival>, model: &mut Screen) -> Command<Effect, Event> {
        if let Some(store) = store {
            model.take(store);
        }
        let what = model.answered(number);
        match result {
            Ok(change) => self.made(number, what, &change, model),
            Err(error) => {
                model.settle();
                failed(number, &what, error.message(), model)
            }
        }
    }

    /// The write `number` made `change`: what was sent with it is closed, and what it made is in
    /// hand and said.
    fn made(&self, number: u64, what: For, change: &Change, model: &mut Screen) -> Command<Effect, Event> {
        let said = say(spoken(change));
        // The devices are the host's to list, not the store's: whatever changed may be one.
        let devices = if change.changed && model.devices.is_some() { host(HostRequest::Devices) } else { Command::done() };
        // Saying one is low offers a lighter rest of the day.
        let mut low = false;
        let mut listing = Command::done();
        match what {
            For::Act(open) => {
                if model.open.as_ref().is_some_and(|shown| shown.writing == Some(number)) {
                    model.open = None;
                }
                if change.changed && let Some(place) = model.store.as_ref().and_then(|store| after_place(&open, change, store)) {
                    // From the sidebar, its row in hand follows the place it acted on to where it
                    // now is.
                    if model.acting == Some(crate::Side::Sidebar) {
                        let key = lumenna_records::places::SidebarEntry::key_of(&lumenna_records::places::SidebarKind::Place(place.clone()));
                        let keys = model.side_keys(crate::Side::Sidebar);
                        model.sidebar_held.hold(&key, &keys);
                    }
                    // On Home the place goes on beneath it: acting on a place there (renaming,
                    // making, recolouring) is not opening it.
                    model.follow(place);
                }
                // A copy of a block, or one from a template, is what is worked on next, as a block
                // made in its form is.
                if open.action().is_some_and(|action| matches!(action.kind, ActionKind::Duplicate | ActionKind::NewFromTemplate)) {
                    model.hold_block(change);
                }
                // Nor are the accounts, on Settings' own page of them, a calendar's address among them, nor the hooks.
                if model.settings.is_some() && (matches!(open.purpose, Purpose::SignIn(_) | Purpose::Hook(_)) || open.action().is_some_and(|action| matches!(action.subject, Subject::Account | Subject::Calendar | Subject::Hook))) {
                    listing = host(HostRequest::Settings);
                }
                low = open.answered.as_deref() == Some("low") && open.action().is_some_and(|action| action.kind == ActionKind::CheckIn);
            }
            // Dealt with: off the list now, and not before, so a failure leaves it there.
            For::Due(id) => model.due.retain(|due| due.id != id),
            For::Details { task, fields } => {
                // The task's form a question asked for is answered once its save is made.
                close_form_for(model, &task);
                model.saved_details(&task, &fields);
            }
            For::Setting { key, value } => {
                if let Some(settings) = &mut model.settings {
                    settings.problems.remove(&key);
                    // A line typed on since is still being typed.
                    if settings.typed.get(&key) == Some(&value) {
                        settings.typed.remove(&key);
                    }
                    return render().and(said).and(host(HostRequest::Settings)).and(devices);
                }
            }
            For::QuickAdd(_) => {
                if model.adding.take_if(|adding| *adding == number).is_some() {
                    model.line = None;
                }
            }
            For::Block => {
                if model.block_form.as_ref().is_some_and(|form| form.is_saving(number)) {
                    model.saved_block(change.affected.blocks.first());
                }
                model.hold_block(change);
            }
            For::Nothing | For::Proposal => {}
        }
        // What it made is what the person works on next.
        if let Some(task) = &change.task {
            model.hold(&task.id);
        }
        model.settle();
        // Replan from Now, open over today, where it has something to take out.
        if low && model.store.as_ref().is_some_and(|store| lumenna_records::energy::lightens(&store.snapshot, &store.now)) {
            return render().and(said).and(self.propose(proposal::Kind::Replan, model));
        }
        render().and(said).and(devices).and(listing)
    }

    pub(crate) fn arrived(&self, store: Arrival, model: &mut Screen) -> Command<Effect, Event> {
        // Each minute, which is as often as one can fall due.
        let minute = |store: &Arrival| store.now.timestamp().as_second().div_euclid(60);
        let reads = !store.snapshot.calendars.is_empty() && model.store.as_ref().is_none_or(|was| minute(was) != minute(&store));
        model.take(store);
        // Dismissed or snoozed elsewhere — another device, a notification's own button — is
        // dealt with here too.
        model.drop_acknowledged();
        model.settle();
        let mut more = render();
        if reads {
            more = more.and(network_tell(NetworkRequest::ReadCalendars));
        }
        // A setting synced from elsewhere is shown as it now is; so is a device, a round's
        // outcome included.
        if model.settings.is_some() {
            more = more.and(host(HostRequest::Settings));
        }
        if model.devices.is_some() {
            more = more.and(host(HostRequest::Devices)).and(network_request(NetworkRequest::Status, Event::SyncStatus));
        }
        more
    }

    pub(crate) fn filter(&self, text: String, model: &mut Screen) -> Command<Effect, Event> {
        model.filter = (!text.trim().is_empty()).then_some(text);
        model.read_filter();
        model.settle();
        render()
    }

    /// The first of `kinds` among `actions` run, or why there is none, said of `subject`.
    pub(crate) fn run_among(&self, actions: &[Action], kinds: &[ActionKind], subject: Subject, model: &mut Screen) -> Command<Effect, Event> {
        match (kinds.iter().find_map(|kind| actions.iter().find(|a| a.kind == *kind)), kinds.first()) {
            (Some(action), _) => self.perform(action.clone(), model),
            (None, Some(kind)) => refused(not_offered(*kind, subject, false)),
            (None, None) => Command::done(),
        }
    }

    /// Runs the action `offered` names in short on the row `on` names, which `turn` has put in
    /// hand: found again there, whole. A row gone since says so; one that no longer offers it is
    /// refused as a key it lacks would be.
    pub(crate) fn act_on(&self, on: &crate::ActingOn, offered: &Offered, model: &mut Screen) -> Command<Effect, Event> {
        let Some(actions) = actions_on(on, model) else { return refused(lumenna_records::no_longer_here()) };
        match actions.iter().find(|action| offered.is(action)) {
            Some(action) => self.perform(action.clone(), model),
            None if actions.is_empty() && !model.holds_a_default() => refused(not_offered(offered.kind, offered.subject, false)),
            None => refuse(offered.kind, &actions, model),
        }
    }

    /// Runs the command `id` on what `on` names, which `turn` has put in hand where it is a row: a
    /// row's command is refused on a row gone since it was drawn, and one of the day's own, the
    /// details' or a list's own is among what that offers.
    pub(crate) fn key_on(&self, on: &crate::ActingOn, id: &str, model: &mut Screen) -> Command<Effect, Event> {
        let crate::keys::Runs::Row(kinds) = crate::keys::what_runs(id) else { return self.command(id, model) };
        match (here(on, model), subject_of(on)) {
            (false, _) => refused(lumenna_records::no_longer_here()),
            // A reminder due has no row action: the key that deletes a row dismisses it.
            (true, None) if id == "delete" && let crate::ActingOn::Held(crate::Side::Due, due) = on => self.due(crate::DueEvent::Press { id: due.clone(), button: "dismiss".to_owned() }, model),
            (true, None) => self.command(id, model),
            (true, Some(subject)) => self.run_among(&actions_on(on, model).unwrap_or_default(), kinds, subject, model),
        }
    }

    /// Runs `letter` on what `on` names, as [`key_on`](Self::key_on) a command: what the letter
    /// runs of the screen's own runs all the same with the row gone.
    pub(crate) fn letter_on(&self, on: &crate::ActingOn, letter: &str, model: &mut Screen) -> Command<Effect, Event> {
        match (here(on, model), subject_of(on)) {
            _ if *on == crate::ActingOn::ScreenAction => self.letter(letter, RowPressed::None, model),
            (here, None) => self.letter(letter, if here { RowPressed::InHand } else { RowPressed::Gone }, model),
            (false, Some(_)) => refused(lumenna_records::no_longer_here()),
            (true, Some(_)) => {
                let actions = actions_on(on, model).unwrap_or_default();
                let letter = letter.trim().to_lowercase();
                match actions.iter().find(|action| crate::braille::action_letter(action.kind) == Some(letter.as_str())) {
                    Some(action) => self.perform(action.clone(), model),
                    None => self.refuse_letter(&letter, &actions, model),
                }
            }
        }
    }

    /// Runs `action` of the row in hand, wherever the person acts from. On the main list the
    /// details follow the row in hand from here on, not a task they were asked to show before.
    pub(crate) fn on_row(&self, action: Action, model: &mut Screen) -> Command<Effect, Event> {
        if model.acting.is_none() && model.actions_in_hand().is_some() {
            model.details.shown = None;
        }
        self.perform(action, model)
    }

    pub(crate) fn run(&self, kinds: Vec<ActionKind>, model: &mut Screen) -> Command<Effect, Event> {
        // Never the main list's row for a key pressed in a side list, which would act on what is
        // not there.
        let actions = model.acted_on();
        // A side list with no row in hand refuses a key as its rows would.
        let actions = actions.or_else(|| model.acting.map(|_| Vec::new()));
        let Some(actions) = actions else { return Command::done() };
        let task = model.held_task(&actions);
        let found = crate::keys::first_of(&kinds, &actions, &task);
        // What Enter, which runs many kinds, would do to a reminder is change its time.
        let first = kinds.iter().find(|kind| model.holds_a_default() && **kind == ActionKind::Edit).or(kinds.first());
        match (found, first) {
            (Some(action), _) => self.on_row(action.clone(), model),
            (None, Some(kind)) => refuse(*kind, &actions, model),
            (None, None) => Command::done(),
        }
    }
}

/// Why the row in hand, offering `actions`, does not offer `kind`, in the core's words.
pub(crate) fn refuse(kind: ActionKind, actions: &[Action], model: &Screen) -> Command<Effect, Event> {
    // What a reminder of its own offers, asked of a default.
    if model.holds_a_default() && matches!(kind, ActionKind::Edit | ActionKind::DeliverOn | ActionKind::Delete) {
        return refused(lumenna_records::reminders::DEFAULT.to_owned());
    }
    // The day's heading offers the day's own actions, and says the day of one it lacks.
    let heading = model.place() == Place::Today && model.focus.as_deref() == Some("summary");
    let subject = actions.first().map_or(
        match model.acting {
            Some(crate::Side::Reminders | crate::Side::Due) => Subject::Reminder,
            Some(crate::Side::Devices) => Subject::Device,
            Some(crate::Side::Sidebar) | None if heading => Subject::Day,
            Some(crate::Side::Sidebar) | None => Subject::Task,
        },
        |a| a.subject,
    );
    let this_device = model.acting == Some(crate::Side::Devices) && model.holds_this_device();
    refused(not_offered(kind, subject, this_device))
}

/// Closes the question that asked for `task`'s form, if one is open: its save is made, or there
/// was nothing to save.
pub(crate) fn close_form_for(model: &mut Screen, task: &str) {
    let asked = model.open.as_ref().and_then(Open::action).is_some_and(|action| action.question == Question::Form && action.subject == Subject::Task && action.target == task);
    if asked {
        model.open = None;
    }
}

/// Whether what `on` names is still there: a row, among those shown; what is no row, while it is
/// shown.
fn here(on: &crate::ActingOn, model: &Screen) -> bool {
    match on {
        crate::ActingOn::Held(side, key) => model.side_keys(*side).contains(key),
        on => actions_on(on, model).is_some(),
    }
}

/// What the actions of `on` are of, where it is no row: a row's say so themselves.
fn subject_of(on: &crate::ActingOn) -> Option<Subject> {
    use crate::ActingOn;
    match on {
        ActingOn::Row(_) | ActingOn::Held(..) => None,
        ActingOn::Day => Some(Subject::Day),
        ActingOn::Details => Some(Subject::Task),
        ActingOn::Reminders => Some(Subject::Reminder),
        ActingOn::Settings | ActingOn::ScreenAction => Some(Subject::Store),
    }
}

/// The actions of what `on` names, whole, as the app has them now: none where it has gone.
fn actions_on(on: &crate::ActingOn, model: &Screen) -> Option<Vec<Action>> {
    use crate::ActingOn;
    match on {
        ActingOn::Row(key) => model.actions_in_hand().filter(|_| model.focus.as_ref() == Some(key)),
        ActingOn::Held(side, key) => {
            if model.side_keys(*side).contains(key) { model.side_actions(*side) } else { None }
        }
        ActingOn::Day => model.day_view().map(|day| day.actions),
        ActingOn::Details => model.details_shown().map(|task| task.actions),
        ActingOn::Reminders => {
            let (store, target) = model.store.as_ref().zip(model.reminders.as_ref())?;
            lumenna_records::reminders::reminders_of(&store.snapshot, target).ok().map(|list| list.actions)
        }
        ActingOn::Settings => model.settings.as_ref().map(|settings| {
            let accounts = settings.accounts.iter().flat_map(lumenna_records::accounts::AccountList::all_actions).cloned();
            let hooks = settings.hooks.iter().flat_map(hooks::HookList::page_actions);
            lumenna_records::actions::store_actions().into_iter().chain(accounts).chain(hooks).collect()
        }),
        ActingOn::ScreenAction => Some(Vec::new()),
    }
}

/// The write `number` was refused, for `reason`: kept where it was asked, else said.
fn failed(number: u64, what: &For, reason: &str, model: &mut Screen) -> Command<Effect, Event> {
    match what {
        For::QuickAdd(_) if model.adding == Some(number) => {
            model.adding = None;
            model.add_refused = Some(reason.to_owned());
            model.refusals += 1;
        }
        // A line refused stays as typed, beside what was wrong with it.
        For::Setting { key, .. } => {
            if let Some(settings) = &mut model.settings {
                settings.problems.insert(key.clone(), reason.to_owned());
            }
        }
        For::Block => {
            if let Some(form) = model.block_form.as_mut().filter(|form| form.is_saving(number)) {
                form.saving = None;
                form.refusal = Some(reason.to_owned());
                model.refusals += 1;
                return render();
            }
        }
        // A refused answer stays in its question, with the reason: a task's form asked for by one
        // too, refused as it saves.
        For::Act(_) | For::Details { .. } => {
            let asked = model.open.as_mut().filter(|open| match what {
                For::Details { task, .. } => open.action().is_some_and(|action| action.question == Question::Form && &action.target == task),
                _ => open.writing == Some(number),
            });
            if let Some(open) = asked {
                open.refusal = Some(reason.to_owned());
                open.writing = None;
                model.refusals += 1;
                return render();
            }
        }
        _ => {}
    }
    render().and(say(reason))
}
