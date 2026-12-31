//! What an assistant can do with Lumenna, once for every assistant: `lum mcp`'s tools, Siri,
//! Shortcuts and Apple Intelligence's App Intents, and Gemini's Android App Functions. Each is
//! drawn from [`operations`] and runs through the host's one dispatcher (`Lumenna::assist`), so
//! no assistant can do what another cannot, and none words an operation its own way.
//!
//! An operation says what it is (its `id`, a name for a person and one for an assistant, a
//! category and words to find it by), what it takes ([`AssistantParameter`]: each by name, what
//! kind of thing it is, and what it means), and what it does to the store: whether it writes,
//! removes something, can be repeated to no further effect, and whether it asks first
//! (`confirms`: it refuses without `confirm`, saying the core's question, for the assistant to
//! put to the person). What it answers is an [`Assisted`], each a record the surface already
//! has, whose `announcement` is the sentence to say.

use serde::{Deserialize, Serialize};

use crate::proposals::{DayPlan, DayPlanned, ProposedSitting, Replan, ReplanChange, Replanned};
use crate::reminders::ReminderList;
use crate::{Change, Choices, Filters, Plan, Rows, TaskShown, Timer};

/// One thing an assistant can do.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantOperation {
    /// What it is called in code and by `lum mcp`: "complete_task".
    pub id: String,
    /// Its name for a person, in Title Case: "Complete a Task".
    pub title: String,
    /// The same in sentence case: "Complete a task".
    pub sentence: String,
    /// What it does and when to use it, for an assistant choosing among them.
    pub description: String,
    /// Where it is listed among the others.
    pub category: AssistantCategory,
    /// Words it is found by, beside its name.
    pub keywords: Vec<String>,
    /// Whether it changes the store; one that does not only reads.
    pub writes: bool,
    /// Whether it removes something, or takes it out of where it was.
    pub destructive: bool,
    /// Whether doing it twice does no more than doing it once.
    pub idempotent: bool,
    /// Whether it refuses without its `confirm` parameter, answering with the question to ask
    /// the person first: what nothing can undo.
    pub confirms: bool,
    /// What it takes, in the order a person would give it.
    pub parameters: Vec<AssistantParameter>,
}

/// Where an operation is listed.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssistantCategory {
    /// Finding, adding and changing tasks.
    Tasks,
    /// The trash, and erasing permanently.
    Trash,
    /// The day's blocks and the tasks in them.
    Day,
    /// A sitting's timer.
    Timers,
    /// What to work on, and the planner's proposals.
    Planning,
    /// Undo and redo.
    Undo,
}

impl AssistantCategory {
    /// Its heading, in Title Case.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Tasks => "Tasks",
            Self::Trash => "The Trash",
            Self::Day => "The Day",
            Self::Timers => "Timers",
            Self::Planning => "Planning",
            Self::Undo => "Undo",
        }
    }
}

/// One thing an operation takes.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantParameter {
    /// Its name: "id", "query".
    pub name: String,
    /// What a person calls it, in Title Case: "Task", "Filter". A form that asks for it labels its
    /// field with this, and its `description` is the field's hint.
    pub title: String,
    /// What to give, for an assistant.
    pub description: String,
    /// What kind of thing it is.
    pub kind: ParameterKind,
    /// Whether it may be left out.
    pub optional: bool,
}

/// What kind of thing a parameter is: what an assistant asks the person for, and what a
/// platform offers to choose from (a task, a project, a block).
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterKind {
    /// Words.
    Text,
    /// A quick-add line, read as a person's would be.
    Line,
    /// A filter in the filter language.
    Query,
    /// A day, or a date and time, as a person says it.
    Date,
    /// A number of minutes.
    Minutes,
    /// A whole number of anything else, which its description names.
    Number,
    /// A priority, 1 to 4, 1 highest.
    Priority,
    /// Yes or no.
    Flag,
    /// A task, by identifier.
    Task,
    /// A block on a day, by identifier, as the day lists it.
    Block,
    /// A block, every day of it, by identifier, as the list of blocks or a day names it.
    Series,
    /// A sitting (a task's place in a block), by identifier.
    Sitting,
    /// A task's or a block's own reminder, by identifier.
    Reminder,
    /// A project, by name.
    Project,
    /// Labels, each by name.
    Labels,
    /// A template, by name.
    Template,
    /// A calendar followed, by name.
    Calendar,
    /// Fields of the person's own, each its name and what it says, `Client=Acme`, or nothing after
    /// the `=` to take it off.
    Fields,
    /// One of What Should I Work On?'s choices, by identifier.
    Choice,
    /// A replan, as it was proposed.
    Replan,
    /// A replan's changes accepted.
    ReplanChanges,
    /// A day plan, as it was proposed.
    DayPlan,
    /// A day plan's sittings accepted.
    DayPlanSittings,
}

/// A value given to an operation's parameter.
#[boltffi::data]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Argument {
    /// The parameter's name.
    pub name: String,
    /// What is given.
    pub value: ArgumentValue,
}

