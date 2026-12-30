//! Any CSV: its columns matched to Lumenna's fields by the names people and apps give them, and by the
//! person for the rest, one question at a time.

use std::collections::BTreeMap;

use jiff::civil::Date;
use lumenna_core::custom;
use lumenna_core::model::{Due, Priority, Start};

use crate::found::{Found, FoundTask, Known, Odd, System, nested};
use crate::omnifocus::unread;
use crate::table::Table;
use crate::values::{Clock, Order, above_high, labels_of, length_of, order_of, priority_of, repeat_of, repeating, yes};
use crate::{Refusal, stem};

/// What a column of a CSV is taken for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    /// The task's title.
    Title,
    /// Its notes, as may be more than one column.
    Notes,
    /// Its project, by name.
    Project,
    /// The project that is inside.
    Folder,
    /// Its section.
    Section,
    /// Its labels, as may be more than one column.
    Labels,
    /// Its priority.
    Priority,
    /// Whether it is flagged or starred.
    Flagged,
    /// When it starts.
    Start,
    /// When it is due.
    Due,
    /// The time of day it is due.
    Time,
    /// Its deadline.
    Deadline,
    /// How it repeats.
    Repeat,
    /// How long it takes, in minutes where only a number is given.
    Length,
    /// The same, in hours.
    Hours,
    /// Whether it is done, or how it stands.
    Status,
    /// When it was done.
    Completed,
    /// When it was made.
    Created,
    /// The task it is under, by its title or its identifier.
    Parent,
    /// Its identifier.
    Id,
    /// A custom field named as the column.
    Own,
    /// Nothing: the column is left out.
    Leave,
}

impl Field {
    /// Every one, with the word a choice names it by, in the order they are offered in.
    pub const ALL: [(Self, &'static str); 22] = [
        (Self::Title, "title"),
        (Self::Notes, "notes"),
        (Self::Project, "project"),
        (Self::Folder, "folder"),
        (Self::Section, "section"),
        (Self::Labels, "labels"),
        (Self::Priority, "priority"),
        (Self::Flagged, "flagged"),
        (Self::Start, "start"),
        (Self::Due, "due"),
        (Self::Time, "time"),
        (Self::Deadline, "deadline"),
        (Self::Repeat, "repeat"),
        (Self::Length, "length"),
        (Self::Hours, "hours"),
        (Self::Status, "status"),
        (Self::Completed, "completed"),
        (Self::Created, "created"),
        (Self::Parent, "parent"),
        (Self::Id, "id"),
        (Self::Own, "own"),
        (Self::Leave, "leave"),
    ];

    /// The word a choice names it by.
    #[must_use]
    pub fn word(self) -> &'static str {
        Self::ALL.iter().find(|(field, _)| *field == self).map_or("", |(_, word)| word)
    }

    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, name)| name.eq_ignore_ascii_case(word.trim())).map(|(field, _)| *field)
    }

    /// Whether several columns may be it.
    const fn shared(self) -> bool {
        matches!(self, Self::Notes | Self::Labels | Self::Own | Self::Leave)
    }

    /// The field a column called `name` is, where that is one of the usual names for it.
    fn called(name: &str) -> Option<Self> {
        let name: String = name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
        Some(match name.as_str() {
            "title" | "task" | "name" | "taskname" | "tasktitle" | "summary" | "subject" | "todo" | "item" | "action" => Self::Title,
            "notes" | "note" | "details" | "comment" | "comments" | "body" | "description" | "content" | "memo" | "tasknotes" | "annotations" => Self::Notes,
            "project" | "projects" | "projectname" | "list" | "listname" | "tasklist" => Self::Project,
            "folder" | "foldername" | "area" => Self::Folder,
            "section" | "sectionname" | "heading" => Self::Section,
            "labels" | "label" | "tags" | "tag" | "context" | "contexts" | "category" | "categories" => Self::Labels,
            "priority" | "importance" | "prio" => Self::Priority,
            "flagged" | "flag" | "starred" | "star" => Self::Flagged,
            "start" | "startdate" | "starton" | "startson" | "defer" | "deferdate" | "deferuntil" | "begin" | "begindate" | "scheduled" | "scheduleddate" => Self::Start,
            "due" | "duedate" | "dueon" | "dueby" | "dueat" | "date" | "duedatetime" => Self::Due,
            "duetime" | "time" => Self::Time,
            "deadline" => Self::Deadline,
            "repeat" | "repeats" | "repetition" | "recurrence" | "recurring" | "recur" | "frequency" | "rrule" => Self::Repeat,
            "duration" | "length" | "estimate" | "estimatedduration" | "estimatedtime" | "timeestimate" | "estimatedminutes" | "minutes" | "durationminutes" => Self::Length,
            "hours" | "estimatedhours" | "durationhours" => Self::Hours,
            "status" | "state" | "done" | "complete" | "completed" | "iscompleted" | "iscomplete" | "isdone" | "finished" => Self::Status,
            "completedat" | "completedon" | "completeddate" | "completiondate" | "completedtime" | "datecompleted" | "donedate" | "dateddone" | "finishedat" | "finishedon" => {
                Self::Completed
            }
            "created" | "createdat" | "createdon" | "createddate" | "creationdate" | "createdtime" | "datecreated" | "added" | "dateadded" | "addedon" => Self::Created,
            "parent" | "parenttask" | "parentid" | "parenttaskid" | "subtaskof" => Self::Parent,
            "id" | "taskid" | "uuid" | "guid" | "identifier" | "uid" => Self::Id,
            _ => return None,
        })
    }
}

