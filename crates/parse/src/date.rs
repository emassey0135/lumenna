//! The date grammar, shared by both parsers.
//!
//! It is one module and not two because two subtly different date parsers in one app is a
//! bug generator. `due before: next friday` parses exactly as `next friday` does in quick
//! add, because it is the same code.
//!
//! # Why this is written rather than adopted
//!
//! The crates — `interim`, `chrono-english`, `two_timer`, `parse_datetime` — all fail for
//! one reason: they expect their input to **be** a date expression, not to *contain* one. Quick add needs to know which span the date consumed so it can be
//! cut out of the title, and no crate exposes that. Writing it also gets recurrence parsing,
//! which nothing off the shelf provides at all.
//!
//! Everything here returns how many words it consumed, which is what makes that span
//! recoverable.

use jiff::civil::{self, Weekday};
use lumenna_core::time::{DateSpec, DueSpec, MonthDay, RecurrenceSpec, RelativeUnit, Which};

use crate::words::Word;

/// A date phrase that matched, and how much of the input it took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct When {
    /// What was understood.
    pub spec: DueSpec,
    /// How many words it consumed.
    pub words: usize,
}

/// Matches the longest date, time, and repetition phrase starting at `at`.
///
/// Greedy on purpose, and in this order: a repetition, then a day, then a time, then a day
/// once more if none came before the time. That is what lets *"every weekday at 9am"*,
/// *"tomorrow 3pm"* and *"at 3pm tomorrow"* come out as single phrases rather than leaving
/// half of themselves in the title — the failure worth avoiding, since a swallowed date is
/// invisible until the task fails to fire.
#[must_use]
pub fn parse_when(words: &[Word], at: usize) -> Option<When> {
    let mut spec = DueSpec::default();
    let mut index = at;

    if let Some((recurrence, from_completion, used)) = parse_recurrence(words, index) {
        spec.recurrence = Some(recurrence);
        spec.from_completion = from_completion;
        index += used;
    }
    if let Some((date, time)) = words.get(index).and_then(iso_moment) {
        spec.date = Some(DateSpec::On(date));
        spec.time = Some(time);
        return Some(When { spec, words: index + 1 - at });
    }
    if let Some((date, used)) = parse_date(words, index) {
        spec.date = Some(date);
        index += used;
    }
    if let Some((time, used)) = parse_time(words, index) {
        spec.time = Some(time);
        index += used;
        if spec.date.is_none()
            && let Some((date, used)) = parse_date(words, index)
        {
            spec.date = Some(date);
            index += used;
        }
    }

    (!spec.is_empty()).then_some(When { spec, words: index - at })
}

/// A day and a time in one ISO word, `2026-05-06T15:00`, to the minute. One with an offset is a
/// moment, not a time on the person's own clock, and is not read.
fn iso_moment(word: &Word) -> Option<(civil::Date, civil::Time)> {
    let (date, time) = word.lower.split_once('t')?;
    if !time.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.') {
        return None;
    }
    let time: civil::Time = time.parse().ok()?;
    Some((date.parse().ok()?, civil::time(time.hour(), time.minute(), 0, 0)))
}

/// Matches a day phrase starting at `at`; none for a day counted in something this grammar has no
/// days of ([`counted_elsewhere`]).
#[must_use]
pub fn parse_date(words: &[Word], at: usize) -> Option<(DateSpec, usize)> {
    read_date(words, at).filter(|(_, used)| !date_is_counted(words, at, *used))
}

/// How many words from `at` count a day in something this grammar has no days of: "every last day
/// of the quarter", "every 1st of january", "last friday of the month", "friday of next week".
/// Read without what it is counted in, each would be another day than the one meant (every
/// month's last, yesterday), so it is no date, for whoever reads the line to say whole.
pub(crate) fn counted_elsewhere(words: &[Word], at: usize) -> Option<usize> {
    let used = match read_recurrence(words, at) {
        Some((spec, _, used)) => repetition_is_counted(words, at, &spec, used).then_some(used),
        None => read_date(words, at).and_then(|(_, used)| date_is_counted(words, at, used).then_some(used)),
    }?;
    Some(used + counted_in(words, at + used).unwrap_or(0))
}

