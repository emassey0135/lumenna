//! A week, a month, a quarter or a year: which days it has, the one before and after it, the rows
//! it is read in, and what each of them holds.
//!
//! Counted in one pass over the blocks and one over the tasks, whatever the length: a year is
//! read on the smallest device as a week is.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use jiff::civil::{Date, Weekday};
use jiff::{Span, ZonedDateTime};

use crate::id::SeriesId;
use crate::model::{Start, Task};
use crate::report::week_of;
use crate::snapshot::Snapshot;

/// How much is shown at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum Period {
    /// Seven days, from the day the person's week starts on.
    #[default]
    Week,
    /// A calendar month, a row to a day.
    Month,
    /// Three calendar months, a row to a week.
    Quarter,
    /// A calendar year, a row to a month.
    Year,
}

impl Period {
    /// Every one, shortest first.
    pub const ALL: [Self; 4] = [Self::Week, Self::Month, Self::Quarter, Self::Year];

    /// Its word: "week".
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Week => "week",
            Self::Month => "month",
            Self::Quarter => "quarter",
            Self::Year => "year",
        }
    }

    /// The one `word` names, however it is cased.
    #[must_use]
    pub fn read(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|period| period.as_str().eq_ignore_ascii_case(word.trim()))
    }

    /// The first day of the one `day` falls in.
    #[must_use]
    pub fn first(self, day: Date, week_start: Weekday) -> Date {
        let month_of = |month: i8| Date::new(day.year(), month, 1).unwrap_or(day);
        match self {
            Self::Week => week_of(day, week_start),
            Self::Month => month_of(day.month()),
            Self::Quarter => month_of((day.month() - 1) / 3 * 3 + 1),
            Self::Year => month_of(1),
        }
    }

    fn length(self) -> Span {
        match self {
            Self::Week => Span::new().weeks(1),
            Self::Month => Span::new().months(1),
            Self::Quarter => Span::new().months(3),
            Self::Year => Span::new().years(1),
        }
    }

    /// The days of the one `day` falls in.
    #[must_use]
    pub fn days(self, day: Date, week_start: Weekday) -> RangeInclusive<Date> {
        let first = self.first(day, week_start);
        // The last there is ends with the last day there is.
        first..=first.checked_add(self.length()).and_then(Date::yesterday).unwrap_or(Date::MAX)
    }

    /// The first day of the next one after the one `day` falls in, or the one before it; none past
    /// the last there is.
    #[must_use]
    pub fn beside(self, day: Date, week_start: Weekday, next: bool) -> Option<Date> {
        let first = self.first(day, week_start);
        if next { first.checked_add(self.length()) } else { first.checked_sub(self.length()) }.ok()
    }

    /// What each of its rows is: a day, a week or a month.
    #[must_use]
    pub const fn row(self) -> Stretch {
        match self {
            Self::Week | Self::Month => Stretch::Day,
            Self::Quarter => Stretch::Week,
            Self::Year => Stretch::Month,
        }
    }

    /// Its rows: each one's days, in order. A quarter's weeks are whole, so its first and last
    /// can hold days of the quarters beside it.
    #[must_use]
    pub fn rows(self, day: Date, week_start: Weekday) -> Vec<RangeInclusive<Date>> {
        let days = self.days(day, week_start);
        let row = match self.row() {
            Stretch::Day => return dates(&days).map(|day| day..=day).collect(),
            Stretch::Week => Self::Week,
            Stretch::Month => Self::Month,
        };
        let mut rows = Vec::new();
        let mut at = Some(*days.start());
        while let Some(day) = at.filter(|day| day <= days.end()) {
            rows.push(row.days(day, week_start));
            at = row.beside(day, week_start, true);
        }
        rows
    }
}

/// What a row of a period stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stretch {
    /// One day.
    Day,
    /// A week.
    Week,
    /// A month.
    Month,
}

/// Every day of `days`.
pub fn dates(days: &RangeInclusive<Date>) -> impl Iterator<Item = Date> + use<> {
    let end = *days.end();
    std::iter::successors(Some(*days.start()), |day| day.tomorrow().ok()).take_while(move |day| *day <= end)
}

/// The number of the week `day` falls in, weeks starting on `week_start`: where they start on
/// Monday, ISO 8601's, week 1 being the one with most of its days in the year (4 January's); where
/// they start on another day, the one holding 1 January, as is counted where they do.
#[must_use]
pub fn week_number(day: Date, week_start: Weekday) -> i8 {
    if week_start == Weekday::Monday {
        return day.iso_week_date().week();
    }
    let first = week_of(day, week_start);
    // The year of its last day: the week of 1 January is that year's first.
    let year = first.saturating_add(Span::new().days(6)).year();
    let new_year = Date::new(year, 1, 1).map_or(first, |day| week_of(day, week_start));
    let days = new_year.until(first).map_or(0, |span| span.get_days());
    i8::try_from(days / 7 + 1).unwrap_or(1)
}

/// What some days hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    /// How many blocks are in them, one of several days once.
    pub blocks: u32,
    /// How many tasks not done are due, start or have their deadline in them, each once.
    pub tasks: u32,
}

