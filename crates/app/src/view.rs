//! What each app draws: the model read into records.

use lumenna_records::reminders::ReminderList;
use lumenna_records::Syntax;
use lumenna_records::drawing::Drawing;
use lumenna_records::Offered;
use jiff::ZonedDateTime;
use lumenna_core::snapshot::Snapshot;
use lumenna_records::places::{Place, SidebarEntry, sidebar};
use lumenna_records::{Action, Choice, Choices, LumennaError, Query, Question, Rows, lists};
use serde::{Deserialize, Serialize};

use crate::list::{self, Item};
use crate::keys::CommandState;
use crate::{DayView, DetailsView, LineView, Screen};

/// Everything on screen.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ViewModel {
    /// Whether the store has arrived: until it has there is nothing to show.
    pub ready: bool,
    /// The places, as a sidebar lists them: a heading or a project with projects inside has
    /// Expand or Collapse among its actions.
    pub sidebar: Vec<SidebarEntry>,
    /// The sidebar's rows folded away, by key; a tree control folds them itself, a flat list
    /// leaves out what is under them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sidebar_folded: Vec<String>,
    /// Where the person is.
    pub place: Option<Place>,
    /// What the window and the list are called.
    pub title: String,
    /// The list shown, for a place that lists tasks or blocks.
    pub list: Option<ListView>,
    /// The day shown, on Today.
    pub day: Option<DayView>,
    /// The row in hand, by identifier.
    pub focus: Option<String>,
    /// The sidebar's row in hand.
    pub sidebar_held: crate::HeldView,
    /// The open reminder list's row in hand.
    pub reminders_held: crate::HeldView,
    /// The devices list's row in hand.
    pub devices_held: crate::HeldView,
    /// The reminders due's row in hand: after a button, what took its place.
    pub due_held: crate::HeldView,
    /// Counted: when this moves, the shell puts focus on `focus` — if focus is in that list, or
    /// lost, or coming back to it from a dialog. It does not move for the person's own moves.
    pub landing: u32,
    /// Counted: each time a command of the person's (a go-to, a day's move, a day answered, a
    /// reminder's block shown, a way in from outside) went to a place or a day, the one shown already included. When it moves
    /// the shell puts focus in that place's list wherever focus is, though `landing` stayed.
    #[serde(default)]
    pub went: u32,
    /// Counted: each time an answer, a quick-add line or a form was refused where it was asked
    /// (`Asking::refusal`, `add_refused`, `BlockFormView::refusal`). The same reason again is a
    /// new refusal, which a shell says again.
    #[serde(default)]
    pub refusals: u32,
    /// Whether the shell's list shows each task's checkbox (`Event::Checkboxes`): its lines then
    /// leave "completed" to it.
    #[serde(default)]
    pub checkboxes: bool,
    /// The question an action is asking.
    pub asking: Option<Asking>,
    /// What a new task typed here starts with: `#Work ` in the Work project.
    pub quick_add: String,
    /// The filter typed above the list, or the place's own query.
    pub query: String,
    /// Why the last quick-add line was refused, for the line to stay with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_refused: Option<String>,
    /// The details of the task in hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<DetailsView>,
    /// The quick-add line, while quick add is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<LineView>,
    /// The block form, while it is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_form: Option<crate::BlockFormView>,
    /// A proposal's screen, while it is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<crate::ProposalView>,
    /// Whether the proposal's screen last closed had made anything.
    pub proposal_made: bool,
    /// Settings, while open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<crate::SettingsView>,
    /// The Devices page, while shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<crate::DevicesView>,
    /// Reminders due, not yet dealt with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub due: Vec<crate::Due>,
    /// A task's or block's reminders, while their list is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminders: Option<ReminderList>,
    /// The open reminder list's title: "Reminders for Pay rent".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminders_title: Option<String>,
    /// The open reminder list's title with what the list says of itself, as one heading:
    /// "Reminders for Pay rent. 2 reminders".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminders_heading: Option<String>,
    /// Every row and day command of the shared table (`keys::COMMANDS`) as it stands: its name now
    /// (Mark Not Done on a task done) and whether what a `Key` would act on offers it, a sitting's
    /// own task answering for what the sitting lacks, for a menu to draw; `DetailsView::commands` while focus is in the details.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<CommandState>,
    /// What the screen shown offers of its own beside its rows, in order (`screen_actions`): the
    /// place's (New Task, the filter, the day's moves, Undo, Redo), or Home's while it is shown.
    /// Buttons on a desktop or a phone, the screen's menu on a braille device; each sent back as
    /// `Event::Key(id)`, but one that is the shell's own (`shell`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screen_actions: Vec<crate::ScreenAction>,
    /// Home, while it is shown (`Event::Home`): only a shell that shows one asks for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<crate::HomeView>,
    /// The day, or the week, month, quarter or year, drawn to go beside its list, for a shell that draws
    /// one (`Abilities::draws`): none elsewhere, nor where the person has it off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<Drawing>,
}