/// Whether the day read from the `used` words at `at` is one of something after it.
fn date_is_counted(words: &[Word], at: usize, used: usize) -> bool {
    let word = &words[at];
    let last = word.is("last");
    if last && at > 1 && words[at - 1].is("the") && words[at - 2].is("on") {
        // "on the last day", after a repetition that was not read.
        return true;
    }
    (last || word.any_of(&["this", "next"]) || (weekday_of(&word.lower).is_some() && !is_ambiguous_weekday(&word.lower)))
        && counted_in(words, at + used).is_some()
}

/// Whether the repetition read from the `used` words at `at` counts days, and counts them in
/// something after it that is not the month: "every last day", "every 15th", "every 1st day".
fn repetition_is_counted(words: &[Word], at: usize, spec: &RecurrenceSpec, used: usize) -> bool {
    let nth_unit = || used > 2 && ordinal(&words[at + used - 2].lower).is_some() && words[at + used - 2].lower.parse::<i64>().is_err();
    (matches!(spec, RecurrenceSpec::Monthly { day: Some(_), .. }) || nth_unit()) && counted_in(words, at + used).is_some()
}

/// How many words at `at` say what the day before them is counted in: "of" with whatever it is of
/// ("of the quarter", "of next week"), or "in" with a period ("in december"), since "in the office"
/// is where.
fn counted_in(words: &[Word], at: usize) -> Option<usize> {
    const PERIODS: &[&str] = &["week", "month", "quarter", "term", "semester", "season", "half", "year", "decade"];
    let of = words.get(at)?.is("of");
    if !of && !words[at].is("in") {
        return None;
    }
    let mut index = at + 1;
    while words.get(index).is_some_and(|w| w.any_of(&["the", "this", "next", "last", "each", "every", "other"])) {
        index += 1;
    }
    let period = words.get(index)?;
    (of || period.any_of(PERIODS) || month_of(&period.lower).is_some()).then_some(index + 1 - at)
}

