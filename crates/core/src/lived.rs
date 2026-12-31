//! A day as it is lived: which blocks are in it on this device's clock, and when each starts and
//! ends there.
//!
//! One answer for Today, the days ahead, the glance, Now, the free time and the planner, so none
//! places a block where another does not. A block is in the day its start falls on by this
//! device's clock, whatever zone it is held to; today holds besides one begun before it and still
//! under way, until it ends. One that ended this morning is last night's: it is not in today, and
//! the hours it took of today are still not free ([`Spans::taken`]).
//!
//! **A block with no time of day is apart** ([`Spans::all_day`]): it is in each of its days, by
//! date and on no clock, takes no time there, is never the block under way, and nothing moves,
//! ends or lengthens it. So what works a day out by its times ([`Snapshot::lived`]) never meets
//! one, and what lists or fills a day asks for both ([`Snapshot::held`]).

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime, civil};

use crate::id::SeriesId;
use crate::model::{BlockException, BlockRef, BlockSeries, DayChange};
use crate::recur::Occurrence;
use crate::snapshot::Snapshot;

/// How many days a repeating block is looked for before the day asked about, at most: only one
/// stored longer than a block may be made needs more than a few.
const FURTHEST_BACK: i64 = 366;

/// One occurrence of a block, with the moments it starts and ends: its start in the zone it is held
/// to, else this device's, and its end its start plus its minutes, as its reminders are made
/// ([`Snapshot::span`]). So one that runs past midnight ends the next day, and one across a change
/// of the clocks keeps its real length.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    /// The occurrence. Its date and start are its series' own, on the clock it is held to.
    pub occurrence: Occurrence,
    /// How a sitting refers to it.
    pub block: BlockRef,
    /// When it starts.
    pub starts: Timestamp,
    /// When it ends.
    pub ends: Timestamp,
}

impl Span {
    /// Whether it is under way at `at`.
    #[must_use]
    pub fn holds(&self, at: Timestamp) -> bool {
        self.starts <= at && at < self.ends
    }

    /// When it starts and ends on `zone`'s clock.
    #[must_use]
    pub fn local(&self, zone: &TimeZone) -> (civil::DateTime, civil::DateTime) {
        let on = |at: Timestamp| at.to_zoned_datetime(zone.clone()).datetime();
        (on(self.starts), on(self.ends))
    }

    /// Whether it is held where this device is: it starts at its own date and time by `zone`'s
    /// clock. One held to a place whose clock differs is shown at another time than its own.
    #[must_use]
    pub fn is_at_its_own_time(&self, zone: &TimeZone) -> bool {
        self.local(zone).0 == self.occurrence.starts()
    }

    /// Whether it has no time of day and `day` is one of its days.
    #[must_use]
    pub fn covers(&self, day: civil::Date) -> bool {
        self.occurrence.last_day().is_some_and(|last| self.occurrence.date <= day && day <= last)
    }

    /// When to leave for it, where it takes time to get there: its start less that time.
    #[must_use]
    pub fn leaves(&self) -> Option<Timestamp> {
        let travel = jiff::SignedDuration::from_mins(i64::from(self.occurrence.travel_mins?));
        Some(self.starts.saturating_sub(travel).unwrap_or(self.starts))
    }

    /// The day it is in on `zone`'s clock: the one it starts on.
    #[must_use]
    pub fn day(&self, zone: &TimeZone) -> civil::Date {
        self.local(zone).0.date()
    }

    /// When it starts and ends on `zone`'s clock, in minutes from the midnight `day` begins at:
    /// below zero from the day before, past 24 hours on the day after.
    #[must_use]
    pub fn minutes(&self, day: civil::Date, zone: &TimeZone) -> (i64, i64) {
        let of = |at: civil::DateTime| days_between(day, at.date()) * 24 * 60 + crate::time::minutes_of_day(at.time());
        let (starts, ends) = self.local(zone);
        (of(starts), of(ends))
    }
}

fn days_between(from: civil::Date, to: civil::Date) -> i64 {
    from.until(to).map_or(0, |span| i64::from(span.get_days()))
}

/// The blocks of some days on one clock, by when they start. Made by [`Snapshot::spans`].
#[derive(Debug, Clone)]
pub struct Spans {
    /// Every timed occurrence that is in one of the days, or has some of one, the time to get
    /// there included, by when it starts.
    pub all: Vec<Span>,
    /// Every occurrence with no time of day that has one of the days, by the day it starts.
    pub all_day: Vec<Span>,
    /// The blocks whose days cannot be worked out, which are in none of them.
    pub unreadable: Vec<SeriesId>,
    zone: TimeZone,
}

impl Spans {
    /// The timed blocks in `day` as it stands at `now`, by when they start: those that start on it, and,
    /// today, one begun before it that is still under way. Where a repeating block outlasts its own
    /// next start, the latest of it is the one under way.
    #[must_use]
    pub fn on(&self, day: civil::Date, now: &ZonedDateTime) -> Vec<Span> {
        let under_way = if day == now.date() { self.under_way(now) } else { BTreeMap::new() };
        self.all
            .iter()
            .filter(|span| span.day(&self.zone) == day || under_way.get(&span.occurrence.series_id) == Some(&span.starts))
            .cloned()
            .collect()
    }

