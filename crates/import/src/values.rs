//! What other apps write in a field, read: days and times in whatever order, lengths, repeats.

use jiff::civil::{Date, Time, Weekday};
use jiff::{Timestamp, ZonedDateTime};
use lumenna_core::model::Due;
use lumenna_core::time::DateSpec;
use lumenna_parse::date::{When, parse_when};
use lumenna_parse::words::{minutes_of, words};

/// When now is, and how the person counts: what a date is read by.
#[derive(Debug, Clone)]
pub struct Clock {
    /// Now, in the device's zone: a moment in a file is said on its clock.
    pub now: ZonedDateTime,
    /// The first day of the person's week.
    pub week_start: Weekday,
    /// How a date written in numbers alone, its year last, is ordered in this file: the day first
    /// or the month. None where nothing has said, and such a date that could be either is not read.
    pub day_first: Option<bool>,
}

/// Which of the two is first in dates such as "3/4/2026", as far as one of them shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    Day,
    Month,
    /// It could be either.
    Either,
    /// The day and the month are the same number: it is one day either way.
    Same,
}

/// A day, and the time on it where one is said.
pub(crate) type Moment = (Date, Option<Time>);

fn midnight(time: Time) -> bool {
    (time.hour(), time.minute(), time.second()) == (0, 0, 0)
}

fn to_the_minute(time: Time) -> Time {
    Time::constant(time.hour(), time.minute(), 0, 0)
}

/// `date` at `time`, midnight being no time at all: it is how an app that keeps moments alone writes
/// a day.
fn moment(date: Date, time: Time) -> Moment {
    (date, (!midnight(time)).then(|| to_the_minute(time)))
}

impl Clock {
    /// `timestamp` on the person's clock. One at midnight there, or at midnight in UTC, is a day.
    pub(crate) fn local(&self, timestamp: Timestamp) -> Moment {
        let here = timestamp.to_zoned_datetime(self.now.time_zone().clone());
        let utc = timestamp.to_zoned_datetime(jiff::tz::TimeZone::UTC);
        if !midnight(here.time()) && midnight(utc.time()) {
            return (utc.date(), None);
        }
        moment(here.date(), here.time())
    }

    /// The day `text` names, and its time if it says one: in ISO, in numbers, or in English words.
    pub(crate) fn day(&self, text: &str) -> Option<Moment> {
        let text = text.trim();
        if let Some(timestamp) = timestamp(text) {
            return Some(self.local(timestamp));
        }
        if let Some(found) = iso(text) {
            return Some(found);
        }
        if let Some((first, second, year, time)) = in_numbers(text) {
            let day_first = match order_of(text)? {
                Order::Day | Order::Same => true,
                Order::Month => false,
                Order::Either => self.day_first?,
            };
            let (day, month) = if day_first { (first, second) } else { (second, first) };
            return Some((Date::new(year, month, day).ok()?, time.filter(|time| !midnight(*time))));
        }
        let spec = whole(text)?.spec;
        if spec.recurrence.is_some() {
            return None;
        }
        Some((spec.date?.resolve_in(&self.now, self.week_start)?, spec.time))
    }

    /// When `text` says something is due, and how it repeats if it does: a day as [`day`](Self::day)
    /// reads it, or a phrase as quick add does ("every weekday at 9am"). The second is whether its day
    /// was said with no year, and so taken as the next to come.
    pub(crate) fn due(&self, text: &str) -> Option<(Due, bool)> {
        // "every monday starting 2027-01-04", as Todoist writes it.
        let phrase = text.trim().replace(" starting on ", " ").replace(" starting ", " ").replace(" from ", " ");
        if let Some(When { spec, .. }) = whole(&phrase) {
            let no_year = matches!(spec.date, Some(DateSpec::MonthDay { .. }));
            return Some((spec.resolve_in(&self.now, self.week_start).ok()??, no_year));
        }
        let (date, time) = self.day(text)?;
        Some((Due { date, time, timezone: None, recurrence: None }, false))
    }
}

/// `text` read whole as a day, a time and a repeat.
fn whole(text: &str) -> Option<When> {
    let words = words(text);
    parse_when(&words, 0).filter(|when| when.words == words.len())
}

/// A moment with its offset, in the ways it is written: "2026-12-29T12:00:00Z", "20261229T120000Z",
/// "2026-12-29T12:00:00+0000", "2026-12-29 12:00:00 +0000".
pub(crate) fn timestamp(text: &str) -> Option<Timestamp> {
    let text = text.trim();
    // Each of these is at least a day, a time and an offset.
    if text.len() < 16 || !text.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let read = text.parse().ok().or_else(|| {
        ["%Y-%m-%dT%H:%M:%S%.f%z", "%Y-%m-%d %H:%M:%S %z", "%Y-%m-%d %H:%M:%S%.f%z"].iter().find_map(|form| Timestamp::strptime(form, text).ok())
    });
    read.map(lumenna_core::time::truncate)
}

