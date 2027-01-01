//! What can be done to each thing a client lists, decided once.
//!
//! Every record a client shows as a row carries its `actions`: which apply now, in the
//! order offered, under their spoken names ("Delete Block", not "Delete"), each with the
//! question it asks before it runs. A client turns them into swipe actions, a context menu,
//! buttons or a key's command, asks the question its own way, and hands the action back with
//! the answer to `Lumenna::act`. It decides none of it: eleven clients deciding which
//! actions a row has, and what deleting asks, had drifted eleven ways.
//!
//! What a picker offers is the core's too (`Lumenna::choices`), so a task is never offered
//! as its own parent, and a project never moved inside itself.
//!
//! Only a [`Question::Form`] is the client's: the task and block forms are its own screens,
//! built on `task_fields` and `block_fields`.

use std::collections::BTreeSet;

use lumenna_core::external;
use lumenna_core::model::{BlockSeries, Label, Project, SavedFilter, Section, Task};
use lumenna_core::row::RowId;
use lumenna_core::snapshot::Snapshot;
use serde::{Deserialize, Serialize};

use crate::types::{CancelledBlock, PlanAssignment, PlanBlock, PlanItem, Rows};

/// What an action does. Generic across what it is done to, so a key can mean one thing
/// everywhere: Delete is [`ActionKind::Delete`] on whatever row has focus.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    /// Complete a task.
    MarkDone,
    /// Take a completion back.
    MarkNotDone,
    /// Open the form: a task's, a block's. Of a reminder, which has the one field, ask when it goes off.
    Edit,
    /// Open the form of the task a sitting is for.
    EditTask,
    /// Put a task in a work block.
    PutInBlock,
    /// Move a task to another project.
    MoveToProject,
    /// Move a task under a section of its project, or out of the one it is under.
    MoveToSection,
    /// Put a task under another.
    MakeSubtaskOf,
    /// Take a task or project out from under its parent.
    MoveToTopLevel,
    /// Make a task wait for another.
    WaitFor,
    /// Stop a task waiting for one it waits for ([`Action::other`]).
    StopWaiting,
    /// Say how many days after a task it waits for is done a task can start ([`Action::other`]).
    GapAfter,
    /// Trash a task; delete a block, project, label or saved filter.
    Delete,
    /// Bring a task back from the trash.
    Restore,
    /// Erase a trashed task.
    DeleteForGood,
    /// Put a task in this block.
    AssignTask,
    /// Skip one day of a repeating block.
    CancelDay,
    /// Put one day of a repeating block back as the series has it.
    RestoreDay,
    /// Start a sitting's timer.
    StartTimer,
    /// Start a paused sitting's timer again.
    ResumeTimer,
    /// Pause a sitting's timer.
    PauseTimer,
    /// End a sitting, logging its time.
    StopTimer,
    /// Set how long a sitting is meant to take.
    PlannedLength,
    /// Set the whole of a sitting's time by hand.
    LogMinutes,
    /// Take a task out of a block.
    Unassign,
    /// Add a block in free time.
    AddBlock,
    /// Rename a project, label, saved filter or device.
    Rename,
    /// Add a project inside this one.
    NewInside,
    /// Move a project under another.
    MoveUnder,
    /// Move up among its siblings.
    MoveUp,
    /// Move down among its siblings.
    MoveDown,
    /// Set a project's weight.
    Weight,
    /// Archive a project.
    Archive,
    /// Unarchive a project.
    Unarchive,
    /// Merge a label into another, or a project into the other of its name.
    MergeInto,
    /// Set a label's colour.
    Colour,
    /// Change a saved filter's query.
    ChangeQuery,
    /// Add a project, label or saved filter, from its heading.
    New,
    /// Stop syncing with a device.
    Unpair,
    /// Open the app's list of a task's or block's reminders.
    Reminders,
    /// End the block under way now.
    EndNow,
    /// Give the block under way more time.
    Extend,
    /// End the block under way and clear the rest of the day.
    EndDay,
    /// Clear the rest of the day, leaving the block under way.
    ClearDay,
    /// Put the rest of a sitting's planned time in another block.
    CarryForward,
    /// Asked of today: what to work on now, and starting on it.
    WhatNow,
    /// Carry the rest of every sitting a block left short to the next block that takes it.
    CarryRest,
    /// Replan the rest of today: the app's own screen over `Lumenna::replan`.
    Replan,
    /// Plan a whole day: the app's own screen over `Lumenna::propose_day_plan`.
    PlanDay,
    /// Show what is under a row folded away: the app's, which changes nothing stored.
    Expand,
    /// Fold away what is under a row.
    Collapse,
    /// Skip a sitting not yet started: it will not happen in this block.
    Skip,
    /// Plan a skipped sitting again.
    Unskip,
    /// Choose which devices a reminder fires on.
    DeliverOn,
    /// Hold a task's due time or a block to one place's time zone, or let it float.
    TimeZone,
    /// Erase a trashed task for good: from every device's history, not only from here, by
    /// beginning the store's history again without it. Never Delete's, nor any key's.
    ErasePermanently,
    /// Erase everything deleted for good: the trash, and every deleted thing's history.
    EraseEverythingDeleted,
    /// Show a day, or a block on its day, from a view of the days ahead: Enter there.
    ShowDay,
    /// Mark a project reviewed: it leaves the review until its interval comes round.
    MarkReviewed,
    /// Set how often a project is reviewed.
    ReviewEvery,
    /// Answer the planner's question about a task: keep it, drop it, make it less often.
    Reconsider,
    /// Open a project's own list, from where it is listed beside other things (the review): the
    /// app's, which changes nothing stored.
    OpenProject,
    /// Rate what a task takes of the person's energy: low, medium, high, or not rated.
    Energy,
    /// Say how the person's energy is today, which planning weighs for today alone.
    CheckIn,
    /// Give a project an emoji to draw beside its name, or take it off: a line the platform's
    /// own emoji picker fills.
    Emoji,
    /// Give a project a field of the person's own, change one or take it off: which is picked, then
    /// what it says ([`crate::custom`]). A task's and a block's are in their forms.
    Fields,
    /// Show where a block is in the platform's maps ([`Action::other`]): the app's, which hands the
    /// shell the addresses and changes nothing stored.
    OpenPlace,
    /// Open the link that joins a block ([`Action::other`]): the app's, as `OpenPlace` is.
    Join,
    /// Give an event to somebody else as a calendar file: the app's, which hands the shell the file
    /// and changes nothing stored.
    Share,
    /// Make a copy of a task with its subtasks, a project with what is in it, or a block, right
    /// after it (`lumenna_core::copy`): of a block on its day, that day's alone.
    Duplicate,
    /// Keep a task with its subtasks, a project with what is in it, or a block (on its day, that
    /// day's alone) under a name, to be made again. A name in use asks whether to replace it
    /// ([`crate::templates::replacing`]), the name then in [`Action::other`].
    SaveAsTemplate,
    /// Make what a template holds: the screen's own, never a row's ([`crate::templates::new_from`]),
    /// in the project in `target`, if any. Its pick answers the template, and in
    /// [`Answer::Picked::length`] the day the first thing in it is for, where it has one.
    NewFromTemplate,
    /// Bring in what a service holds that is not here yet: with a new sign-in to the service in
    /// `target`, or again with the account there ([`crate::accounts`]). It asks the service, so it runs
    /// where the network's requests do.
    ImportFrom,
    /// Hand an account to another of the person's devices, picked.
    HandOver,
    /// Leave a calendar's events out of everything shown and planned, on every device.
    Hide,
    /// Show a calendar hidden; on the Calendars heading, every one.
    Show,
    /// Show the calendars of one set, picked, and hide the rest: the Calendars heading's.
    ShowOnly,
    /// Set which sets a calendar is in: a line of their names.
    Sets,
    /// Ask where a calendar is fetched from for what it holds now, which runs where the network's
    /// requests do.
    Update,
    /// Sign in to a service that keeps calendars, picked: the Calendars heading's, which the
    /// questions of `calendar_accounts` follow.
    SignIn,
    /// Follow the calendars this device has itself, where the platform hands them over.
    FollowDevice,
    /// Follow the birthdays of this device's contacts, as a calendar.
    FollowBirthdays,
    /// Import what Apple's Reminders holds, which only its own devices hand over.
    ImportReminders,
    /// Do what a hook does now, for something it could have waited for ([`crate::hooks`]).
    Try,
    /// Have a hook do what it does again.
    TurnOn,
    /// Leave a hook as it is, doing nothing.
    TurnOff,
    /// Choose a hook, to try, change or delete it.
    ManageHooks,
    /// Open a place, or a day, in a window of its own beside this one: the app's, offered only where a
    /// shell can open another.
    OpenWindow,
}