    /// The days each timed block is in, as [`on`](Self::on) has them, asked once for every day:
    /// the one it starts on, and today for one still under way.
    #[must_use]
    pub fn on_days(&self, now: &ZonedDateTime) -> Vec<Vec<RangeInclusive<civil::Date>>> {
        let (today, under_way) = (now.date(), self.under_way(now));
        self.all
            .iter()
            .map(|span| {
                let day = span.day(&self.zone);
                let still = day != today && under_way.get(&span.occurrence.series_id) == Some(&span.starts);
                std::iter::once(day..=day).chain(still.then_some(today..=today)).collect()
            })
            .collect()
    }

    /// When the one of each block under way at `now` began, the latest where a repeating one
    /// outlasts its own next start.
    fn under_way(&self, now: &ZonedDateTime) -> BTreeMap<SeriesId, Timestamp> {
        self.all.iter().filter(|span| span.holds(now.timestamp())).map(|span| (span.occurrence.series_id, span.starts)).collect()
    }

    /// The blocks with no time of day that have `day`, by the day they start.
    #[must_use]
    pub fn all_day_on(&self, day: civil::Date) -> Vec<Span> {
        self.all_day.iter().filter(|span| span.covers(day)).cloned().collect()
    }

    /// Every block in `day` as it stands at `now`: those with no time of day, then the timed.
    #[must_use]
    pub fn held(&self, day: civil::Date, now: &ZonedDateTime) -> Vec<Span> {
        let mut held = self.all_day_on(day);
        held.extend(self.on(day, now));
        held
    }

    /// The minutes of `day` its timed blocks take, each as [`Span::minutes`] with the time it takes
    /// to get there before it, in order: those of every block with some of it, one that began the
    /// day before and is over by now too.
    #[must_use]
    pub fn taken(&self, day: civil::Date) -> Vec<(i64, i64)> {
        let mut taken: Vec<(i64, i64)> = self
            .all
            .iter()
            .map(|span| {
                let (from, to) = span.minutes(day, &self.zone);
                (from - i64::from(span.occurrence.travel_mins.unwrap_or(0)), to)
            })
            .filter(|(from, to)| *to > 0 && *from < 24 * 60)
            .collect();
        taken.sort_unstable();
        taken
    }

    /// The time of `day` between `from` and `to`, in minutes from its midnight, that no block takes:
    /// each stretch of at least `least` minutes, in order.
    #[must_use]
    pub fn free(&self, day: civil::Date, from: i64, to: i64, least: i64) -> Vec<(i64, i64)> {
        let mut free = Vec::new();
        let mut start = from;
        // Overlapping blocks leave no gap between them; only time after the latest end so far is free.
        for (taken_from, taken_to) in self.taken(day).into_iter().chain([(to, to)]) {
            let until = taken_from.min(to);
            if until - start >= least.max(1) {
                free.push((start, until));
            }
            start = start.max(taken_to);
        }
        free
    }
}

/// The last of the `days` days from `first`.
pub(crate) fn last_of(first: civil::Date, days: u32) -> civil::Date {
    first.saturating_add(jiff::Span::new().days(i64::from(days.clamp(1, BlockSeries::LONGEST_DAYS)) - 1))
}

/// When `series` starts and ends on `date`, at `time` for `minutes`, by the zone it is held to, else
/// `local`'s. One with no time of day is held to none: it has its days whole, wherever this device
/// is, from the midnight they begin at to the one after the last.
pub(crate) fn span_of(series: &BlockSeries, date: civil::Date, time: civil::Time, minutes: u32, local: &TimeZone) -> (Timestamp, Timestamp) {
    if let Some(days) = series.all_day() {
        let midnight = |date| crate::remind::instant(date, civil::Time::midnight(), local);
        return (midnight(date), midnight(last_of(date, days).saturating_add(jiff::Span::new().days(1))));
    }
    let starts = crate::remind::instant(date, time, &crate::remind::zone_of(series.timezone.as_ref(), local));
    (starts, starts.saturating_add(jiff::SignedDuration::from_mins(i64::from(minutes))).unwrap_or(starts))
}