/// A day with its year first, and a time after it or none: "2026-12-29", "2026/12/29 14:00",
/// "2026-12-29T14:00:00.000".
fn iso(text: &str) -> Option<Moment> {
    let (day, rest) = text.split_once(['T', ' ']).map_or((text, ""), |(day, rest)| (day, rest.trim()));
    let day = day.trim_end_matches(',');
    let mut parts = day.split(['-', '/', '.']);
    let date = match (parts.next()?, parts.next(), parts.next(), parts.next()) {
        (year, Some(month), Some(day), None) if year.len() == 4 => Date::new(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?).ok()?,
        (all, None, ..) if all.len() == 8 => Date::new(all.get(..4)?.parse().ok()?, all.get(4..6)?.parse().ok()?, all.get(6..)?.parse().ok()?).ok()?,
        _ => return None,
    };
    if rest.is_empty() {
        return Some((date, None));
    }
    Some(moment(date, time_of(rest)?))
}

/// A time of day: "14:00", "14:00:30", "2:00 PM", "2pm".
pub(crate) fn time_of(text: &str) -> Option<Time> {
    let text = text.trim().to_lowercase().replace(['\u{202f}', '\u{a0}'], " ");
    let (clock, later) = match (text.strip_suffix("pm").or_else(|| text.strip_suffix("p.m.")), text.strip_suffix("am").or_else(|| text.strip_suffix("a.m."))) {
        (Some(clock), _) => (clock, Some(true)),
        (_, Some(clock)) => (clock, Some(false)),
        _ => (text.as_str(), None),
    };
    let mut parts = clock.trim().split(':');
    let hour: i8 = parts.next()?.parse().ok()?;
    let minute = match parts.next() {
        Some(minute) => minute.parse().ok()?,
        // "14" alone is no time; "2 pm" is.
        None => later.map(|_| 0)?,
    };
    if parts.next().is_some_and(|seconds| seconds.parse::<f32>().is_err()) || parts.next().is_some() {
        return None;
    }
    let hour = match later {
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(later) => hour % 12 + if later { 12 } else { 0 },
        None => hour,
    };
    Time::new(hour, minute, 0, 0).ok()
}

/// A day written in numbers with its year last: its two first numbers, the year, and the time after.
fn in_numbers(text: &str) -> Option<(i8, i8, i16, Option<Time>)> {
    let (day, rest) = text.split_once(' ').map_or((text, ""), |(day, rest)| (day, rest.trim()));
    let mut parts = day.trim_end_matches([',', '.']).split(['/', '-', '.']);
    let (first, second, year) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || first.len() > 2 || second.len() > 2 || !matches!(year.len(), 2 | 4) {
        return None;
    }
    let long = year.len() == 4;
    let year: i16 = year.parse().ok()?;
    let time = if rest.is_empty() { None } else { Some(time_of(rest)?) };
    Some((first.parse().ok()?, second.parse().ok()?, if long { year } else { 2000 + year }, time))
}

/// Which way round `text` is, where it is a date in numbers with its year last: by a number too big
/// for a month, or by the full stops that only countries writing the day first use.
pub(crate) fn order_of(text: &str) -> Option<Order> {
    let (first, second, ..) = in_numbers(text.trim())?;
    match (first, second) {
        (1..=12, 13..=31) => Some(Order::Month),
        (13..=31, 1..=12) => Some(Order::Day),
        (1..=12, 1..=12) if first == second => Some(Order::Same),
        (1..=12, 1..=12) => Some(if text.contains(['/', '-']) { Order::Either } else { Order::Day }),
        _ => None,
    }
}

/// A length in minutes: "45m", "1h 30m", "1.5 hours", "1:30", or a bare number, which is minutes, or
/// hours where the column says so.
pub(crate) fn length_of(text: &str, in_hours: bool) -> Option<u32> {
    let text = text.trim().to_lowercase();
    let one = text.replace(' ', "");
    let of_hours = |hours: f64| {
        let minutes = (hours * 60.0).round();
        (minutes > 0.0 && minutes < 1_000_000.0).then_some(minutes as u32)
    };
    if let Ok(number) = one.parse::<f64>() {
        return of_hours(if in_hours { number } else { number / 60.0 });
    }
    if let Some((hours, minutes)) = one.split_once(':') {
        let minutes = minutes.split(':').next()?;
        return hours.parse::<u32>().ok()?.checked_mul(60)?.checked_add(minutes.parse().ok()?).filter(|total| *total > 0);
    }
    if let Some(hours) = ["hours", "hour", "hrs", "hr", "h"].iter().find_map(|unit| one.strip_suffix(unit)).filter(|hours| hours.contains('.')) {
        return of_hours(hours.parse().ok()?);
    }
    minutes_of(&one).filter(|minutes| *minutes > 0)
}