/// What an action is done to: with [`ActionKind`], what runs.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    /// A task, by identifier.
    Task,
    /// One day of a block, `<series>@<date>`.
    Block,
    /// A block series, as the Blocks list shows it, by identifier.
    Series,
    /// A sitting, by assignment identifier.
    Sitting,
    /// Free time on a day: the day in `target`, its start (`HH:MM`) in `other`.
    FreeTime,
    /// A project, by name.
    Project,
    /// A label, by name.
    Label,
    /// A saved filter, by name.
    Filter,
    /// A section of a project, by identifier; for New, the project it is added to.
    Section,
    /// A paired device, by key.
    Device,
    /// A reminder of a task's or block's own, by identifier; for New, the task or block it
    /// is for.
    Reminder,
    /// A day of the plan, as an ISO date.
    Day,
    /// The whole store, as Settings offers what is done to it. No target.
    Store,
    /// A template, by identifier; for New from Template, the project what it makes goes in.
    Template,
    /// What this device signs in with, by its identifier here; for a new one, its service.
    Account,
    /// A calendar followed, by identifier.
    Calendar,
    /// A hook of this device's, by its identifier here.
    Hook,
    /// A place, as a window is opened on it.
    Place,
}

/// An action as a view offers it, in short: what it is called and does, and what it asks in
/// kind, never the record it acts on or the question's words, which name that record. The app
/// keeps the actions whole and finds one again when a shell hands this back for its row
/// (`Event::ActOn`). A list's rows name theirs by place in the list (`ListView::offered`), since
/// a list of 2,000 tasks offered 15,372 actions in full and eleven in short; every other row
/// carries its own (`offered`). Outside a view, a record's `offered` is empty: its `actions`
/// are whole.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Offered {
    /// What it does.
    pub kind: ActionKind,
    /// What it is done to.
    pub subject: Subject,
    /// Its spoken name: "Mark Done".
    pub title: String,
    /// The same in sentence case ("Mark done").
    pub sentence: String,
    /// Whether it removes something, so is shown as such.
    #[serde(default)]
    pub destructive: bool,
    /// Whether it is one of the two or three a row shows by itself.
    #[serde(default)]
    pub primary: bool,
    /// A second record, where it takes one: the task Stop Waiting is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
    /// What it asks before it runs, in kind: the words are the app's when it asks.
    pub asks: Asks,
}

/// What an action asks before it runs, as a shell needs to know it ahead: whether it asks at
/// all (a menu item that asks ends in "…" on the Mac) and whether its form is the shell's own.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Asks {
    /// It runs at once.
    #[default]
    Nothing,
    /// It asks a question first, which the app opens.
    Something,
    /// It opens the shell's own form (`Question::Form`): a task's details, a reminder list.
    Form,
}

impl Offered {
    /// `action` in short.
    #[must_use]
    pub fn of(action: &Action) -> Self {
        Self {
            kind: action.kind,
            subject: action.subject,
            title: action.title.clone(),
            sentence: action.sentence.clone(),
            destructive: action.destructive,
            primary: action.primary,
            other: action.other.clone(),
            asks: match action.question {
                Question::Immediate => Asks::Nothing,
                Question::Form => Asks::Form,
                _ => Asks::Something,
            },
        }
    }

    /// Whether `action` is this one, for the row it is offered on: a row offers each once.
    #[must_use]
    pub fn is(&self, action: &Action) -> bool {
        action.kind == self.kind && action.subject == self.subject && action.title == self.title && action.other == self.other
    }
}

/// One thing that can be done, and what it asks first.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Action {
    /// What it does.
    pub kind: ActionKind,
    /// What it is done to.
    pub subject: Subject,
    /// Its spoken name: "Mark Done", "Delete Block".
    pub title: String,
    /// The record it acts on (see [`Subject`]). Empty for a heading's New.
    pub target: String,
    /// A second record, where it takes one: the task Stop Waiting is about, free time's start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
    /// The same in sentence case ("Move to trash"), for a platform whose convention it is
    /// and for braille. Names in it keep their own capitals.
    #[serde(default)]
    pub sentence: String,
    /// Whether it removes something, so is shown as such.
    #[serde(default)]
    pub destructive: bool,
    /// Whether it is one of the two or three a row shows by itself — the iPhone's swipe
    /// actions, a watch row's — with the rest a menu away. Everything is still offered.
    #[serde(default)]
    pub primary: bool,
    /// What it asks before it runs.
    pub question: Question,
}

/// What an action asks before it runs, which the client asks its own way.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Question {
    /// Nothing: it runs at once, answered [`Answer::Yes`].
    Immediate,
    /// The client's own form, which `Lumenna::act` does not run.
    Form,
    /// Whether to go ahead, for what cannot be put right by moving it back.
    Confirm {
        /// The question: "Delete Deep work?"
        title: String,
        /// What going ahead does.
        message: String,
        /// The button that goes ahead: "Delete Block". Cancel is the client's, and first.
        yes: String,
    },
    /// A line of text.
    Text {
        /// The dialog's title: "Rename Work".
        title: String,
        /// The field's name: "Name".
        label: String,
        /// What the field starts with.
        initial: String,
        /// What it takes, for under the field. Empty for nothing to say.
        hint: String,
        /// Whether an empty answer means "none" rather than going unanswered.
        optional: bool,
        /// The button that answers: "Rename", "Add", "Save". Cancel is the client's.
        yes: String,
        /// The title in sentence case, for a platform whose convention it is: names in it keep
        /// their capitals.
        #[serde(default)]
        sentence: String,
    },
    /// One of what `Lumenna::choices` offers for this action.
    Pick {
        /// The chooser's title: "Move Write report to".
        title: String,
        /// A second question once one is picked: how long the sitting is meant to take, in
        /// [`Answer::Picked::length`], optional.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<String>,
        /// The button that answers: "Move", "Assign", "Merge". Cancel is the client's.
        #[serde(default)]
        yes: String,
    },
    /// One of a few answers, each its own button, answered [`Answer::Picked`] by its `id`.
    Choose {
        /// The question.
        title: String,
        /// What the answers decide.
        message: String,
        /// The answers, in order. Cancel is the client's.
        answers: Vec<Choice>,
    },
}

/// Something to choose.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Choice {
    /// What [`Answer::Picked`] sends back.
    pub id: String,
    /// What it is called.
    pub title: String,
    /// How deep it sits in a tree, for a chooser that shows one.
    #[serde(default)]
    pub depth: u32,
    /// What else tells it apart: a task's project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// A block's day, ISO, for the client to say in its own words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// A block's start, `HH:MM`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// A block's end, `HH:MM`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    /// Why it is offered where it is, for its description: "Suggested because overdue by
    /// 2 days, priority 1, and its estimate of 30 minutes fits the 35 minutes left."
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// A colour's, for a pick of colours to draw beside each name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swatch: Option<crate::types::Swatch>,
}

/// What a picker offers.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices {
    /// How many there are; or, when there are none, why, which is all a client says.
    pub announcement: String,
    /// Anything else worth saying.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// What to choose from, in order.
    pub choices: Vec<Choice>,
}

crate::announced!(Choices);

/// The answer to an action's question.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    /// Go ahead: an immediate action, or a confirmation.
    Yes,
    /// A line typed.
    Text {
        /// What was typed.
        text: String,
    },
    /// A choice picked.
    Picked {
        /// Its `id`.
        id: String,
        /// The answer to [`Question::Pick::length`], if it was asked.
        #[serde(default)]
        length: Option<String>,
    },
}

// ---------------------------------------------------------------------------------------
// The words
// ---------------------------------------------------------------------------------------

/// What marking a task done is called, wherever it is offered: a row's action, a widget's button.
pub const MARK_DONE: &str = "Mark Done";