/// What a parameter is given.
#[boltffi::data]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ArgumentValue {
    /// Words, an identifier or a name.
    Text(String),
    /// A number.
    Number(i64),
    /// Yes or no.
    Flag(bool),
    /// Several names.
    Texts(Vec<String>),
    /// A replan, as proposed.
    Replan(Replan),
    /// A replan's changes.
    ReplanChanges(Vec<ReplanChange>),
    /// A day plan, as proposed.
    DayPlan(DayPlan),
    /// A day plan's sittings.
    DayPlanSittings(Vec<ProposedSitting>),
}

/// What an operation answers: a record of the surface's, its `announcement` the sentence to say.
#[boltffi::data]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum Assisted {
    /// A change made.
    Change(Change),
    /// A listing.
    Rows(Rows),
    /// One task whole.
    Task(TaskShown),
    /// A day.
    Plan(Plan),
    /// The saved filters.
    Filters(Filters),
    /// The calendars followed.
    Calendars(crate::calendars::Calendars),
    /// The templates.
    Templates(crate::templates::Templates),
    /// The reminders a task or a block has.
    Reminders(ReminderList),
    /// What to work on.
    Choices(Choices),
    /// A replan proposed.
    Replan(Replan),
    /// A day plan proposed.
    DayPlan(DayPlan),
    /// A timer paused or stopped.
    Timer(Timer),
    /// A replan's changes made, and the next proposal.
    Replanned(Replanned),
    /// A day plan's sittings made, and the next plan.
    DayPlanned(DayPlanned),
}

impl Assisted {
    /// The sentence to say.
    #[must_use]
    pub fn announcement(&self) -> &str {
        use crate::Announced;
        match self {
            Self::Change(x) => x.announcement(),
            Self::Rows(x) => x.announcement(),
            Self::Task(x) => x.announcement(),
            Self::Plan(x) => x.announcement(),
            Self::Filters(x) => x.announcement(),
            Self::Calendars(x) => x.announcement(),
            Self::Templates(x) => x.announcement(),
            Self::Reminders(x) => x.announcement(),
            Self::Choices(x) => x.announcement(),
            Self::Replan(x) => x.announcement(),
            Self::DayPlan(x) => x.announcement(),
            Self::Timer(x) => x.announcement(),
            Self::Replanned(x) => x.announcement(),
            Self::DayPlanned(x) => x.announcement(),
        }
    }
}

/// An operation as the table writes it.
struct Op {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    category: AssistantCategory,
    keywords: &'static [&'static str],
    writes: bool,
    destructive: bool,
    idempotent: bool,
    confirms: bool,
    parameters: &'static [Param],
}

/// A parameter as the table writes it.
/// Its name, its title, its kind, whether it may be left out, and what it means.
struct Param(&'static str, &'static str, ParameterKind, bool, &'static str);

const fn read(id: &'static str, title: &'static str, category: AssistantCategory, keywords: &'static [&'static str], parameters: &'static [Param], description: &'static str) -> Op {
    Op { id, title, description, category, keywords, writes: false, destructive: false, idempotent: true, confirms: false, parameters }
}

const fn write(id: &'static str, title: &'static str, category: AssistantCategory, keywords: &'static [&'static str], parameters: &'static [Param], description: &'static str) -> Op {
    Op { id, title, description, category, keywords, writes: true, destructive: false, idempotent: false, confirms: false, parameters }
}

impl Op {
    const fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// Doing it twice does no more than once, for a repeating task too: completing one again
    /// completes its next date.
    const fn idempotent(mut self) -> Self {
        self.idempotent = true;
        self
    }

    const fn confirms(mut self) -> Self {
        self.confirms = true;
        self
    }
}

use AssistantCategory as C;
use ParameterKind as K;

const ID: Param = Param("id", "Task", K::Task, false, "The task's identifier: a whole UUID, or a prefix that names one task.");
const DAY: Param = Param("date", "Day", K::Date, true, "The day, as a person says it (\"tomorrow\", \"friday\", \"2026-11-03\"); today if left out.");
const SITTING: Param = Param("assignment", "Sitting", K::Sitting, false, "The sitting's identifier: a task's place in a block, as the day lists it.");
const RUNNING: Param = Param("assignment", "Sitting", K::Sitting, true, "The sitting's identifier, as the day lists it; the sitting whose timer runs when left out.");
const COLOUR: Param = Param("colour", "Colour", K::Text, true, "A colour of Lumenna's palette, by name (\"teal\", \"red\"), or `none` to take it away. It is drawn beside the name, never in place of it.");
const REMINDED_TASK: Param = Param("task", "Task", K::Task, true, "The task's identifier, for a task's reminders. Give this or `block`, not both.");
const REMINDED_BLOCK: Param = Param("block", "Block", K::Series, true, "The block's identifier, for a block's reminders, which are every day's. Give this or `task`, not both.");
const REMINDER: Param = Param("reminder", "Reminder", K::Reminder, false, "The identifier of a task's or a block's own reminder, whole, as `list_reminders` gives it.");
const BLOCK: Param = Param("block", "Block", K::Series, false, "The block's identifier, as the day or the list of blocks names it.");
const COPIED_TASK: Param = Param("task", "Task", K::Task, true, "A task, by identifier. Give one of a task, a project and a block.");
const COPIED_PROJECT: Param = Param("project", "Project", K::Project, true, "A project, by name. Give one of a task, a project and a block.");
const COPIED_BLOCK: Param = Param("block", "Block", K::Series, true, "A block, by identifier. Give one of a task, a project and a block.");
const CONFIRM: Param = Param("confirm", "Confirm", K::Flag, true, "True only once the person has said yes to the question this asks without it.");

