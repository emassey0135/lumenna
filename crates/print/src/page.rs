//! What is on the paper, before it is laid out.

use jiff::ZonedDateTime;
use jiff::civil::Date;
use lumenna_app::speech::{Clock, English, Line, Spoken, block_line};
use lumenna_core::model::Task;
use lumenna_core::period::{Period, dates};
use lumenna_core::snapshot::Snapshot;
use lumenna_core::time::{day_words_long, long_date, month_words};
use lumenna_records::agenda::{AgendaDay, agenda};
use lumenna_records::drawing::Drawing;
use lumenna_records::paper;
use lumenna_records::proposals::TimeStyle;
use lumenna_records::types::{PlanAssignment, PlanBlock, Rows, Swatch};
use lumenna_records::words::capitalised;

/// A day, a week, a month, a quarter or a year, as it goes on paper.
#[derive(Debug, Clone, Default)]
pub struct Page {
    /// What it is of: "Thursday 31 December 2026", "December 2026".
    pub title: String,
    /// What is in it, in a sentence.
    pub summary: String,
    /// Each block left out of it, since nobody can work out its days: a sentence.
    pub left_out: Vec<String>,
    /// A day or a week to scale, for eyes alone.
    pub drawing: Option<Drawing>,
    /// Its days, a day's or a week's, each with everything on it.
    pub days: Vec<Day>,
    /// Its months, a grid of days each, in place of `days`.
    pub months: Vec<Month>,
    /// Whether its times are on the 12-hour clock.
    pub twelve_hour: bool,
}

/// One day.
#[derive(Debug, Clone, Default)]
pub struct Day {
    /// Which.
    pub date: Date,
    /// What it is called: "Thursday 31 December".
    pub title: String,
    /// What is on it: its blocks, then the tasks that fall on it and are in none of them.
    pub entries: Vec<Entry>,
}

/// One month, its days in weeks.
#[derive(Debug, Clone, Default)]
pub struct Month {
    /// What it is called: "December 2026".
    pub title: String,
    /// How many columns before its first day.
    pub before: usize,
    /// Its weekdays, from the first of the person's week.
    pub weekdays: Vec<&'static str>,
    /// Its days.
    pub days: Vec<Day>,
}

/// A block, a sitting in one or a task.
#[derive(Debug, Clone, Default)]
pub struct Entry {
    /// What it says, a block's times first.
    pub line: Line,
    /// What it is called: a block's or a task's title.
    pub title: String,
    /// The same as `line` in a few words, for a day in a month's grid: "9:00 AM Write".
    pub short: String,
    /// Whether it is something to tick, and is ticked.
    pub done: Option<bool>,
    /// Its colour.
    pub swatch: Option<Swatch>,
    /// Its emoji.
    pub emoji: Option<String>,
    /// Its notes.
    pub notes: String,
    /// What is in it: a block's sittings.
    pub under: Vec<Entry>,
    /// When it starts and ends, in minutes from its day's midnight, for a block with a time of day.
    pub span: Option<(i64, i64)>,
}