/// What changing when a reminder goes off is called.
pub const CHANGE_TIME: &str = "Change Time";
/// What erasing asks: it is gone from here, and not from history.
pub const ERASING: &str =
    "Undo can bring it back. It also stays in the history every device keeps, and in backups, until it is erased permanently.";
/// What erasing permanently asks: what the history begun again takes with it, and what it
/// cannot reach.
pub const ERASING_FOR_GOOD: &str = "Permanently erase — rebuilds your database and re-syncs all devices. \
     It also erases the history of everything deleted before, and nothing can be undone. Each device deletes \
     its automatic backups and takes a new one; a backup saved anywhere else still holds it.";
/// What erasing everything deleted asks.
pub const ERASING_EVERYTHING: &str = "Permanently erase — rebuilds your database and re-syncs all devices. \
     Everything in the trash goes, with the history of everything ever deleted, and nothing can be undone. \
     Each device deletes its automatic backups and takes a new one; a backup saved anywhere else still holds it.";
/// What a device says once it has taken in another's erasure.
pub const ERASED_ELSEWHERE: &str =
    "Another device erased deleted things permanently, so this device rebuilt its database without them";

/// What Settings says under the store's own actions ([`store_actions`]).
pub const STORE_ACTIONS: &str =
    "Takes what was deleted out of the history every device keeps, so nothing can bring it back.";

/// What the store as a whole offers, in Settings: Erase Everything Deleted.
#[must_use]
pub fn store_actions() -> Vec<Action> {
    vec![action(ActionKind::EraseEverythingDeleted, Subject::Store, "Erase Everything Deleted", String::new()).asking(
        confirm("Erase everything deleted permanently?".to_owned(), ERASING_EVERYTHING, "Erase Everything Deleted"),
    )]
}
/// What unpairing asks: what it does, and what it does not.
pub const UNPAIRING: &str = "It stops syncing with your devices but keeps everything it already has. \
                             Unpairing is for a device you replaced; it does not take data back from a lost one.";
/// What logging minutes takes.
pub const LOGGING: &str = "The whole of this sitting, replacing what is logged.";
/// How long a sitting is meant to take.
pub const LENGTH: &str = "How long is it meant to take? Such as 45m or 1h 30m; empty for no planned length.";
/// What a block's colour is for, under the block form's choice.
pub const COLOUR: &str = "Drawn beside its name, which is always said too.";
/// What an emoji's line takes, in the task and block forms and a project's Emoji: one chosen
/// with the platform's own picker, whatever that is, and never said.
pub const EMOJI: &str = "One emoji, from your keyboard's emoji picker, drawn beside the name and never read aloud. Empty for none.";
/// What a project's weight takes.
pub const WEIGHT: &str =
    "How much this whole area matters now, roughly 0.5 to 2. Type inherit to take the parent's again.";
/// What a saved filter's query takes.
pub const QUERY: &str = "A filter, such as p1 & due before: friday.";

fn action(kind: ActionKind, subject: Subject, title: impl Into<String>, target: impl Into<String>) -> Action {
    let title = title.into();
    Action {
        kind,
        subject,
        sentence: crate::fields::sentence_case(title.clone()),
        primary: is_primary(kind, subject),
        title,
        target: target.into(),
        other: None,
        destructive: matches!(
            kind,
            ActionKind::Delete
                | ActionKind::DeleteForGood
                | ActionKind::ErasePermanently
                | ActionKind::EraseEverythingDeleted
                | ActionKind::Unassign
                | ActionKind::Unpair
        ),
        question: if matches!(
            kind,
            ActionKind::Edit
                | ActionKind::EditTask
                | ActionKind::AddBlock
                | ActionKind::Reminders
                | ActionKind::Replan
                | ActionKind::PlanDay
        ) {
            Question::Form
        } else {
            Question::Immediate
        },
    }
}

/// The two or three a row shows by itself: what is done to it most, and what removes it.
const fn is_primary(kind: ActionKind, subject: Subject) -> bool {
    use ActionKind as K;
    match kind {
        K::MarkDone | K::MarkNotDone | K::Restore | K::DeleteForGood | K::Delete | K::AssignTask | K::StartTimer
        | K::PauseTimer | K::ResumeTimer | K::StopTimer | K::AddBlock | K::RestoreDay | K::Unpair | K::ShowDay | K::Join => true,
        // A project's New Section is a menu away; a heading's New, and a section's New Task, show.
        K::New => !matches!(subject, Subject::Section),
        K::Edit => matches!(subject, Subject::Reminder),
        K::Rename => matches!(subject, Subject::Project | Subject::Label | Subject::Filter | Subject::Device | Subject::Section | Subject::Calendar),
        K::Hide | K::Show => true,
        _ => false,
    }
}

impl Action {
    /// An action with no question yet, for the modules that build their own.
    pub fn new(kind: ActionKind, subject: Subject, title: &str, target: String) -> Self {
        action(kind, subject, title, target)
    }

    /// The action with what it asks first.
    #[must_use]
    pub(crate) fn asking(mut self, question: Question) -> Self {
        self.question = question;
        self
    }

    #[must_use]
    pub(crate) fn with(mut self, other: impl Into<String>) -> Self {
        self.other = Some(other.into());
        self
    }
}

fn text(title: impl Into<String>, label: &str, initial: impl Into<String>, hint: &str, optional: bool) -> Question {
    let title = title.into();
    // The button says what answering does: the verb that starts the title, else Save.
    let yes = if title.starts_with("Rename") {
        "Rename"
    } else if title.starts_with("New") {
        "Add"
    } else if label == "Minutes" {
        "Log"
    } else {
        "Save"
    };
    Question::Text {
        sentence: title.clone(),
        title,
        label: label.to_owned(),
        initial: initial.into(),
        hint: hint.to_owned(),
        optional,
        yes: yes.to_owned(),
    }
}

fn confirm(title: impl Into<String>, message: &str, yes: &str) -> Question {
    Question::Confirm { title: title.into(), message: message.to_owned(), yes: yes.to_owned() }
}

fn pick(title: impl Into<String>, yes: &str) -> Question {
    Question::Pick { title: title.into(), length: None, yes: yes.to_owned() }
}

fn minutes_text(minutes: u32) -> String {
    format!("{minutes}m")
}

// ---------------------------------------------------------------------------------------
// Which apply
// ---------------------------------------------------------------------------------------

/// A task's, wherever it is listed or shown. `shown` leaves out Edit Details, for the
/// task's own screen, which is that form.
pub fn task(snapshot: &Snapshot, task: &Task, done: bool, shown: bool) -> Vec<Action> {
    use ActionKind as K;
    let id = task.id.to_string();
    let a = |kind, title: &str| action(kind, Subject::Task, title, id.clone());
    if task.is_deleted() {
        return vec![
            a(K::Restore, "Restore"),
            a(K::DeleteForGood, "Delete from Trash").asking(confirm(
                format!("Delete {} from the trash?", task.title),
                ERASING,
                "Delete",
            )),
            a(K::ErasePermanently, "Erase Permanently").asking(confirm(
                format!("Erase {} permanently?", task.title),
                ERASING_FOR_GOOD,
                "Erase Permanently",
            )),
        ];
    }
    let mut actions = vec![if done { a(K::MarkNotDone, "Mark Not Done") } else { a(K::MarkDone, MARK_DONE) }];
    if !shown {
        actions.push(a(K::Edit, "Edit Details"));
    }
    actions.push(a(K::PutInBlock, "Put in a Block").asking(Question::Pick {
        title: format!("Put {} in a block", task.title),
        length: Some(LENGTH.to_owned()),
        yes: "Put It There".to_owned(),
    }));
    actions.push(a(K::MoveToProject, "Move to Project").asking(pick(format!("Move {} to", task.title), "Move")));
    // Under a heading of its project, once the project has one to go under.
    if !snapshot.sections_of(task.project_id).is_empty() {
        actions.push(a(K::MoveToSection, "Move to Section").asking(pick(format!("Move {} to the section", task.title), "Move")));
    }
    actions.push(a(K::MakeSubtaskOf, "Make Subtask Of").asking(pick(format!("Make {} a subtask of", task.title), "Move")));
    if task.parent_id.is_some() {
        actions.push(a(K::MoveToTopLevel, "Move to Top Level"));
    }
    actions.push(a(K::WaitFor, "Wait For").asking(pick(format!("What does {} wait for?", task.title), "Wait For It")));
    for on in &task.depends {
        let title = snapshot.tasks.get(on).map_or("a task not loaded here", |t| t.title.as_str());
        let mut stop = a(K::StopWaiting, &format!("Stop Waiting for {title}")).with(on.to_string());
        stop.sentence = format!("Stop waiting for {title}");
        actions.push(stop);
        actions.push(gap_after(task, on, title));
    }
    // A due time can be held to one place's time zone.
    if let Some(due) = task.due.as_ref().filter(|due| due.time.is_some()) {
        actions.push(time_zone(Subject::Task, &task.id.to_string(), &task.title, due.timezone.as_ref().map(lumenna_core::model::TzName::as_str)));
    }
    // What it takes of the person's energy, a few rated being worth having.
    if !done {
        actions.push(a(K::Energy, "Energy").asking(Question::Choose {
            title: format!("How much energy does {} take?", task.title),
            message: crate::energy::ENERGY_HINT.to_owned(),
            answers: crate::energy::energy_choices(task.energy),
        }));
    }
    // A task still to do can be reminded of at a moment of its own; one with a due date, also
    // counting from it (a repeating one comes round again, done or not).
    if !done || task.due.is_some() {
        actions.push(a(K::Reminders, "Reminders"));
    }
    actions.push(a(K::Duplicate, "Duplicate"));
    actions.push(save_as_template(Subject::Task, &id, &task.title));
    actions.push(a(K::Delete, "Move to Trash"));
    actions.retain(|action| !changes(action.kind).is_some_and(|field| external::holds(task.external.as_ref(), field)));
    actions
}