/// A list of tasks as shown.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ListView {
    /// Every row, those folded away marked hidden.
    pub items: Vec<Item>,
    /// The actions the rows offer, each once, in short: each row names its own by place here
    /// (`Item::actions`), and a shell hands one back with `Event::ActOn`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offered: Vec<Offered>,
    /// How many there are, in a sentence: "3 tasks".
    pub announcement: String,
    /// What the list says when it has none.
    pub empty: String,
    /// How the query was understood, for a filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<Query>,
    /// Anything wrong with the query: a project it names that does not exist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// Why the filter typed does not read yet: the rows are the last that did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
}

/// A question open.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asking {
    /// The action asking, when it is a row's action that asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
    /// What to ask now: the action's question, or, once a pick that asks how long has its
    /// choice, how long. Never `Question::Immediate`: an action that asks nothing runs as it is
    /// handed back, and no question opens for it, so a shell never answers one itself.
    pub question: Question,
    /// What a pick offers, once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Choices>,
    /// Why the last answer was refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
    /// When the question asks for a day (Go to Day, Another Day's), the day, ISO, it starts
    /// from: the day shown, else today. A shell offers its own calendar beside the line, open
    /// on it, a day picked there answered as its ISO date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<String>,
    /// When the answer is written in the filter language (a saved filter's query), which a
    /// shell offers completion in, as it does in the list's filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub syntax: Option<Syntax>,
    /// Which question this is, from one: a new number is a new question to ask, the same one
    /// the question still open, its refusal shown in it. A shell need not wait for the app to be
    /// still before asking, nor keep what was typed.
    pub number: u32,
    /// The line last typed in answer: where a field starts once its answer is refused. None for a
    /// `secret` one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typed: Option<String>,
    /// When it asks how long (a pick's length, Planned Length, Log Time): the usual lengths, each
    /// its answer and words, for a shell that offers a short list (a watch) beside the line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lengths: Vec<Choice>,
    /// Whether the answer is a secret, a service's token: a shell hides it as it is typed, as its
    /// platform hides a password, and keeps it nowhere once its
    /// field is closed (no history, no state saved). Not hidden on
    /// a braille device, whose cells only the person reads, and which is how they check it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
}

/// The rows a place lists under `query`: tasks, or the block series; `weeks` is what Weeks and
/// Months shows and a day in it. `None` for the day.
pub fn listing(
    snapshot: &Snapshot,
    place: &Place,
    query: &str,
    weeks: (lumenna_core::period::Period, jiff::civil::Date),
    now: &ZonedDateTime,
) -> Option<Result<Rows, LumennaError>> {
    match place {
        // The day is no list, and the app keeps what looking ahead works out (`Screen::listing`).
        Place::Today | Place::Ahead => None,
        Place::Blocks => Some(lumenna_records::plan::blocks(snapshot, now.date())),
        Place::History => Some(lumenna_records::lists::history(snapshot, now)),
        Place::Upcoming => Some(lumenna_records::lists::upcoming(snapshot, now)),
        Place::Weeks => Some(lumenna_records::period::period(snapshot, weeks.0, weeks.1, now)),
        Place::Calendar { id, .. } => Some(lumenna_records::calendars::coming(snapshot, id, now)),
        Place::Review => Some(lumenna_records::review::review(snapshot, now)),
        Place::Report => Some(lumenna_records::report::report(snapshot, now)),
        _ => Some(lists::tasks_in(snapshot, place, query, now)),
    }
}