/// The `period` holding `day` as `snapshot` has it at `now`, or with none the day itself.
#[must_use]
pub fn page(snapshot: &Snapshot, period: Option<Period>, day: Date, now: &ZonedDateTime, style: TimeStyle) -> Page {
    let twelve_hour = style == TimeStyle::TwelveHour;
    let clock = Spoken(English { twelve_hour });
    let week_start = snapshot.settings.week_start;
    let Some(period) = period else {
        let plan = lumenna_records::plan::plan(snapshot, day, now).ok();
        let day = held(snapshot, &(day..=day), now, true, &clock).pop().unwrap_or_default();
        return Page {
            title: long_date(day.date),
            summary: plan.as_ref().map(|plan| plan.summary.clone()).unwrap_or_default(),
            left_out: plan.as_ref().map(|plan| plan.notices.clone()).unwrap_or_default(),
            drawing: plan.map(|plan| lumenna_records::drawing::day(snapshot, &plan, now, style)),
            days: vec![day],
            months: Vec::new(),
            twelve_hour,
        };
    };
    let days = period.days(day, week_start);
    let called = lumenna_records::period::title(snapshot, period, day, now.date());
    let rows = lumenna_records::period::period(snapshot, period, day, now).unwrap_or_else(|_| Rows::new(&[], "day"));
    // The year is said whatever year it is: paper is kept.
    let title = match period {
        Period::Week => format!("{} to {}", long_date(*days.start()), long_date(*days.end())),
        _ => called.clone(),
    };
    let summary = rows.announcement.strip_prefix(&called).unwrap_or(&rows.announcement);
    let summary = capitalised(summary.trim_start_matches(", "));
    let left_out = rows.notices.clone();
    if period == Period::Week {
        let drawing = lumenna_records::drawing::period(snapshot, period, day, &rows, now, style);
        return Page { title, summary, left_out, drawing: Some(drawing), days: held(snapshot, &days, now, false, &clock), months: Vec::new(), twelve_hour };
    }
    let mut months: Vec<Month> = Vec::new();
    for day in held(snapshot, &days, now, false, &clock) {
        if day.date.day() == 1 {
            let first = Period::Week.first(day.date, week_start);
            months.push(Month {
                title: format!("{} {}", month_words(day.date), day.date.year()),
                before: dates(&(first..=day.date)).count() - 1,
                weekdays: dates(&Period::Week.days(day.date, week_start)).map(|date| lumenna_core::time::weekday_name(date.weekday())).collect(),
                days: Vec::new(),
            });
        }
        if let Some(month) = months.last_mut() {
            month.days.push(day);
        }
    }
    Page { title, summary, left_out, drawing: None, days: Vec::new(), months, twelve_hour }
}

/// What each of `days` holds, a block's own notes with it where `notes`.
fn held(snapshot: &Snapshot, days: &std::ops::RangeInclusive<Date>, now: &ZonedDateTime, notes: bool, clock: &dyn Clock) -> Vec<Day> {
    let (agenda, _) = agenda(snapshot, days, now);
    let facts = snapshot.facts();
    let day = |AgendaDay { date, blocks, tasks }: AgendaDay| {
        // A task planned into the day's blocks is there, not a second time.
        let planned = |task: &Task| blocks.iter().flat_map(|block| &block.assignments).any(|sitting| sitting.task == task.id.to_string());
        let others: Vec<&Task> = tasks.into_iter().filter(|task| !planned(task)).collect();
        let task = |task: &Task| Entry {
            line: Line::of(task.title.clone(), paper::task_details(snapshot, task, date, &|at| clock.time(at))),
            title: task.title.clone(),
            short: task.title.clone(),
            done: Some(false),
            emoji: lumenna_core::emoji::shown(task.emoji.as_deref()),
            ..Entry::default()
        };
        let done = |id: &str| id.parse().ok().and_then(|id| snapshot.tasks.get(&id)).is_some_and(|task| facts.is_completed(task));
        Day { date, title: day_words_long(date, date), entries: blocks.iter().map(|b| block(b, date, notes, &done, clock)).chain(others.into_iter().map(task)).collect() }
    };
    agenda.into_iter().map(day).collect()
}

/// A block as it is on paper on `day`, `done` saying whether a task is, by its identifier.
fn block(block: &PlanBlock, day: Date, notes: bool, done: &dyn Fn(&str) -> bool, clock: &dyn Clock) -> Entry {
    let sitting = |sitting: &PlanAssignment| {
        let done = done(&sitting.task);
        Entry {
            line: Line::of(sitting.title.clone(), paper::sitting_details(sitting, done)),
            title: sitting.title.clone(),
            short: sitting.title.clone(),
            done: Some(done),
            emoji: sitting.emoji.clone(),
            ..Entry::default()
        }
    };
    Entry {
        line: block_line(&PlanBlock { details: paper::block_details(block), ..block.clone() }, clock),
        title: block.title.clone(),
        short: block.start.as_deref().map_or_else(|| block.title.clone(), |start| format!("{} {}", clock.time(start), block.title)),
        done: None,
        swatch: block.swatch.clone(),
        emoji: block.emoji.clone(),
        notes: if notes { block.notes.clone() } else { String::new() },
        under: block.assignments.iter().map(sitting).collect(),
        span: lumenna_records::drawing::minutes_on(block, day),
    }
}