/// How long after `on`, which `task` waits for, is done it can start.
fn gap_after(task: &Task, on: &lumenna_core::id::TaskId, title: &str) -> Action {
    let days = task.gap_after(*on);
    let mut action = action(ActionKind::GapAfter, Subject::Task, format!("Days to Wait After {title}"), task.id.to_string()).with(on.to_string());
    action.sentence = format!("Days to wait after {title}");
    let ask = format!("How long after {title} is done can {} start?", task.title);
    action.asking(Question::Text {
        title: ask.clone(),
        label: "Days".to_owned(),
        initial: if days == 0 { String::new() } else { crate::words::count_line(days as usize, "day") },
        hint: crate::waits::GAP_HINT.to_owned(),
        optional: true,
        yes: "Save".to_owned(),
        sentence: ask,
    })
}

/// The field an action of a task's changes, which one whose source sets it does not offer
/// ([`external::holds`]).
const fn changes(kind: ActionKind) -> Option<&'static str> {
    use ActionKind as K;
    match kind {
        K::MoveToProject => Some("project_id"),
        K::MoveToSection => Some("section_id"),
        K::MakeSubtaskOf | K::MoveToTopLevel => Some("parent_id"),
        K::WaitFor | K::StopWaiting | K::GapAfter => Some("depends"),
        K::TimeZone => Some("due"),
        _ => None,
    }
}

/// Leaves out of a block's actions what its source, only read, sets.
fn left_to_source(actions: &mut Vec<Action>, series: Option<&BlockSeries>) {
    if series.is_some_and(|series| external::sets_of_block(series, "timezone")) {
        actions.retain(|action| action.kind != ActionKind::TimeZone);
    }
}

/// Whether the day `target` names (`<series>@<date>`) is as its block's source has it, so that a
/// person cannot restore it.
fn day_is_theirs(snapshot: &Snapshot, target: &str) -> bool {
    let day = target.split_once('@').and_then(|(series, date)| Some((series.parse().ok()?, date.parse().ok()?)));
    day.and_then(|day| Some((snapshot.series.get(&day.0)?, snapshot.exceptions.get(&day)?)))
        .is_some_and(|(series, held)| external::holds_day(series, held))
}

/// A block's, on its day: tasks go in one that takes them, a repeating one can skip a day,
/// and a day changed apart from its series can go back to it.
#[must_use]
pub fn block(snapshot: &Snapshot, block: &PlanBlock) -> Vec<Action> {
    use ActionKind as K;
    let a = |kind, title: &str| action(kind, Subject::Block, title, block.id.clone());
    let mut actions = Vec::new();
    if block.accepts_tasks {
        actions.push(a(K::AssignTask, "Assign a Task").asking(Question::Pick {
            title: format!("Assign a task to {}", block.title),
            length: Some(LENGTH.to_owned()),
            yes: "Assign".to_owned(),
        }));
    }
    actions.extend(opening(Subject::Block, &block.id, block.location.as_deref(), block.link.as_deref()));
    actions.push(a(K::Edit, "Edit Block"));
    // The block under way can end now or run longer: a modified day, the person's own call.
    if block.when == "now" {
        actions.push(a(K::EndNow, "End Now"));
        if block.duration_mins.saturating_add(crate::day::EXTEND_MINS) <= lumenna_core::model::BlockSeries::LONGEST_MINS {
            actions.push(a(K::Extend, &format!("Add {} Minutes", crate::day::EXTEND_MINS)));
        }
    }
    let series = block.series.parse().ok().and_then(|id| snapshot.series.get(&id));
    if block.kind == crate::plan::kind_word(lumenna_core::model::BlockKind::Event) {
        let title = if block.repeats { "Share This Day" } else { "Share Event" };
        actions.push(sharing(Subject::Block, title, &block.id, &block.title, series.is_some_and(|series| !series.notes.is_empty())));
    }
    if block.repeats {
        actions.push(a(K::CancelDay, "Cancel This Day"));
    }
    if block.changed_for_this_day && !day_is_theirs(snapshot, &block.id) {
        actions.push(a(K::RestoreDay, "Restore This Day"));
    }
    actions.push(action(K::Reminders, Subject::Series, "Reminders", block.series.clone()));
    actions.push(time_zone(Subject::Series, &block.series, &block.title, block.timezone.as_deref()));
    actions.push(a(K::Duplicate, "Duplicate"));
    actions.push(save_as_template(Subject::Block, &block.id, &block.title));
    actions.push(a(K::Delete, "Delete Block").asking(deleting_block(&block.title, block.repeats)));
    left_to_source(&mut actions, series);
    actions
}

fn deleting_block(title: &str, repeats: bool) -> Question {
    confirm(
        format!("Delete {title}?"),
        if repeats {
            "Every occurrence goes, not only this day. To skip one day, cancel it instead."
        } else {
            "Its assignments go with it. Undo brings it back."
        },
        "Delete Block",
    )
}

/// A sitting's: start, pause or resume, and stop — a paused sitting is still in progress,
/// and stopping a running or a paused one ends it — then its length, its time, its task.
#[must_use]
pub fn sitting(sitting: &PlanAssignment, position: usize, count: usize) -> Vec<Action> {
    use ActionKind as K;
    let a = |kind, title: &str| action(kind, Subject::Sitting, title, sitting.id.clone());
    let paused = sitting.status == "paused";
    let mut actions = vec![if sitting.running {
        a(K::PauseTimer, "Pause Timer")
    } else if paused {
        a(K::ResumeTimer, "Resume Timer")
    } else {
        a(K::StartTimer, "Start Timer")
    }];
    if sitting.running || paused {
        actions.push(a(K::StopTimer, "Stop Timer"));
    }
    actions.push(a(K::PlannedLength, "Planned Length").asking(text(
        format!("Planned length of {}", sitting.title),
        "Planned length",
        sitting.planned_mins.map(minutes_text).unwrap_or_default(),
        LENGTH,
        true,
    )));
    actions.push(a(K::LogMinutes, "Log Minutes").asking(text(
        format!("Minutes on {}", sitting.title),
        "Minutes",
        minutes_text(sitting.minutes),
        LOGGING,
        false,
    )));
    // Not yet started, it can be skipped; skipped, planned again.
    match sitting.status.as_str() {
        "planned" if !sitting.running && sitting.minutes == 0 => actions.push(a(K::Skip, "Skip")),
        "skipped" => actions.push(a(K::Unskip, "Plan Again")),
        _ => {}
    }
    reorder(&mut actions, Subject::Sitting, &sitting.id, position, count);
    actions.push(action(K::EditTask, Subject::Task, "Edit Task Details", sitting.task.clone()));
    actions.push(a(K::Unassign, "Unassign"));
    actions
}