#[cfg(test)]
pub(crate) mod tests {
    use jiff::civil::{date, time};

    use super::*;

    /// Tuesday 29 December 2026, in a zone behind UTC.
    pub(crate) fn clock() -> Clock {
        Clock { now: date(2026, 12, 29).at(10, 0, 0, 0).in_tz("America/New_York").unwrap(), week_start: Weekday::Monday, day_first: None }
    }

    #[test]
    fn a_day_is_read_however_it_is_written() {
        let day = date(2027, 1, 14);
        for text in ["2027-01-14", "2027/1/14", "20270114", "14/1/2027", "1/14/2027", "14.01.2027", "14-01-27", "Jan 14 2027", "14 January 2027", "January 14, 2027", "2027-01-14T00:00:00Z", "2027-01-14T05:00:00+0000", "2027-01-14 05:00:00 +0000", "2027-01-14 00:00:00"] {
            assert_eq!(clock().day(text), Some((day, None)), "{text}");
        }
        let at_two = Some((day, Some(time(14, 0, 0, 0))));
        for text in ["2027-01-14 14:00", "2027-01-14T14:00:00.000", "20270114T190000Z", "2027-01-14T19:00:00.000+0000", "1/14/2027 2:00 PM", "14/01/2027 14:00:00", "Jan 14 2027 2pm"] {
            assert_eq!(clock().day(text), at_two, "{text}");
        }
        for text in ["", "soon", "2027-13-40", "32/1/2027", "1/2", "every day", "2027-01-14 whenever"] {
            assert_eq!(clock().day(text), None, "{text}");
        }
    }

    #[test]
    fn a_day_that_could_be_two_is_not_guessed() {
        assert_eq!(order_of("3/4/2026"), Some(Order::Either));
        assert_eq!(order_of("13/4/2026"), Some(Order::Day));
        assert_eq!(order_of("4/13/2026"), Some(Order::Month));
        assert_eq!(order_of("3.4.2026"), Some(Order::Day));
        assert_eq!(order_of("4/4/2026"), Some(Order::Same));
        assert_eq!(order_of("2026-04-03"), None);
        assert_eq!(clock().day("3/4/2026"), None);
        let day_first = Clock { day_first: Some(true), ..clock() };
        assert_eq!(day_first.day("3/4/2026"), Some((date(2026, 4, 3), None)));
        assert_eq!(day_first.day("4/13/2026"), Some((date(2026, 4, 13), None)), "it says so itself");
    }

    #[test]
    fn a_due_phrase_is_read_as_quick_add_reads_it() {
        let read = |text: &str| clock().due(text).map(|(due, no_year)| (due.date, due.time, due.recurrence.map(|r| (r.rrule, r.from_completion)), no_year));
        assert_eq!(read("every weekday at 9am"), Some((date(2026, 12, 29), Some(time(9, 0, 0, 0)), Some(("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".to_owned(), false)), false)));
        assert_eq!(read("every! 3 days"), Some((date(2026, 12, 29), None, Some(("FREQ=DAILY;INTERVAL=3".to_owned(), true)), false)));
        assert_eq!(read("every monday starting 2027-02-01"), Some((date(2027, 2, 1), None, Some(("FREQ=WEEKLY;BYDAY=MO".to_owned(), false)), false)));
        assert_eq!(read("Jan 5"), Some((date(2027, 1, 5), None, None, true)));
        assert_eq!(read("2026-11-03 15:30"), Some((date(2026, 11, 3), Some(time(15, 30, 0, 0)), None, false)));
        assert_eq!(read("jeden Tag"), None);
    }

    #[test]
    fn a_length_is_read_in_minutes() {
        for (text, minutes) in [("45", 45), ("45m", 45), ("1h 30m", 90), ("1.5 hours", 90), ("1:30", 90), ("2 hours", 120), ("0:45:00", 45)] {
            assert_eq!(length_of(text, false), Some(minutes), "{text}");
        }
        assert_eq!(length_of("1.5", true), Some(90));
        for text in ["", "0", "-5", "a while"] {
            assert_eq!(length_of(text, false), None, "{text}");
        }
    }
}