const CALENDAR: Param = Param("calendar", "Calendar", K::Calendar, false, "The calendar's name, as list_calendars has it.");

const OPERATIONS: &[Op] = &[
    read("list_tasks", "List Tasks", C::Tasks, &["tasks", "to do", "overdue", "due"], &[
        Param("query", "Filter", K::Query, true, "A filter in Lumenna's filter language, such as `overdue`, `today & #Work`, `@calls`, `#Work & /Errands` (a section), `p1`, `energy: low`, `client=Acme` (a field of the person's own), or `search: words`; empty for every open task."),
    ], "Lists tasks: by default every open task, most urgent first, subtasks under their task; or those a filter admits."),
    read("search_tasks", "Search Tasks", C::Tasks, &["find", "search"], &[
        Param("text", "Words", K::Text, false, "Words to search titles and notes for."),
    ], "Searches task titles and notes for words."),
    read("show_task", "Show a Task", C::Tasks, &["details", "notes"], &[ID],
        "One task whole: its fields, states, subtasks, what it waits for, its sittings and its history."),
    read("day", "Show the Day", C::Day, &["today", "schedule", "agenda", "blocks", "plan"], &[DAY],
        "A day as it is lived: its blocks in time order, each with the tasks in it (its sittings), the free time between them, and where now falls."),
    read("list_upcoming", "Show What Is Coming Up", C::Day, &["upcoming", "this week", "coming up", "ahead", "forecast"], &[],
        "The days ahead at once, today first: each day's blocks in time order, then the tasks due, starting or with their deadline that day."),
    read("list_period", "Show a Week, Month, Quarter or Year", C::Day, &["week", "month", "quarter", "year", "calendar", "how busy"], &[
        Param("period", "Which", K::Text, true, "`week`, `month`, `quarter` or `year`; the one the person has Weeks and Months open on if left out."),
        Param("date", "Day", K::Date, true, "A day in it, as a person says it (\"tomorrow\", \"friday\", \"2026-11-03\"); today if left out."),
    ], "A week, a month, a quarter or a year, a row to each of its days, weeks or months, each with how many blocks and tasks it holds."),
    read("list_blocks", "List Blocks", C::Day, &["blocks", "routine", "schedule"], &[],
        "Every time block, each with when it happens and how often."),
    read("list_projects", "List Projects", C::Tasks, &["projects"], &[], "Every project, its subprojects under it."),
    read("list_sections", "List a Project's Sections", C::Tasks, &["sections", "headings"], &[
        Param("project", "Project", K::Project, false, "The project, by name."),
    ], "A project's sections, the headings its tasks sit under, in order, each with how many open tasks it holds."),
    read("list_labels", "List Labels", C::Tasks, &["labels", "tags"], &[], "Every label."),
    read("list_filters", "List Saved Filters", C::Tasks, &["filters", "views"], &[], "Every saved filter, with its query."),
    read("list_calendars", "List Calendars", C::Day, &["calendars", "subscriptions", "feeds"], &[],
        "Every calendar the person follows, each with whether it is shown, the sets it is in and when it was last read."),
    read("list_calendar_events", "List a Calendar's Events", C::Day, &["calendar", "events", "meetings", "assignments"], &[CALENDAR],
        "What is coming in a calendar the person follows, soonest first: each event at the next day it happens, and the tasks it gave that are not done."),
    read("list_templates", "List Templates", C::Tasks, &["templates", "checklist", "routine"], &[], "Every template, each with whether it makes a task, a project or a block."),
    read("list_reminders", "List Reminders", C::Tasks, &["reminders", "alerts", "notifications"], &[REMINDED_TASK, REMINDED_BLOCK],
        "The reminders a task or a block has, each with when it goes off and where: its own (`own`), or the defaults it takes from settings while it has none. With neither given, every reminder set on a task or a block itself."),
    read("what_should_i_work_on", "What Should I Work On?", C::Planning, &["next", "focus", "now", "suggest"], &[],
        "What to work on now, ranked, each choice with the reason it is offered: in a block under way its own unfinished sittings, then its suggestions; in free time, what fits before the next block. Starting on one is `start_on`."),
    read("propose_replan", "Propose a Replan of Today", C::Planning, &["replan", "behind", "reschedule", "running late"], &[],
        "Proposes how to replan the rest of today, when the day has slipped: every change as a whole sentence. Nothing changes until `apply_replan` is given the ones the person accepted; say them to the person first."),
    read("timer", "Show the Timer", C::Timers, &["timer", "running", "how long", "tracking", "time left", "countdown"], &[],
        "What the timer is doing now: running, on which task, how long so far and how much of the sitting's planned length is left; else what `toggle_timer` would start, or why nothing would."),
    read("report", "Show the Time Report", C::Timers, &["report", "time spent", "logged", "hours", "productivity", "estimates"], &[],
        "What every sitting logged over the last four weeks, summed by week, by project and by label, each with the estimates of the tasks worked beside it."),
    read("look_ahead", "Look Ahead", C::Planning, &["forecast", "workload", "how full", "when would it be done", "late", "briefing"], &[],
        "How full today and the next four weeks are (hours booked in blocks, hours free, hours of tasks due), which tasks would be late, and when each project and each task with subtasks would be done with the blocks as they are, with what holds it back. A forecast, only told: nothing is planned or changed."),
    read("propose_day_plan", "Propose a Plan for a Day", C::Planning, &["plan the day", "fill", "schedule"], &[DAY],
        "Proposes which tasks to put in each of a day's work blocks still to come, each with why. Nothing changes until `apply_day_plan` is given the sittings the person accepted."),
    write("add_task", "Add a Task", C::Tasks, &["new", "create", "remember", "capture", "remind"], &[
        Param("text", "Line", K::Line, false, "A quick-add line, read as a person's would be: the title, then any of a due date or time (\"tomorrow at 3pm\", \"every weekday\"), a priority (p1 to p4), labels (@calls), a project (#Work, #\"Home Office\") and a section of it (/Errands), an estimate (30m), how long a sitting of it is (\"3h in 45m sittings\"), when it may be begun (\"from monday\", or \"someday\"), the day it must be done by (\"by friday\"), a field of the person's own (client=Acme), and after a `//` standing alone its notes, each further `//` a new line of them. A line starting with `block` makes a time block instead (\"block Deep work 9-11am weekdays\"). The answer says how it was read."),
    ], "Adds a task (or, from a line starting with `block`, a time block) from one quick-add line, and says how it read it."),
    write("edit_task", "Edit a Task", C::Tasks, &["change", "rename", "reschedule", "due date"], &[
        ID,
        Param("title", "Title", K::Text, true, "A new title."),
        Param("due", "Due", K::Date, true, "A date phrase (\"next monday\", \"in 3 days at 9am\"), or `none` to clear it."),
        Param("repeat", "Repeats", K::Text, true, "A repetition (\"every monday\", \"every! 2 weeks\"), or `none` to stop it repeating."),
        Param("priority", "Priority", K::Priority, true, "1 to 4, where 1 is highest."),
        Param("estimate", "Estimate", K::Text, true, "How long it should take (\"45m\", \"1h30m\"), or `none`."),
        Param("sittings", "Sitting Length", K::Text, true, "How long one sitting of it is (\"45m\"), for work better done in pieces: planning gives it a sitting at a time. `none` to plan it whole."),
        Param("start", "Starts", K::Text, true, "When it may be begun, as a person says a day (\"next monday\"): until then it is left out of the lists and the planner. `someday` keeps it until it is given a date; `none` starts it now."),
        Param("deadline", "Deadline", K::Date, true, "The day it must be done by (\"friday\"), or `none`."),
        Param("energy", "Energy", K::Text, true, "What it takes of the person's energy: `low`, `medium` or `high`, or `none` for not rated. Planning puts demanding work in their best hours and plans less on a day they are low."),
        Param("emoji", "Emoji", K::Text, true, "One emoji to draw beside its title (\"🎯\"), never read aloud, or `none` to take it off."),
        Param("fields", "Fields", K::Fields, true, "Fields of the person's own to give or change, each its name and what it says, \"Client=Acme\"; with nothing after the =, it is taken off."),
        Param("notes", "Notes", K::Text, true, "Its notes, whole."),
        Param("project", "Project", K::Project, true, "The project to move it to, by name."),
        Param("labels", "Labels", K::Labels, true, "Its labels, all of them, by name."),
    ], "Changes a task's fields: only those given."),
    write("complete_task", "Complete a Task", C::Tasks, &["done", "finish", "check off", "tick"], &[ID],
        "Marks a task done. A repeating one moves on to its next date."),
    write("uncomplete_task", "Mark a Task Not Done", C::Tasks, &["undone", "reopen"], &[ID], "Marks a done task not done."),
    write("trash_task", "Move a Task to the Trash", C::Trash, &["delete", "remove", "trash"], &[ID],
        "Moves a task to the trash, from which `restore_task` brings it back.").destructive().idempotent(),
    write("erase_task_permanently", "Erase a Task Permanently", C::Trash, &["erase", "permanently", "forever"], &[
        Param("id", "Task", K::Task, false, "The identifier of a task in the trash."),
        CONFIRM,
    ], "Erases a task in the trash permanently: from the history every device keeps, and with it the history of everything deleted before. Nothing can undo it, so without `confirm` it answers with the question to ask the person first.").destructive().confirms(),
    write("erase_everything_deleted", "Erase Everything Deleted", C::Trash, &["erase", "empty the trash", "permanently"], &[CONFIRM],
        "Erases everything deleted permanently: every task in the trash, and the history of everything ever deleted, on every device. Nothing can undo it, so without `confirm` it answers with the question to ask the person first.").destructive().confirms(),
    write("restore_task", "Restore a Task", C::Trash, &["undelete", "bring back", "restore"], &[ID],
        "Brings a task back from the trash.").idempotent(),
    write("move_task", "Move a Task", C::Tasks, &["subtask", "project", "move"], &[
        ID,
        Param("parent", "Parent Task", K::Task, true, "A task to make it a subtask of, by identifier."),
        Param("project", "Project", K::Project, true, "A project to move it to, by name."),
        Param("top", "A Task of Its Own", K::Flag, true, "True to make it a task of its own again, under no other."),
        Param("section", "Section", K::Text, true, "A section of its project to put it under, by name (Project/Section for another project's), or `none` to take it out of the one it is under."),
    ], "Makes a task a subtask of another, moves it to a project or under a section of one, or makes it a task of its own."),
    write("duplicate", "Duplicate a Task, Project or Block", C::Tasks, &["copy", "duplicate", "again"], &[
        COPIED_TASK,
        COPIED_PROJECT,
        COPIED_BLOCK,
        Param("date", "Day", K::Date, true, "Of a block, the one day to copy, as a block of its own that happens once; every day still to come if left out."),
    ], "Copies a task with its subtasks, a project with its sections, tasks and the projects inside it, or a block, right after the original. Nothing in the copy is done or worked on."),
    write("new_from_template", "New from Template", C::Tasks, &["template", "new", "checklist", "routine"], &[
        Param("template", "Template", K::Template, false, "The template's name, as list_templates has it."),
        Param("date", "Day", K::Date, true, "The day the first thing in it is for; everything after keeps its distance from that. Today if left out."),
        Param("project", "Project", K::Project, true, "The project what it makes goes in; where it was saved from if left out."),
    ], "Makes what a template holds: a task with its subtasks, a project with everything in it, or a block."),
    write("save_template", "Save as a Template", C::Tasks, &["template", "save", "reuse"], &[
        COPIED_TASK,
        COPIED_PROJECT,
        COPIED_BLOCK,
        Param("date", "Day", K::Date, true, "Of a block, the one day to save, as a block that happens once; the whole of it if left out."),
        Param("name", "Name", K::Text, true, "What to call the template; the task's, project's or block's own name if left out."),
        Param("replace", "Replace", K::Flag, true, "Whether to replace a template of that name; one there is refused otherwise. Ask the person first."),
    ], "Saves a task with its subtasks, a project with everything in it, or a block as a template, to make again on other days."),
    write("rename_template", "Rename a Template", C::Tasks, &["template", "rename", "name"], &[
        Param("template", "Template", K::Template, false, "The template's name, as list_templates has it."),
        Param("name", "Name", K::Text, false, "The new name, one no other template has."),
    ], "Gives a template another name."),
    write("delete_template", "Delete a Template", C::Tasks, &["template", "delete", "remove"], &[
        Param("template", "Template", K::Template, false, "The template's name, as list_templates has it."),
    ], "Deletes a template. What was made from it stays.").destructive(),
    write("show_calendar", "Show or Hide a Calendar", C::Day, &["calendar", "hide", "show"], &[
        CALENDAR,
        Param("shown", "Shown", K::Flag, false, "True to show its events, false to leave them out of the day, the plans and the reminders."),
    ], "Shows a calendar's events, or hides them everywhere, on every device. It is followed either way.").idempotent(),
    write("show_calendars", "Show a Set of Calendars", C::Day, &["calendars", "set", "only", "focus"], &[
        Param("set", "Set", K::Text, true, "The set's name, as list_calendars has it. Left out, every calendar is shown."),
    ], "Shows the calendars of one set and hides the rest, or shows every calendar.").idempotent(),
    write("add_section", "Add a Section", C::Tasks, &["section", "heading", "new"], &[
        Param("project", "Project", K::Project, false, "The project, by name."),
        Param("name", "Name", K::Text, false, "The section's name."),
    ], "Adds a section to a project, after its others: a heading its tasks can sit under."),
    write("edit_project", "Edit a Project", C::Tasks, &["rename", "colour", "color", "emoji", "project"], &[
        Param("project", "Project", K::Project, false, "The project, by name."),
        Param("name", "Name", K::Text, true, "A new name."),
        COLOUR,
        Param("emoji", "Emoji", K::Text, true, "One emoji to draw beside its name (\"📚\"), never read aloud, or `none` to take it off."),
        Param("fields", "Fields", K::Fields, true, "Fields of the person's own to give or change, each its name and what it says, \"Client=Acme\"; with nothing after the =, it is taken off."),
    ], "Changes a project's name, colour, emoji or fields of the person's own: only those given."),
    write("add_reminder", "Add a Reminder", C::Tasks, &["remind", "alert", "notify", "reminder"], &[
        Param("when", "When", K::Text, false, "When it goes off: counted from a task's due time (\"30m before\", \"at due\", \"1h after\") or a block's start or end (\"5m before start\", \"at end\"), or a day and a time (\"tomorrow at 9am\"), the only kind for a task with no due date."),
        REMINDED_TASK,
        REMINDED_BLOCK,
    ], "Gives a task or a block a reminder of its own. The first it has replaces the defaults it took from settings."),
    write("edit_reminder", "Change a Reminder", C::Tasks, &["reminder", "time", "earlier", "later", "device", "only on"], &[
        REMINDER,
        Param("when", "When", K::Text, true, "When it goes off instead, as `add_reminder` takes it: \"1h before\", \"at end\", \"tomorrow at 9am\"."),
        Param("devices", "Devices", K::Text, true, "`all` for every device, `only` and a device's name for that one alone, or `except` and a device's name for every other."),
    ], "Changes when one of a task's or a block's own reminders goes off, which of the person's devices it goes off on, or both: only what is given. A default is not changed for one task or block alone: it is changed in settings, or a reminder added in the defaults' place."),
    write("remove_reminder", "Remove a Reminder", C::Tasks, &["reminder", "stop reminding", "delete"], &[REMINDER],
        "Removes one of a task's or a block's own reminders. With its last one gone it takes the defaults from settings again; a default is not removed from one task or block alone.").destructive(),
    write("edit_block", "Edit a Block", C::Day, &["rename", "time", "length", "longer", "shorter", "all day", "place", "location", "travel", "link", "meeting", "colour", "color", "emoji", "block"], &[
        BLOCK,
        Param("title", "Title", K::Text, true, "A new title."),
        Param("at", "Starts at", K::Text, true, "A new time to start, such as \"9am\" or \"14:30\"."),
        Param("minutes", "Length in Minutes", K::Minutes, true, "How long it lasts, in minutes."),
        Param("days", "Lasts, in Days", K::Number, true, "For a block with no time of day: how many days it lasts, 1 for an all-day block. 0 gives it back its time of day, as a new time to start does."),
        Param("location", "Place", K::Text, true, "Where it is: a room, an address. `none` for nowhere."),
        Param("travel_minutes", "Time to Get There, in Minutes", K::Minutes, true, "How long it takes to get there, as the person says: kept free before it, with a reminder when to leave. 0 for none."),
        Param("link", "Link to Join", K::Text, true, "The web address that joins a meeting, or a number to call (`tel:+15551234567`). `none` to take it off."),
        Param("date", "Only on This Day", K::Date, true, "For a block that repeats: the one day that changes, the others staying as they are."),
        Param("every_day", "Every Day", K::Flag, true, "For a block that repeats: true to change every day it happens."),
        COLOUR,
        Param("emoji", "Emoji", K::Text, true, "One emoji to draw beside its title (\"☕\"), never read aloud, or `none` to take it off."),
        Param("fields", "Fields", K::Fields, true, "Fields of the person's own to give or change, each its name and what it says, \"Client=Acme\"; with nothing after the =, it is taken off."),
    ], "Changes a block's title, start time, length, place, link, colour, emoji or fields of the person's own: only those given. For a block that repeats, all but its colour, its emoji, its fields and how many days it lasts need `date`, for that day alone, or `every_day`: ask the person which they mean. Those are always every day's."),
    write("cancel_block_day", "Cancel a Day of a Block", C::Day, &["cancel", "skip", "day off", "block"], &[
        BLOCK,
        Param("date", "Day", K::Date, false, "The day to cancel, as a person says it (\"friday\", \"2026-11-03\")."),
    ], "Cancels one day of a block that repeats, every other day staying as it is. `restore_block_day` brings it back.").idempotent(),
    write("restore_block_day", "Bring Back a Day of a Block", C::Day, &["restore", "uncancel", "bring back", "block"], &[
        BLOCK,
        Param("date", "Day", K::Date, false, "The day to bring back, as a person says it (\"friday\", \"2026-11-03\")."),
    ], "Puts one day of a block that repeats back as its other days are: a day cancelled (`day` lists those), or one whose title, time or length was changed alone.").idempotent(),
    write("assign", "Put a Task in a Block", C::Day, &["schedule", "block", "time block", "plan"], &[
        Param("task", "Task", K::Task, false, "The task's identifier."),
        Param("block", "Block", K::Block, false, "The block's identifier, as the day lists it."),
        Param("date", "Day", K::Date, true, "The day, for a block that repeats; the block's own day otherwise."),
        Param("minutes", "Minutes", K::Minutes, true, "How long the sitting is planned to take, in minutes."),
    ], "Puts a task in a block, as a sitting: one session of work on it there."),
    write("unassign", "Take a Task out of a Block", C::Day, &["unschedule", "remove from block"], &[SITTING],
        "Takes a sitting out of its block; the task itself stays.").destructive(),
    write("start_timer", "Start a Timer", C::Timers, &["start", "begin", "work on", "resume"], &[SITTING],
        "Starts, or resumes, a sitting's timer."),
    write("pause_timer", "Pause a Timer", C::Timers, &["pause", "break"], &[RUNNING],
        "Pauses a sitting's timer, keeping what it has logged: the timer running, unless a sitting is named. Refused when none runs."),
    write("stop_timer", "Stop a Timer", C::Timers, &["stop", "finish", "log time"], &[
        RUNNING,
        Param("minutes", "Minutes", K::Minutes, true, "The minutes to log instead of the timer's, when it ran on by mistake."),
    ], "Stops a sitting's timer and logs its time: the timer running, unless a sitting is named. Refused when none runs."),
    write("toggle_timer", "Start or Stop the Timer", C::Timers, &["timer", "toggle", "start", "stop", "track time"], &[],
        "Presses the timer's one control: stops the timer running, or with none running starts on the first of What Should I Work On?'s choices, its timer running. `timer` says first which it would do."),
    write("start_on", "Start on a Choice", C::Planning, &["start", "work on", "focus"], &[
        Param("choice", "Choice", K::Choice, false, "The `id` of one of the choices What Should I Work On? offered."),
    ], "Starts on one of What Should I Work On?'s choices at once, its timer running: in the block under way, or in a block of its own in free time."),
    write("apply_replan", "Apply a Replan", C::Planning, &["replan", "accept"], &[
        Param("proposal", "Proposal", K::Replan, false, "The proposal as `propose_replan` returned it, whole."),
        Param("accepted", "Accepted", K::ReplanChanges, false, "Those of its `changes` the person accepted, each as it was proposed."),
    ], "Makes the replan changes the person accepted, as one change they can undo, and proposes again around what they turned down."),
    write("apply_day_plan", "Apply a Day Plan", C::Planning, &["plan", "accept"], &[
        Param("proposal", "Proposal", K::DayPlan, false, "The proposal as `propose_day_plan` returned it, whole."),
        Param("accepted", "Accepted", K::DayPlanSittings, false, "Those of its `sittings` the person accepted, each as it was proposed."),
    ], "Puts the sittings the person accepted into their blocks, as one change they can undo, and plans again around what they turned down."),
    write("check_in_energy", "Say How Your Energy Is Today", C::Planning, &["energy", "tired", "low", "check in", "capacity", "spoons", "exhausted"], &[
        Param("level", "Energy", K::Text, true, "How the person says they are today: `low`, `usual` or `high`. Left out, says what they said today."),
    ], "Says how the person's energy is today, which planning weighs for today alone: low plans less and leaves what takes the most for another day, high plans more. On a low day, `propose_replan` then proposes a lighter rest of the day.").idempotent(),
    read("review", "Show the Review", C::Planning, &["review", "weekly review", "stale", "put off", "second look"], &[],
        "What is due for a second look: the projects due for review, each with when it was last reviewed and how often it is, then the tasks the planner asks about, each with its question in short. A task's whole question is its `asking` in `show_task`."),
    write("mark_reviewed", "Mark a Project Reviewed", C::Planning, &["reviewed", "review", "looked at"], &[
        Param("project", "Project", K::Project, false, "The project, by name."),
    ], "Marks a project reviewed now: it leaves the review until its interval comes round.").idempotent(),
    write("review_every", "Set How Often a Project Is Reviewed", C::Planning, &["review", "interval", "how often"], &[
        Param("project", "Project", K::Project, false, "The project, by name."),
        Param("every", "Every", K::Text, false, "How often, such as every week, every 2 weeks, every month, or never."),
    ], "Sets how often a project comes up for review.").idempotent(),
    write("reconsider_task", "Answer the Planner's Question About a Task", C::Planning, &["keep", "drop", "less often", "stale", "put off"], &[
        ID,
        Param("answer", "Answer", K::Text, false, "One of the answers its question offers: `keep` (asked again later), `drop` (to the trash), `less-often` (a repeating task half as often), or `no-date` (its due date taken away)."),
    ], "Answers the planner's question about a task (its `asking` in `show_task`, put to the person first): keeps it, drops it, makes it repeat less often, or takes its date away.").destructive(),
    write("undo", "Undo", C::Undo, &["undo", "take back"], &[], "Undoes the last change made on this device, whoever made it: an app, a command, or an assistant."),
    write("redo", "Redo", C::Undo, &["redo"], &[], "Redoes what was last undone."),
];