/// The answer to Share that sends an event's notes with it.
pub const WITH_NOTES: &str = "notes";

/// What gives an event to somebody else. Notes may hold what the person wrote for nobody else, so an
/// event with any asks whether they go.
fn sharing(subject: Subject, name: &str, target: &str, title: &str, notes: bool) -> Action {
    let share = action(ActionKind::Share, subject, name, target);
    if !notes {
        return share;
    }
    let answer = |id: &str, title: &str| Choice { id: id.to_owned(), title: title.to_owned(), ..Choice::default() };
    share.asking(Question::Choose {
        title: format!("Share {title}?"),
        message: "It has notes, which whoever you share it with would read.".to_owned(),
        answers: vec![answer("without", "Share Without Its Notes"), answer(WITH_NOTES, "Share with Its Notes")],
    })
}

/// What opens a block's link and its place, where it has them.
fn opening(subject: Subject, target: &str, location: Option<&str>, link: Option<&str>) -> Vec<Action> {
    let join = link.and_then(lumenna_core::outside::address).map(|link| {
        let title = if link.starts_with("tel:") { "Call to Join" } else { "Join Meeting" };
        action(ActionKind::Join, subject, title, target).with(link)
    });
    let place = location.map(|location| action(ActionKind::OpenPlace, subject, "Open in Maps", target).with(location));
    join.into_iter().chain(place).collect()
}

/// Free time's, on `date` from `start`.
#[must_use]
pub fn free_time(date: &str, start: &str) -> Vec<Action> {
    vec![action(ActionKind::AddBlock, Subject::FreeTime, "Add Block Here", date).with(start)]
}

/// A day cancelled from a repeating block's.
#[must_use]
pub fn cancelled(snapshot: &Snapshot, block: &CancelledBlock) -> Vec<Action> {
    let day = format!("{}@{}", block.series, block.date);
    // One called off where it comes from is not on.
    if day_is_theirs(snapshot, &day) {
        return Vec::new();
    }
    vec![action(ActionKind::RestoreDay, Subject::Block, "Restore This Day", day)]
}

/// A block series' own, as the Blocks list has it.
pub fn series(series: &BlockSeries) -> Vec<Action> {
    let id = series.id.to_string();
    let mut actions = vec![action(ActionKind::Edit, Subject::Series, "Edit Block", id.clone())];
    actions.extend(opening(Subject::Series, &id, series.location.as_deref(), series.link.as_deref()));
    if series.kind == lumenna_core::model::BlockKind::Event {
        actions.push(sharing(Subject::Series, "Share Event", &id, &series.title, !series.notes.is_empty()));
    }
    actions.extend([
        action(ActionKind::Reminders, Subject::Series, "Reminders", id.clone()),
        time_zone(Subject::Series, &id, &series.title, series.timezone.as_ref().map(lumenna_core::model::TzName::as_str)),
        action(ActionKind::Duplicate, Subject::Series, "Duplicate", id.clone()),
        save_as_template(Subject::Series, &id, &series.title),
        action(ActionKind::Delete, Subject::Series, "Delete Block", id)
            .asking(deleting_block(&series.title, series.is_recurring())),
    ]);
    left_to_source(&mut actions, Some(series));
    actions
}

/// Up and down where there is somewhere to go.
fn reorder(actions: &mut Vec<Action>, subject: Subject, target: &str, position: usize, count: usize) {
    if position > 0 {
        actions.push(action(ActionKind::MoveUp, subject, "Move Up", target));
    }
    if position + 1 < count {
        actions.push(action(ActionKind::MoveDown, subject, "Move Down", target));
    }
}

fn position_of<T: PartialEq>(siblings: &[T], item: &T) -> usize {
    siblings.iter().position(|s| s == item).unwrap_or(0)
}

/// A project's. The Inbox keeps its name and place in the tree, so it is only reordered
/// and weighed.
pub fn project(snapshot: &Snapshot, project: &Project) -> Vec<Action> {
    use ActionKind as K;
    // Acted on by identifier, said by name: two projects under different parents may share one.
    let name = project.name.clone();
    let target = project.id.to_string();
    let a = |kind, title: &str| action(kind, Subject::Project, title, target.clone());
    let mut siblings: Vec<&Project> = snapshot
        .projects
        .values()
        .filter(|p| p.deleted_at.is_none() && p.parent_id == project.parent_id)
        .collect();
    siblings.sort_by(|x, y| x.order.cmp_with(&x.id, &y.order, &y.id));
    let ids: Vec<_> = siblings.iter().map(|p| p.id).collect();
    let weight = a(K::Weight, "Weight").asking(text(
        format!("Weight of {name}"),
        "Weight",
        match (project.weight, project.parent_id) {
            (Some(weight), _) => format!("{weight}"),
            (None, Some(_)) => "inherit".to_owned(),
            (None, None) => format!("{}", Project::NEUTRAL_WEIGHT),
        },
        WEIGHT,
        false,
    ));
    let mut actions = Vec::new();
    if project.is_inbox {
        reorder(&mut actions, Subject::Project, &target, position_of(&ids, &project.id), ids.len());
        actions.push(weight);
        // After the project's own: a row is said to be what its first action is done to.
        actions.push(new_section(project));
        return actions;
    }
    actions.push(a(K::Rename, "Rename").asking(text(format!("Rename {name}"), "Name", name.clone(), "", false)));
    actions.push(a(K::NewInside, "New Project Inside").asking(text(format!("New project inside {name}"), "Name", "", "", false)));
    actions.push(new_section(project));
    actions.push(a(K::MoveUnder, "Move Under").asking(pick(format!("Move {name} under"), "Move")));
    if project.parent_id.is_some() {
        actions.push(a(K::MoveToTopLevel, "Move to Top Level"));
    }
    // Only while another has its name, as when two devices each made one: offered, since two under
    // different parents can share a name and mean it.
    if !snapshot.namesakes_of(project).is_empty() {
        actions.push(a(K::MergeInto, "Merge Into").asking(pick(format!("Merge {name} into"), "Merge")));
    }
    reorder(&mut actions, Subject::Project, &target, position_of(&ids, &project.id), ids.len());
    actions.push(weight);
    actions.push(colour(Subject::Project, &target, &name));
    actions.push(a(K::Emoji, "Emoji").asking(text(
        format!("Emoji of {name}"),
        "Emoji",
        project.emoji.clone().unwrap_or_default(),
        EMOJI,
        true,
    )));
    actions.push(a(K::Fields, "Fields").asking(Question::Pick {
        title: format!("Fields of {name}"),
        // What the one picked says, which the app asks as that field's (`custom::field_question`).
        length: Some("What it says. Empty takes it off.".to_owned()),
        yes: "Change".to_owned(),
    }));
    actions.push(crate::review::mark_reviewed_action(project));
    actions.push(crate::review::review_every_action(project));
    actions.push(a(K::Duplicate, "Duplicate"));
    actions.push(save_as_template(Subject::Project, &target, &name));
    actions.push(if project.archived { a(K::Unarchive, "Unarchive") } else { a(K::Archive, "Archive") });
    actions.push(a(K::Delete, "Delete").asking(Question::Choose {
        title: format!("Delete {name}?"),
        message: "Its tasks can go to the trash with it, or move to the Inbox.".to_owned(),
        answers: vec![
            Choice { id: "trash".to_owned(), title: "Delete and Trash Its Tasks".to_owned(), ..Choice::default() },
            Choice { id: "keep".to_owned(), title: "Delete and Keep Its Tasks".to_owned(), ..Choice::default() },
        ],
    }));
    actions
}

/// A project's New Section, asking the new section's name.
#[must_use]
pub fn new_section(project: &Project) -> Action {
    action(ActionKind::New, Subject::Section, "New Section", project.id.to_string())
        .asking(text(format!("New section in {}", project.name), "Name", "", "", false))
}

/// What a section's New Task takes: a quick-add line, which lands under the section.
pub const NEW_TASK_IN: &str = "A task as quick add takes it, such as Post the parcel tomorrow p2.";

