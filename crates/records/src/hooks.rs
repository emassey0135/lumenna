//! Hooks as the person sets them up: what each waits for and does, asked a question at a time, and what
//! an event tells whatever it sets off.
//!
//! A hook is this device's alone and only its person's to add: one that runs a program would let whoever
//! wrote the document it synced in run anything. So none is a record, and no assistant, link or
//! automation adds one.

use std::collections::BTreeSet;
use std::net::IpAddr;

use jiff::ZonedDateTime;
use lumenna_core::hooks::{About, Awaited, Event, Happened, Kind};
use lumenna_core::model::Task;
use lumenna_core::snapshot::Snapshot;
use lumenna_core::words::listed;
use serde::{Deserialize, Serialize};

use crate::actions::{Action, ActionKind, Answer, Choice, Choices, Offered, Question, Subject};
use crate::assistant::{AssistantParameter, ParameterKind};
use crate::automation::{self, AutomationGiven};
use crate::error::{LumennaError, Result};
use crate::types::{BlockShown, TaskDetail};
use crate::words::{count_line, duration};

/// How late one of the clock's events may still set a hook off, where its person says nothing else:
/// silencing a phone forty minutes into a meeting is worse than not at all.
pub const LATE_MINS: u32 = 5;

/// How long before its block one that is upcoming is told of, unless its person says.
const AHEAD_MINS: u32 = 10;

/// What a hook does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookAction {
    /// Something Lumenna does itself: an operation that can run unattended ([`automation::operations`]).
    Operation {
        /// Which.
        id: String,
        /// What it is given, each value holding what is filled in from the event ([`FACTS`]).
        given: Vec<AutomationGiven>,
    },
    /// A notification that says this.
    Notify {
        /// What it says.
        text: String,
    },
    /// The event sent to an address of the person's.
    Web {
        /// Where.
        address: String,
    },
    /// A program run with the event on its standard input: it, then what it is given, with no shell between.
    Program {
        /// It and its arguments.
        line: Vec<String>,
    },
    /// A shortcut of the person's run by its name, on a Mac.
    Shortcut {
        /// Its name.
        name: String,
    },
    /// A message to one app, on Android.
    App {
        /// Its package.
        package: String,
        /// What it is called.
        name: String,
        /// What the message is called, which the app listens for.
        message: String,
    },
}

/// A hook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hook {
    /// Its identifier, on this device alone.
    pub id: String,
    /// What it waits for, by its name.
    #[serde(with = "named_event")]
    pub event: Event,
    /// How many minutes before its block, for one that is upcoming.
    #[serde(default)]
    pub ahead_mins: u32,
    /// Which tasks, as a filter, or which blocks, by words in their titles; every one where empty.
    #[serde(default)]
    pub only: String,
    /// What it does.
    pub action: HookAction,
    /// How late an event of the clock's may still set it off, in minutes.
    #[serde(default = "late")]
    pub late_mins: u32,
    /// Whether it is turned on.
    pub on: bool,
}

/// An event by its name. One a newer build added is refused, and with it the hook, which is left as it is.
mod named_event {
    use super::{Deserialize, Event};

    pub fn serialize<S: serde::Serializer>(event: &Event, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(event.as_str())
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Event, D::Error> {
        let name = String::deserialize(from)?;
        Event::read(&name).ok_or_else(|| serde::de::Error::custom(format!("{name} is no event this build knows")))
    }
}

const fn late() -> u32 {
    LATE_MINS
}

/// Which kinds of thing a hook can do on this device.
#[boltffi::data]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HookAbilities {
    /// Whether hooks run here at all: something of Lumenna's can stay running, or be woken.
    pub runs: bool,
    /// Which programs one can run.
    pub programs: HookPrograms,
    /// Whether one can run a shortcut.
    pub shortcuts: bool,
    /// Whether one can send a message to another app.
    pub apps: bool,
}

/// Which programs a hook can run.
#[boltffi::data]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookPrograms {
    /// None: the platform lets the app start no other.
    #[default]
    None,
    /// The scripts the person put in the folder Apple gives a sandboxed app for them.
    Scripts,
    /// Any.
    Any,
}

/// An app on this device a hook can send a message to.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookApp {
    /// Its package.
    pub package: String,
    /// What it is called.
    pub name: String,
    /// Whether it says it takes part in automation, and so is offered first.
    pub automates: bool,
}

/// `event` as a hook's sentence says it: "a task is completed".
fn happens(event: Event, ahead_mins: u32) -> String {
    match event {
        Event::TaskAdded => "a task is added",
        Event::TaskCompleted => "a task is completed",
        Event::TaskReopened => "a completed task is opened again",
        Event::TaskChanged => "a task is changed",
        Event::TaskDeleted => "a task is deleted",
        Event::TaskDue => "a task falls due",
        Event::TaskAssigned => "a task is put in a block",
        Event::TaskUnassigned => "a task is taken out of a block",
        Event::TimerStarted => "a timer starts",
        Event::TimerStopped => "a timer stops",
        Event::BlockAdded => "a block is added",
        Event::BlockChanged => "a block is changed",
        Event::BlockDeleted => "a block is deleted",
        Event::BlockUpcoming if ahead_mins > 0 => return format!("a block is {} away", duration(ahead_mins)),
        Event::BlockUpcoming => "a block is coming up",
        Event::BlockStarted => "a block starts",
        Event::BlockEnded => "a block ends",
        Event::DayStarted => "your day starts",
        Event::DayEnded => "your day ends",
    }
    .to_owned()
}

/// Part of what an event tells: the name a program's environment and a text's braces give it by, and what it is.
type Fact = (&'static str, &'static str);

/// Everything an event tells by name. Where it has nothing to say of one, that is empty.
pub const FACTS: [Fact; 9] = [
    ("title", "the title of the task or the block"),
    ("task", "the task's identifier"),
    ("project", "the task's project"),
    ("sitting", "the identifier of the task's sitting in a block"),
    ("block", "the block's identifier"),
    ("block_title", "the block's title"),
    ("date", "the day, such as 2027-02-24"),
    ("start", "when the block starts, such as 09:00"),
    ("end", "when it ends"),
];

/// What fills in a text, as a hint says it.
fn filled_in() -> String {
    "Lumenna fills in {title}, {project}, {block_title}, {date}, {start} and {end}.".to_owned()
}

/// Each `{name}` in `text`, in order.
fn named(text: &str) -> impl Iterator<Item = &str> {
    text.split('{').skip(1).filter_map(|rest| rest.split_once('}')).map(|(name, _)| name).filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
}

/// Refuses a text that names what no event tells, which would only ever be read out as typed.
fn known(text: &str) -> Result<()> {
    match named(text).find(|name| !FACTS.iter().any(|(fact, _)| fact == name)) {
        Some(name) => {
            let all: Vec<String> = FACTS.iter().map(|(fact, _)| format!("{{{fact}}}")).collect();
            Err(LumennaError::new(format!("nothing is filled in for {{{name}}}; there are {}", listed(&all))))
        }
        None => Ok(()),
    }
}

