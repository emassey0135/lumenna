//! Weeks and Months: a week, a month, a quarter or a year as a listing, a row to a day, a week or a
//! month, each saying what is in it ("Tuesday 15 December, 3 blocks and 2 tasks"). Enter on a day
//! shows it, on a week or a month opens that. Which days each has and what they hold is
//! `lumenna_core::period`'s.

use jiff::ZonedDateTime;
use jiff::civil::Date;
use lumenna_core::period::{Held, Period, Stretch, held, week_number};
use lumenna_core::snapshot::Snapshot;
use lumenna_core::time::{day_words, days_words, month_words};

use crate::actions::{Subject, show_day};
use crate::error::Result;
use crate::types::{RowView, Rows};
use crate::words::{capitalised, count_line, to_u32};

/// What some days hold, as their row says it: "3 blocks and 2 tasks", or "nothing planned".
#[must_use]
pub fn held_words(held: Held) -> String {
    let said: Vec<String> =
        [(held.blocks, "block"), (held.tasks, "task")].into_iter().filter(|(n, _)| *n > 0).map(|(n, noun)| count_line(n as usize, noun)).collect();
    if said.is_empty() { "nothing planned".to_owned() } else { lumenna_core::words::listed(&said) }
}

/// "week 51".
fn number_words(snapshot: &Snapshot, day: Date) -> String {
    format!("week {}", week_number(day, snapshot.settings.week_start))
}

/// What the `period` holding `day` is called: "14 to 20 December", with week numbers on "Week 51,
/// 14 to 20 December"; "December 2026"; "October to December 2026"; "2026".
#[must_use]
pub fn title(snapshot: &Snapshot, period: Period, day: Date, today: Date) -> String {
    let days = period.days(day, snapshot.settings.week_start);
    match period {
        Period::Week if snapshot.settings.week_numbers => format!("{}, {}", capitalised(&number_words(snapshot, day)), days_words(&days, today)),
        Period::Week => days_words(&days, today),
        Period::Month => format!("{} {}", month_words(day), day.year()),
        Period::Quarter => format!("{} to {} {}", month_words(*days.start()), month_words(*days.end()), day.year()),
        Period::Year => day.year().to_string(),
    }
}

/// The key of the row holding `day`, where a `period` is listed.
#[must_use]
pub fn row_of(snapshot: &Snapshot, period: Period, day: Date) -> String {
    let week_start = snapshot.settings.week_start;
    match period.row() {
        Stretch::Day => day.to_string(),
        Stretch::Week => format!("week:{}", Period::Week.first(day, week_start)),
        Stretch::Month => format!("month:{}", Period::Month.first(day, week_start)),
    }
}

/// The period a row's Show the Week or Show the Month opens, and the day it opens on: `target` as
/// [`row_of`] writes it. None for a day.
#[must_use]
pub fn opened(target: &str) -> Option<(Period, Date)> {
    let (kind, day) = target.split_once(':')?;
    Some((Period::read(kind)?, day.parse().ok()?))
}

/// The first day of a row, by its key.
#[must_use]
pub fn day_of(key: &str) -> Option<Date> {
    opened(key).map(|(_, day)| day).or_else(|| key.parse().ok())
}

/// The `period` holding `day`, as a listing at `now`.
///
/// # Errors
///
/// Never; a `Result` as every listing is.
pub fn period(snapshot: &Snapshot, period: Period, day: Date, now: &ZonedDateTime) -> Result<Rows> {
    let today = now.date();
    let numbered = snapshot.settings.week_numbers;
    let week_start = snapshot.settings.week_start;
    let days = period.rows(day, week_start);
    let (each, whole, unreadable) = held(snapshot, &days, &period.days(day, week_start), now);
    let count = to_u32(days.len());
    let rows = days
        .iter()
        .zip(each)
        .enumerate()
        .map(|(at, (days, held))| {
            let first = *days.start();
            let mut value = Vec::new();
            let title = match period.row() {
                Stretch::Day => {
                    // Said once, on the first of each week.
                    if numbered && period != Period::Week && (at == 0 || first.weekday() == week_start) {
                        value.push(number_words(snapshot, first));
                    }
                    capitalised(&day_words(first, today))
                }
                Stretch::Week => {
                    if days.contains(&today) {
                        value.push("this week".to_owned());
                    }
                    let words = days_words(days, today);
                    if numbered { format!("{}, {words}", capitalised(&number_words(snapshot, first))) } else { words }
                }
                Stretch::Month => {
                    if days.contains(&today) {
                        value.push("this month".to_owned());
                    }
                    month_words(first).to_owned()
                }
            };
            value.push(held_words(held));
            let id = row_of(snapshot, period, first);
            RowView {
                row: to_u32(at + 1),
                actions: vec![show_day(Subject::Day, &id)],
                id,
                role: "group".to_owned(),
                index: to_u32(at + 1),
                count,
                title,
                value: Some(value.join(", ")),
                ..RowView::default()
            }
        })
        .collect();
    Ok(Rows {
        announcement: format!("{}, {}", title(snapshot, period, day, today), held_words(whole)),
        notices: unreadable.iter().map(|series| crate::plan::left_out_words(snapshot, *series)).collect(),
        noun: match period.row() {
            Stretch::Day => "day",
            Stretch::Week => "week",
            Stretch::Month => "month",
        }
        .to_owned(),
        count,
        query: None,
        rows,
        empty: String::new(),
    })
}