/// A section heading's: a task added under it, its name, its place among its project's, and
/// deleting it, its tasks with it or kept in the project.
pub fn section(snapshot: &Snapshot, section: &Section) -> Vec<Action> {
    use ActionKind as K;
    let name = section.name.clone();
    let target = section.id.to_string();
    let a = |kind, title: &str| action(kind, Subject::Section, title, target.clone());
    let ids: Vec<_> = snapshot.sections_of(section.project_id).iter().map(|s| s.id).collect();
    let project = snapshot.projects.get(&section.project_id).map_or("its project", |p| p.name.as_str());
    // Rename first: a row is said to be what its first action is done to.
    let mut actions = vec![
        a(K::Rename, "Rename").asking(text(format!("Rename {name}"), "Name", name.clone(), "", false)),
        action(K::New, Subject::Task, "New Task", target.clone())
            .asking(text(format!("New task in {name}"), "Task", "", NEW_TASK_IN, false)),
    ];
    reorder(&mut actions, Subject::Section, &target, position_of(&ids, &section.id), ids.len());
    actions.push(a(K::Delete, "Delete").asking(Question::Choose {
        title: format!("Delete {name}?"),
        message: format!("Its tasks can go to the trash with it, or stay in {project} under no section."),
        answers: vec![
            Choice { id: "trash".to_owned(), title: "Delete and Trash Its Tasks".to_owned(), ..Choice::default() },
            Choice { id: "keep".to_owned(), title: "Delete and Keep Its Tasks".to_owned(), ..Choice::default() },
        ],
    }));
    actions
}

/// What a time zone takes.
pub const ZONE: &str = "A place's zone, such as America/New_York or Europe/London, for something tied to that place. Empty to keep to this device's time.";

/// A task's or block's Time Zone, asking for a zone's name.
fn time_zone(subject: Subject, target: &str, name: &str, zone: Option<&str>) -> Action {
    action(ActionKind::TimeZone, subject, "Time Zone", target)
        .asking(text(format!("Time zone of {name}"), "Time zone", zone.unwrap_or_default(), ZONE, true))
}

/// A project's, label's or saved filter's Colour, a pick of the palette's colours.
fn colour(subject: Subject, target: &str, name: &str) -> Action {
    action(ActionKind::Colour, subject, "Colour", target).asking(Question::Pick {
        title: format!("Colour of {name}"),
        length: None,
        yes: "Set Colour".to_owned(),
    })
}

/// A label's.
pub fn label(snapshot: &Snapshot, label: &Label) -> Vec<Action> {
    use ActionKind as K;
    let name = label.name.clone();
    let target = label.id.to_string();
    let a = |kind, title: &str| action(kind, Subject::Label, title, target.clone());
    let mut live: Vec<&Label> = snapshot.labels.values().filter(|l| l.deleted_at.is_none()).collect();
    live.sort_by(|x, y| x.order.cmp_with(&x.id, &y.order, &y.id));
    let ids: Vec<_> = live.iter().map(|l| l.id).collect();
    let mut actions = vec![
        a(K::Rename, "Rename").asking(text(format!("Rename {name}"), "Name", name.clone(), "", false)),
        a(K::MergeInto, "Merge Into").asking(pick(format!("Merge {name} into"), "Merge")),
        colour(Subject::Label, &target, &name),
    ];
    reorder(&mut actions, Subject::Label, &target, position_of(&ids, &label.id), ids.len());
    actions.push(a(K::Delete, "Delete").asking(confirm(
        format!("Delete {name}?"),
        "Tasks wearing it stay; they just stop showing it.",
        "Delete Label",
    )));
    actions
}

/// A saved filter's.
pub fn filter(snapshot: &Snapshot, filter: &SavedFilter) -> Vec<Action> {
    use ActionKind as K;
    let name = filter.name.clone();
    let target = filter.id.to_string();
    let a = |kind, title: &str| action(kind, Subject::Filter, title, target.clone());
    let mut live: Vec<&SavedFilter> = snapshot.saved_filters.values().filter(|f| f.deleted_at.is_none()).collect();
    live.sort_by(|x, y| x.order.cmp_with(&x.id, &y.order, &y.id));
    let ids: Vec<_> = live.iter().map(|f| f.id).collect();
    let mut actions = vec![
        a(K::Rename, "Rename").asking(text(format!("Rename {name}"), "Name", name.clone(), "", false)),
        a(K::ChangeQuery, "Change Query").asking(text(
            format!("Query of {name}"),
            "Query",
            filter.query.clone(),
            QUERY,
            false,
        )),
    ];
    reorder(&mut actions, Subject::Filter, &target, position_of(&ids, &filter.id), ids.len());
    actions.push(colour(Subject::Filter, &target, &name));
    actions.push(a(K::Delete, "Delete").asking(confirm(
        format!("Delete {name}?"),
        "The tasks it shows are not touched.",
        "Delete Filter",
    )));
    actions
}

/// Save as Template, on the task, project or block `target` called `name`.
fn save_as_template(subject: Subject, target: &str, name: &str) -> Action {
    let hint = "Everything in it is kept as it is set up, its days as far apart as they are now.";
    action(ActionKind::SaveAsTemplate, subject, "Save as Template", target)
        .asking(text(format!("Save {name} as a template"), "Name", name, hint, false))
}

/// A template's.
#[must_use]
pub fn template(template: &lumenna_core::model::Template) -> Vec<Action> {
    let name = &template.name;
    let id = template.id.to_string();
    vec![
        action(ActionKind::Rename, Subject::Template, "Rename", id.clone()).asking(text(format!("Rename {name}"), "Name", name, "", false)),
        action(ActionKind::Delete, Subject::Template, "Delete", id).asking(confirm(
            format!("Delete the template {name}?"),
            "What was made from it stays.",
            "Delete Template",
        )),
    ]
}

/// A sidebar heading's: what adds one more of what is under it.
#[must_use]
pub fn heading(group: crate::places::SidebarGroup) -> Vec<Action> {
    use crate::places::SidebarGroup as G;
    vec![match group {
        G::Projects => action(ActionKind::New, Subject::Project, "New Project", "")
            .asking(sentenced(text("New Project", "Name", "", "", false))),
        G::Labels => action(ActionKind::New, Subject::Label, "New Label", "")
            .asking(sentenced(text("New Label", "Name", "", "", false))),
        G::Filters => action(ActionKind::New, Subject::Filter, "New Saved Filter", "").asking(Question::Form),
        G::Calendars => crate::calendars::add(),
    }]
}

/// A question whose title holds no one's own words, in sentence case as well.
fn sentenced(mut question: Question) -> Question {
    if let Question::Text { title, sentence, .. } = &mut question {
        *sentence = crate::fields::sentence_case(title.clone());
    }
    question
}

/// What Go to Day asks, in every client that has it.
#[must_use]
pub fn go_to_day_question() -> Question {
    let Question::Text { title, label, initial, hint, optional, sentence, .. } =
        sentenced(text("Go to Day", "Day", "", "A date, such as Friday, or 12 October.", false))
    else {
        unreachable!()
    };
    Question::Text { title, label, initial, hint, optional, yes: "Go".to_owned(), sentence }
}

/// What a new saved filter asks, in two steps: its name, then its query.
#[must_use]
pub fn new_filter_questions() -> Vec<Question> {
    let step = |label: &str, hint: &str, yes: &str| {
        let Question::Text { title, initial, optional, sentence, .. } =
            sentenced(text("New Saved Filter", label, "", hint, false))
        else {
            unreachable!()
        };
        Question::Text { title, label: label.to_owned(), initial, hint: hint.to_owned(), optional, yes: yes.to_owned(), sentence }
    };
    vec![step("Name", "", "Next"), step("Query", QUERY, "Add")]
}

/// What a pick with a [`Question::Pick::length`] asks once something is picked.
#[must_use]
pub fn length_question() -> Question {
    let Question::Text { title, label, initial, hint, optional, sentence, .. } =
        sentenced(text("Planned Length", "Planned length", "", LENGTH, true))
    else {
        unreachable!()
    };
    Question::Text { title, label, initial, hint, optional, yes: "Save".to_owned(), sentence }
}