/// [`parse_date`], whatever follows it.
fn read_date(words: &[Word], at: usize) -> Option<(DateSpec, usize)> {
    let word = words.get(at)?;

    if word.any_of(&["today", "tonight"]) {
        return Some((DateSpec::Today, 1));
    }
    if word.any_of(&["tomorrow", "tmr", "tmrw"]) {
        return Some((DateSpec::Tomorrow, 1));
    }
    if word.is("yesterday") {
        return Some((DateSpec::Yesterday, 1));
    }
    // A day alone: jiff reads one from a day and time too, dropping the time without a word.
    if !word.lower.contains('t')
        && let Ok(date) = word.lower.parse::<civil::Date>()
    {
        return Some((DateSpec::On(date), 1));
    }

    // "on friday", "on sep 1": the preposition belongs to the date, not the title.
    if word.is("on")
        && let Some((date, used)) = parse_date(words, at + 1)
    {
        return Some((date, used + 1));
    }

    // "this friday" / "next friday" / "last friday", and the bare weekday.
    let which = match word.lower.as_str() {
        "this" => Some(Which::This),
        "next" => Some(Which::Next),
        "last" => Some(Which::Last),
        _ => None,
    };
    if let Some(which) = which {
        let next = words.get(at + 1)?;
        if let Some(day) = weekday_of(&next.lower) {
            return Some((DateSpec::Weekday { day, which }, 2));
        }
        // "next week" is the first day of next week, "last week" of last week, and "this week"
        // its last day, the week starting on the person's day; "next month" is a month away.
        if next.any_of(&["week", "wk"]) {
            let spec = match which {
                Which::Next => DateSpec::WeekStart { weeks: 1 },
                Which::Last => DateSpec::WeekStart { weeks: -1 },
                Which::This => DateSpec::WeekEnd { weeks: 0 },
            };
            return Some((spec, 2));
        }
        // "next month" is a month away and "last year" a year ago. "This day" is today; "this
        // month" and "this year" name no one day, so they are no date, and quick add says so.
        if let Some(unit) = unit_of(&next.lower) {
            return match (which, unit) {
                (Which::This, RelativeUnit::Day) => Some((DateSpec::Today, 2)),
                (Which::This, _) => None,
                (Which::Next, unit) => Some((DateSpec::Offset { amount: 1, unit }, 2)),
                (Which::Last, unit) => Some((DateSpec::Offset { amount: -1, unit }, 2)),
            };
        }
        return None;
    }
    if let Some(day) = weekday_of(&word.lower) {
        return Some((DateSpec::Weekday { day, which: Which::This }, 1));
    }

    // "end of week", "end of the week", "end of this week", "end of next week".
    if word.is("end") && words.get(at + 1).is_some_and(|w| w.is("of")) {
        let mut index = at + 2;
        if words.get(index).is_some_and(|w| w.is("the")) {
            index += 1;
        }
        let weeks = match words.get(index).map(|w| w.lower.as_str()) {
            Some("this") => Some(0),
            Some("next") => Some(1),
            _ => None,
        };
        if weeks.is_some() {
            index += 1;
        }
        if words.get(index).is_some_and(|w| w.any_of(&["week", "wk"])) {
            return Some((DateSpec::WeekEnd { weeks: weeks.unwrap_or(0) }, index + 1 - at));
        }
    }

    // "in 3 days"
    if word.is("in")
        && let Some(amount) = words.get(at + 1).and_then(|w| integer(&w.lower))
        && let Some(unit) = words.get(at + 2).and_then(|w| unit_of(&w.lower))
    {
        return Some((DateSpec::Offset { amount, unit }, 3));
    }

    // "3 days ago"
    if let Some(amount) = integer(&word.lower)
        && let Some(unit) = words.get(at + 1).and_then(|w| unit_of(&w.lower))
        && words.get(at + 2).is_some_and(|w| w.is("ago"))
    {
        return Some((DateSpec::Offset { amount: -amount, unit }, 3));
    }

    // "sep 1" / "september 1st"
    if let Some(month) = month_of(&word.lower)
        && let Some(day) = words.get(at + 1).and_then(|w| ordinal(&w.lower))
        && (1..=31).contains(&day)
    {
        return Some(month_day_of_year(words, at, month, day as i8));
    }

    // "1 sep" / "1st september"
    if let Some(day) = ordinal(&word.lower)
        && (1..=31).contains(&day)
        && let Some(month) = words.get(at + 1).and_then(|w| month_of(&w.lower))
    {
        return Some(month_day_of_year(words, at, month, day as i8));
    }

    None
}

/// The day and month the two words at `at` name, in the year after them if one is given:
/// "15 march 2028", "march 15, 2028".
fn month_day_of_year(words: &[Word], at: usize, month: i8, day: i8) -> (DateSpec, usize) {
    let comma = usize::from(words.get(at + 2).is_some_and(|w| w.is(",")));
    words
        .get(at + 2 + comma)
        .filter(|w| w.lower.len() == 4 && w.lower.starts_with("20"))
        .and_then(|w| w.lower.parse().ok())
        .and_then(|year| civil::Date::new(year, month, day).ok())
        .map_or((DateSpec::MonthDay { month, day }, 2), |date| (DateSpec::On(date), 3 + comma))
}

/// Matches a time of day starting at `at`, skipping a leading "at".
///
/// A bare number is deliberately **not** a time. *"Call mum 3"* is not three o'clock, and
/// treating it as one would silently eat a digit out of every title that has one. A time has
/// to look like a time: a meridiem, a colon, or a word.
#[must_use]
pub fn parse_time(words: &[Word], at: usize) -> Option<(civil::Time, usize)> {
    let mut index = at;
    let mut consumed = 0;
    if words.get(index).is_some_and(|w| w.is("at")) {
        index += 1;
        consumed += 1;
    }
    let word = words.get(index)?;

    let time = if word.is("noon") {
        civil::time(12, 0, 0, 0)
    } else if word.is("midnight") {
        civil::time(0, 0, 0, 0)
    } else {
        clock(&word.lower)?
    };
    Some((time, consumed + 1))
}