/// What has to be asked of the person before a CSV can be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asks {
    /// Which column says what the task is, of these, each with an example of what it holds.
    Title(Vec<(String, String)>),
    /// What a column is.
    Column {
        /// Its name.
        name: String,
        /// Something it holds.
        example: String,
        /// What it may be, the likeliest first.
        fields: Vec<Field>,
        /// The columns still to be asked of after it, each with an example.
        rest: Vec<(String, String)>,
    },
    /// Which way round a date in numbers is.
    Order {
        /// One that could be two days.
        example: String,
        /// What it is with the day first.
        day_first: Date,
        /// What it is with the month first.
        month_first: Date,
    },
}

/// The answer that takes a CSV's dates as the day, then the month.
pub const DAY_FIRST: &str = "day-first";
/// The answer that takes them as the month, then the day.
pub const MONTH_FIRST: &str = "month-first";
/// What stands for every column not answered for, in an answer: "*=own".
pub const THE_REST: &str = "*";

/// Whether `row` reads as a CSV's header without being told it is one: it names the task and something
/// more of it.
pub(crate) fn is_header(row: &[String]) -> bool {
    let fields: Vec<Field> = row.iter().filter_map(|name| Field::called(name)).collect();
    fields.len() > 1 && fields.contains(&Field::Title)
}

/// What each column of `table` is, by its name and by `answers`, each "<column>=<field>"; or what to
/// ask next.
fn matched(table: &Table, answers: &[String]) -> Result<Result<Vec<Field>, Asks>, Refusal> {
    let mut fields: Vec<Option<Field>> = vec![None; table.header.len()];
    let mut rest = None;
    for answer in answers.iter().filter(|answer| ![DAY_FIRST, MONTH_FIRST].contains(&answer.as_str())) {
        let words = || Field::ALL.iter().map(|(_, word)| *word).collect::<Vec<_>>().join(", ");
        let (name, word) = answer.rsplit_once('=').ok_or_else(|| Refusal::new(format!("'{answer}' does not say what a column is: write the column, = and one of {}", words())))?;
        let field = Field::from_word(word).ok_or_else(|| Refusal::new(format!("'{word}' is not something a column can be: it is one of {}", words())))?;
        if name.trim() == THE_REST {
            if !field.shared() {
                return Err(Refusal::new(format!("only one of its columns can be the {}, so not every one left", field.word())));
            }
            rest = Some(field);
            continue;
        }
        let at = table.column(name.trim()).ok_or_else(|| Refusal::new(format!("it has no column called '{}': it has {}", name.trim(), table.header.join(", "))))?;
        if !field.shared() && fields.contains(&Some(field)) {
            return Err(Refusal::new(format!("two of its columns cannot both be the {}", field.word())));
        }
        fields[at] = Some(field);
    }
    for (at, name) in table.header.iter().enumerate() {
        let field = Field::called(name).filter(|field| field.shared() || !fields.contains(&Some(*field)));
        fields[at] = fields[at].or(field);
    }
    let example = |at: usize| table.rows.iter().map(|row| row[at].trim()).find(|text| !text.is_empty());
    // What a task is may be called its description, where nothing else is.
    if !fields.contains(&Some(Field::Title)) {
        let described = table.header.iter().position(|name| ["description", "content"].iter().any(|usual| name.eq_ignore_ascii_case(usual)));
        match described.filter(|at| fields[*at] == Some(Field::Notes) && !answers.iter().any(|answer| answer.starts_with(&table.header[*at]))) {
            Some(at) => fields[at] = Some(Field::Title),
            None => {
                let mut columns: Vec<(bool, String, String)> = (0..table.header.len())
                    .filter(|at| fields[*at].is_none())
                    .filter_map(|at| Some((!in_words(table, at), table.header[at].clone(), example(at)?.to_owned())))
                    .collect();
                // The likeliest first, else in the file's order.
                columns.sort_by_key(|(other, ..)| *other);
                if columns.is_empty() {
                    return Err(Refusal::new("none of its columns says what a task is called"));
                }
                return Ok(Err(Asks::Title(columns.into_iter().map(|(_, name, example)| (name, example)).collect())));
            }
        }
    }
    // One with nothing in it needs no matching.
    let asked: Vec<usize> = (0..fields.len()).filter(|at| fields[*at].is_none() && example(*at).is_some()).collect();
    if let (Some(at), None) = (asked.first(), rest) {
        return Ok(Err(Asks::Column {
            name: table.header[*at].clone(),
            example: example(*at).unwrap_or_default().to_owned(),
            fields: offered(table, *at, &fields),
            rest: asked[1..].iter().map(|at| (table.header[*at].clone(), example(*at).unwrap_or_default().to_owned())).collect(),
        }));
    }
    Ok(Ok(fields.into_iter().map(|field| field.or(rest).unwrap_or(Field::Leave)).collect()))
}

