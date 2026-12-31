//! Weeks and Months: which of a week, a month, a quarter or a year is shown and when, moving
//! through them, and going from one to another with the day in hand kept in hand.
//!
//! The day's own commands move it: Previous Day is Previous Month where a month is shown, so a
//! platform's keys and buttons for the one are the other's ([`moved_title`]).

use crux_core::Command;
use crux_core::render::render;
use jiff::civil::Date;
use lumenna_core::period::Period;
use lumenna_records::period::{day_of, row_of};
use lumenna_records::places::Place;

use crate::model::Screen;
use crate::{Effect, Event, say};

/// What a screen shows of Weeks and Months.
#[derive(Debug, Default, Clone, Copy)]
pub struct Weeks {
    /// Which, once the person has chosen here: what the `period` setting says until then.
    pub period: Option<Period>,
    /// A day in the one shown, where today is not in it: with none it follows the clock.
    pub day: Option<Date>,
}

/// The commands that show each, by their ids.
pub const SHOWS: [(&str, Period); 4] =
    [("show-week", Period::Week), ("show-month", Period::Month), ("show-quarter", Period::Quarter), ("show-year", Period::Year)];

/// What one of the day's moves is called where a `period` is shown: "Next Month". None for any
/// other command.
#[must_use]
pub fn moved_title(id: &str, period: Period) -> Option<&'static str> {
    let which = match id {
        "previous-day" => 0,
        "next-day" => 1,
        "go-to-now" => 2,
        _ => return None,
    };
    let titles = match period {
        Period::Week => ["Previous Week", "Next Week", "This Week"],
        Period::Month => ["Previous Month", "Next Month", "This Month"],
        Period::Quarter => ["Previous Quarter", "Next Quarter", "This Quarter"],
        Period::Year => ["Previous Year", "Next Year", "This Year"],
    };
    Some(titles[which])
}

impl Screen {
    /// What Weeks and Months shows, where it is the place in front: not beneath Home.
    pub(crate) fn period_shown(&self) -> Option<Period> {
        (self.place() == Place::Weeks && !self.home).then(|| self.period())
    }

    /// Which of them it shows, or would.
    pub(crate) fn period(&self) -> Period {
        self.weeks.period.or_else(|| self.store.as_ref().map(|store| store.snapshot.settings.period)).unwrap_or_default()
    }

    /// A day in the one it shows.
    pub(crate) fn period_day(&self) -> Option<Date> {
        self.weeks.day.or_else(|| self.store.as_ref().map(|store| store.now.date()))
    }

    /// The day in hand there: today where the row in hand has it, else the row's first in what is
    /// shown.
    pub(crate) fn period_day_in_hand(&self) -> Option<Date> {
        let store = self.store.as_ref()?;
        let shown = self.period().days(self.period_day()?, store.snapshot.settings.week_start);
        let today = store.now.date();
        let Some(focus) = &self.focus else { return self.period_day() };
        if shown.contains(&today) && *focus == row_of(&store.snapshot, self.period(), today) {
            return Some(today);
        }
        Some(day_of(focus)?.max(*shown.start()))
    }

    /// Puts the row holding `day` in hand.
    pub(crate) fn hold_day(&mut self, day: Date) {
        let Some(store) = &self.store else { return };
        let row = row_of(&store.snapshot, self.period(), day);
        self.hold(&row);
    }

    /// Shows the `period` holding `day` with that day's row in hand, or where it is `None` the one
    /// holding today; and says it, where it was not shown already.
    pub(crate) fn show_period(&mut self, period: Period, day: Option<Date>) -> Command<Effect, Event> {
        let Some((today, week_start)) = self.store.as_ref().map(|store| (store.now.date(), store.snapshot.settings.week_start)) else { return Command::done() };
        let shown = |screen: &Self| (screen.period_shown().is_some()).then(|| screen.listing()?.ok().map(|rows| rows.announcement.clone())).flatten();
        let before = shown(self);
        self.open = None;
        if self.period_shown().is_none() {
            self.go(Place::Weeks);
        }
        let day = day.unwrap_or(today);
        let now_in_it = period.days(day, week_start).contains(&today);
        self.weeks = Weeks { period: Some(period), day: (!now_in_it).then_some(day) };
        self.hold_day(day);
        let said = shown(self).filter(|said| before.as_ref() != Some(said));
        render().and(said.map_or_else(Command::done, say))
    }

    /// The one after what is shown, or before it: today's row in hand where it has today, else its
    /// first.
    pub(crate) fn move_period(&mut self, next: bool) -> Command<Effect, Event> {
        let (Some(store), Some(day)) = (&self.store, self.period_day()) else { return Command::done() };
        let (period, week_start, today) = (self.period(), store.snapshot.settings.week_start, store.now.date());
        let Some(first) = period.beside(day, week_start, next) else { return Command::done() };
        self.show_period(period, Some(if period.days(first, week_start).contains(&today) { today } else { first }))
    }

    /// Another of them, from whatever is shown: the day in hand here, or the day shown on Today,
    /// is in it and in hand.
    pub(crate) fn turn_period(&mut self, period: Period) -> Command<Effect, Event> {
        let day = match self.place() {
            Place::Weeks => self.period_day_in_hand(),
            Place::Today if !self.home => self.day,
            _ => None,
        };
        self.show_period(period, day)
    }
}