/// `text` with every fact named in it filled in from `facts`.
#[must_use]
pub fn filled(text: &str, facts: &[(&'static str, String)]) -> String {
    // In one pass, so that what is filled in is never itself read for more.
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = facts.iter().find_map(|(name, value)| Some((rest.strip_prefix('{')?.strip_prefix(name)?.strip_prefix('}')?, value)));
        match found {
            Some((after, value)) => {
                out.push_str(value);
                rest = after;
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

/// A program and its arguments, as typed on one line: apart at spaces, but for what is in quotation
/// marks. A backslash is only itself, being how Windows writes a path.
///
/// # Errors
///
/// If there is nothing, or a quotation mark is never closed.
pub fn read_line(line: &str) -> Result<Vec<String>> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    for c in line.chars() {
        match (c, quote) {
            (c, Some(q)) if c == q => quote = None,
            (c, Some(_)) => word.get_or_insert_default().push(c),
            ('"' | '\'', None) => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (c, None) if c.is_whitespace() => words.extend(word.take()),
            (c, None) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    match quote {
        Some(_) => Err(LumennaError::new("a quotation mark is not closed")),
        None if words.first().is_none_or(String::is_empty) => Err(LumennaError::new(NO_PROGRAM)),
        None => Ok(words),
    }
}

/// The same back as a line that reads so.
#[must_use]
pub fn write_line(words: &[String]) -> String {
    let quoted = |word: &String| match word {
        word if !word.is_empty() && !word.contains(|c: char| c.is_whitespace() || c == '"' || c == '\'') => word.clone(),
        word if word.contains('"') && !word.contains('\'') => format!("'{word}'"),
        // Both marks in one: what is in either, one after the other, is one word.
        word if word.contains('"') => format!("\"{}\"", word.replace('"', "\"'\"'\"")),
        word => format!("\"{word}\""),
    };
    words.iter().map(quoted).collect::<Vec<_>>().join(" ")
}

/// What an address is said as: what it goes to, and none of the rest, which may be as good as a password.
fn host_of(address: &str) -> &str {
    let after = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = after.split(['/', '?', '#']).next().unwrap_or(after);
    host.rsplit('@').next().unwrap_or(host)
}

/// The last part of a path, on any platform.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(path)
}

const NO_PROGRAM: &str = "type the program to run";

/// The longest before a block that it can be told of: every block from now until then is looked through.
const MOST_AHEAD_MINS: u32 = 31 * 24 * 60;

/// Refuses `mins` as how long before a block it is told of.
///
/// # Errors
///
/// If it is none, or more than a month.
pub fn known_ahead(mins: u32) -> Result<()> {
    match mins {
        0 => Err(LumennaError::new("for a block's start itself, choose that a block starts")),
        mins if mins > MOST_AHEAD_MINS => Err(LumennaError::new("a block is told of at most 31 days before it")),
        _ => Ok(()),
    }
}

/// Refuses a program's line that would be made of what happened: a title is often somebody else's words, an
/// invitation's, and a shell, or whatever a program hands its arguments to, could run them. The program is told
/// it apart, in its environment and on its standard input.
fn is_its_own(line: &[String]) -> Result<()> {
    let fact = line.iter().flat_map(|word| named(word)).find(|name| FACTS.iter().any(|(fact, _)| fact == name));
    match fact {
        Some(fact) => Err(LumennaError::new(format!(
            "{{{fact}}} is not filled in for a program, which could run a title somebody else wrote; it finds it in its environment, as LUMENNA_{}, and in the JSON on its standard input",
            fact.to_uppercase()
        ))),
        None => Ok(()),
    }
}

impl HookAction {
    /// What it does, to follow "When a task is completed, ".
    #[must_use]
    pub fn does(&self) -> String {
        match self {
            Self::Operation { id, given } => {
                let Ok(op) = automation::operation(id) else { return "do what this version of Lumenna cannot".to_owned() };
                let mut letters = op.sentence.chars();
                let name = letters.next().map(|first| first.to_lowercase().chain(letters).collect::<String>()).unwrap_or_default();
                let of = |one: &AutomationGiven| Some(shown(&op.parameters.iter().find(|p| p.name == one.name)?.title, &one.text));
                let given: Vec<String> = given.iter().filter(|one| !one.text.trim().is_empty()).filter_map(of).collect();
                if given.is_empty() { name } else { format!("{name}, with {}", listed(&given)) }
            }
            Self::Notify { text } => format!("show “{text}”"),
            Self::Web { address } => format!("send it to {}", host_of(address)),
            Self::Program { line } => format!("run {}", line.first().map_or("nothing", |program| file_name(program))),
            Self::Shortcut { name } => format!("run the shortcut “{name}”"),
            Self::App { name, .. } => format!("tell {name}"),
        }
    }

    /// Whether this device can do it.
    #[must_use]
    pub const fn can(&self, here: HookAbilities) -> bool {
        match self {
            Self::Operation { .. } | Self::Notify { .. } | Self::Web { .. } => here.runs,
            Self::Program { .. } => !matches!(here.programs, HookPrograms::None),
            Self::Shortcut { .. } => here.shortcuts,
            Self::App { .. } => here.apps,
        }
    }
}

/// A value given as the parameter `title`, as a person reads it: what is filled in whole by what it is, not
/// by the braces.
fn shown(title: &str, value: &str) -> String {
    match value {
        "{task}" => "the task it happened to".to_owned(),
        "{block}" => "the block it happened to".to_owned(),
        "{sitting}" => "the sitting it happened to".to_owned(),
        "{project}" => "the task's project".to_owned(),
        // A record by its identifier says nothing to anybody.
        value if value.len() >= 32 && value.bytes().all(|b| b.is_ascii_hexdigit() || matches!(b, b'-' | b'@')) => format!("the {} chosen", title.to_lowercase()),
        value => format!("{} “{value}”", title.to_lowercase()),
    }
}

impl Hook {
    /// It as a sentence, without its full stop: "When a task is completed, if it matches #Work, show “Done”".
    #[must_use]
    pub fn line(&self) -> String {
        let only = match (self.only.is_empty(), self.event.kind()) {
            (false, Kind::Task) => format!(", if it matches {}", self.only),
            (false, Kind::Block) => format!(", if its title has “{}”", self.only),
            _ => String::new(),
        };
        let off = if self.on { "" } else { ". Turned off" };
        format!("When {}{only}, {}{off}", happens(self.event, self.ahead_mins), self.action.does())
    }

    /// The moment of the clock's it waits for, if that is what it does.
    #[must_use]
    pub fn awaits(&self) -> Option<Awaited> {
        self.event.is_of_the_clock().then_some((self.event, self.ahead_mins))
    }

    /// Whether it is one that can be kept, what it fills in being told; and what its filter names that is not
    /// there now.
    ///
    /// # Errors
    ///
    /// Saying what is wrong with it.
    pub fn check(&self, snapshot: &Snapshot) -> Result<Vec<String>> {
        let mut missing = Vec::new();
        if self.event == Event::BlockUpcoming {
            known_ahead(self.ahead_mins)?;
        }
        if self.event.kind() == Kind::Task && !self.only.is_empty() {
            let filter = crate::resolve::query(snapshot, &self.only)?;
            missing = crate::lists::unresolved(&filter, snapshot).iter().map(crate::lists::not_called).collect();
        }
        match &self.action {
            HookAction::Operation { id, given } => {
                given.iter().try_for_each(|one| known(&one.text))?;
                automation::check_but(id, given.clone(), |text| named(text).next().is_some())
            }
            HookAction::Notify { text } => {
                known(text)?;
                if text.trim().is_empty() { Err(LumennaError::new("type what the notification says")) } else { Ok(()) }
            }
            HookAction::Program { line } if line.first().is_none_or(|program| program.trim().is_empty()) => Err(LumennaError::new(NO_PROGRAM)),
            HookAction::Program { line } => is_its_own(line),
            HookAction::Web { address } => read_address(address).map(|_| ()),
            HookAction::Shortcut { name: typed } | HookAction::App { message: typed, .. } if typed.trim().is_empty() => Err(LumennaError::new("nothing was typed")),
            HookAction::Shortcut { .. } | HookAction::App { .. } => Ok(()),
        }
        .map(|()| missing)
    }

    /// Whether `happened`, between `before` and `after`, sets it off.
    ///
    /// # Errors
    ///
    /// If its filter can no longer be read.
    pub fn takes(&self, happened: &Happened, before: &Snapshot, after: &Snapshot, now: &ZonedDateTime) -> Result<bool> {
        if !self.on || self.event != happened.event || (self.event == Event::BlockUpcoming && self.ahead_mins != happened.ahead_mins) {
            return Ok(false);
        }
        if self.only.is_empty() {
            return Ok(true);
        }
        Ok(match happened.about {
            About::Task(id, _) => {
                let (snapshot, task) = match live(after, id) {
                    Some(task) => (after, task),
                    None => match before.tasks.get(&id).or_else(|| after.tasks.get(&id)) {
                        Some(task) => (before, task),
                        None => return Ok(false),
                    },
                };
                crate::resolve::query(snapshot, &self.only)?.matches(task, &lumenna_core::filter::Context::new(snapshot, now))
            }
            About::Block(id, day) => block_title(after, id, day)
                .or_else(|| block_title(before, id, day))
                .is_some_and(|title| lumenna_core::custom::folded(&title).contains(&lumenna_core::custom::folded(&self.only))),
            About::Day(_) => true,
        })
    }
}

impl Hook {
    /// Something it could have waited for, to try it with: the last task of those it takes, the block
    /// under way or the next, today.
    #[must_use]
    pub fn example(&self, snapshot: &Snapshot, now: &ZonedDateTime) -> Option<Happened> {
        let of = |about| Happened { event: self.event, ahead_mins: self.ahead_mins, at: now.timestamp(), about };
        let on = Self { on: true, ..self.clone() };
        let taken = |happened: &Happened| on.takes(happened, snapshot, snapshot, now).unwrap_or(false);
        let sitting = matches!(self.event, Event::TaskAssigned | Event::TaskUnassigned | Event::TimerStarted | Event::TimerStopped);
        match self.event.kind() {
            Kind::Task if sitting => {
                let sittings = snapshot.assignments.values().rev().filter(|sitting| live(snapshot, sitting.task_id).is_some());
                sittings.map(|sitting| of(About::Task(sitting.task_id, Some((sitting.id, sitting.block_ref))))).find(taken)
            }
            Kind::Task => snapshot.tasks.values().rev().filter(|task| !task.is_deleted()).map(|task| of(About::Task(task.id, None))).find(taken),
            Kind::Block => {
                let today = now.date();
                let spans = snapshot.spans(&(today..=today.saturating_add(jiff::Span::new().days(7))), now.time_zone());
                let mut next: Vec<_> = spans.all.iter().chain(&spans.all_day).filter(|span| span.ends > now.timestamp()).collect();
                next.sort_by_key(|span| span.starts);
                next.into_iter().map(|span| of(About::Block(span.occurrence.series_id, Some(span.occurrence.date)))).find(taken)
            }
            Kind::Day => Some(of(About::Day(now.date()))),
        }
    }
}

fn live(snapshot: &Snapshot, id: lumenna_core::TaskId) -> Option<&Task> {
    snapshot.tasks.get(&id).filter(|task| !task.is_deleted())
}

fn block_title(snapshot: &Snapshot, id: lumenna_core::SeriesId, day: Option<jiff::civil::Date>) -> Option<String> {
    let that_day = day.and_then(|day| snapshot.exceptions.get(&(id, day))?.change()?.title.clone());
    that_day.or_else(|| Some(snapshot.series.get(&id)?.title.clone()))
}

/// An event as a program is given it on its standard input and an address is sent it, as JSON: a task and
/// a block as `lum --json` writes them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Told {
    /// What happened: "task-completed".
    pub event: String,
    /// When, RFC 3339.
    pub at: String,
    /// The hook it set off; none for a client that runs its own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hook: String,
    /// The task, as it is, or as it was before it was deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskDetail>,
    /// The task as it was, where it was another then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_before: Option<TaskDetail>,
    /// The task's sitting in the block, by identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sitting: Option<String>,
    /// The block, every day of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<BlockShown>,
    /// The block as it was, where it was another then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_before: Option<BlockShown>,
    /// Everything a text can be filled in with ([`FACTS`]), by name.
    pub facts: std::collections::BTreeMap<String, String>,
}

/// What `happened` tells the hook `hook`, and the same by name.
#[must_use]
pub fn told(hook: &str, happened: &Happened, before: &Snapshot, after: &Snapshot, now: &ZonedDateTime) -> (Told, Vec<(&'static str, String)>) {
    let (mut told, mut facts) = (
        Told {
            event: happened.event.as_str().to_owned(),
            at: happened.at.to_string(),
            hook: hook.to_owned(),
            task: None,
            task_before: None,
            sitting: None,
            block: None,
            block_before: None,
            facts: std::collections::BTreeMap::new(),
        },
        Vec::new(),
    );
    let zone = now.time_zone();
    let block = |id, day: Option<jiff::civil::Date>, facts: &mut Vec<(&'static str, String)>| {
        let shown = |snapshot| crate::plan::block_shown(snapshot, &lumenna_core::SeriesId::to_string(&id)).ok();
        let (is, was) = (shown(after), shown(before));
        let snapshot = if after.series.contains_key(&id) { after } else { before };
        let series = snapshot.series.get(&id);
        let day = day.or(series.filter(|series| !series.is_recurring()).map(|series| series.start_date));
        facts.push(("block", day.map_or_else(|| id.to_string(), |day| format!("{id}@{day}"))));
        facts.push(("block_title", block_title(snapshot, id, day).unwrap_or_default()));
        if let Some(day) = day {
            facts.push(("date", day.to_string()));
            // The day as it is held, whatever its series says; one called off has no times.
            // On this device's clock, one held to another place's can be a day either side of its own.
            let around = jiff::Span::new().days(1);
            let around = day.saturating_sub(around)..=day.saturating_add(around);
            if let Some(span) = snapshot.spans(&around, zone).all.iter().find(|span| span.occurrence.series_id == id && span.occurrence.date == day) {
                let (starts, ends) = span.local(zone);
                facts.push(("start", starts.time().strftime("%H:%M").to_string()));
                facts.push(("end", ends.time().strftime("%H:%M").to_string()));
            }
        }
        let was = was.filter(|was| Some(was) != is.as_ref());
        if is.is_none() { (was, None) } else { (is, was) }
    };
    match happened.about {
        About::Task(id, sitting) => {
            let detail = |snapshot: &Snapshot, live_only: bool| {
                snapshot.tasks.get(&id).filter(|task| !live_only || !task.is_deleted()).map(|task| {
                    // What a row can have done to it is a screen's.
                    TaskDetail { actions: Vec::new(), offered: Vec::new(), ..TaskDetail::of(task, snapshot, now) }
                })
            };
            let was = detail(before, true);
            told.task = detail(after, true).or_else(|| was.clone()).or_else(|| detail(after, false));
            told.task_before = was.filter(|was| Some(was) != told.task.as_ref());
            facts.push(("task", id.to_string()));
            facts.push(("title", told.task.as_ref().map(|task| task.title.clone()).unwrap_or_default()));
            facts.push(("project", told.task.as_ref().and_then(|task| task.project.clone()).unwrap_or_default()));
            if let Some((sitting, of)) = sitting {
                told.sitting = Some(sitting.to_string());
                facts.push(("sitting", sitting.to_string()));
                (told.block, told.block_before) = block(of.series_id(), of.date(), &mut facts);
            }
        }
        About::Block(id, day) => {
            (told.block, told.block_before) = block(id, day, &mut facts);
            let title = facts.iter().find(|(name, _)| *name == "block_title").map(|(_, title)| title.clone()).unwrap_or_default();
            facts.push(("title", title));
        }
        About::Day(day) => facts.push(("date", day.to_string())),
    }
    let mut every: Vec<(&'static str, String)> = Vec::new();
    for (name, _) in FACTS {
        let value = facts.iter().find(|(fact, _)| *fact == name).map(|(_, value)| value.clone()).unwrap_or_default();
        told.facts.insert(name.to_owned(), value.clone());
        every.push((name, value));
    }
    (told, every)
}

/// What came of a hook set off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookRun {
    /// When, RFC 3339.
    pub at: String,
    /// Whether it did what it does.
    pub done: bool,
    /// What it did, or why it did not, as a sentence.
    pub said: String,
}

/// A hook as it is listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookView {
    /// It.
    #[serde(flatten)]
    pub hook: Hook,
    /// It in a sentence: "When a task is completed, show “Well done”".
    pub line: String,
    /// What came of it lately, the newest first.
    pub runs: Vec<HookRun>,
    /// What can be done with it.
    pub actions: Vec<Action>,
}

/// What came of one hook lately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookRuns {
    /// How many times it was set off, of those kept.
    pub announcement: String,
    /// Nothing, as a rule.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// Each, the newest first.
    pub runs: Vec<HookRun>,
}

crate::announced!(HookRuns);

impl HookRuns {
    /// What came of `hook`.
    #[must_use]
    pub fn of(hook: HookView) -> Self {
        let announcement = if hook.runs.is_empty() { "nothing has set it off yet".to_owned() } else { crate::words::count_line(hook.runs.len(), "run") };
        Self { announcement, notices: Vec::new(), runs: hook.runs }
    }
}

/// This device's hooks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookList {
    /// How many there are.
    pub announcement: String,
    /// Anything else worth saying.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// Each, by when it was added.
    pub hooks: Vec<HookView>,
    /// What to say with none.
    pub empty: String,
    /// What a hook can do here.
    pub here: HookAbilities,
    /// The apps one can send a message to, where it can send any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<HookApp>,
}

crate::announced!(HookList);

const NONE: &str = "There are no hooks on this device.";

/// What is said beside a list of hooks while nothing runs them.
pub const NOT_RUNNING: &str = "Nothing on this device is running hooks now. They run while Lumenna is open, or its background service is running, and then for what happened since.";

/// What the page says under its buttons.
pub const CAPTION: &str = "A hook does something of yours when something happens in Lumenna, whichever device it happened on. It is this device's alone: it never syncs, and is in no backup or export.";


fn button(kind: ActionKind, title: &str, target: &str) -> Action {
    Action::new(kind, Subject::Hook, title, target.to_owned())
}

fn actions(hook: &Hook) -> Vec<Action> {
    let mut remove = button(ActionKind::Delete, "Delete Hook", &hook.id).asking(Question::Confirm {
        title: "Delete this hook?".to_owned(),
        message: format!("{}.", hook.line()),
        yes: "Delete".to_owned(),
    });
    remove.destructive = true;
    vec![
        button(ActionKind::Try, "Try It Now", &hook.id),
        button(ActionKind::Edit, "Change Hook", &hook.id).asking(pick(WHEN)),
        if hook.on { button(ActionKind::TurnOff, "Turn Off", &hook.id) } else { button(ActionKind::TurnOn, "Turn On", &hook.id) },
        remove,
    ]
}

const WHEN: &str = "What should the hook wait for?";

fn pick(title: &str) -> Question {
    Question::Pick { title: title.to_owned(), length: None, yes: crate::words::go_on() }
}

/// What choosing among them asks.
#[must_use]
pub fn manage_question() -> Question {
    pick("Which hook?")
}

/// `hooks`, each with what came of it lately, the newest first, on a device that can do what `here` says and
/// has `apps`.
#[must_use]
pub fn hooks(hooks: Vec<(Hook, Vec<HookRun>)>, here: HookAbilities, apps: Vec<HookApp>) -> HookList {
    let hooks: Vec<HookView> = hooks.into_iter().map(|(hook, runs)| HookView { line: hook.line(), actions: actions(&hook), runs, hook }).collect();
    HookList {
        announcement: if hooks.is_empty() { NONE.to_owned() } else { count_line(hooks.len(), "hook") },
        notices: Vec::new(),
        hooks,
        empty: NONE.to_owned(),
        here,
        apps,
    }
}

impl HookView {
    /// What came of it last: "Done 5 minutes ago", "Failed 2 hours ago: ...".
    #[must_use]
    pub fn last(&self, now: jiff::Timestamp) -> Option<String> {
        let run = self.runs.first()?;
        let ago = crate::words::ago(&run.at, now);
        Some(if run.done { format!("Last run {ago}") } else { format!("Not done {ago}: {}", run.said.trim_end_matches('.')) })
    }
}

impl HookList {
    /// Its lines, for the settings page.
    #[must_use]
    pub fn lines(&self, now: jiff::Timestamp) -> Vec<String> {
        if self.hooks.is_empty() {
            return vec![self.empty.clone()];
        }
        self.hooks.iter().map(|hook| std::iter::once(hook.line.clone()).chain(hook.last(now)).map(|part| format!("{part}.")).collect::<Vec<_>>().join(" ")).collect()
    }

    /// The page's own actions: adding one, and choosing one to change.
    #[must_use]
    pub fn page_actions(&self) -> Vec<Action> {
        let add = button(ActionKind::New, "Add a Hook", "").asking(pick(WHEN));
        let manage = (!self.hooks.is_empty()).then(|| button(ActionKind::ManageHooks, "Try, Change or Delete a Hook", "").asking(manage_question()));
        std::iter::once(add).chain(manage).collect()
    }

    /// The same in short, as its buttons.
    #[must_use]
    pub fn offered(&self) -> Vec<Offered> {
        self.page_actions().iter().map(Offered::of).collect()
    }

    /// What the action `edit` or a new one goes through, a question at a time; none if its hook has gone.
    #[must_use]
    pub fn draft(&self, target: &str) -> Option<HookDraft> {
        let new = HookDraft::new(self.here, self.apps.clone());
        if target.is_empty() {
            return Some(new);
        }
        let hook = self.hooks.iter().find(|hook| hook.hook.id == target)?;
        Some(new.changing(hook.hook.clone()))
    }

    /// Every hook to choose among.
    #[must_use]
    pub fn choices(&self) -> Choices {
        let choice = |hook: &HookView| Choice { id: hook.hook.id.clone(), title: hook.line.clone(), ..Choice::default() };
        Choices { announcement: self.announcement.clone(), notices: Vec::new(), choices: self.hooks.iter().map(choice).collect() }
    }
}

/// What is asked next of a hook being set up.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    When,
    Ahead,
    Only,
    Does,
    App,
    Text,
    Operation,
    Value(Box<AssistantParameter>),
    More,
    Late,
    Done,
}

/// The kinds of thing one does, as [`Step::Does`] offers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    Operation,
    Notify,
    Web,
    Program,
    Shortcut,
    App,
}