/// Whether the column `at` is mostly words, as a title is, and not dates or numbers.
fn in_words(table: &Table, at: usize) -> bool {
    let (mut words, mut all) = (0, 0);
    for text in table.rows.iter().map(|row| row[at].trim()).filter(|text| !text.is_empty()) {
        all += 1;
        words += usize::from(text.contains(' ') && text.contains(char::is_alphabetic));
    }
    words * 2 > all
}

/// What the column `at` may be, the likeliest first, less what other columns are.
fn offered(table: &Table, at: usize, fields: &[Option<Field>]) -> Vec<Field> {
    let held: Vec<&str> = table.rows.iter().map(|row| row[at].trim()).filter(|text| !text.is_empty()).collect();
    let free = |field: Field| field.shared() || !fields.contains(&Some(field));
    let dated = |text: &&str| order_of(text).is_some() || (text.starts_with(|c: char| c.is_ascii_digit()) && text.contains(['-', '/']));
    let likely = if held.iter().all(dated) {
        [Field::Due, Field::Start].into_iter().find(|field| free(*field))
    } else if held.iter().all(|text| priority_of(text, false).is_some() && !text.starts_with(|c: char| c.is_ascii_digit())) {
        Some(Field::Priority).filter(|field| free(*field))
    } else if held.iter().any(|text| text.contains('\n') || text.chars().count() > custom::TEXT_MAX) || custom::read_name(&table.header[at]).is_err() {
        Some(Field::Notes)
    } else {
        None
    };
    let mut all = vec![likely.unwrap_or(Field::Own)];
    // Its own field next, then the rest as they are listed, leaving it out last.
    let rest = std::iter::once(Field::Own).chain(Field::ALL.iter().map(|(field, _)| *field));
    for field in rest {
        // A title is asked for by itself, and the last two are only the names' to say.
        if free(field) && !all.contains(&field) && !matches!(field, Field::Title | Field::Id | Field::Flagged) {
            all.push(field);
        }
    }
    all
}

/// Which way round this file's dates are, by those that can be only one; or one to ask about.
fn day_first(table: &Table, fields: &[Field], clock: &Clock, answers: &[String]) -> Result<Option<bool>, Asks> {
    if let Some(answer) = answers.iter().rev().find(|answer| [DAY_FIRST, MONTH_FIRST].contains(&answer.as_str())) {
        return Ok(Some(answer == DAY_FIRST));
    }
    let dates = |at: &usize| matches!(fields[*at], Field::Start | Field::Due | Field::Deadline | Field::Completed | Field::Created | Field::Status);
    let (mut day, mut month, mut either) = (false, false, None);
    for at in (0..fields.len()).filter(dates) {
        for text in table.rows.iter().map(|row| row[at].trim()) {
            match order_of(text) {
                Some(Order::Day) => day = true,
                Some(Order::Month) => month = true,
                Some(Order::Either) => either = either.or(Some(text)),
                Some(Order::Same) | None => {}
            }
        }
    }
    let read = |example: &str, day_first: bool| Clock { day_first: Some(day_first), ..clock.clone() }.day(example).map(|(date, _)| date);
    match (either, day, month) {
        (None, ..) => Ok(None),
        (_, true, false) => Ok(Some(true)),
        (_, false, true) => Ok(Some(false)),
        // Nothing says, or some say one and some the other.
        (Some(example), ..) => match (read(example, true), read(example, false)) {
            (Some(day_first), Some(month_first)) => Err(Asks::Order { example: example.to_owned(), day_first, month_first }),
            _ => Ok(None),
        },
    }
}

