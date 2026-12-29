//! todo.txt, a task a line: <https://github.com/todotxt/todo.txt>, with the `key:value`s its tools
//! share (`due:`, `t:`, `rec:`, `pri:`, and `id:` with `p:` for what a task is under), and what
//! Lumenna's own export adds (`lumenna_store::export::todo_txt`).

use std::collections::BTreeMap;

use jiff::civil::Date;
use lumenna_core::custom;
use lumenna_core::id::TaskId;
use lumenna_core::model::{Due, Priority, Recurrence, Start, TzName};

use crate::found::{Found, FoundTask, Known, Odd, System, nested};
use crate::omnifocus::unread;
use crate::values::{Clock, length_of, repeating, rule_of, time_of};

/// A line, taken apart.
#[derive(Default)]
struct Line<'a> {
    done: Option<Option<Date>>,
    priority: Option<char>,
    created: Option<Date>,
    title: Vec<&'a str>,
    /// What stands at its marks, in order: '+', '@', or its key.
    more: Vec<(&'a str, &'a str)>,
    /// Lumenna's identifier, where Lumenna wrote the line.
    ours: Option<TaskId>,
}

/// `word` as something said of the task: a project, a label, or a `key:value`, which an address, a
/// time of day and "Note: this" are not.
fn more(word: &str) -> Option<(&str, &str)> {
    for mark in ["+", "@"] {
        if let Some(name) = word.strip_prefix(mark) {
            return (!name.is_empty()).then_some((mark, name));
        }
    }
    let (key, value) = word.split_once(':')?;
    let named = key.starts_with(char::is_alphabetic) && custom::read_name(key).is_ok();
    (named && !value.is_empty() && !value.starts_with(['/', '\\', ':'])).then_some((key, value))
}

/// Before the last word of a title in a line Lumenna wrote, where it would be taken for more: as no
/// name it writes can begin.
const TITLE: &str = "\\:";

/// The same in a line Lumenna wrote, where everything after the title is said of the task, by any name
/// and with any text.
fn ours_more(word: &str) -> Option<(&str, &str)> {
    if word.starts_with(TITLE) {
        return None;
    }
    more(word).or_else(|| word.split_once(':').filter(|(key, value)| !key.is_empty() && !value.is_empty() && !value.starts_with("//")))
}

/// A letter in brackets: a priority.
fn letter(word: &str) -> Option<char> {
    let letter = word.strip_prefix('(')?.strip_suffix(')')?;
    letter.chars().next().filter(|c| letter.len() == 1 && c.is_ascii_uppercase())
}

fn date(word: &str) -> Option<Date> {
    (word.len() == 10).then(|| word.parse().ok()).flatten()
}

fn taken_apart(text: &str) -> Line<'_> {
    let mut line = Line::default();
    let mut words: std::collections::VecDeque<&str> = text.split_whitespace().collect();
    let take_date = |words: &mut std::collections::VecDeque<&str>| {
        let found = words.front().and_then(|word| date(word));
        if found.is_some() {
            words.pop_front();
        }
        found
    };
    if words.front().is_some_and(|word| *word == "x") && words.len() > 1 {
        words.pop_front();
        line.done = Some(None);
    }
    line.priority = words.front().and_then(|word| letter(word));
    if line.priority.is_some() {
        words.pop_front();
    }
    let first = take_date(&mut words);
    if line.done.is_some() {
        // The day it was done comes first, and the day it was made only after it.
        line.done = Some(first);
        line.created = first.and_then(|_| take_date(&mut words));
    } else {
        line.created = first;
    }
    // Lumenna ends each line with its own identifier, and says everything after the title: what
    // stands in the title is the title's.
    line.ours = words.back().and_then(|word| word.strip_prefix("id:")).and_then(ours);
    if line.ours.is_some() {
        words.pop_back();
        while let Some(said) = words.back().and_then(|word| ours_more(word)) {
            line.more.insert(0, said);
            words.pop_back();
        }
        line.title = words.into();
        return line;
    }
    for word in words {
        match more(word) {
            Some(said) => line.more.push(said),
            None => line.title.push(word),
        }
    }
    line
}

