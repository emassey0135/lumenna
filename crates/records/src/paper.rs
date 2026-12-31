//! What a day, a week, a month or longer says on paper, printed or embossed, and Print's question. The
//! paper is laid out by `lumenna-print`.
//!
//! Paper is kept and is not worked with: it says dates and not "tomorrow", and leaves out what only says
//! what can be done with a thing, and what the thing under it shows.

use jiff::civil::Date;
use lumenna_core::model::Task;
use lumenna_core::period::Period;
use lumenna_core::snapshot::Snapshot;

use crate::actions::{Choice, Choices, Question};
use crate::types::{PlanAssignment, PlanBlock};
use crate::words::{at_place, capitalised, duration};

/// What of a block goes after its times and title: which of its days it is, where it is and how long it
/// takes to get there, and whose it is.
#[must_use]
pub fn block_details(block: &PlanBlock) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(days) = block.days {
        parts.extend((days > 1).then(|| format!("day {} of {days}", block.day.unwrap_or(1))));
        parts.extend((block.duration_mins > 0).then(|| duration(block.duration_mins)));
    }
    parts.extend(block.location.as_deref().map(at_place));
    parts.extend(block.travel_mins.map(|mins| format!("{} to get there", duration(mins))));
    parts.extend(block.calendar.as_ref().map(|calendar| format!("from {calendar}")));
    parts
}

/// Said of what is done.
pub const DONE: &str = "done";

/// What of a sitting goes after its task's title: how long it is for, or what came of it, and whether
/// the task is done.
#[must_use]
pub fn sitting_details(sitting: &PlanAssignment, done: bool) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    parts.extend(sitting.planned_mins.map(duration));
    if done {
        parts.push(DONE.to_owned());
    } else if sitting.status != "planned" {
        parts.push(sitting.status.clone());
    }
    parts
}

/// What of a task goes after its title on `day`: why it is on that day, how much it matters and what
/// it is of. `time` says a time of day.
#[must_use]
pub fn task_details(snapshot: &Snapshot, task: &Task, day: Date, time: &dyn Fn(&str) -> String) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(due) = task.due.as_ref().filter(|due| due.date == day) {
        parts.push(due.time.map_or_else(|| "due".to_owned(), |at| format!("due at {}", time(&crate::words::time_text(at)))));
    } else if lumenna_core::when::done_by(task) == Some(day) {
        parts.push("deadline".to_owned());
    } else {
        parts.push("starts".to_owned());
    }
    if task.priority != lumenna_core::model::Priority::P4 {
        parts.push(format!("priority {}", task.priority.as_u8()));
    }
    let project = snapshot.projects.get(&task.project_id).filter(|project| !project.is_inbox);
    parts.extend(project.map(|project| project.name.clone()));
    parts
}

/// What a day with nothing on it says.
#[must_use]
pub const fn nothing() -> &'static str {
    "Nothing planned"
}

/// What a month in braille says of the cell after a date.
#[must_use]
pub const fn marked_days() -> &'static str {
    "A full cell after a date marks a day with something on it."
}

/// What Print asks: which, and whether as braille.
#[must_use]
pub fn question() -> Question {
    Question::Pick { title: "Print".to_owned(), length: None, yes: "Print".to_owned() }
}

/// What a choice of Print's ends in where it is made as braille.
const BRAILLE: &str = "braille";

/// What Print offers with `day` in hand: that day, its week and its month, the quarter or the year where
/// `shown` is one, what is shown first; then each as a braille file.
#[must_use]
pub fn choices(snapshot: &Snapshot, shown: Option<Period>, day: Date, today: Date) -> Choices {
    let mut offered = vec![None, Some(Period::Week), Some(Period::Month)];
    offered.retain(|period| *period != shown);
    offered.insert(0, shown);
    let title = |period: Option<Period>| match period {
        None => capitalised(&lumenna_core::time::day_words_long(day, today)),
        Some(period) => crate::period::title(snapshot, period, day, today),
    };
    let of = |braille: bool| {
        let title = &title;
        offered.iter().map(move |period| Choice {
            id: format!("{}{}", period.map_or("day", Period::as_str), if braille { format!(" {BRAILLE}") } else { String::new() }),
            title: title(*period),
            detail: Some(if braille { "a braille file, to emboss".to_owned() } else { period.map_or("day", Period::as_str).to_owned() }),
            ..Choice::default()
        })
    };
    let choices: Vec<Choice> = of(false).chain(of(true)).collect();
    Choices { announcement: crate::words::count_line(choices.len(), "choice"), notices: Vec::new(), choices }
}

/// What the choice `id` of [`choices`] is: the period, none for a day, and whether as braille.
#[must_use]
pub fn chosen(id: &str) -> Option<(Option<Period>, bool)> {
    let (which, braille) = match id.split_once(' ') {
        None => (id, false),
        Some((which, how)) if how == BRAILLE => (which, true),
        Some(_) => return None,
    };
    if which == "day" { Some((None, braille)) } else { Period::read(which).map(|period| (Some(period), braille)) }
}

/// The name of the file: "Lumenna 2026-12-31.html", "Lumenna December 2026.brf".
#[must_use]
pub fn file_name(snapshot: &Snapshot, period: Option<Period>, day: Date, braille: bool) -> String {
    let first = period.map_or(day, |period| period.first(day, snapshot.settings.week_start));
    let of = match period {
        None => day.to_string(),
        Some(Period::Week) => format!("week of {first}"),
        Some(Period::Month) => format!("{} {}", lumenna_core::time::month_words(first), first.year()),
        Some(Period::Quarter) => format!("{} to {} {}", lumenna_core::time::month_words(first), lumenna_core::time::month_words(first.saturating_add(jiff::Span::new().months(2))), first.year()),
        Some(Period::Year) => first.year().to_string(),
    };
    format!("Lumenna {of}.{}", if braille { "brf" } else { "html" })
}

/// What is said of a page once it is saved, where nothing here prints it.
#[must_use]
pub const fn to_print() -> &'static str {
    "a page to print from a browser"
}

/// What is said of a braille file once it is saved: how many pages it has, and how many characters are
/// question marks in it.
#[must_use]
pub fn embossed(pages: usize, unknown: usize) -> Vec<String> {
    let pages = crate::words::count_line(pages, "braille page");
    let unknown = match unknown {
        0 => None,
        1 => Some("one character without braille here left as a question mark".to_owned()),
        n => Some(format!("{n} characters without braille here left as question marks")),
    };
    std::iter::once(pages).chain(unknown).collect()
}

/// What is said once a file is made, which the shell then asks where to keep: "Made Lumenna 2026-12-31.brf, 2 braille pages".
#[must_use]
pub fn saved(name: &str, details: &[String]) -> String {
    std::iter::once(format!("Made {name}")).chain(details.iter().cloned()).collect::<Vec<_>>().join(", ")
}