impl Does {
    const ALL: [Self; 6] = [Self::Notify, Self::Operation, Self::Program, Self::Shortcut, Self::App, Self::Web];

    const fn id(self) -> &'static str {
        match self {
            Self::Operation => "operation",
            Self::Notify => "notify",
            Self::Web => "web",
            Self::Program => "program",
            Self::Shortcut => "shortcut",
            Self::App => "app",
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::Operation => "Do something in Lumenna",
            Self::Notify => "Show a notification",
            Self::Web => "Send it to a web address",
            Self::Program => "Run a program or a script",
            Self::Shortcut => "Run a shortcut",
            Self::App => "Tell another app",
        }
    }

    const fn is_here(self, here: HookAbilities) -> bool {
        match self {
            Self::Operation | Self::Notify | Self::Web => here.runs,
            Self::Program => !matches!(here.programs, HookPrograms::None),
            Self::Shortcut => here.shortcuts,
            Self::App => here.apps,
        }
    }

    const fn of(action: &HookAction) -> Self {
        match action {
            HookAction::Operation { .. } => Self::Operation,
            HookAction::Notify { .. } => Self::Notify,
            HookAction::Web { .. } => Self::Web,
            HookAction::Program { .. } => Self::Program,
            HookAction::Shortcut { .. } => Self::Shortcut,
            HookAction::App { .. } => Self::App,
        }
    }
}