impl Snapshot {
    /// The blocks of `days` on `zone`'s clock.
    #[must_use]
    pub fn spans(&self, days: &RangeInclusive<civil::Date>, zone: &TimeZone) -> Spans {
        let mut all = Vec::new();
        let mut all_day = Vec::new();
        let mut unreadable = Vec::new();
        for series in self.series.values().filter(|series| series.deleted_at.is_none()) {
            // Two clocks can be a day and more apart, and a block a day long: one dated some days
            // before or after can be in these.
            let from = days.start().saturating_sub(jiff::Span::new().days(3 + self.longest_days(series)));
            let to = days.end().saturating_add(jiff::Span::new().days(2));
            let exception = |date| self.exceptions.get(&(series.id, date)).map(|e| &e.action);
            match crate::recur::expand(series, exception, &(from..=to)) {
                Ok(found) => {
                    let list = if series.days.is_some() { &mut all_day } else { &mut all };
                    list.extend(found.into_iter().map(|occurrence| {
                        let (starts, ends) = self.span(&occurrence, zone);
                        Span { block: occurrence.block_ref(series), occurrence, starts, ends }
                    }));
                }
                Err(_) => unreadable.push(series.id),
            }
        }
        all.retain(|span| span.minutes(*days.start(), zone).1 > 0 && span.leaves().unwrap_or(span.starts).to_zoned_datetime(zone.clone()).date() <= *days.end());
        // By the moment each starts; together, the shorter first, then the same on every device.
        all.sort_by_key(|span| (span.starts, span.occurrence.duration_mins, span.occurrence.series_id));
        // By date alone, the same on any clock.
        all_day.retain(|span| span.occurrence.date <= *days.end() && span.occurrence.last_day().is_some_and(|last| last >= *days.start()));
        all_day.sort_by_key(|span| (span.occurrence.date, span.occurrence.days, span.occurrence.series_id));
        Spans { all, all_day, unreadable, zone: zone.clone() }
    }

    /// The timed blocks in `day` as it stands at `now` ([`Spans::on`]): what works a day out by its
    /// times.
    #[must_use]
    pub fn lived(&self, day: civil::Date, now: &ZonedDateTime) -> Vec<Span> {
        self.spans(&(day..=day), now.time_zone()).on(day, now)
    }

    /// Every block in `day` as it stands at `now`, those with no time of day first
    /// ([`Spans::held`]): what fills or counts a day.
    #[must_use]
    pub fn held(&self, day: civil::Date, now: &ZonedDateTime) -> Vec<Span> {
        self.spans(&(day..=day), now.time_zone()).held(day, now)
    }

    /// When the block a sitting names starts and ends, cancelled or not, without following its
    /// rule; none for one not loaded.
    #[must_use]
    pub fn block_span(&self, block: BlockRef, zone: &TimeZone) -> Option<(Timestamp, Timestamp)> {
        let series = self.series.get(&block.series_id())?;
        let date = self.block_date(block)?;
        let unchanged = DayChange::default();
        let change = self.exceptions.get(&(series.id, date)).and_then(BlockException::change).unwrap_or(&unchanged);
        let (time, minutes) = (change.start_time.unwrap_or(series.start_time), change.duration_mins.unwrap_or(series.duration_mins));
        Some(span_of(series, date, time, minutes, zone))
    }

    /// The days the block a sitting names is on, by its own dates: the one it is dated, and those
    /// after it that a block of several days has. None for a one-off not loaded, whose day is not
    /// known.
    #[must_use]
    pub fn block_days(&self, block: BlockRef) -> Option<RangeInclusive<civil::Date>> {
        let first = self.block_date(block)?;
        let days = self.series.get(&block.series_id()).and_then(BlockSeries::all_day);
        Some(first..=days.map_or(first, |days| last_of(first, days)))
    }

    /// Whether the block a sitting names is in `day` as it stands at `now`: any of its days, for
    /// one with no time of day, else its [`block_day`](Self::block_day).
    #[must_use]
    pub fn is_in(&self, block: BlockRef, day: civil::Date, now: &ZonedDateTime) -> bool {
        if self.series.get(&block.series_id()).is_some_and(|series| series.days.is_some()) {
            return self.block_days(block).is_some_and(|days| days.contains(&day));
        }
        self.block_day(block, now) == Some(day)
    }

    /// When the block a sitting names starts on `zone`'s clock ([`block_span`](Self::block_span)).
    #[must_use]
    pub fn block_starts(&self, block: BlockRef, zone: &TimeZone) -> Option<civil::DateTime> {
        self.block_span(block, zone).map(|(starts, _)| starts.to_zoned_datetime(zone.clone()).datetime())
    }

    /// The day the block a sitting names is in as it stands at `now`: the one it starts on by
    /// `now`'s clock, or today while it is still under way. One not loaded here is taken by the
    /// date it is named by.
    #[must_use]
    pub fn block_day(&self, block: BlockRef, now: &ZonedDateTime) -> Option<civil::Date> {
        let Some((starts, ends)) = self.block_span(block, now.time_zone()) else { return block.date() };
        if starts <= now.timestamp() && now.timestamp() < ends {
            return Some(now.date());
        }
        Some(starts.to_zoned_datetime(now.time_zone().clone()).date())
    }

    /// How many days the longest of `series`' occurrences runs past the one it starts on: more
    /// than one only for a block stored longer than one may be made.
    fn longest_days(&self, series: &BlockSeries) -> i64 {
        if let Some(days) = series.all_day() {
            return i64::from(days);
        }
        let changed = self
            .exceptions
            .range((series.id, civil::Date::MIN)..=(series.id, civil::Date::MAX))
            .filter_map(|(_, e)| e.change()?.duration_mins);
        let days = i64::from(changed.fold(series.duration_mins, u32::max) / (24 * 60));
        if series.is_recurring() { days.min(FURTHEST_BACK) } else { days }
    }
}