/// `id` as one of Lumenna's: in its order of making, or worked out from another app's file.
fn ours(id: &str) -> Option<TaskId> {
    let id: uuid::Uuid = id.parse().ok()?;
    matches!(id.get_version_num(), 5 | 7).then(|| TaskId::from_uuid(id))
}

/// A name Lumenna wrote as one word, as it was.
fn unwritten(word: &str) -> String {
    let mut name = String::new();
    let mut letters = word.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '\\' => name.extend(letters.next()),
            '_' => name.push(' '),
            _ => name.push(letter),
        }
    }
    name
}

/// `rec:` as a rule: "1w" from when it is done, "+1w" from when it was due, `b` for weekdays.
fn repeat(value: &str) -> Option<Recurrence> {
    let (strict, value) = value.strip_prefix('+').map_or((false, value), |value| (true, value));
    let digits = value.find(|c: char| !c.is_ascii_digit())?;
    let every: u32 = if digits == 0 { 1 } else { value[..digits].parse().ok()? };
    let freq = match &value[digits..] {
        "d" => "FREQ=DAILY",
        "w" => "FREQ=WEEKLY",
        "m" => "FREQ=MONTHLY",
        "y" => "FREQ=YEARLY",
        "b" if every == 1 => "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
        _ => return None,
    };
    let rule = rule_of(&if every == 1 { freq.to_owned() } else { format!("{freq};INTERVAL={every}") })?;
    Some(Recurrence { from_completion: !strict, ..rule })
}

pub(crate) fn read(text: &str, clock: &Clock) -> Found {
    let mut found = Found::new(System::TodoTxt);
    let lines: Vec<Line<'_>> = text.lines().map(str::trim).filter(|line| !line.is_empty()).map(taken_apart).collect();
    let said = |line: &Line<'_>, key: &str| line.more.iter().find(|(held, _)| *held == key).map(|(_, value)| (*value).to_owned());
    // By the identifier each line gives, Lumenna's or a tool's own number.
    let ids: BTreeMap<String, usize> =
        lines.iter().enumerate().filter_map(|(at, line)| Some((line.ours.map(|id| id.to_string()).or_else(|| said(line, "id"))?, at))).collect();
    let above: Vec<Option<usize>> = lines.iter().map(|line| ids.get(&said(line, "p")?).copied()).collect();
    let is_above: std::collections::BTreeSet<usize> = above.iter().flatten().copied().collect();
    let mut parents = above.clone();
    let mut places = vec![0; lines.len()];
    for at in nested(&mut parents) {
        places[at] = found.tasks.len();
        let task = task(&mut found, &lines[at], clock, above[at].is_some(), is_above.contains(&at));
        found.tasks.push(FoundTask { parent: parents[at].map(|parent| places[parent]), ..task });
    }
    found
}