/// `3pm`, `3:30pm`, `15:00`, `9:05`.
pub(crate) fn clock(text: &str) -> Option<civil::Time> {
    let (body, meridiem) = if let Some(rest) = text.strip_suffix("pm") {
        (rest, Some(true))
    } else if let Some(rest) = text.strip_suffix("am") {
        (rest, Some(false))
    } else {
        (text, None)
    };
    let body = body.trim_end_matches('.').trim();

    let (hour_text, minute_text) = match body.split_once(':') {
        Some((h, m)) => (h, Some(m)),
        // Without a colon it is only a time if a meridiem said so.
        None if meridiem.is_some() => (body, None),
        None => return None,
    };

    let hour: i8 = hour_text.parse().ok()?;
    let minute: i8 = match minute_text {
        Some(m) => m.parse().ok()?,
        None => 0,
    };

    let hour = match meridiem {
        // 12pm is noon and 12am is midnight, which is the one case where the arithmetic is
        // not "add twelve".
        Some(true) if hour == 12 => 12,
        Some(true) if (1..12).contains(&hour) => hour + 12,
        Some(false) if hour == 12 => 0,
        Some(false) if (1..12).contains(&hour) => hour,
        Some(_) => return None,
        None => hour,
    };
    civil::Time::new(hour, minute, 0, 0).ok()
}

/// Matches a repetition starting at `at`, returning whether it counts from completion.
///
/// The trailing `!` is Todoist's, and the distinction is kept: `every day` advances from
/// the scheduled date and can fall behind, `every! day` advances from when you actually
/// finished.
///
/// None for days counted in anything but a month ([`counted_elsewhere`]).
#[must_use]
pub fn parse_recurrence(words: &[Word], at: usize) -> Option<(RecurrenceSpec, bool, usize)> {
    read_recurrence(words, at).filter(|(spec, _, used)| !repetition_is_counted(words, at, spec, *used))
}