/// A reminder of a target's own: when it goes off, asked as a new one's is with what it is set for
/// now to start from; where, once there is more than one device for it to choose between
/// (`devices`); and removing it, which undo brings back.
#[must_use]
pub fn reminder(id: &str, trigger: &lumenna_core::model::Trigger, hint: &str, devices: bool) -> Vec<Action> {
    let words = crate::reminders::trigger_words(trigger);
    let mut actions = vec![action(ActionKind::Edit, Subject::Reminder, CHANGE_TIME, id).asking(text(
        format!("Change the reminder {words}"),
        "When",
        crate::reminders::trigger_phrase(trigger),
        hint,
        false,
    ))];
    if devices {
        actions.push(action(ActionKind::DeliverOn, Subject::Reminder, "Deliver On", id).asking(Question::Pick {
            title: format!("Where to remind {words}"),
            length: None,
            yes: "Deliver Here".to_owned(),
        }));
    }
    actions.push(remove_reminder(id));
    actions
}

/// Removing a reminder of a target's own.
#[must_use]
pub fn remove_reminder(id: &str) -> Action {
    let mut remove = action(ActionKind::Delete, Subject::Reminder, "Remove", id);
    remove.title = "Remove Reminder".to_owned();
    remove.sentence = crate::fields::sentence_case(remove.title.clone());
    remove
}

/// What a reminder's line says to type, by what there is to count from: a block's start and end, a
/// task's due time (`due`), or nothing.
pub(crate) const fn reminder_hint(block: bool, due: bool) -> &'static str {
    match (block, due) {
        (true, _) => "Such as 5m before start, at end, 10m after end, or tomorrow at 9am.",
        (false, true) => "Such as 30m before, at due, 1h after, or tomorrow at 9am.",
        // Nothing to count from: a moment of its own.
        (false, false) => "A day and a time, such as tomorrow at 9am.",
    }
}

/// A target's list of reminders: adding one, by a phrase the core reads.
#[must_use]
pub fn add_reminder(target: &str, name: &str, block: bool, due: bool) -> Vec<Action> {
    vec![action(ActionKind::New, Subject::Reminder, "Add Reminder", target)
        .asking(text(format!("New reminder for {name}"), "When", "", reminder_hint(block, due), false))]
}