/// What picking nothing more to give an operation is told by.
const NOTHING_MORE: &str = "nothing-more";

/// What a message to another app is called, unless its person says.
#[must_use]
pub fn message_name() -> String {
    format!("{}.HOOK", crate::words::PACKAGE_ID)
}

/// A hook being set up, as far as it has been answered, for the app's questions to go through one at a time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HookDraft {
    here: HookAbilities,
    apps: Vec<HookApp>,
    /// The one being changed, whose answers are offered again.
    was: Option<Hook>,
    event: Option<Event>,
    ahead_mins: Option<u32>,
    only: Option<String>,
    does: Option<Does>,
    app: Option<HookApp>,
    text: Option<String>,
    operation: Option<String>,
    given: Vec<AutomationGiven>,
    asking: Option<String>,
    settled: bool,
    late_mins: Option<u32>,
}

impl HookDraft {
    /// A new one, on a device that can do what `here` says and has `apps`.
    #[must_use]
    pub fn new(here: HookAbilities, mut apps: Vec<HookApp>) -> Self {
        apps.sort_by_cached_key(|app| (!app.automates, app.name.to_lowercase()));
        Self { here, apps, ..Self::default() }
    }

    /// One that changes `hook`.
    #[must_use]
    pub fn changing(self, hook: Hook) -> Self {
        Self { was: Some(hook), ..self }
    }

