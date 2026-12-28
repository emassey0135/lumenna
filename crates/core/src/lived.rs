//! A day as it is lived: which blocks are in it on this device's clock, and when each starts and
//! ends there.
//!
//! One answer for Today, the days ahead, the glance, Now, the free time and the planner, so none
//! places a block where another does not. A block is in the day its start falls on by this
//! device's clock, whatever zone it is held to; today holds besides one begun before it and still
//! under way, until it ends. One that ended this morning is last night's: it is not in today, and
//! the hours it took of today are still not free ([`Spans::taken`]).

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime, civil};

use crate::id::SeriesId;
use crate::model::{BlockRef, BlockSeries, ExceptionAction};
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
    /// Every occurrence that is in one of the days, or has some of one, by when it starts.
    pub all: Vec<Span>,
    /// The blocks whose days cannot be worked out, which are in none of them.
    pub unreadable: Vec<SeriesId>,
    zone: TimeZone,
}

impl Spans {
    /// The blocks in `day` as it stands at `now`, by when they start: those that start on it, and,
    /// today, one begun before it that is still under way. Where a repeating block outlasts its own
    /// next start, the latest of it is the one under way.
    #[must_use]
    pub fn on(&self, day: civil::Date, now: &ZonedDateTime) -> Vec<Span> {
        let mut under_way: BTreeMap<SeriesId, Timestamp> = BTreeMap::new();
        if day == now.date() {
            for span in self.all.iter().filter(|span| span.holds(now.timestamp())) {
                under_way.insert(span.occurrence.series_id, span.starts);
            }
        }
        self.all
            .iter()
            .filter(|span| span.day(&self.zone) == day || under_way.get(&span.occurrence.series_id) == Some(&span.starts))
            .cloned()
            .collect()
    }

    /// The minutes of `day` its blocks take, each as [`Span::minutes`], in order: those of every
    /// block with some of it, one that began the day before and is over by now too.
    #[must_use]
    pub fn taken(&self, day: civil::Date) -> Vec<(i64, i64)> {
        self.all.iter().map(|span| span.minutes(day, &self.zone)).filter(|(from, to)| *to > 0 && *from < 24 * 60).collect()
    }
}

impl Snapshot {
    /// The blocks of `days` on `zone`'s clock.
    #[must_use]
    pub fn spans(&self, days: &RangeInclusive<civil::Date>, zone: &TimeZone) -> Spans {
        let mut all = Vec::new();
        let mut unreadable = Vec::new();
        for series in self.series.values().filter(|series| series.deleted_at.is_none()) {
            // Two clocks can be a day and more apart, and a block a day long: one dated some days
            // before or after can be in these.
            let from = days.start().saturating_sub(jiff::Span::new().days(3 + self.longest_days(series)));
            let to = days.end().saturating_add(jiff::Span::new().days(2));
            let exception = |date| self.exceptions.get(&(series.id, date)).map(|e| &e.action);
            match crate::recur::expand(series, exception, &(from..=to)) {
                Ok(found) => all.extend(found.into_iter().map(|occurrence| {
                    let (starts, ends) = self.span(&occurrence, zone);
                    Span { block: occurrence.block_ref(series), occurrence, starts, ends }
                })),
                Err(_) => unreadable.push(series.id),
            }
        }
        all.retain(|span| span.minutes(*days.start(), zone).1 > 0 && span.day(zone) <= *days.end());
        // By the moment each starts; together, the shorter first, then the same on every device.
        all.sort_by_key(|span| (span.starts, span.occurrence.duration_mins, span.occurrence.series_id));
        Spans { all, unreadable, zone: zone.clone() }
    }

    /// The blocks in `day` as it stands at `now` ([`Spans::on`]).
    #[must_use]
    pub fn lived(&self, day: civil::Date, now: &ZonedDateTime) -> Vec<Span> {
        self.spans(&(day..=day), now.time_zone()).on(day, now)
    }

    /// When the block a sitting names starts and ends, cancelled or not, without following its
    /// rule; none for one not loaded.
    #[must_use]
    pub fn block_span(&self, block: BlockRef, zone: &TimeZone) -> Option<(Timestamp, Timestamp)> {
        let series = self.series.get(&block.series_id())?;
        let date = self.block_date(block)?;
        let (time, minutes) = match self.exceptions.get(&(series.id, date)).map(|e| &e.action) {
            Some(ExceptionAction::Modified { start_time, duration_mins, .. }) => {
                (start_time.unwrap_or(series.start_time), duration_mins.unwrap_or(series.duration_mins))
            }
            _ => (series.start_time, series.duration_mins),
        };
        let starts = crate::remind::instant(date, time, &crate::remind::zone_of(series.timezone.as_ref(), zone));
        Some((starts, starts.saturating_add(jiff::SignedDuration::from_mins(i64::from(minutes))).unwrap_or(starts)))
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
        let changed = self.exceptions.range((series.id, civil::Date::MIN)..=(series.id, civil::Date::MAX)).filter_map(|(_, e)| match e.action {
            ExceptionAction::Modified { duration_mins, .. } => duration_mins,
            ExceptionAction::Cancelled => None,
        });
        let days = i64::from(changed.fold(series.duration_mins, u32::max) / (24 * 60));
        if series.is_recurring() { days.min(FURTHEST_BACK) } else { days }
    }
}