/// [`parse_recurrence`], whatever follows it.
fn read_recurrence(words: &[Word], at: usize) -> Option<(RecurrenceSpec, bool, usize)> {
    let word = words.get(at)?;
    if !word.any_of(&["every", "each"]) {
        // "daily", "weekly" and friends stand alone.
        let standalone = match word.lower.as_str() {
            "daily" => RecurrenceSpec::Daily { interval: 1 },
            "weekly" => RecurrenceSpec::Weekly { interval: 1, days: Vec::new() },
            "monthly" => {
                // "monthly on the 15th"
                let (day, used) = month_day(words, at + 1).map_or((None, 0), |(d, n)| (Some(d), n));
                return Some((RecurrenceSpec::Monthly { interval: 1, day }, false, 1 + used));
            }
            "yearly" | "annually" => RecurrenceSpec::Yearly { interval: 1 },
            _ => return None,
        };
        return Some((standalone, false, 1));
    }

    let mut index = at + 1;
    // Todoist writes `every!` for "advance from completion". The tokeniser splits the
    // bang into its own word, since in a filter the same character is negation.
    let from_completion = words.get(index).is_some_and(|w| w.is("!"));
    if from_completion {
        index += 1;
    }
    // "every other week" is an interval of two, and "every 3 days" or "every 3rd day" of
    // three: an ordinal before a unit counts the units, it is no day of the month.
    let mut interval: u16 = 1;
    if words.get(index).is_some_and(|w| w.is("other")) {
        interval = 2;
        index += 1;
    } else if let Some(n) = words.get(index).and_then(|w| ordinal(&w.lower))
        && (1..=1000).contains(&n)
        && words.get(index + 1).is_some_and(|w| unit_of(&w.lower).is_some())
    {
        interval = u16::try_from(n).ok()?;
        index += 1;
    }

    let word = words.get(index)?;

    // "every weekday". Weekdays have no interval to keep, so "every other weekday" is no
    // repetition, said rather than read as every weekday.
    if word.any_of(&["weekday", "weekdays"]) {
        return (interval == 1).then_some((RecurrenceSpec::Weekdays, from_completion, index + 1 - at));
    }

    // "every first monday", "every last friday (of the month)"
    if let Some((nth, weekday, used)) = nth_weekday(words, index) {
        return Some((
            RecurrenceSpec::Monthly { interval, day: Some(MonthDay::Weekday { nth, weekday }) },
            from_completion,
            index + used + of_the_month(words, index + used) - at,
        ));
    }

    // "every last day (of the month)"
    if word.is("last") && words.get(index + 1).is_some_and(|w| w.any_of(&["day"])) {
        let used = index + 2 + of_the_month(words, index + 2);
        return Some((
            RecurrenceSpec::Monthly { interval, day: Some(MonthDay::Last) },
            from_completion,
            used - at,
        ));
    }

    // "every monday", "every mon, wed and fri"
    if weekday_of(&word.lower).is_some() {
        let (days, used) = weekday_list(words, index);
        return Some((
            RecurrenceSpec::Weekly { interval, days },
            from_completion,
            index + used - at,
        ));
    }

    // "every 15th (of the month)"
    if let Some(day) = ordinal(&word.lower)
        && (1..=31).contains(&day)
    {
        return Some((
            RecurrenceSpec::Monthly { interval, day: Some(MonthDay::Nth(day as i8)) },
            from_completion,
            index + 1 + of_the_month(words, index + 1) - at,
        ));
    }

    // "every day", "every 3 weeks"
    let spec = match unit_of(&word.lower)? {
        RelativeUnit::Day => RecurrenceSpec::Daily { interval },
        RelativeUnit::Week => RecurrenceSpec::Weekly { interval, days: Vec::new() },
        RelativeUnit::Month => {
            // "every month on the 15th", "every 2 months on the last day"
            let (day, used) = month_day(words, index + 1).map_or((None, 0), |(d, n)| (Some(d), n));
            return Some((RecurrenceSpec::Monthly { interval, day }, from_completion, index + 1 + used - at));
        }
        RelativeUnit::Year => RecurrenceSpec::Yearly { interval },
    };
    Some((spec, from_completion, index + 1 - at))
}

/// A day of the month after a monthly repetition: "on the 15th", "on 15", "on the last day",
/// each with an optional "of the month". Returns the day and how many words it took.
fn month_day(words: &[Word], at: usize) -> Option<(MonthDay, usize)> {
    if !words.get(at)?.is("on") {
        return None;
    }
    let mut index = at + 1;
    if words.get(index).is_some_and(|w| w.is("the")) {
        index += 1;
    }
    let word = words.get(index)?;
    let day = if let Some((nth, weekday, used)) = nth_weekday(words, index) {
        // "on the first monday", "on the last friday"
        index += used;
        MonthDay::Weekday { nth, weekday }
    } else if word.is("last") && words.get(index + 1).is_some_and(|w| w.is("day")) {
        index += 2;
        MonthDay::Last
    } else {
        let n = ordinal(&word.lower).filter(|n| (1..=31).contains(n))?;
        index += 1;
        MonthDay::Nth(i8::try_from(n).ok()?)
    };
    Some((day, index + of_the_month(words, index) - at))
}

/// A weekday counted within the month at `at`: "first monday" to "fifth monday", "1st" to
/// "5th", or "last friday". Returns which (-1 for the last), the weekday and the words taken.
fn nth_weekday(words: &[Word], at: usize) -> Option<(i8, Weekday, usize)> {
    let word = words.get(at)?;
    let nth = match word.lower.as_str() {
        "first" => 1,
        "second" => 2,
        "third" => 3,
        "fourth" => 4,
        "fifth" => 5,
        "last" => -1,
        other => ordinal(other).filter(|n| (1..=5).contains(n)).and_then(|n| i8::try_from(n).ok())?,
    };
    let weekday = words.get(at + 1).and_then(|w| weekday_of(&w.lower))?;
    Some((nth, weekday, 2))
}