    fn was_does(&self) -> Option<&HookAction> {
        self.was.as_ref().map(|was| &was.action).filter(|action| self.does.is_none_or(|does| does == Does::of(action)))
    }

    fn parameters(&self) -> Vec<AssistantParameter> {
        self.operation.as_deref().and_then(|id| automation::operation(id).ok()).map(|op| op.parameters).unwrap_or_default()
    }

    fn step(&self) -> Step {
        let Some(event) = self.event else { return Step::When };
        if event == Event::BlockUpcoming && self.ahead_mins.is_none() {
            return Step::Ahead;
        }
        if event.kind() != Kind::Day && self.only.is_none() {
            return Step::Only;
        }
        match self.does {
            None => return Step::Does,
            Some(Does::App) if self.app.is_none() => return Step::App,
            Some(Does::Operation) => {
                if self.operation.is_none() {
                    return Step::Operation;
                }
                let has = |name: &str| self.given.iter().any(|one| one.name == name);
                let parameters = self.parameters();
                if let Some(next) = parameters.iter().find(|p| (!p.optional && !has(&p.name)) || self.asking.as_deref() == Some(p.name.as_str())) {
                    return Step::Value(Box::new(next.clone()));
                }
                if !self.settled && parameters.iter().any(|p| p.optional) {
                    return Step::More;
                }
            }
            Some(_) if self.text.is_none() => return Step::Text,
            Some(_) => {}
        }
        if event.is_of_the_clock() && self.late_mins.is_none() { Step::Late } else { Step::Done }
    }

