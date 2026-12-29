//! Blocks as iCalendar (RFC 5545), so a planned day can be read by any calendar.
//!
//! One `VEVENT` per live series. A repeating block carries its `RRULE` as stored, a cancelled
//! occurrence becomes an `EXDATE`, and a changed one becomes its own `VEVENT` with a
//! `RECURRENCE-ID` — the same sparse-exception shape the model uses, which is no accident: it is
//! the calendar world's shape.
//!
//! Times **float** unless the block is anchored to a zone. A floating `DTSTART` — no
//! `Z`, no `TZID` — is iCalendar's own way of saying "9am wherever you are", so the meaning
//! survives the trip. An anchored block names its IANA zone in `TZID`, with the `VTIMEZONE` that says
//! what it is for a calendar that does not know the name. **One shared with other people is always
//! anchored** ([`ics_event`]): nine o'clock is the sender's nine, wherever it is opened.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{Dst, Offset, TimeZone};
use jiff::{SignedDuration, Timestamp};
use lumenna_core::id::SeriesId;
use lumenna_core::model::{BlockException, BlockKind, BlockSeries, DayChange, ExceptionAction, TzName};
use lumenna_core::snapshot::Snapshot;

use crate::words::Word;

/// The live block series as an iCalendar file.
#[must_use]
pub fn ics(snapshot: &Snapshot, now: Timestamp) -> String {
    let series: Vec<&BlockSeries> = snapshot.series.values().filter(|s| s.deleted_at.is_none()).collect();
    let mut events = Vec::new();
    for series in &series {
        let exceptions = exceptions(snapshot, series);
        events.extend(event_lines(series, &exceptions, &uid(series), &[stamp(now)]));
    }
    calendar(&series, events)
}

/// One block as a file for somebody else's calendar, or only its day `on`: `None` where there is no
/// such block or it does not happen that day.
///
/// Its times are held to `home`, the zone the person is in, where the block floats. The calendar that
/// takes it in knows it by its `UID`, so one shared again after a change updates it there, and its
/// `SEQUENCE` rises with the clock, so that the later is the one believed. What is only the person's is
/// left out: how long it takes to get there and, unless `with_notes`, the notes.
#[must_use]
pub fn ics_event(snapshot: &Snapshot, id: SeriesId, on: Option<Date>, with_notes: bool, home: Option<&TzName>, now: Timestamp) -> Option<String> {
    let mut series = snapshot.series.get(&id).filter(|series| series.deleted_at.is_none())?.clone();
    let mut exceptions = exceptions(snapshot, &series);
    let mut uid = uid(&series);
    if let Some(day) = on.filter(|_| series.is_recurring()) {
        match exceptions.iter().find(|exception| exception.original_date == day).map(|exception| &exception.action) {
            Some(ExceptionAction::Cancelled) => return None,
            Some(ExceptionAction::Modified(change)) => {
                series.start_time = change.start_time.unwrap_or(series.start_time);
                series.duration_mins = change.duration_mins.unwrap_or(series.duration_mins);
                series.title = change.title.clone().unwrap_or(series.title);
                series.kind = change.kind.unwrap_or(series.kind);
                series.location = change.location.clone().or(series.location);
                series.link = change.link.clone().or(series.link);
            }
            None if !lumenna_core::recur::expand(&series, |_| None, &(day..=day)).is_ok_and(|days| !days.is_empty()) => return None,
            None => {}
        }
        // A day by itself is an event of its own there, and known as that day's.
        uid = format!("{}-{uid}", day.strftime("%Y%m%d"));
        (series.start_date, series.end_date, series.rrule) = (day, None, None);
        exceptions.clear();
    }
    if !with_notes {
        series.notes.clear();
    }
    series.travel_mins = Some(0);
    let exceptions: Vec<BlockException> = exceptions
        .into_iter()
        .cloned()
        .map(|mut exception| {
            if let ExceptionAction::Modified(change) = &mut exception.action {
                change.travel_mins = None;
            }
            exception
        })
        .collect();
    if series.timezone.is_none() && series.days.is_none() {
        series.timezone = home.cloned();
    }
    let about = [stamp(now), format!("SEQUENCE:{}", now.as_second().max(0) / 60)];
    let events = event_lines(&series, &exceptions.iter().collect::<Vec<_>>(), &uid, &about);
    Some(calendar(&[&series], events))
}