/// How many words an optional "of the month" (or "of each month") takes at `at`.
fn of_the_month(words: &[Word], at: usize) -> usize {
    if !words.get(at).is_some_and(|w| w.is("of")) {
        return 0;
    }
    let mut index = at + 1;
    if words.get(index).is_some_and(|w| w.any_of(&["the", "each", "every"])) {
        index += 1;
    }
    if words.get(index).is_some_and(|w| w.is("month")) { index + 1 - at } else { 0 }
}

/// Reads `mon, wed and fri` as a list, returning the days and words consumed.
fn weekday_list(words: &[Word], at: usize) -> (Vec<Weekday>, usize) {
    let mut days = Vec::new();
    let mut index = at;
    while let Some(day) = words.get(index).and_then(|w| weekday_of(&w.lower)) {
        if !days.contains(&day) {
            days.push(day);
        }
        index += 1;
        // A separator only counts if another weekday follows it; otherwise "every mon and
        // call the dentist" would eat the "and".
        let mut lookahead = index;
        while words.get(lookahead).is_some_and(|w| w.any_of(&[",", "and", "&"])) {
            lookahead += 1;
        }
        if words.get(lookahead).and_then(|w| weekday_of(&w.lower)).is_some() {
            index = lookahead;
        } else {
            break;
        }
    }
    (days, index - at)
}

/// A weekday by full name or three-letter abbreviation.
#[must_use]
pub fn weekday_of(text: &str) -> Option<Weekday> {
    // Plurals are spelt out rather than made by trimming an `s`, which would read "thus" as
    // Thursday.
    Some(match text {
        "monday" | "mondays" | "mon" => Weekday::Monday,
        "tuesday" | "tuesdays" | "tue" | "tues" => Weekday::Tuesday,
        "wednesday" | "wednesdays" | "wed" => Weekday::Wednesday,
        "thursday" | "thursdays" | "thu" | "thur" | "thurs" => Weekday::Thursday,
        "friday" | "fridays" | "fri" => Weekday::Friday,
        "saturday" | "saturdays" | "sat" => Weekday::Saturday,
        "sunday" | "sundays" | "sun" => Weekday::Sunday,
        _ => return None,
    })
}

/// Weekday abbreviations that are also everyday English words.
///
/// "Buy sun cream" is not due on Sunday. Quick add accepts these only where something else
/// says a date is meant — `on sat`, `next wed`, `every sun`, `sat 3pm` — and never as a lone
/// word, since a date swallowed out of a title is invisible until the task fails to appear.
#[must_use]
pub fn is_ambiguous_weekday(text: &str) -> bool {
    matches!(text, "sun" | "sat" | "wed")
}

/// A month by full name or three-letter abbreviation.
#[must_use]
pub fn month_of(text: &str) -> Option<i8> {
    Some(match text {
        "january" | "jan" => 1,
        "february" | "feb" => 2,
        "march" | "mar" => 3,
        "april" | "apr" => 4,
        "may" => 5,
        "june" | "jun" => 6,
        "july" | "jul" => 7,
        "august" | "aug" => 8,
        "september" | "sep" | "sept" => 9,
        "october" | "oct" => 10,
        "november" | "nov" => 11,
        "december" | "dec" => 12,
        _ => return None,
    })
}

fn unit_of(text: &str) -> Option<RelativeUnit> {
    Some(match text {
        "day" | "days" => RelativeUnit::Day,
        "week" | "weeks" => RelativeUnit::Week,
        "month" | "months" => RelativeUnit::Month,
        "year" | "years" => RelativeUnit::Year,
        _ => return None,
    })
}

fn integer(text: &str) -> Option<i64> {
    text.parse().ok()
}

/// A plain number or an English ordinal: `15`, `15th`, `1st`, `2nd`, `3rd`.
fn ordinal(text: &str) -> Option<i64> {
    let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &text[digits.len()..];
    if !matches!(suffix, "" | "st" | "nd" | "rd" | "th") {
        return None;
    }
    digits.parse().ok()
}