    /// What is asked next; none once everything is answered.
    #[must_use]
    pub fn question(&self) -> Option<Question> {
        let step = self.step();
        // The last thing asked says what answering does.
        let clock = self.event.is_some_and(Event::is_of_the_clock);
        let yes = match step {
            Step::Late => true,
            Step::Text => !clock,
            _ => false,
        };
        let yes = match (yes, &self.was) {
            (false, _) => crate::words::go_on(),
            (true, None) => "Add Hook".to_owned(),
            (true, Some(_)) => "Save".to_owned(),
        };
        let pick = |title: &str| Some(pick(title));
        let ask = |title: &str, label: &str, initial: String, hint: String, optional: bool| {
            Some(Question::Text { title: title.to_owned(), sentence: title.to_owned(), label: label.to_owned(), initial, hint, optional, yes: yes.clone() })
        };
        match step {
            Step::When => pick(WHEN),
            Step::Ahead => {
                let mins = self.was.as_ref().map(|was| was.ahead_mins).filter(|mins| *mins > 0).unwrap_or(AHEAD_MINS);
                ask("How long before the block starts?", "Time before", duration(mins), "Such as 10 minutes, or 1h30m.".to_owned(), false)
            }
            Step::Only => {
                let same = |was: &&Hook| self.event.is_some_and(|event| event.kind() == was.event.kind());
                let initial = self.was.as_ref().filter(same).map(|was| was.only.clone()).unwrap_or_default();
                if self.event.is_some_and(|event| event.kind() == Kind::Task) {
                    ask("Only for some tasks?", "Filter", initial, "Only tasks that match it, such as #Work or p1. Leave it empty for every task.".to_owned(), true)
                } else {
                    ask("Only for some blocks?", "Words in the title", initial, "Only blocks with these words in their title. Leave it empty for every block.".to_owned(), true)
                }
            }
            Step::Does => pick("What should the hook do?"),
            Step::App => pick("Which app should it tell?"),
            Step::Operation => pick("What should it do in Lumenna?"),
            Step::More => pick("Anything else to give it?"),
            Step::Value(parameter) => {
                let initial = self.initial(&parameter);
                if Self::chosen(parameter.kind) {
                    return pick(&parameter.title);
                }
                let hint = format!("{} {}", parameter.description, filled_in());
                ask(&parameter.title, &parameter.title, initial, hint, parameter.optional)
            }
            Step::Text => {
                let was = self.was_does();
                match self.does? {
                    Does::Notify => {
                        let was = was.and_then(|action| if let HookAction::Notify { text } = action { Some(text.clone()) } else { None });
                        let first = if self.event.is_some_and(|event| event.kind() == Kind::Day) { "" } else { "{title}" };
                        ask("What should the notification say?", "Notification", was.unwrap_or_else(|| first.to_owned()), filled_in(), false)
                    }
                    Does::Web => {
                        let was = was.and_then(|action| if let HookAction::Web { address } = action { Some(address.clone()) } else { None });
                        let hint = "Lumenna posts what happened there as JSON. It begins with https, or http on your own network.";
                        ask("Which web address?", "Address", was.unwrap_or_default(), hint.to_owned(), false)
                    }
                    Does::Program => {
                        let was = was.and_then(|action| if let HookAction::Program { line } = action { Some(write_line(line)) } else { None });
                        let (label, hint) = if self.here.programs == HookPrograms::Scripts {
                            let folder = format!("Library/Application Scripts/{}", crate::words::PACKAGE_ID);
                            ("Script", format!("The name of a script in {folder}, in your home folder: apps from the App Store may run no others. Anything after its name is given to it. What happened comes on its standard input, as JSON."))
                        } else {
                            ("Program", "The whole path of the program, then anything it is given, in quotation marks where it has spaces. What happened is in its environment, such as LUMENNA_TITLE, and on its standard input, as JSON.".to_owned())
                        };
                        ask("Which program or script?", label, was.unwrap_or_default(), hint, false)
                    }
                    Does::Shortcut => {
                        let was = was.and_then(|action| if let HookAction::Shortcut { name } = action { Some(name.clone()) } else { None });
                        ask("Which shortcut?", "Shortcut", was.unwrap_or_default(), "Its name, as the Shortcuts app has it. What happened is its input, as JSON.".to_owned(), false)
                    }
                    Does::App => {
                        let was = was.and_then(|action| if let HookAction::App { message, .. } = action { Some(message.clone()) } else { None });
                        let app = self.app.as_ref().map_or("the app", |app| app.name.as_str());
                        let hint = format!("In {app}, choose to act when an intent of this name is received. What happened comes in its extras: event, title, project, date, and json, which holds everything.");
                        ask("What should the message be called?", "Message name", was.unwrap_or_else(message_name), hint, false)
                    }
                    Does::Operation => None,
                }
            }
            Step::Late => {
                let mins = self.was.as_ref().map_or(LATE_MINS, |was| was.late_mins);
                ask("How late may it still be done?", "At most", duration(mins), "Where this device was asleep or Lumenna was closed at the time. Later than this it is left undone.".to_owned(), false)
            }
            Step::Done => None,
        }
    }

    /// Whether a parameter of `kind` is chosen from what there is rather than typed.
    const fn chosen(kind: ParameterKind) -> bool {
        matches!(
            kind,
            ParameterKind::Task | ParameterKind::Block | ParameterKind::Series | ParameterKind::Sitting | ParameterKind::Reminder | ParameterKind::Project | ParameterKind::Template | ParameterKind::Calendar | ParameterKind::Priority | ParameterKind::Flag
        )
    }

    /// What a parameter of `kind` can be of the event itself, and how that is said.
    fn of_the_event(&self, kind: ParameterKind) -> Option<(&'static str, &'static str)> {
        let event = self.event?;
        let sits = matches!(event, Event::TaskAssigned | Event::TaskUnassigned | Event::TimerStarted | Event::TimerStopped);
        match kind {
            ParameterKind::Task if event.kind() == Kind::Task => Some(("{task}", "The task it happened to")),
            ParameterKind::Project if event.kind() == Kind::Task => Some(("{project}", "The task's project")),
            ParameterKind::Sitting if sits => Some(("{sitting}", "The sitting it happened to")),
            ParameterKind::Block | ParameterKind::Series if event.kind() == Kind::Block || sits => Some(("{block}", "The block it happened to")),
            _ => None,
        }
    }

    fn initial(&self, parameter: &AssistantParameter) -> String {
        match self.was_does() {
            Some(HookAction::Operation { id, given }) if Some(id) == self.operation.as_ref() => {
                given.iter().find(|one| one.name == parameter.name).map(|one| one.text.clone()).unwrap_or_default()
            }
            _ => String::new(),
        }
    }