/// How a status says a task stands.
enum Stands {
    Open,
    Done,
    /// Over, and not by being done.
    Dropped,
    /// Something between.
    Between,
}

fn stands(text: &str) -> Stands {
    let word: String = text.chars().filter(|c| c.is_alphanumeric() || *c == '%').flat_map(char::to_lowercase).collect();
    match word.as_str() {
        "done" | "completed" | "complete" | "finished" | "closed" | "resolved" | "archived" | "100%" => Stands::Done,
        "cancelled" | "canceled" | "dropped" | "wontdo" | "abandoned" => Stands::Dropped,
        "" | "todo" | "open" | "notstarted" | "new" | "pending" | "active" | "incomplete" | "notdone" | "needsaction" | "backlog" | "0%" => Stands::Open,
        _ => match yes(text) {
            Some(true) => Stands::Done,
            Some(false) => Stands::Open,
            None => Stands::Between,
        },
    }
}

/// Reads `table`, the file `path` that `system` wrote, its columns as `answers` say what those its names
/// do not.
pub(crate) fn read(system: System, path: &str, table: &Table, clock: &Clock, answers: &[String]) -> Result<Result<Found, Asks>, Refusal> {
    let fields = match matched(table, answers)? {
        Ok(fields) => fields,
        Err(asks) => return Ok(Err(asks)),
    };
    let day_first = match day_first(table, &fields, clock, answers) {
        Ok(day_first) => day_first,
        Err(asks) => return Ok(Err(asks)),
    };
    let clock = Clock { day_first, ..clock.clone() };
    let column = |field: Field| fields.iter().position(|held| *held == field);
    let of = |row: &[String], field: Field| column(field).map_or(String::new(), |at| row[at].trim().to_owned());
    let four = table.rows.iter().any(|row| above_high(&of(row, Field::Priority)));

    let mut found = Found::new(system);
    // Where a file names no projects, it is one.
    let whole = (column(Field::Project).is_none() && column(Field::Folder).is_none()).then(|| found.named_project(stem(path))).flatten();

    let (mut by_id, mut by_title) = (BTreeMap::new(), BTreeMap::new());
    for (at, row) in table.rows.iter().enumerate() {
        by_id.entry(of(row, Field::Id)).or_insert(at);
        by_title.entry(of(row, Field::Title).to_lowercase()).or_insert(at);
    }
    let named = |name: &str| if name.is_empty() { None } else { by_id.get(name).or_else(|| by_title.get(&name.to_lowercase())).copied() };
    let above: Vec<Option<usize>> = table.rows.iter().map(|row| named(&of(row, Field::Parent))).collect();
    let mut parents = above.clone();
    let mut places = vec![0; table.rows.len()];
    for at in nested(&mut parents) {
        places[at] = found.tasks.len();
        let row = &table.rows[at];
        let text = |field: Field| of(row, field);
        let mut task = FoundTask { title: text(Field::Title), parent: parents[at].map(|parent| places[parent]), ..FoundTask::default() };
        let folder = found.named_project(&text(Field::Folder));
        task.project = match text(Field::Project) {
            name if name.is_empty() => folder.or(whole),
            name if folder.is_some() => Some(found.project(&name, folder)),
            name => found.named_project(&name),
        };
        if task.parent.is_none() && !text(Field::Section).is_empty() {
            task.section = Some(found.section(&text(Field::Section), task.project));
        }
        task.known = Known::by(&text(Field::Id));
        for (at, field) in fields.iter().enumerate() {
            let text = row[at].trim();
            match field {
                Field::Notes => task.note(text),
                Field::Labels => task.labels.extend(labels_of(text)),
                Field::Own => task.keep(&table.header[at], text),
                _ => {}
            }
        }
        if above[at].is_none() {
            task.keep("Parent", &text(Field::Parent));
        }
        ranked(&mut task, &text(Field::Priority), four, &text(Field::Flagged));
        when(&mut found, &mut task, &text, &clock);
        let (length, hours) = (text(Field::Length), text(Field::Hours));
        task.estimate_mins = length_of(&length, false).or_else(|| length_of(&hours, true));
        if task.estimate_mins.is_none() && !matches!(length.as_str(), "0" | "0m") {
            task.keep("Duration", if length.is_empty() { &hours } else { &length });
        }
        finished(&mut task, &text(Field::Status), &text(Field::Completed), &clock);
        task.created = clock.instant(&text(Field::Created));
        if task.created.is_none() {
            unread(&mut found, &mut task, "Created", &text(Field::Created));
        }
        found.tasks.push(task);
    }
    Ok(Ok(found))
}