/// What a calendar knows it by: its own where it came from one, so that it is the same event there.
fn uid(series: &BlockSeries) -> String {
    match &series.external {
        Some(external) if !external.external_id.is_empty() => escape(&external.external_id),
        _ => format!("{}@lumenna", series.id),
    }
}

fn stamp(now: Timestamp) -> String {
    format!("DTSTAMP:{}", now.strftime("%Y%m%dT%H%M%SZ"))
}

fn exceptions<'a>(snapshot: &'a Snapshot, series: &BlockSeries) -> Vec<&'a BlockException> {
    snapshot.exceptions.values().filter(|e| e.series_id == series.id && series.is_recurring()).collect()
}

/// The file: what it says of itself, the zones its events are in, and them.
fn calendar(series: &[&BlockSeries], events: Vec<String>) -> String {
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_owned(),
        "VERSION:2.0".to_owned(),
        "PRODID:-//Lumenna//Lumenna//EN".to_owned(),
        "CALSCALE:GREGORIAN".to_owned(),
        "METHOD:PUBLISH".to_owned(),
    ];
    // Each zone once, from the first day anything in it is on.
    let mut zones: BTreeMap<&str, Date> = BTreeMap::new();
    for series in series.iter().filter(|series| series.days.is_none()) {
        if let Some(zone) = &series.timezone {
            let from = zones.entry(zone.as_str()).or_insert(series.start_date);
            *from = (*from).min(series.start_date);
        }
    }
    lines.extend(zones.into_iter().flat_map(|(zone, from)| zone_lines(zone, from)));
    lines.extend(events);
    lines.push("END:VCALENDAR".to_owned());
    lines.iter().map(|line| fold(line)).collect()
}

/// A block's events: itself, and one for each day of it that is otherwise.
fn event_lines(series: &BlockSeries, exceptions: &[&BlockException], uid: &str, about: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    {
        lines.push("BEGIN:VEVENT".to_owned());
        lines.push(format!("UID:{uid}"));
        lines.extend_from_slice(about);
        lines.push(start_line("DTSTART", series, series.start_date, series.start_time));
        lines.push(duration_line(series, None));
        lines.push(format!("SUMMARY:{}", escape(&series.title)));
        lines.extend(outside_lines(series, &DayChange::default()));
        if !series.notes.is_empty() {
            lines.push(format!("DESCRIPTION:{}", escape(&series.notes)));
        }
        lines.push(format!("CATEGORIES:{}", series.kind.word()));
        if series.kind == BlockKind::Break {
            // A break is free time as far as anyone else's calendar is concerned.
            lines.push("TRANSP:TRANSPARENT".to_owned());
        }
        if let Some(rrule) = &series.rrule {
            lines.push(format!("RRULE:{}", bounded(rrule, series.end_date, series.days.is_some())));
            for exception in exceptions {
                if exception.action == ExceptionAction::Cancelled {
                    lines.push(start_line(
                        "EXDATE",
                        series,
                        exception.original_date,
                        series.start_time,
                    ));
                }
            }
        }
        lines.push("END:VEVENT".to_owned());

        for exception in exceptions {
            let Some(change) = exception.change() else { continue };
            lines.push("BEGIN:VEVENT".to_owned());
            lines.push(format!("UID:{uid}"));
            lines.extend_from_slice(about);
            lines.push(start_line(
                "RECURRENCE-ID",
                series,
                exception.original_date,
                series.start_time,
            ));
            lines.push(start_line(
                "DTSTART",
                series,
                exception.original_date,
                change.start_time.unwrap_or(series.start_time),
            ));
            lines.push(duration_line(series, change.duration_mins));
            lines.push(format!("SUMMARY:{}", escape(change.title.as_deref().unwrap_or(&series.title))));
            lines.extend(outside_lines(series, change));
            lines.push(format!("CATEGORIES:{}", change.kind.unwrap_or(series.kind).word()));
            lines.push("END:VEVENT".to_owned());
        }
    }
    lines
}