    /// What its question, a pick, offers, whatever is chosen now first; none for a question that is no pick.
    ///
    /// # Errors
    ///
    /// If a listing cannot be made.
    pub fn choices(&self, snapshot: &Snapshot, now: &ZonedDateTime) -> Result<Option<Choices>> {
        let choice = |id: &str, title: &str| Choice { id: id.to_owned(), title: title.to_owned(), ..Choice::default() };
        let upper = |text: String| crate::words::capitalised(&text);
        let was = self.was.as_ref();
        let (mut choices, chosen, noun) = match self.step() {
            Step::When => {
                (Event::ALL.map(|event| choice(event.as_str(), &upper(happens(event, 0)))).to_vec(), was.map(|was| was.event.as_str().to_owned()), "event")
            }
            Step::Does => {
                let here = Does::ALL.into_iter().filter(|does| does.is_here(self.here)).map(|does| choice(does.id(), does.title())).collect();
                (here, was.map(|was| Does::of(&was.action).id().to_owned()), "action")
            }
            Step::App => {
                let was = self.was_does().and_then(|action| if let HookAction::App { package, .. } = action { Some(package.clone()) } else { None });
                (self.apps.iter().map(|app| choice(&app.package, &app.name)).collect(), was, "app")
            }
            Step::Operation => {
                let was = self.was_does().and_then(|action| if let HookAction::Operation { id, .. } = action { Some(id.clone()) } else { None });
                (operations().into_iter().map(|op| choice(&op.id, &op.sentence)).collect(), was, "action")
            }
            Step::Value(parameter) if Self::chosen(parameter.kind) => {
                let of_it = self.of_the_event(parameter.kind).map(|(value, title)| choice(value, title));
                let there = automation::choices(snapshot, parameter.kind, now)?.into_iter().map(|one| Choice { detail: one.detail, ..choice(&one.value, &one.title) });
                (of_it.into_iter().chain(there).collect(), Some(self.initial(&parameter)), "choice")
            }
            Step::More => {
                let nothing = choice(NOTHING_MORE, "Nothing else");
                let was = |p: &AssistantParameter| self.given.iter().find(|one| one.name == p.name).map(|one| shown(&p.title, &one.text));
                let more = self.parameters().into_iter().filter(|p| p.optional).map(|p| Choice { detail: was(&p), ..choice(&p.name, &p.title) });
                (std::iter::once(nothing).chain(more).collect(), None, "choice")
            }
            _ => return Ok(None),
        };
        if let Some(at) = chosen.and_then(|id| choices.iter().position(|one| one.id == id)) {
            choices[..=at].rotate_right(1);
        }
        let announcement = if choices.is_empty() { "There is nothing here to choose.".to_owned() } else { count_line(choices.len(), noun) };
        Ok(Some(Choices { announcement, notices: Vec::new(), choices }))
    }

    /// It with `answer` to its [`question`](Self::question).
    ///
    /// # Errors
    ///
    /// If the answer is not one it takes.
    pub fn answered(mut self, answer: &Answer, snapshot: &Snapshot) -> Result<Self> {
        let text = match answer {
            Answer::Text { text } => text.trim().to_owned(),
            Answer::Picked { id, .. } => id.clone(),
            Answer::Yes => return Ok(self),
        };
        let unknown = || LumennaError::new("that is not one of the choices");
        match self.step() {
            Step::When => self.event = Some(Event::read(&text).ok_or_else(unknown)?),
            Step::Ahead => {
                let mins = crate::resolve::minutes(&text)?;
                known_ahead(mins)?;
                self.ahead_mins = Some(mins);
            }
            Step::Only => {
                if self.event.is_some_and(|event| event.kind() == Kind::Task) && !text.is_empty() {
                    crate::resolve::query(snapshot, &text)?;
                }
                self.only = Some(text);
            }
            Step::Does => self.does = Some(Does::ALL.into_iter().find(|does| does.id() == text).ok_or_else(unknown)?),
            Step::App => self.app = Some(self.apps.iter().find(|app| app.package == text).cloned().ok_or_else(unknown)?),
            Step::Operation => {
                self.operation = Some(automation::operation(&text)?.id);
                // One changed keeps what it was given beside what is asked again.
                if let Some(HookAction::Operation { id, given }) = self.was_does()
                    && *id == text
                {
                    let optional: BTreeSet<String> = self.parameters().into_iter().filter(|p| p.optional).map(|p| p.name).collect();
                    self.given = given.iter().filter(|one| optional.contains(&one.name)).cloned().collect();
                }
            }
            Step::Value(parameter) => {
                known(&text)?;
                if text.is_empty() && !parameter.optional {
                    return Err(LumennaError::new(format!("type the {}", parameter.title.to_lowercase())));
                }
                let given = AutomationGiven { name: parameter.name.clone(), text };
                if named(&given.text).next().is_none()
                    && let Some(id) = &self.operation
                {
                    automation::arguments(&automation::operation(id)?, vec![given.clone()])?;
                }
                self.given.retain(|one| one.name != parameter.name);
                self.asking = None;
                if !given.text.is_empty() {
                    self.given.push(given);
                }
            }
            Step::More => {
                if text == NOTHING_MORE {
                    self.settled = true;
                } else {
                    self.asking = Some(text);
                }
            }
            Step::Text => {
                if text.is_empty() {
                    return Err(LumennaError::new("nothing was typed"));
                }
                let kept = self.text.replace(text);
                // Read as it will be, so that what is wrong with it is said while it can be put right.
                if let Err(error) = self.action().and_then(|action| Hook { action, ..self.like() }.check(snapshot).map(|_| ())) {
                    self.text = kept;
                    return Err(error);
                }
            }
            Step::Late => self.late_mins = Some(crate::resolve::minutes(&text)?),
            Step::Done => {}
        }
        Ok(self)
    }

    /// A hook that waits for the same, whatever it does.
    fn like(&self) -> Hook {
        Hook {
            id: self.was.as_ref().map_or_else(String::new, |was| was.id.clone()),
            event: self.event.unwrap_or(Event::TaskAdded),
            ahead_mins: self.ahead_mins.unwrap_or(0),
            only: self.only.clone().unwrap_or_default(),
            action: HookAction::Notify { text: String::new() },
            late_mins: self.late_mins.unwrap_or(LATE_MINS),
            on: self.was.as_ref().is_none_or(|was| was.on),
        }
    }

    fn action(&self) -> Result<HookAction> {
        let text = self.text.clone().unwrap_or_default();
        let unanswered = || LumennaError::new("the hook is not set up yet");
        Ok(match self.does.ok_or_else(unanswered)? {
            Does::Operation => HookAction::Operation { id: self.operation.clone().ok_or_else(unanswered)?, given: self.given.clone() },
            Does::Notify => HookAction::Notify { text },
            Does::Web => HookAction::Web { address: read_address(&text)? },
            Does::Program => HookAction::Program { line: read_line(&text)? },
            Does::Shortcut => HookAction::Shortcut { name: text },
            Does::App => {
                let app = self.app.clone().ok_or_else(unanswered)?;
                HookAction::App { package: app.package, name: app.name, message: text }
            }
        })
    }

    /// The hook, everything answered; its identifier empty where it is new.
    ///
    /// # Errors
    ///
    /// If something is still to be asked.
    pub fn finished(&self) -> Result<Hook> {
        Ok(Hook { action: self.action()?, ..self.like() })
    }
}

/// The operations a hook can do: those that change something, and need nothing only the moment offers.
#[must_use]
pub fn operations() -> Vec<crate::assistant::AssistantOperation> {
    automation::operations().into_iter().filter(|op| op.writes && op.parameters.iter().all(|p| p.optional || p.kind != ParameterKind::Choice)).collect()
}

