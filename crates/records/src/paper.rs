//! What a day, a week, a month or longer says on paper, printed or embossed, and Print's question. The
//! paper is laid out by `lumenna-print`.
//!
//! Paper is kept and is not worked with: it says dates and not "tomorrow", and leaves out what only says
//! what can be done with a thing, and what the thing under it shows.

use jiff::civil::Date;
use lumenna_core::model::Task;
use lumenna_core::period::Period;
use lumenna_core::snapshot::Snapshot;
use serde::{Deserialize, Serialize};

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

/// What a braille timeline says before its first bar of how it is read: `beside`, whether it has bars beside
/// each other, `under`, whether one begins right under another, `between`, whether a block in it starts between its lines, and `over`, whether names run
/// over onto lines of their own.
#[must_use]
pub fn timeline_key(beside: bool, under: bool, between: bool, over: bool) -> String {
    let mut said = "Each line is half an hour. A bar of full cells after the time is a block, as long as it lasts, its name beside its first line.".to_owned();
    for (is, more) in [
        (beside, " Bars side by side are blocks in the same half hour."),
        (under, " Where one block follows right after another, the first ends in a cell without its lowest dots."),
        (between, " A time before a name is when that block starts, where it is not the line's."),
        (over, " A line with no time goes on with the names above it."),
    ] {
        if is {
            said.push_str(more);
        }
    }
    said
}

/// What a braille timeline says of a day whose bars leave no room for names in lines of `cells`: the day is a
/// list there.
#[must_use]
pub fn too_many_bars(cells: usize) -> String {
    format!("Too many blocks at once to draw in lines of {cells} cells, so this day is a list.")
}

/// What Print makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A page to print.
    Page,
    /// A braille file.
    Braille,
    /// A braille file of each day drawn to scale, a line to each half hour.
    Timeline,
}

impl Kind {
    /// Whether it is made of `period`, a day with none: only what is drawn to scale has a timeline.
    #[must_use]
    pub const fn is_of(self, period: Option<Period>) -> bool {
        !matches!(self, Self::Timeline) || matches!(period, None | Some(Period::Week))
    }

    /// What the id of a choice of it ends in.
    const fn id(self) -> &'static str {
        match self {
            Self::Page => "",
            Self::Braille => " braille",
            Self::Timeline => " timeline",
        }
    }
}

/// What Print asks: which, and whether as braille.
#[must_use]
pub fn question() -> Question {
    Question::Pick { title: "Print".to_owned(), length: None, yes: "Print".to_owned() }
}

/// What Print offers with `day` in hand: that day, its week and its month, the quarter or the year where
/// `shown` is one, what is shown first; then each as a braille file, and the day and the week as a braille timeline.
#[must_use]
pub fn choices(snapshot: &Snapshot, shown: Option<Period>, day: Date, today: Date) -> Choices {
    let mut offered = vec![None, Some(Period::Week), Some(Period::Month)];
    offered.retain(|period| *period != shown);
    offered.insert(0, shown);
    let title = |period: Option<Period>| match period {
        None => capitalised(&lumenna_core::time::day_words_long(day, today)),
        Some(period) => crate::period::title(snapshot, period, day, today),
    };
    let of = |kind: Kind| {
        let title = &title;
        offered.iter().filter(move |period| kind.is_of(**period)).map(move |period| {
            let which = period.map_or("day", Period::as_str);
            let detail = match kind {
                Kind::Page => which,
                Kind::Braille => "a braille file, to emboss",
                Kind::Timeline => "a braille timeline, to emboss",
            };
            Choice { id: format!("{which}{}", kind.id()), title: title(*period), detail: Some(detail.to_owned()), ..Choice::default() }
        })
    };
    let choices: Vec<Choice> = [Kind::Page, Kind::Braille, Kind::Timeline].into_iter().flat_map(of).collect();
    Choices { announcement: crate::words::count_line(choices.len(), "choice"), notices: Vec::new(), choices }
}

/// What the choice `id` of [`choices`] is: the period, none for a day, and what is made of it.
#[must_use]
pub fn chosen(id: &str) -> Option<(Option<Period>, Kind)> {
    let (which, kind) = [Kind::Braille, Kind::Timeline].into_iter().find_map(|kind| Some((id.strip_suffix(kind.id())?, kind))).unwrap_or((id, Kind::Page));
    let period = if which == "day" { None } else { Some(Period::read(which)?) };
    kind.is_of(period).then_some((period, kind))
}

/// The name of the file: "Lumenna 2026-12-31.html", "Lumenna December 2026.brf", "Lumenna 2026-12-31 timeline.brf".
#[must_use]
pub fn file_name(snapshot: &Snapshot, period: Option<Period>, day: Date, kind: Kind) -> String {
    let first = period.map_or(day, |period| period.first(day, snapshot.settings.week_start));
    let of = match period {
        None => day.to_string(),
        Some(Period::Week) => format!("week of {first}"),
        Some(Period::Month) => format!("{} {}", lumenna_core::time::month_words(first), first.year()),
        Some(Period::Quarter) => format!("{} to {} {}", lumenna_core::time::month_words(first), lumenna_core::time::month_words(first.saturating_add(jiff::Span::new().months(2))), first.year()),
        Some(Period::Year) => first.year().to_string(),
    };
    let ends = match kind {
        Kind::Page => ".html",
        Kind::Braille => ".brf",
        Kind::Timeline => " timeline.brf",
    };
    format!("Lumenna {of}{ends}")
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
