//! Tasks as todo.txt, a line each, <https://github.com/todotxt/todo.txt>, for any of its tools.
//!
//! `lumenna-import` reads it back (`todotxt.rs` there, tested against this in `lumenna-host`): what
//! only Lumenna has is a `key:value`, which the format leaves to whoever writes it. A space in a name
//! is `_`, and a `_` in one `\_`; the task's identifier ends the line, and says it is one of these.

use jiff::ZonedDateTime;
use jiff::civil::Date;
use lumenna_core::model::{Due, Priority, Start, Task};
use lumenna_core::snapshot::Snapshot;

use super::text::Outline;

/// A name as one word.
fn word(name: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    name.replace('\\', "\\\\").replace('_', "\\_").replace(' ', "_")
}

/// A field's text as one word, never read as the rest of a web address.
fn text(field: &str) -> String {
    let text = word(field);
    if text.starts_with("//") { format!("\\{text}") } else { text }
}

/// The keys that say something of the task itself, here and to the tools that share them.
const KEYS: [&str; 12] = ["due", "time", "tz", "rec", "rrule", "t", "deadline", "est", "pri", "section", "p", "id"];

/// A field's name as a key, marked where it is one of those.
fn key(name: &str) -> String {
    let key = word(name).replace(':', "");
    if KEYS.contains(&key.as_str()) { format!("\\{key}") } else { key }
}

/// Whether a word at the end of a title would read as something said of the task: a web address would
/// not, and stays one other tools open.
fn reads_as_more(word: &str) -> bool {
    word.starts_with(['+', '@', '\\']) || word.split_once(':').is_some_and(|(key, value)| !key.is_empty() && !value.is_empty() && !value.starts_with("//"))
}

/// How `due` repeats: `rec:1w` from when it is done, `rec:+1w` from when it was due, as most tools
/// that repeat have it, or the whole rule where that cannot say it.
fn repeats(due: &Due) -> Option<String> {
    let recurrence = due.recurrence.as_ref()?;
    let (mut unit, mut every, mut simple) = (None, "1", true);
    for part in recurrence.rrule.split(';') {
        match part.split_once('=') {
            Some(("FREQ", "DAILY")) => unit = Some('d'),
            Some(("FREQ", "WEEKLY")) => unit = Some('w'),
            Some(("FREQ", "MONTHLY")) => unit = Some('m'),
            Some(("FREQ", "YEARLY")) => unit = Some('y'),
            Some(("INTERVAL", times)) => every = times,
            _ => simple = false,
        }
    }
    Some(match unit.filter(|_| simple) {
        Some(unit) => format!("rec:{}{every}{unit}", if recurrence.from_completion { "" } else { "+" }),
        None => format!("rrule:{}{}", if recurrence.from_completion { "!" } else { "" }, recurrence.rrule),
    })
}

/// The present state's tasks as todo.txt, those done among them.
#[must_use]
pub fn todo_txt(snapshot: &Snapshot, now: &ZonedDateTime) -> String {
    let outline = Outline::new(snapshot);
    let on = |at: jiff::Timestamp| -> Date { at.to_zoned_datetime(now.time_zone().clone()).date() };
    let mut out = String::new();
    for (project, _) in &outline.projects {
        for (section, task, depth) in outline.ordered(project.id) {
            let done = outline.facts.is_completed(task);
            let priority = match task.priority {
                Priority::P1 => Some('A'),
                Priority::P2 => Some('B'),
                Priority::P3 => Some('C'),
                Priority::P4 => None,
            };
            let mut words: Vec<String> = Vec::new();
            if done {
                let when = outline.facts.completions_of(task.id).iter().map(|completion| completion.completed_at).max();
                words.extend(["x".to_owned(), on(when.unwrap_or(task.created_at)).to_string()]);
            } else {
                words.extend(priority.map(|letter| format!("({letter})")));
            }
            words.push(on(task.created_at).to_string());
            words.push(title(task));
            if !project.is_inbox {
                words.push(format!("+{}", word(&project.name)));
            }
            words.extend(outline.label_names(task).iter().map(|label| format!("@{}", word(label))));
            if let Some(due) = &task.due {
                words.push(format!("due:{}", due.date));
                words.extend(due.time.map(|time| format!("time:{}", lumenna_core::time::time_text(time))));
                words.extend(due.timezone.as_ref().map(|zone| format!("tz:{zone}")));
                words.extend(repeats(due).filter(|_| !done));
            }
            words.extend(task.start.map(|start| match start {
                Start::On(date) => format!("t:{date}"),
                Start::Someday => format!("t:{}", Start::SOMEDAY),
            }));
            words.extend(task.deadline.map(|date| format!("deadline:{date}")));
            words.extend(task.estimate_mins.map(|minutes| format!("est:{minutes}m")));
            words.extend(priority.filter(|_| done).map(|letter| format!("pri:{letter}")));
            words.extend(section.filter(|_| depth == 0).map(|section| format!("section:{}", word(&section.name))));
            words.extend(task.custom.iter().map(|field| format!("{}:{}", key(&field.name), text(&field.text))));
            if depth > 0 {
                words.extend(task.parent_id.map(|parent| format!("p:{parent}")));
            }
            words.push(format!("id:{}", task.id));
            out.push_str(&words.join(" "));
            out.push('\n');
        }
    }
    out
}

/// The title on one line, its last word marked where it would read as more than the title.
fn title(task: &Task) -> String {
    let mut words: Vec<&str> = task.title.split_whitespace().collect();
    let last = words.pop().unwrap_or_default();
    let marked = if reads_as_more(last) { format!("\\:{last}") } else { last.to_owned() };
    words.push(&marked);
    words.join(" ")
}