/// What each of `rows`, some days in order, holds as it stands at `now`: a block in the days it
/// is lived on ([`crate::lived`]), a task on each day it falls on ([`crate::when::falls_on`]).
/// With what `whole` holds, days all in those rows (a quarter's first and last weeks have some of
/// the quarters beside it), and the blocks whose days cannot be worked out.
#[must_use]
pub fn held(snapshot: &Snapshot, rows: &[RangeInclusive<Date>], whole: &RangeInclusive<Date>, now: &ZonedDateTime) -> (Vec<Held>, Held, Vec<SeriesId>) {
    let mut each = vec![Held::default(); rows.len()];
    let mut together = Held::default();
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return (each, together, Vec::new()) };
    // The rows with any of `from..=to`, since they are in order.
    let within = |from: Date, to: Date| {
        let start = rows.partition_point(|days| *days.end() < from);
        let end = rows.partition_point(|days| *days.start() <= to);
        start..end.max(start)
    };
    let zone = now.time_zone();
    let spans = snapshot.spans(&(*first.start()..=*last.end()), zone);
    let mut in_rows = BTreeSet::new();
    let blocks = spans.on_days(now).into_iter().chain(spans.all_day.iter().filter_map(|span| Some(vec![span.occurrence.date..=span.occurrence.last_day()?])));
    for days in blocks {
        in_rows.clear();
        in_rows.extend(days.iter().flat_map(|days| within(*days.start(), *days.end())));
        for row in &in_rows {
            each[*row].blocks += 1;
        }
        together.blocks += u32::from(days.iter().any(|days| days.start() <= whole.end() && whole.start() <= days.end()));
    }
    let facts = snapshot.facts();
    for task in snapshot.tasks.values().filter(|task| !task.is_deleted()) {
        in_rows.clear();
        in_rows.extend(falls_on(task).flat_map(|day| within(day, day)));
        if in_rows.is_empty() || facts.is_completed(task) {
            continue;
        }
        for row in &in_rows {
            each[*row].tasks += 1;
        }
        together.tasks += u32::from(falls_on(task).any(|day| whole.contains(&day)));
    }
    (each, together, spans.unreadable)
}

/// The days `task` falls on: what [`crate::when::falls_on`] asks one at a time.
fn falls_on(task: &Task) -> impl Iterator<Item = Date> {
    [task.due.as_ref().map(|due| due.date), task.start.and_then(Start::date), task.deadline].into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn a_period_has_its_own_days_and_the_ones_beside_it_begin_where_it_ends() {
        let day = date(2026, 12, 30);
        let monday = Weekday::Monday;
        assert_eq!(Period::Week.days(day, monday), date(2026, 12, 28)..=date(2027, 1, 3));
        assert_eq!(Period::Week.days(day, Weekday::Sunday), date(2026, 12, 27)..=date(2027, 1, 2));
        assert_eq!(Period::Month.days(day, monday), date(2026, 12, 1)..=date(2026, 12, 31));
        assert_eq!(Period::Quarter.days(day, monday), date(2026, 10, 1)..=date(2026, 12, 31));
        assert_eq!(Period::Year.days(day, monday), date(2026, 1, 1)..=date(2026, 12, 31));
        for period in Period::ALL {
            for day in [day, date(2024, 2, 29), date(2027, 1, 1)] {
                let next = period.beside(day, monday, true).unwrap();
                assert_eq!(next, period.days(day, monday).end().tomorrow().unwrap(), "{period:?}");
                assert_eq!(period.beside(next, monday, false).unwrap(), *period.days(day, monday).start(), "{period:?}");
            }
        }
    }

    #[test]
    fn a_quarter_is_read_in_whole_weeks_and_a_year_in_months() {
        let quarter = Period::Quarter.rows(date(2026, 12, 30), Weekday::Monday);
        assert_eq!(quarter.first(), Some(&(date(2026, 9, 28)..=date(2026, 10, 4))));
        assert_eq!(quarter.last(), Some(&(date(2026, 12, 28)..=date(2027, 1, 3))));
        assert_eq!(quarter.len(), 14);
        let year = Period::Year.rows(date(2026, 12, 30), Weekday::Monday);
        assert_eq!((year.len(), &year[1]), (12, &(date(2026, 2, 1)..=date(2026, 2, 28))));
        assert_eq!(Period::Month.rows(date(2024, 2, 1), Weekday::Monday).len(), 29);
    }

    #[test]
    fn a_week_starting_on_monday_is_numbered_by_iso_and_any_other_from_the_one_holding_the_first_of_january() {
        assert_eq!(week_number(date(2026, 12, 30), Weekday::Monday), 53);
        assert_eq!(week_number(date(2027, 1, 4), Weekday::Monday), 1);
        assert_eq!(week_number(date(2026, 12, 30), Weekday::Sunday), 1);
        assert_eq!(week_number(date(2026, 12, 26), Weekday::Sunday), 52);
        assert_eq!(week_number(date(2026, 1, 1), Weekday::Sunday), 1);
        assert_eq!(week_number(date(2026, 1, 4), Weekday::Sunday), 2);
    }

    #[test]
    fn the_first_and_the_last_days_there_are_have_periods_too() {
        for period in Period::ALL {
            for day in [Date::MIN, Date::MAX] {
                let days = period.days(day, Weekday::Sunday);
                assert!(days.start() <= days.end(), "{period:?}");
                assert!(!period.rows(day, Weekday::Sunday).is_empty(), "{period:?}");
                for start in [Weekday::Sunday, Weekday::Monday] {
                    assert!((1..=54).contains(&week_number(day, start)), "{day} {start:?}");
                }
            }
            assert_eq!(period.beside(Date::MAX, Weekday::Monday, true), None);
        }
        // Where the last day begins a week of its own, the one before it ends the day before.
        let last = Date::MAX.weekday();
        assert_eq!(*Period::Week.days(date(9999, 12, 30), last).end(), date(9999, 12, 30));
        assert_eq!(Period::Week.days(Date::MAX, last), Date::MAX..=Date::MAX);
    }
}