/// What the zone `name` is from `from` on, as a `VTIMEZONE`: nothing for a name this build does not
/// know. The rule its clocks change by is found in the changes themselves, as every calendar writes
/// one; where no yearly rule gives them, each of the next years' is listed.
fn zone_lines(name: &str, from: Date) -> Vec<String> {
    /// How far ahead the changes are read: a rule must give all of them.
    const AHEAD: SignedDuration = SignedDuration::from_hours(24 * 365 * 10);
    /// How far back the ones in force as it begins are found.
    const BEHIND: SignedDuration = SignedDuration::from_hours(24 * 370);

    let Ok(zone) = TimeZone::get(name) else { return Vec::new() };
    let Ok(start) = zone.to_timestamp(from.at(0, 0, 0, 0)) else { return Vec::new() };
    let mut before: Vec<_> = zone.preceding(start).take_while(|t| start.duration_since(t.timestamp()) < BEHIND).collect();
    before.reverse();
    let after = zone.following(start).take_while(|t| t.timestamp().duration_since(start) < AHEAD);
    let changes: Vec<Onset> = before
        .into_iter()
        .chain(after)
        .filter_map(|change| {
            let was = zone.to_offset(change.timestamp().checked_sub(SignedDuration::from_secs(1)).ok()?);
            Some(Onset {
                at: was.to_datetime(change.timestamp()),
                was,
                is: change.offset(),
                summer: change.dst() == Dst::Yes,
                called: change.abbreviation().to_owned(),
            })
        })
        .collect();

    let mut lines = vec!["BEGIN:VTIMEZONE".to_owned(), format!("TZID:{name}")];
    let begun = |onset: &Onset| was_before(&zone, onset, start);
    if !changes.iter().any(begun) {
        let info = zone.to_offset_info(start);
        let since = jiff::civil::date(1970, 1, 1).at(0, 0, 0, 0);
        let standing = Onset { at: since, was: info.offset(), is: info.offset(), summer: false, called: info.abbreviation().to_owned() };
        lines.extend(standing.lines(None));
    }
    for summer in [true, false] {
        let of_kind: Vec<&Onset> = changes.iter().filter(|onset| onset.summer == summer).collect();
        match yearly(&of_kind) {
            Some(rule) => lines.extend(of_kind[0].lines(Some(&rule))),
            None => lines.extend(of_kind.iter().flat_map(|onset| onset.lines(None))),
        }
    }
    lines.push("END:VTIMEZONE".to_owned());
    lines
}

fn was_before(zone: &TimeZone, onset: &Onset, start: Timestamp) -> bool {
    onset.was.to_timestamp(onset.at).is_ok_and(|at| at <= start) && zone.to_offset(start) == onset.is
}

/// One change of a zone's clocks.
struct Onset {
    /// When, by the clocks as they were.
    at: DateTime,
    was: Offset,
    is: Offset,
    summer: bool,
    called: String,
}

impl Onset {
    fn lines(&self, rule: Option<&str>) -> Vec<String> {
        let kind = if self.summer { "DAYLIGHT" } else { "STANDARD" };
        let offset = |offset: Offset| {
            let minutes = offset.seconds().abs() / 60;
            format!("{}{:02}{:02}", if offset.seconds() < 0 { '-' } else { '+' }, minutes / 60, minutes % 60)
        };
        let mut lines = vec![
            format!("BEGIN:{kind}"),
            format!("DTSTART:{}", self.at.strftime("%Y%m%dT%H%M%S")),
            format!("TZOFFSETFROM:{}", offset(self.was)),
            format!("TZOFFSETTO:{}", offset(self.is)),
            format!("TZNAME:{}", self.called),
        ];
        lines.extend(rule.map(|rule| format!("RRULE:{rule}")));
        lines.push(format!("END:{kind}"));
        lines
    }
}

/// The yearly rule that gives all of `onsets`: a weekday of a month counted from its start, or its
/// last. None for fewer than a few of them, which could be of any.
fn yearly(onsets: &[&Onset]) -> Option<String> {
    let first = onsets.first().filter(|_| onsets.len() > 3)?;
    let alike = onsets.windows(2).all(|pair| {
        let (a, b) = (pair[0], pair[1]);
        (a.at.month(), a.at.weekday(), a.at.time(), a.was, a.is) == (b.at.month(), b.at.weekday(), b.at.time(), b.was, b.is)
            && a.at.year() + 1 == b.at.year()
    });
    let which = |onset: &Onset| (onset.at.day() - 1) / 7 + 1;
    let last = |onset: &&Onset| onset.at.day() + 7 > onset.at.date().days_in_month();
    let nth = if onsets.iter().all(last) {
        -1
    } else if onsets.iter().all(|onset| which(onset) == which(first)) {
        which(first)
    } else {
        return None;
    };
    let day = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"][usize::try_from(first.at.weekday().to_monday_zero_offset()).ok()?];
    alike.then(|| format!("FREQ=YEARLY;BYMONTH={};BYDAY={nth}{day}", first.at.month()))
}