/// The sidebar with Expand or Collapse on each row that has rows under it, as it is folded.
/// Each row with rows under it says whether they are shown (`expanded`), what is folded away is
/// marked `hidden`, and the level is said where it changes from the row shown before.
pub(crate) fn folded_sidebar(mut entries: Vec<SidebarEntry>, folded: &std::collections::BTreeSet<String>) -> Vec<SidebarEntry> {
    let depths: Vec<u32> = entries.iter().map(|e| e.depth).collect();
    let mut hidden_below: Option<u32> = None;
    for (at, entry) in entries.iter_mut().enumerate() {
        if hidden_below.is_some_and(|depth| entry.depth <= depth) {
            hidden_below = None;
        }
        entry.hidden = hidden_below.is_some();
        if depths.get(at + 1).is_some_and(|next| *next > entry.depth) {
            let key = entry.key();
            let collapsed = folded.contains(&key);
            entry.expanded = Some(!collapsed);
            if collapsed && !entry.hidden {
                hidden_below = Some(entry.depth);
            }
            let subject = entry.actions.first().map_or(lumenna_records::Subject::Project, |a| a.subject);
            entry.actions.push(crate::list::fold_action(subject, &key, collapsed));
        }
    }
    let shown = || entries.iter().filter(|entry| !entry.hidden);
    let levels = crate::lines::levels(&shown().map(|entry| entry.depth).collect::<Vec<_>>());
    for (entry, level) in entries.iter_mut().filter(|entry| !entry.hidden).zip(levels) {
        entry.level = level;
    }
    entries
}

pub fn view(model: &Screen) -> ViewModel {
    let mut view = whole(model);
    offer(&mut view, model.abilities);
    view
}

/// The view with every row's actions whole.
fn whole(model: &Screen) -> ViewModel {
    let mut view = shown(model);
    if model.capitals == crate::Capitals::Sentence {
        crate::capitals::in_sentence_case(&mut view);
    }
    if let Some(proposal) = &mut view.proposal {
        crate::proposal::compose(proposal);
    }
    view.reminders_heading = view.reminders_title.as_ref().map(|title| crate::screen::prompt(&[title.as_str(), view.reminders.as_ref().map_or("", |list| list.announcement.as_str())]));
    // Worded in the shell's capitals as they are made, over the sidebar as it is now cased.
    if view.ready {
        view.screen_actions = model.screen_actions();
        view.home = model.home.then(|| model.home_view(&view.sidebar));
    }
    view
}

impl ViewModel {
    /// The day's row in hand, where the day is what is shown.
    pub(crate) fn day_row_in_hand(&self) -> Option<&crate::DayItem> {
        let day = self.day.as_ref().filter(|_| self.home.is_none())?;
        day.items.iter().find(|item| Some(&item.key) == self.focus.as_ref())
    }
}

/// Every row's actions in short (`Offered`), and none carried whole: a shell hands one back with
/// `Event::ActOn`, naming its row, and the app runs that row's own as it has it then. A list's rows
/// name theirs by place in the list (`ListView::offered`, made with the list). The reminder list's own Add
/// Reminder stays whole beside its short form, its question's words being the field a shell
/// draws for it.
fn offer(view: &mut ViewModel, abilities: crate::Abilities) {
    let short = |actions: &mut Vec<lumenna_records::Action>| {
        std::mem::take(actions).iter().filter(|action| abilities.offers(action.kind)).map(Offered::of).collect::<Vec<_>>()
    };
    for entry in &mut view.sidebar {
        entry.offered = short(&mut entry.actions);
    }
    if let Some(home) = &mut view.home {
        for place in &mut home.places {
            place.entry.offered = short(&mut place.entry.actions);
        }
    }
    if let Some(day) = &mut view.day {
        day.offered = short(&mut day.actions);
        for item in &mut day.items {
            item.offered = short(&mut item.actions);
            if let Some(block) = &mut item.block {
                block.actions.clear();
            }
            if let Some(sitting) = &mut item.sitting {
                sitting.actions.clear();
            }
        }
    }
    if let Some(details) = &mut view.details {
        details.task.offered = short(&mut details.task.actions);
    }
    if let Some(reminders) = &mut view.reminders {
        reminders.offered = reminders.actions.iter().map(Offered::of).collect();
        for reminder in &mut reminders.reminders {
            reminder.offered = short(&mut reminder.actions);
        }
    }
    if let Some(list) = view.devices.as_mut().and_then(|devices| devices.list.as_mut()) {
        for device in &mut list.devices {
            device.offered = short(&mut device.actions);
        }
    }
}