/// One line's task: `under` whether its `p:` names another, and `over` whether another's names it.
fn task(found: &mut Found, line: &Line<'_>, clock: &Clock, under: bool, over: bool) -> FoundTask {
    let name = |word: &str| if line.ours.is_some() { unwritten(word) } else { word.to_owned() };
    let mut title = line.title.join(" ");
    if line.ours.is_some() {
        // The last word, marked where it would have read as more.
        let last = title.rfind(' ').map_or(0, |at| at + 1);
        if title[last..].starts_with(TITLE) {
            title.replace_range(last..last + TITLE.len(), "");
        }
    }
    let noon = |date: Date| clock.instant(&date.to_string());
    let mut task = FoundTask {
        known: match (line.ours, line.created, line.more.iter().find(|(key, _)| *key == "id").map(|(_, id)| Known::by(id))) {
            (Some(id), ..) => Known::Ours(id),
            // A short one is as likely this file's own numbers, made anew each time.
            (None, _, Some(known @ Known::Theirs(_))) => known,
            (None, Some(date), _) => Known::NameAnd(date.to_string()),
            (None, None, _) => Known::Name,
        },
        title,
        created: line.created.and_then(noon),
        done: line.done.is_some(),
        done_at: line.done.flatten().and_then(noon),
        ..FoundTask::default()
    };
    let mut priority = line.priority;
    let (mut time, mut zone, mut section, mut rule) = (None, None, None, None);
    for (key, value) in &line.more {
        match *key {
            "+" if task.project.is_none() => task.project = found.named_project(&name(value)),
            // A task is in one project: what else it is part of is a label.
            "+" | "@" => task.labels.push(name(value)),
            "due" => match clock.day(value) {
                Some((date, at)) => {
                    task.due = Some(Due { time: at, ..Due::on(date) });
                }
                None => unread(found, &mut task, "Due", value),
            },
            "t" if *value == Start::SOMEDAY => task.start = Some(Start::Someday),
            "t" => match clock.day(value) {
                Some((date, _)) => task.start = Some(Start::On(date)),
                None => unread(found, &mut task, "Start", value),
            },
            "deadline" => match clock.day(value) {
                Some((date, _)) => task.deadline = Some(date),
                None => unread(found, &mut task, "Deadline", value),
            },
            "est" if length_of(value, false).is_some() => task.estimate_mins = length_of(value, false),
            "pri" if value.len() == 1 && value.starts_with(|c: char| c.is_ascii_alphabetic()) => priority = value.chars().next().map(|c| c.to_ascii_uppercase()),
            "rec" if repeat(value).is_some() => rule = repeat(value),
            "rrule" if rule_of(value.trim_start_matches('!')).is_some() => {
                rule = rule_of(value.trim_start_matches('!')).map(|read| Recurrence { from_completion: value.starts_with('!'), ..read });
            }
            "rec" | "rrule" => {
                task.note(&format!("Repeats: {value}"));
                found.odd(Odd::Repeat);
            }
            "time" if time_of(value).is_some() => time = time_of(value),
            "tz" if TzName::new(*value).get().is_ok() => zone = Some(TzName::new(*value)),
            "section" => section = Some(name(value)),
            "p" if under || line.ours.is_some() => {}
            "id" if over => {}
            key => task.keep(&name(key), &name(value)),
        }
    }
    task.section = section.filter(|_| !under).map(|section| found.section(&section, task.project));
    task.priority = match priority {
        Some('A') => Priority::P1,
        Some('B') => Priority::P2,
        Some('C') => Priority::P3,
        Some(other) => {
            task.keep("Priority", &other.to_string());
            Priority::P4
        }
        None => Priority::P4,
    };
    match &mut task.due {
        Some(due) => {
            due.time = time.or(due.time);
            due.timezone = zone;
        }
        None => {
            if let Some(time) = time {
                task.keep("time", &time.strftime("%H:%M").to_string());
            }
        }
    }
    if let Some(rule) = rule {
        task.due = repeating(clock, task.due.take(), rule);
    }
    task
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_said_of_a_task_is_taken_out_of_its_title() {
        for word in ["https://example.com", "10:30", "Note:", "C:\\notes", "+", "@", "bob@example.com", ":x"] {
            assert_eq!(more(word), None, "{word}");
        }
        assert_eq!(more("due:2027-01-14"), Some(("due", "2027-01-14")));
        assert_eq!(more("+Garden"), Some(("+", "Garden")));
    }

    #[test]
    fn a_name_of_several_words_is_written_as_one_and_read_back() {
        assert_eq!(unwritten("Home_Office"), "Home Office");
        assert_eq!(unwritten("a\\_b_\\\\c"), "a_b \\c");
    }
}