/// Every operation an assistant can do, in the order they are listed.
#[must_use]
pub fn operations() -> Vec<AssistantOperation> {
    OPERATIONS
        .iter()
        .map(|op| AssistantOperation {
            id: op.id.to_owned(),
            title: op.title.to_owned(),
            sentence: crate::fields::sentence_case(op.title.to_owned()),
            description: op.description.to_owned(),
            category: op.category,
            keywords: op.keywords.iter().map(|&k| k.to_owned()).collect(),
            writes: op.writes,
            destructive: op.destructive,
            idempotent: op.idempotent,
            confirms: op.confirms,
            parameters: op
                .parameters
                .iter()
                .map(|Param(name, title, kind, optional, description)| AssistantParameter {
                    name: (*name).to_owned(),
                    title: (*title).to_owned(),
                    description: (*description).to_owned(),
                    kind: *kind,
                    optional: *optional,
                })
                .collect(),
        })
        .collect()
}

/// The operation called `id`, if there is one.
#[must_use]
pub fn operation(id: &str) -> Option<AssistantOperation> {
    operations().into_iter().find(|op| op.id == id)
}

/// A record an assistant hands back and takes: a task, a block, a choice. A platform that
/// declares its records ahead (App Intents' entities) names each, its fields, and how it opens
/// one, as this says, and checks itself against it, so no assistant words them its own way.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantEntity {
    /// What it is in code: "task", "saved_filter".
    pub id: String,
    /// Its name for a person, in Title Case: "Saved Filter".
    pub name: String,
    /// What a person is shown of it, in order.
    pub properties: Vec<AssistantProperty>,
    /// What opens one in the app, where one can be opened: "Open Task".
    pub open: Option<String>,
}