fn shown(model: &Screen) -> ViewModel {
    let place = model.place();
    let Some(store) = &model.store else {
        return ViewModel { place: Some(place.clone()), title: place.title(), ..ViewModel::default() };
    };
    // The rows of the last query that read; why the one typed does not, if it does not.
    let refusal = (place != Place::Blocks)
        .then(|| lumenna_records::resolve::list_query(&store.snapshot, &model.query()).err().map(|e| e.message().to_owned()))
        .flatten();
    let list = model.listing().map(|found| match found {
        Ok(rows) => {
            let mut items = list::items(&rows, &model.folded);
            for item in &mut items {
                item.row.actions.retain(|action| model.abilities.offers(action.kind));
            }
            let offered = list::offer(&mut items);
            // Named in short, each once: the rows carry none whole, which the app finds again
            // when `Event::ActOn` names the row (a list of 2,000 tasks carried 15,372).
            for item in &mut items {
                item.row.actions.clear();
            }
            ListView {
            items,
            offered,
            announcement: rows.announcement.clone(),
            empty: rows.empty.clone(),
            query: rows.query.clone(),
            notices: rows.notices.clone(),
            refusal,
        }
        }
        Err(error) => ListView { refusal: Some(error.message().to_owned()), ..ListView::default() },
    });
    // The row and day commands as a menu draws them, for what a row's would act on.
    let commands = |row: &[lumenna_records::Action]| {
        let day = model.day_view().filter(|_| model.place() == Place::Today).map(|day| day.actions).unwrap_or_default();
        let mut states = crate::keys::states(row, &model.held_task(row), &day, model.capitals == crate::Capitals::Sentence);
        // What Should I Work On? and Energy Today go to today from anywhere: each applies
        // wherever today offers it.
        for state in &mut states {
            if let Some(enabled) = model.offered_from_today(&state.id) {
                state.enabled = enabled;
            }
        }
        // The day's moves are the month's where one is shown, and are named so.
        states.extend(["previous-day", "next-day", "go-to-now"].into_iter().map(|id| crate::keys::CommandState { id: id.to_owned(), title: model.command_title(id), enabled: true }));
        states
    };
    ViewModel {
        ready: true,
        sidebar: folded_sidebar(sidebar(&store.snapshot, &store.now), &model.sidebar_folded),
        sidebar_folded: model.sidebar_folded.iter().cloned().collect(),
        title: place.title(),
        quick_add: if model.home { String::new() } else { place.quick_add_prefix() },
        query: model.query(),
        add_refused: model.add_refused.clone(),
        day: (place == Place::Today).then(|| model.day_view()).flatten(),
        details: model.details_shown().map(|task| {
            let draft = model.details.drafts.get(&task.id);
            let fields = draft.map_or_else(|| lumenna_records::task_fields(task.clone()), |d| d.fields.clone());
            let projects = projects_for(&task, &store.snapshot);
            // The Section field offers the sections of the project the form holds now.
            let form = lumenna_records::fields::task_form_in(&store.snapshot, &task.id, &fields);
            DetailsView {
                field_lines: crate::details::field_lines(&fields, &form, &projects),
                commands: commands(&task.actions),
                dirty: draft.is_some_and(|d| d.fields != lumenna_records::task_fields(d.original.clone())),
                fields,
                lines: crate::details::lines(&task, &form, &projects, model.capitals == crate::Capitals::Sentence),
                task,
                form,
                projects,
            }
        }),
        block_form: model.block_form.as_ref().map(|form| form.view(model.capitals == crate::Capitals::Sentence)),
        proposal: model.proposal.as_ref().map(crate::proposal::view),
        proposal_made: model.proposal_made,
        settings: model.settings.as_ref().map(|s| crate::settings::view(s, model.background, model.abilities, &store.now, model.own_clock, model.capitals == crate::Capitals::Sentence)),
        devices: model.devices.as_ref().map(|d| crate::DevicesView {
            pairing_status: model.pairing.as_ref().map_or_else(|| model.pairing_words().intro, |pairing| pairing.view(&model.pairing_words()).status),
            pairing: model.pairing.as_ref().map(|pairing| pairing.view(&model.pairing_words())),
            words: model.pairing_words(),
            list: d.list.clone(),
            status: d.status.clone().unwrap_or_default(),
            syncing: model.syncing,
        }),
        due: model.due.clone(),
        reminders: model
            .reminders
            .as_ref()
            .and_then(|target| lumenna_records::reminders::reminders_of(&store.snapshot, target).ok()),
        reminders_title: model.reminders.as_ref().map(|target| {
            let name = lumenna_records::plan::task_shown(&store.snapshot, target, &store.now)
                .map(|shown| shown.task.title)
                .or_else(|_| lumenna_records::plan::block_shown(&store.snapshot, target).map(|shown| shown.title))
                .unwrap_or_default();
            lumenna_records::words::reminders_for(&name)
        }),
        reminders_heading: None,
        line: model.line.as_ref().map(|line| {
            crate::typing::LineView::of(line, &store.snapshot, &store.now, model.style.unwrap_or(crate::proposal::default_style()))
        }),
        place: Some(place),
        list,
        focus: model.focus.clone(),
        sidebar_held: model.sidebar_held.view(),
        reminders_held: model.reminders_held.view(),
        devices_held: model.devices_held.view(),
        due_held: model.due_held.view(),
        landing: model.landing,
        went: model.went,
        refusals: model.refusals,
        checkboxes: model.checkboxes,
        asking: model.open.as_ref().map(|open| asking(open, model)),
        commands: commands(&model.acted_on().unwrap_or_default()),
        screen_actions: Vec::new(),
        home: None,
        drawing: model.drawing(),
    }
}