/// Whether `host`, a name or an address, is somewhere only the person's own network reaches, by what it is called.
#[must_use]
pub fn is_near(host: &str) -> bool {
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            // Those a provider or a private network such as Tailscale gives out (RFC 6598) too.
            let shared = ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]);
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || shared
        }
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        Err(_) => !host.contains('.') || [".local", ".lan", ".internal", ".home.arpa"].iter().any(|end| host.ends_with(end)),
    }
}

/// Why an address anybody on the way could read what is sent to is refused.
pub const OPEN_ADDRESS: &str = "what happens is sent over https alone, but on your own network";

/// An address an event can be sent to, as typed: over https, or http on the person's own network. The host
/// asks again of the address as it reads it whole.
///
/// # Errors
///
/// If it is not one.
pub fn read_address(text: &str) -> Result<String> {
    let text = text.trim();
    let scheme = text.split_once("://").map(|(scheme, rest)| (scheme.to_lowercase(), rest));
    match scheme {
        Some((scheme, rest)) if ["http", "https"].contains(&scheme.as_str()) && !host_of(rest).is_empty() && !text.contains(char::is_whitespace) => {
            let host = host_of(rest).to_lowercase();
            // Without its port, which an IPv6 address has after its bracket.
            let host = host.find(']').map_or_else(|| host.split(':').next().unwrap_or_default(), |end| &host[..=end]);
            if scheme == "http" && !is_near(host) { Err(LumennaError::new(OPEN_ADDRESS)) } else { Ok(text.to_owned()) }
        }
        _ => Err(LumennaError::new("type a whole web address, such as https://example.com/lumenna")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &[&str]) -> Vec<String> {
        line.iter().map(|word| (*word).to_owned()).collect()
    }

    fn hook(event: Event, only: &str, action: HookAction) -> Hook {
        Hook { id: String::new(), event, ahead_mins: 10, only: only.to_owned(), action, late_mins: 5, on: true }
    }

    #[test]
    fn a_program_typed_on_a_line_reads_back_as_it_was_whatever_is_in_it() {
        assert_eq!(read_line(r#""C:\Program Files\a.exe" --name "it's {title}" '' x"#).unwrap(), words(&[r"C:\Program Files\a.exe", "--name", "it's {title}", "", "x"]));
        for line in [&["/bin/a"][..], &["/a b/c", "d e", ""], &["a", "it's", "say \"hi\""], &["a", "it's \"both\"", "'\""]] {
            assert_eq!(read_line(&write_line(&words(line))).unwrap(), words(line));
        }
        assert!(read_line("  ").is_err() && read_line("\"\" a").is_err());
        assert!(read_line("a \"b").unwrap_err().message().contains("not closed"));
    }

    #[test]
    fn what_is_filled_in_is_never_read_for_more_to_fill_in() {
        let facts = [("title", "{date} {title}".to_owned()), ("date", "2027-01-02".to_owned())];
        assert_eq!(filled("{title} on {date}, {other} {", &facts), "{date} {title} on 2027-01-02, {other} {");
    }

    #[test]
    fn a_hook_reads_as_a_sentence_which_shows_no_more_of_an_address_than_where_it_goes() {
        let web = HookAction::Web { address: "https://kim:secret@hooks.example.com/T0/secret?key=secret".to_owned() };
        assert_eq!(hook(Event::BlockUpcoming, "Focus", web).line(), "When a block is 10 minutes away, if its title has “Focus”, send it to hooks.example.com");
        let run = HookAction::Program { line: words(&[r"C:\bin\quiet.ps1", "on"]) };
        assert_eq!(Hook { on: false, ..hook(Event::DayStarted, "", run) }.line(), "When your day starts, run quiet.ps1. Turned off");
        let id = "0190a000-0000-7000-8000-000000000001".to_owned();
        let given = vec![AutomationGiven { name: automation::operation("complete_task").unwrap().parameters[0].name.clone(), text: id }];
        let line = hook(Event::TaskAdded, "#Work", HookAction::Operation { id: "complete_task".to_owned(), given }).line();
        assert_eq!(line, "When a task is added, if it matches #Work, complete a task, with the task chosen");
        for event in Event::ALL {
            let line = hook(event, "", HookAction::Notify { text: "a".to_owned() }).line();
            assert!(line.starts_with("When ") && line.ends_with(", show “a”"), "{line}");
        }
    }

    #[test]
    fn what_happened_is_never_made_part_of_a_programs_line() {
        let checked = |line: &[&str]| hook(Event::TaskAdded, "", HookAction::Program { line: words(line) }).check(&Snapshot::default());
        for line in [&["{title}"][..], &["/bin/a", "{title}"], &["bash", "-lc", "echo {title}"], &["ssh", "host", "say {block_title}"]] {
            assert!(checked(line).unwrap_err().message().contains("LUMENNA_"), "{line:?}");
        }
        assert!(checked(&["/bin/sh", "-c", "echo \"$LUMENNA_TITLE\""]).is_ok() && checked(&["awk", "{print}"]).is_ok());
    }

    #[test]
    fn an_address_anybody_could_read_on_the_way_is_refused_as_it_is_typed() {
        for near in ["http://localhost:8123/hook", "http://192.168.1.4", "http://[fe80::1]:80/a", "http://Home.LOCAL/x", "https://example.com"] {
            assert!(read_address(near).is_ok(), "{near}");
        }
        for open in ["http://example.com/hook", "http://8.8.8.8:80", "http://localhost@example.com/", "http://[2001:db8::1]/"] {
            assert_eq!(read_address(open).unwrap_err().message(), OPEN_ADDRESS, "{open}");
        }
    }

    #[test]
    fn a_hook_with_nothing_to_do_or_too_far_ahead_is_refused_however_it_is_made() {
        let snapshot = Snapshot::default();
        let notify = || HookAction::Notify { text: "Soon".to_owned() };
        let nothing = [
            hook(Event::TaskAdded, "", HookAction::Program { line: Vec::new() }),
            hook(Event::TaskAdded, "", HookAction::Program { line: words(&[" "]) }),
            hook(Event::TaskAdded, "", HookAction::Shortcut { name: String::new() }),
            Hook { ahead_mins: 0, ..hook(Event::BlockUpcoming, "", notify()) },
            Hook { ahead_mins: 50_000_000, ..hook(Event::BlockUpcoming, "", notify()) },
        ];
        for refused in nothing {
            assert!(refused.check(&snapshot).is_err(), "{refused:?}");
        }
        assert!(Hook { ahead_mins: 0, ..hook(Event::TaskAdded, "", notify()) }.check(&snapshot).is_ok());
    }

    #[test]
    fn an_address_is_whole_and_over_http() {
        assert!(read_address(" https://example.com/a ").is_ok_and(|address| address == "https://example.com/a"));
        for wrong in ["example.com", "file:///etc/passwd", "https://", "https://exa mple.com", "javascript:alert(1)"] {
            assert!(read_address(wrong).is_err(), "{wrong}");
        }
    }
}