/// How long it lasts: `P2D` in days for one with no time of day, else `PT45M`.
fn duration_line(series: &BlockSeries, changed: Option<u32>) -> String {
    match series.all_day() {
        Some(days) => format!("DURATION:P{days}D"),
        None => format!("DURATION:PT{}M", changed.unwrap_or(series.duration_mins)),
    }
}

/// Where it is, the link that joins it, and how long it takes to get there, as Apple's Calendar
/// writes it: iCalendar has no word for that.
fn outside_lines(series: &BlockSeries, change: &DayChange) -> Vec<String> {
    let text = |day: &Option<String>, every: &Option<String>| day.as_ref().or(every.as_ref()).filter(|t| !t.is_empty()).cloned();
    let mut lines = Vec::new();
    if let Some(location) = text(&change.location, &series.location) {
        lines.push(format!("LOCATION:{}", escape(&location)));
    }
    if let Some(link) = text(&change.link, &series.link).filter(|link| lumenna_core::outside::opens(link)) {
        lines.push(format!("URL:{link}"));
    }
    if let Some(mins) = change.travel_mins.or(series.travel_mins).filter(|mins| *mins > 0 && series.days.is_none()) {
        lines.push(format!("X-APPLE-TRAVEL-DURATION;VALUE=DURATION:PT{mins}M"));
    }
    lines
}

/// `NAME:20261003T090000` floating, `NAME;TZID=Europe/London:20261003T090000` anchored, or
/// `NAME;VALUE=DATE:20261003` with no time of day.
fn start_line(name: &str, series: &BlockSeries, date: Date, time: Time) -> String {
    if series.days.is_some() {
        return format!("{name};VALUE=DATE:{}", date.strftime("%Y%m%d"));
    }
    let value = format!("{}T{:02}{:02}{:02}", date.strftime("%Y%m%d"), time.hour(), time.minute(), time.second());
    match &series.timezone {
        Some(zone) => format!("{name};TZID={zone}:{value}"),
        None => format!("{name}:{value}"),
    }
}

/// The series' end date, carried into the rule when the rule does not already end itself: a date
/// alone for a block with no time of day, as its start is.
fn bounded(rrule: &str, end: Option<Date>, all_day: bool) -> String {
    let ends = rrule.split(';').any(|part| part.starts_with("UNTIL=") || part.starts_with("COUNT="));
    match end {
        Some(end) if !ends && all_day => format!("{rrule};UNTIL={}", end.strftime("%Y%m%d")),
        Some(end) if !ends => format!("{rrule};UNTIL={}T235959", end.strftime("%Y%m%d")),
        _ => rrule.to_owned(),
    }
}

/// RFC 5545 section 3.3.11 text escaping.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            other => out.push(other),
        }
    }
    out
}