/// The question open, as shown. Put in a Block's pick ends in Another Day, the app's own choice:
/// picked, it asks which day, and offers that day's blocks.
fn asking(open: &crate::Open, model: &Screen) -> Asking {
    let mut choices = open.choices.clone();
    let picking = matches!(open.purpose, crate::Purpose::Action(_)) && open.picked.is_none();
    if picking
        && open.action().is_some_and(|action| action.kind == lumenna_records::ActionKind::PutInBlock)
        && let Some(choices) = &mut choices
    {
        choices.choices.push(lumenna_records::Choice {
            id: crate::asking::ANOTHER_DAY.to_owned(),
            title: lumenna_records::fields::another_day(),
            ..lumenna_records::Choice::default()
        });
    }
    // New from Template's ends in going on to rename or delete one.
    if picking
        && open.action().is_some_and(|action| action.kind == lumenna_records::ActionKind::NewFromTemplate)
        && let Some(choices) = &mut choices
    {
        choices.choices.push(lumenna_records::Choice {
            id: lumenna_records::templates::MANAGE.to_owned(),
            title: lumenna_records::templates::manage_title(),
            ..lumenna_records::Choice::default()
        });
    }
    let day = matches!(open.purpose, crate::Purpose::GoToDay | crate::Purpose::PickDay(_) | crate::Purpose::TemplateDay(..))
        .then(|| if model.period_shown().is_some() { model.period_day_in_hand() } else { model.day_shown() })
        .flatten()
        .map(|day| day.to_string());
    // A saved filter's query, new or changed, is the filter language.
    let query = match &open.purpose {
        crate::Purpose::NewFilter(Some(_)) => true,
        _ => open.action().is_some_and(|a| a.kind == lumenna_records::ActionKind::ChangeQuery),
    };
    let syntax = query.then_some(Syntax::Filter);
    let question = open.question(model.capitals == crate::Capitals::Sentence);
    debug_assert!(question != Question::Immediate, "an action that asks nothing never opens a question");
    // How long: once a pick that asks it has its choice, or an action whose line is a length.
    let length = (open.picked.is_some() && open.picked_field().is_none() && !matches!(open.purpose, crate::Purpose::TemplateDay(..)))
        || open.action().is_some_and(|a| matches!(a.kind, lumenna_records::ActionKind::PlannedLength | lumenna_records::ActionKind::LogMinutes));
    let lengths = match &question {
        Question::Text { optional, .. } if length => lumenna_records::fields::usual_lengths(*optional),
        _ => Vec::new(),
    };
    Asking {
        action: open.action().cloned(),
        question,
        choices,
        refusal: open.refusal.clone(),
        day,
        syntax,
        number: open.number,
        typed: open.typed.clone(),
        lengths,
        secret: open.asks_a_secret(),
    }
}

/// The projects a task's Project field offers: every one not archived, in tree order, and the
/// task's own when it is archived, so the field does not lose it.
fn projects_for(task: &lumenna_records::types::TaskDetail, snapshot: &lumenna_core::snapshot::Snapshot) -> Vec<lumenna_records::Choice> {
    let mut projects = lumenna_records::tree::project_options(snapshot);
    if let Some(name) = &task.project
        && let own = task.project_choice.as_ref().unwrap_or(name)
        && !projects.iter().any(|project| &project.id == own)
    {
        projects.push(lumenna_records::Choice { id: own.clone(), title: name.clone(), ..lumenna_records::Choice::default() });
    }
    projects
}