/// One field of an [`AssistantEntity`].
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantProperty {
    /// Its name in code: "estimate".
    pub name: String,
    /// What a person calls it, in Title Case: "Estimate in Minutes".
    pub title: String,
}

fn entity(id: &str, name: &str, properties: &[(&str, &str)], open: Option<&str>) -> AssistantEntity {
    AssistantEntity {
        id: id.to_owned(),
        name: name.to_owned(),
        properties: properties
            .iter()
            .map(|&(name, title)| AssistantProperty { name: name.to_owned(), title: title.to_owned() })
            .collect(),
        open: open.map(str::to_owned),
    }
}

/// Every record an assistant hands back and takes, in the order a platform lists them.
#[must_use]
pub fn entities() -> Vec<AssistantEntity> {
    vec![
        entity(
            "task",
            "Task",
            &[
                ("title", "Title"),
                ("due", "Due"),
                ("project", "Project"),
                ("section", "Section"),
                ("labels", "Labels"),
                ("priority", "Priority"),
                ("done", "Done"),
                ("notes", "Notes"),
                ("estimate", "Estimate in Minutes"),
                ("sittings", "Sitting Length in Minutes"),
                ("start", "Starts"),
                ("deadline", "Deadline"),
                ("energy", "Energy"),
                ("repeats", "Repeats"),
                ("streak", "Streak"),
                ("fields", "Fields"),
                ("states", "States"),
                ("added", "Added"),
            ],
            Some("Open Task"),
        ),
        entity("project", "Project", &[("name", "Name"), ("fields", "Fields")], Some("Open Project")),
        entity("label", "Label", &[("name", "Name")], Some("Open Label")),
        entity("saved_filter", "Saved Filter", &[("name", "Name"), ("query", "Query")], Some("Open Saved Filter")),
        entity("block", "Block", &[("title", "Title"), ("fields", "Fields")], Some("Open Block")),
        entity("block_on_day", "Block on a Day", &[
            ("title", "Title"),
            ("start", "Starts"),
            ("end", "Ends"),
            ("days", "Lasts, in Days"),
            ("location", "Place"),
            ("travel", "Time to Get There, in Minutes"),
            ("link", "Link to Join"),
        ], None),
        entity(
            "sitting",
            "Sitting",
            &[("task", "Task"), ("block", "Block"), ("running", "Running"), ("minutes", "Minutes Worked")],
            None,
        ),
        entity("reminder", "Reminder", &[("about", "About"), ("when", "When")], None),
        entity("choice", "Choice", &[("title", "Title"), ("reason", "Reason")], None),
        entity("replan_change", "Replan Change", &[("sentence", "Change")], None),
        entity("proposed_sitting", "Proposed Sitting", &[("sentence", "Sitting"), ("reason", "Reason")], None),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operations_that_advance_or_reverse_a_repeating_task_do_not_promise_idempotence() {
        for id in ["complete_task", "uncomplete_task"] {
            assert!(!operations().into_iter().find(|op| op.id == id).unwrap().idempotent, "{id}");
        }
    }

    #[test]
    fn every_operation_is_named_once_and_what_asks_first_takes_its_confirm() {
        let all = operations();
        let mut ids: Vec<&str> = all.iter().map(|op| op.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
        for op in &all {
            assert_eq!(op.confirms, op.parameters.iter().any(|p| p.name == "confirm"), "{}", op.id);
            assert!(!op.confirms || op.destructive, "{}", op.id);
            assert!(op.writes || !op.destructive, "{}", op.id);
            assert!(!op.description.is_empty() && !op.keywords.is_empty(), "{}", op.id);
        }
    }

    #[test]
    fn every_entity_is_named_and_titles_each_of_its_properties_once() {
        let entities = entities();
        let ids: std::collections::HashSet<_> = entities.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids.len(), entities.len());
        for entity in &entities {
            assert!(!entity.name.is_empty() && !entity.properties.is_empty(), "{}", entity.id);
            let names: std::collections::HashSet<_> = entity.properties.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(names.len(), entity.properties.len(), "{}", entity.id);
            assert!(entity.properties.iter().all(|p| !p.title.is_empty()), "{}", entity.id);
        }
    }
}