/// Its priority, by a name, a letter from A, or a number from 1, which is the highest.
fn ranked(task: &mut FoundTask, text: &str, four: bool, flagged: &str) {
    match priority_of(text, four) {
        Some(priority) => task.priority = priority,
        None => match text.trim_matches(['(', ')']) {
            "1" | "A" | "a" => task.priority = Priority::P1,
            "2" | "B" | "b" => task.priority = Priority::P2,
            "3" | "C" | "c" => task.priority = Priority::P3,
            "4" | "D" | "d" => task.priority = Priority::P4,
            _ => task.keep("Priority", text),
        },
    }
    if yes(flagged) == Some(true) && task.priority == Priority::P4 {
        task.priority = Priority::P1;
    }
}

/// When it starts, is due and must be done, and how it repeats.
fn when(found: &mut Found, task: &mut FoundTask, text: &impl Fn(Field) -> String, clock: &Clock) {
    let start = text(Field::Start);
    if start.eq_ignore_ascii_case(Start::SOMEDAY) {
        task.start = Some(Start::Someday);
    } else if let Some((day, time)) = clock.day(&start) {
        task.start = Some(Start::On(day));
        if time.is_some() {
            found.odd(Odd::StartTime);
        }
    } else {
        unread(found, task, "Start", &start);
    }
    let due = text(Field::Due);
    // In numbers first: only the file's own order says which day "3/4/2026" is.
    match clock.day(&due).map(|(date, time)| (Due { time, ..Due::on(date) }, false)).or_else(|| order_of(&due).is_none().then(|| clock.due(&due)).flatten()) {
        Some((read, no_year)) => {
            task.due = Some(read);
            if no_year {
                found.odd(Odd::NoYear);
            }
        }
        None => unread(found, task, "Due", &due),
    }
    let time = text(Field::Time);
    if !time.is_empty() {
        match (&mut task.due, crate::values::time_of(&time)) {
            (Some(due), Some(time)) => due.time = Some(time),
            _ => task.keep("Time", &time),
        }
    }
    let deadline = text(Field::Deadline);
    match clock.day(&deadline) {
        Some((day, time)) => {
            task.deadline = Some(day);
            if time.is_some() {
                found.odd(Odd::DeadlineTime);
            }
        }
        None => unread(found, task, "Deadline", &deadline),
    }
    let repeat = text(Field::Repeat);
    if !matches!(repeat.to_lowercase().as_str(), "" | "none" | "never" | "no" | "false") {
        match repeat_of(&repeat).and_then(|rule| repeating(clock, task.due.clone(), rule)) {
            Some(due) => task.due = Some(due),
            None => {
                task.note(&format!("Repeats: {repeat}"));
                found.odd(Odd::Repeat);
            }
        }
    }
}

/// Whether it is done, by its status, or by saying when.
fn finished(task: &mut FoundTask, status: &str, completed: &str, clock: &Clock) {
    task.done_at = clock.instant(completed).or_else(|| clock.instant(status));
    task.done = task.done_at.is_some();
    match stands(status) {
        _ if clock.instant(status).is_some() => {}
        Stands::Open => {}
        Stands::Done => task.done = true,
        Stands::Dropped => {
            task.done = true;
            task.keep("Status", status);
        }
        Stands::Between => task.keep("Status", status),
    }
    if !completed.is_empty() && task.done_at.is_none() {
        task.done |= yes(completed) == Some(true);
        if yes(completed).is_none() {
            task.keep("Completed", completed);
        }
    }
}