/// "10 Minutes" from "10 minutes": a fixed phrase in Title Case, for a button.
#[must_use]
pub fn title_case(text: &str) -> String {
    text.split(' ')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A paired device's, which signs in to `accounts`. A device cannot unpair itself, so that is not offered
/// on its own row.
#[must_use]
pub fn device(name: &str, node_id: &str, this_device: bool, accounts: &[String]) -> Vec<Action> {
    let mut actions = vec![action(ActionKind::Rename, Subject::Device, "Rename", node_id).asking(text(
        format!("Rename {name}"),
        "Name",
        name,
        "",
        false,
    ))];
    if !this_device {
        let kept = crate::accounts::kept_by_unpaired(accounts);
        let message = if kept.is_empty() { UNPAIRING.to_owned() } else { format!("{UNPAIRING} {kept}") };
        actions.push(
            action(ActionKind::Unpair, Subject::Device, "Unpair", node_id)
                .asking(confirm(format!("Unpair {name}?"), &message, "Unpair")),
        );
    }
    actions
}

/// Why a row does not offer `kind`, for a key or a menu command pressed on it anyway:
/// silence would leave a screen-reader user guessing. `this_device` is a device row's own.
#[must_use]
pub fn not_offered(kind: ActionKind, subject: Subject, this_device: bool) -> String {
    match (subject, kind) {
        (Subject::Device, ActionKind::Unpair) if this_device => {
            "This is the device you are using; unpair it from one of your other devices.".to_owned()
        }
        (Subject::Project, ActionKind::Rename | ActionKind::Delete | ActionKind::Archive | ActionKind::MoveUnder) => {
            "The Inbox keeps its name and its place; only its order and weight change.".to_owned()
        }
        (Subject::Project, ActionKind::MarkReviewed | ActionKind::ReviewEvery) => {
            "The Inbox is emptied rather than reviewed.".to_owned()
        }
        (Subject::Project, ActionKind::Duplicate) => "There is one Inbox, and no copy of it can be made.".to_owned(),
        (Subject::Project, ActionKind::SaveAsTemplate) => "There is one Inbox, so it cannot be a template.".to_owned(),
        (Subject::Task, ActionKind::Reconsider) => "The planner has no question about this task.".to_owned(),
        (Subject::Project | Subject::Label | Subject::Filter | Subject::Sitting | Subject::Section, ActionKind::MoveUp) => "It is already first.".to_owned(),
        (Subject::Project | Subject::Label | Subject::Filter | Subject::Sitting | Subject::Section, ActionKind::MoveDown) => "It is already last.".to_owned(),
        (Subject::Task, ActionKind::MoveToSection) => "Its project has no sections; add one with New Section.".to_owned(),
        (Subject::Sitting, ActionKind::Skip) => "Only a sitting not yet started can be skipped.".to_owned(),
        (Subject::Sitting, ActionKind::Unskip) => "It is not skipped.".to_owned(),
        (Subject::Block, ActionKind::AssignTask) => "This block does not take tasks.".to_owned(),
        (Subject::Block, ActionKind::CancelDay) => {
            "It happens only once; to remove it, delete it.".to_owned()
        }
        _ => "That does not apply here.".to_owned(),
    }
}

/// What an action on a row gone since it was offered says: deleted, done or moved on another
/// device, or a place left.
pub fn no_longer_here() -> String {
    "That is no longer here.".to_owned()
}

/// Gives every row of a listing its actions, by what it is.
pub fn fill_rows(rows: &mut Rows, snapshot: &Snapshot) {
    let facts = snapshot.facts();
    let ids = rows_ids(rows);
    for (row, id) in rows.rows.iter_mut().zip(ids) {
        let blocks;
        let colour = match &id {
            Some(RowId::Project(id)) => snapshot.projects.get(id).and_then(|p| p.color.as_deref()),
            Some(RowId::Label(id)) => snapshot.labels.get(id).and_then(|l| l.color.as_deref()),
            Some(RowId::Occurrence(id, _)) => {
                blocks = snapshot.series.get(id).and_then(|s| crate::calendars::colour_of(snapshot, s));
                blocks.as_deref()
            }
            _ => None,
        };
        row.swatch = crate::types::Swatch::of(colour);
        row.emoji = lumenna_core::emoji::shown(match &id {
            Some(RowId::Task(id)) => snapshot.tasks.get(id).and_then(|t| t.emoji.as_deref()),
            Some(RowId::Project(id)) => snapshot.projects.get(id).and_then(|p| p.emoji.as_deref()),
            Some(RowId::Occurrence(id, _)) => snapshot.series.get(id).and_then(|s| s.emoji.as_deref()),
            _ => None,
        });
        row.fields = match &id {
            Some(RowId::Task(id)) => snapshot.tasks.get(id).map(|t| &t.custom),
            Some(RowId::Project(id)) => snapshot.projects.get(id).map(|p| &p.custom),
            Some(RowId::Occurrence(id, _)) => snapshot.series.get(id).map(|s| &s.custom),
            _ => None,
        }
        .map(crate::custom::custom_fields)
        .unwrap_or_default();
        row.actions = match id {
            Some(RowId::Task(id)) => snapshot
                .tasks
                .get(&id)
                .map(|t| task(snapshot, t, row.checked.unwrap_or_else(|| facts.is_completed(t)), false))
                .unwrap_or_default(),
            Some(RowId::Project(id)) => snapshot.projects.get(&id).map(|p| project(snapshot, p)).unwrap_or_default(),
            Some(RowId::Label(id)) => snapshot.labels.get(&id).map(|l| label(snapshot, l)).unwrap_or_default(),
            // A block under a day (a view of the days ahead has it so, and the Blocks list under
            // nothing): shown on its day first, then what is done to its series.
            Some(RowId::Occurrence(id, date)) if row.depth > 0 => std::iter::once(show_day(Subject::Block, &format!("{id}@{date}")))
                .chain(snapshot.series.get(&id).map(series).unwrap_or_default())
                .collect(),
            Some(RowId::Occurrence(id, _)) => snapshot.series.get(&id).map(series).unwrap_or_default(),
            Some(RowId::Day(date)) => vec![show_day(Subject::Day, &date.to_string())],
            Some(RowId::Section(id)) => snapshot.sections.get(&id).map(|s| section(snapshot, s)).unwrap_or_default(),
            None => Vec::new(),
        };
    }
}

/// Show a Day, from a view of the days ahead: a day (`Subject::Day`, its ISO date) shown, a week or
/// a month of a longer one (its [`crate::period::row_of`]) opened as its own, or a
/// block (`Subject::Block`, `<series>@<date>`) shown on its day and put in hand.
pub(crate) fn show_day(subject: Subject, target: &str) -> Action {
    let title = match target.split_once(':') {
        _ if subject == Subject::Block => "Show on Its Day",
        Some(("week", _)) => "Show the Week",
        Some(("month", _)) => "Show the Month",
        _ => "Show the Day",
    };
    action(ActionKind::ShowDay, subject, title, target)
}

/// Each row's identifier read back from its text, by its role.
fn rows_ids(rows: &Rows) -> Vec<Option<RowId>> {
    rows.rows
        .iter()
        .map(|row| match row.role.as_str() {
            "task" => row.id.parse().ok().map(RowId::Task),
            "project" => row.id.parse().ok().map(RowId::Project),
            "label" => row.id.parse().ok().map(RowId::Label),
            "group" => row.id.parse().ok().map(RowId::Day),
            "section" => row.id.parse().ok().map(RowId::Section),
            "block" => {
                let (series, date) = row.id.split_once('@')?;
                Some(RowId::Occurrence(series.parse().ok()?, date.parse().ok()?))
            }
            _ => None,
        })
        .collect()
}

/// Gives a day's blocks, sittings, free time and cancelled days their actions.
pub fn fill_plan(snapshot: &Snapshot, plan: &mut crate::types::Plan, carries: &BTreeSet<String>, what_now: bool) {
    for block in &mut plan.blocks {
        let count = block.assignments.len();
        for (position, sitting) in block.assignments.iter_mut().enumerate() {
            sitting.actions = self::sitting(sitting, position, count);
            // Ended short of its planned time with the task still open: the rest can go on.
            if carries.contains(&sitting.id) {
                let left = sitting.planned_mins.unwrap_or(0).saturating_sub(sitting.minutes);
                let mut carry = action(ActionKind::CarryForward, Subject::Sitting, "Carry Forward", sitting.id.clone());
                carry.question = Question::Pick {
                    title: format!("Carry the remaining {} of {} to", crate::words::duration(left), sitting.title),
                    length: None,
                    yes: "Carry Forward".to_owned(),
                };
                let at = sitting.actions.len().saturating_sub(1);
                sitting.actions.insert(at, carry);
            }
        }
        block.actions = self::block(snapshot, block);
        // What its end offers: the rest of every sitting it left short, each to its next block.
        if block.assignments.iter().filter(|s| carries.contains(&s.id)).count() > 1 {
            let mut all = action(ActionKind::CarryRest, Subject::Block, "Carry the Rest Forward", block.id.clone());
            all.question = Question::Immediate;
            let at = block.actions.len().saturating_sub(1);
            block.actions.insert(at, all);
        }
    }
    plan.actions = crate::day::day_actions(plan, what_now);
    for item in &mut plan.timeline {
        if let PlanItem::Free { start, actions, .. } = item {
            *actions = free_time(&plan.date, start);
        }
    }
    for day in &mut plan.cancelled {
        day.actions = cancelled(snapshot, day);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::ZonedDateTime;

    #[test]
    fn what_only_its_source_sets_is_not_offered_and_the_details_say_where_it_is_changed() {
        use lumenna_core::external::{Fetched, Source, Told, take_in};
        use lumenna_core::model::{DayChange, Due, ExceptionAction, ExternalProvider};
        let now = ZonedDateTime::now();
        let today = now.date();
        let noon = jiff::civil::time(12, 0, 0, 0);
        let assignment = Task {
            due: Some(Due { time: Some(noon), ..Due::on(today) }),
            ..Task::new(lumenna_core::ProjectId::INBOX, "Lab report", lumenna_core::order::OrderKey::middle())
        };
        let class = BlockSeries {
            rrule: Some("FREQ=DAILY".to_owned()),
            end_date: None,
            ..BlockSeries::one_off("Biology", lumenna_core::model::BlockKind::Event, today, noon, 60).unwrap()
        };
        let later = ExceptionAction::Modified(DayChange { title: Some("Biology lab".to_owned()), ..DayChange::default() });
        let tomorrow = today.tomorrow().unwrap();
        let fetched = Fetched {
            source: Source { provider: ExternalProvider::IcsUrl, id: "feed".to_owned(), read_only: true },
            projects: Vec::new(),
            sections: Vec::new(),
            tasks: vec![Told { external_id: "lab".to_owned(), record: assignment, says: &["title", "due"], days: Default::default() }],
            blocks: vec![Told {
                external_id: "class".to_owned(),
                record: class,
                says: &["title", "start_time", "timezone"],
                days: [(today, later), (tomorrow, ExceptionAction::Cancelled)].into(),
            }],
            whole: None,
        };
        let mut snapshot = Snapshot::default();
        for change in take_in(&snapshot, &fetched, &BTreeSet::new(), now.timestamp()).changes {
            use lumenna_core::edit::Change;
            match change {
                Change::Task(change) => change.after.map(|task| drop(snapshot.tasks.insert(task.id, task))),
                Change::Series(change) => change.after.map(|series| drop(snapshot.series.insert(series.id, series))),
                Change::Exception(change) => change.after.map(|day| drop(snapshot.exceptions.insert((day.series_id, day.original_date), day))),
                other => panic!("{other:?}"),
            };
        }
        let kinds = |actions: &[Action]| actions.iter().map(|action| action.kind).collect::<Vec<_>>();
        let check = |snapshot: &Snapshot, offered: bool| {
            let task = snapshot.tasks.values().next().unwrap();
            assert!(kinds(&self::task(snapshot, task, false, false)).contains(&ActionKind::MoveToProject), "that is the person's");
            assert_eq!(kinds(&self::task(snapshot, task, false, false)).contains(&ActionKind::TimeZone), offered);
            let plan = |day| crate::plan::plan(snapshot, day, &now).unwrap();
            let block = &plan(today).blocks[0];
            assert!(kinds(&block.actions).contains(&ActionKind::CancelDay), "{:?}", block.actions);
            assert_eq!(kinds(&block.actions).contains(&ActionKind::TimeZone), offered);
            assert_eq!(kinds(&block.actions).contains(&ActionKind::RestoreDay), offered);
            assert_eq!(kinds(&plan(tomorrow).cancelled[0].actions).contains(&ActionKind::RestoreDay), offered);
        };
        check(&snapshot, false);
        let source = |snapshot: &Snapshot| crate::types::TaskDetail::of(snapshot.tasks.values().next().unwrap(), snapshot, &now).source;
        assert_eq!(source(&snapshot).as_deref(), Some("a subscribed calendar, which sets its title and due date"));
        // One the person can write to sets nothing.
        for external in snapshot.tasks.values_mut().map(|t| &mut t.external).chain(snapshot.series.values_mut().map(|s| &mut s.external)) {
            external.as_mut().unwrap().read_only = false;
        }
        check(&snapshot, true);
        assert_eq!(source(&snapshot).as_deref(), Some("a subscribed calendar"));
    }

    #[test]
    fn block_deletion_names_the_available_recovery_action() {
        let Question::Confirm { message, .. } = deleting_block("Deep work", false) else { panic!("not a confirmation") };
        assert!(!message.contains("trash") && message.contains("Undo brings it back"), "the Trash lists tasks alone: {message}");
        let now = ZonedDateTime::now();
        let noon = jiff::civil::time(12, 0, 0, 0);
        let block = lumenna_core::model::BlockSeries::one_off("Deep work", lumenna_core::model::BlockKind::Work, now.date(), noon, 60).unwrap();
        let mut snapshot = Snapshot::default();
        snapshot.series.insert(block.id, block);
        let mut plan = crate::plan::plan(&snapshot, now.date(), &now).unwrap();
        plan.blocks[0].when = "upcoming".to_owned();
        let clear = crate::day::day_actions(&plan, false).into_iter().find(|a| a.kind == ActionKind::ClearDay).unwrap();
        let Question::Confirm { message, .. } = clear.question else { panic!("not a confirmation") };
        assert!(!message.contains("trash") && message.contains("Undo brings them back"), "{message}");
    }
}