/// RFC 5545 section 3.1: lines end in CRLF and are folded at 75 octets, never inside a character.
fn fold(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + 8);
    let mut width = 0;
    for c in line.chars() {
        let size = c.len_utf8();
        // A continuation line starts with a space, which counts against its 75.
        if width + size > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += size;
    }
    let _ = write!(out, "\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_escaped() {
        assert_eq!(escape("a, b; c\\d\nnext"), "a\\, b\\; c\\\\d\\nnext");
    }

    #[test]
    fn long_lines_fold_at_75_octets_without_splitting_a_character() {
        let line = format!("SUMMARY:{}", "é".repeat(60));
        let folded = fold(&line);
        for physical in folded.split("\r\n").filter(|l| !l.is_empty()) {
            assert!(physical.len() <= 75, "{} octets", physical.len());
        }
        let unfolded = folded.replace("\r\n ", "").replace("\r\n", "");
        assert_eq!(unfolded, line);
    }

    #[test]
    fn a_block_held_to_no_zone_floats_and_one_with_no_time_of_day_has_a_date_alone() {
        let (day, noon) = (jiff::civil::date(2026, 12, 31), jiff::civil::time(12, 0, 0, 0));
        let mut lunch = BlockSeries::one_off("Lunch", BlockKind::Break, day, noon, 45).unwrap();
        assert_eq!(start_line("DTSTART", &lunch, day, noon), "DTSTART:20261231T120000");
        lunch.days = Some(1);
        assert_eq!(start_line("DTSTART", &lunch, day, noon), "DTSTART;VALUE=DATE:20261231");
        assert_eq!(bounded("FREQ=DAILY", Some(day), true), "FREQ=DAILY;UNTIL=20261231", "and so ends on one");
    }

    #[test]
    fn an_end_date_bounds_a_rule_that_does_not_end_itself() {
        let end = jiff::civil::date(2026, 12, 31);
        assert_eq!(bounded("FREQ=DAILY", Some(end), false), "FREQ=DAILY;UNTIL=20261231T235959");
        assert_eq!(bounded("FREQ=DAILY;COUNT=3", Some(end), false), "FREQ=DAILY;COUNT=3");
        assert_eq!(bounded("FREQ=DAILY", None, false), "FREQ=DAILY");
    }

    #[test]
    fn a_zone_is_written_by_the_rule_its_clocks_change_by() {
        let lines = zone_lines("America/New_York", jiff::civil::date(2027, 1, 5)).join("\n");
        assert!(lines.contains("BEGIN:DAYLIGHT\nDTSTART:20260308T020000\nTZOFFSETFROM:-0500\nTZOFFSETTO:-0400\nTZNAME:EDT\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=2SU"), "{lines}");
        assert!(lines.contains("DTSTART:20261101T020000\nTZOFFSETFROM:-0400\nTZOFFSETTO:-0500\nTZNAME:EST\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU"), "{lines}");
        assert!(zone_lines("Europe/London", jiff::civil::date(2027, 1, 5)).join("\n").contains("BYMONTH=3;BYDAY=-1SU"));

        let tokyo = zone_lines("Asia/Tokyo", jiff::civil::date(2027, 1, 5));
        assert_eq!(tokyo.iter().filter(|line| line.starts_with("BEGIN:")).count(), 2, "one that never changes: {tokyo:?}");
        assert!(tokyo.contains(&"TZOFFSETTO:+0900".to_owned()));
        assert!(zone_lines("Nowhere/Real", jiff::civil::date(2027, 1, 5)).is_empty());
    }

    /// Read back by the rules alone, every zone says the hour the zone itself does.
    #[test]
    fn every_zone_as_written_gives_the_offsets_it_has() {
        let from = jiff::civil::date(2027, 1, 5);
        for name in jiff::tz::db().available() {
            let zone = TimeZone::get(name.as_str()).unwrap();
            let lines = zone_lines(name.as_str(), from);
            let value = |part: &[String], key: &str| part.iter().find_map(|line| line.strip_prefix(key).map(str::to_owned));
            let mut onsets: Vec<(DateTime, String)> = Vec::new();
            for part in lines.split(|line| line.starts_with("END:")).filter(|part| part.iter().any(|line| line.starts_with("TZOFFSETTO:"))) {
                let start = DateTime::strptime("%Y%m%dT%H%M%S", value(part, "DTSTART:").unwrap()).unwrap();
                let to = value(part, "TZOFFSETTO:").unwrap();
                match value(part, "RRULE:") {
                    None => onsets.push((start, to)),
                    Some(rule) => {
                        let rule = lumenna_core::recur::Rule::parse(&rule).unwrap();
                        let days = rule.occurrences(start.date(), &(start.date()..=jiff::civil::date(2032, 1, 1))).unwrap();
                        onsets.extend(days.into_iter().map(|day| (day.to_datetime(start.time()), to.clone())));
                    }
                }
            }
            onsets.sort();
            for days in (0..1600).step_by(9) {
                let noon = from.checked_add(jiff::Span::new().days(days)).unwrap().at(12, 0, 0, 0);
                let offset = zone.to_offset(zone.to_timestamp(noon).unwrap()).seconds() / 60;
                let said = &onsets.iter().rev().find(|(at, _)| *at <= noon).unwrap_or_else(|| panic!("{name} {noon}")).1;
                let expected = format!("{}{:02}{:02}", if offset < 0 { '-' } else { '+' }, offset.abs() / 60, offset.abs() % 60);
                assert_eq!(*said, expected, "{name} at {noon}");
            }
        }
    }
}
