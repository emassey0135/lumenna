//! Reading iCalendar (RFC 5545): an invitation's attachment, one event another person shared, or a
//! whole calendar.
//!
//! An event is known by its `UID`, the same in every calendar and every file it is ever sent in, so
//! what is read is given as a source gives it ([`Told`]) and taken in as any source's is
//! ([`lumenna_core::external`]): one sent again after a change updates the block it made.
//!
//! What a block cannot say as an event does is kept another way and never dropped without a word: a
//! day moved to another day is called off and made a block of its own, and so is a day added to a
//! repeating event.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{Offset, TimeZone};
use jiff::{SignedDuration, Timestamp};
use lumenna_core::external::Told;
use lumenna_core::model::{BlockKind, BlockSeries, DayChange, ExceptionAction, TzName};
use lumenna_core::outside;
use lumenna_core::recur::Rule;

use crate::values::Clock;
use crate::{LARGEST, MOST_TASKS, Refusal, windows_zones};

/// What an event says of its block. The rest, its kind and its reminders among it, is the person's.
const SAYS: &[&str] = &[
    "title", "notes", "start_time", "duration_mins", "days", "start_date", "end_date", "rrule", "timezone", "location", "link",
];

/// How long an event that says no end is taken to last: as long as a new block.
const NO_END_MINS: u32 = 60;

/// The most text the days made blocks of their own may have over again: as much as a whole file.
const MOST_COPIED: usize = LARGEST;

/// How far in one part of a file may be of another: an alarm is in an event, in a calendar.
const DEEPEST: usize = 8;

/// What a calendar's file holds.
#[derive(Debug, Clone, Default)]
pub struct Events {
    /// Its events, each as its source says it.
    pub blocks: Vec<Told<BlockSeries>>,
    /// Events it says are off, by their `UID`.
    pub cancelled: Vec<String>,
    /// Days of a repeating event sent without the event itself.
    pub days: Vec<LoneDay>,
    /// What could not be kept as it was, and how many times.
    pub odd: BTreeMap<EventOdd, usize>,
    /// How many bytes of text days made blocks of their own have over again.
    copied: usize,
}

/// One day of a repeating event, sent by itself.
#[derive(Debug, Clone)]
pub struct LoneDay {
    /// The event's `UID`.
    pub uid: String,
    /// When it would have been.
    was: At,
    /// What that day is now; none for one called off.
    now: Option<BlockSeries>,
}

impl LoneDay {
    /// The day it would have been on by the clock of `series`, the event here, and what becomes of it
    /// there; and the day as an event of its own, where the event cannot hold it.
    #[must_use]
    pub fn of(&self, series: &BlockSeries) -> (Date, ExceptionAction, Option<Told<BlockSeries>>) {
        let zone = series.timezone.as_ref().and_then(|zone| zone.get().ok());
        let day = self.was.by(zone.as_ref()).date();
        let Some(now) = &self.now else { return (day, ExceptionAction::Cancelled, None) };
        let (action, moved) = change(series, now, day);
        (day, action, moved.then(|| by_itself(self.id(Some(series)), now.clone())))
    }

    /// That day as an event of its own, where the event it is of is not here; none for one called off.
    #[must_use]
    pub fn alone(&self) -> Option<Told<BlockSeries>> {
        let now = self.now.as_ref()?;
        Some(by_itself(self.id(None), now.clone()))
    }

    /// What the day is known by as an event of its own ([`apart_of`]), by the clock of `series`, or by
    /// its own where the event is not here.
    #[must_use]
    pub fn id(&self, series: Option<&BlockSeries>) -> String {
        let zone = series.or(self.now.as_ref()).and_then(|block| block.timezone.as_ref()?.get().ok());
        apart_id(&self.uid, &self.was, zone.as_ref(), series)
    }

    /// Whether the day has notes that are not those of `series`, which has one for all its days.
    #[must_use]
    pub fn has_own_notes(&self, series: &BlockSeries) -> bool {
        self.now.as_ref().is_some_and(|now| has_own_notes(series, now))
    }
}

fn has_own_notes(series: &BlockSeries, day: &BlockSeries) -> bool {
    !day.notes.is_empty() && day.notes != series.notes
}

/// Between an event's `UID` and which of its days one is. Words of Lumenna's own, since a `UID` may be
/// anything at all.
const DAY: &str = "#lumenna-day=";

/// What the day `was` of the event `uid` is known by: its date, and its time too where that is not the
/// time of `series`, so that two of one day are told apart whichever the file says first. Its time
/// always would give every day moved a new name whenever the event itself moves to another time.
fn apart_id(uid: &str, was: &At, zone: Option<&TimeZone>, series: Option<&BlockSeries>) -> String {
    let at = was.by(zone);
    let own = matches!(was, At::Day(_)) || series.is_none_or(|series| series.days.is_some() || series.start_time == at.time());
    format!("{uid}{DAY}{}", at.strftime(if own { "%Y%m%d" } else { "%Y%m%dT%H%M" }))
}

/// The event that `external_id` is a day of, made a block of its own; none where it is no such day.
#[must_use]
pub fn apart_of(external_id: &str) -> Option<&str> {
    let (uid, day) = external_id.rsplit_once(DAY)?;
    // A day, with its time where that is not the event's own: anything else is somebody else's name.
    let (date, time) = day.split_once('T').map_or((day, None), |(date, time)| (date, Some(time)));
    let digits = |text: &str, count| text.len() == count && text.bytes().all(|c| c.is_ascii_digit());
    (digits(date, 8) && time.is_none_or(|time| digits(time, 4))).then_some(uid)
}

/// What of a calendar's file is not kept as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventOdd {
    /// No end, so given a new block's length.
    NoEnd,
    /// Longer than a day with a time of day, so made to last whole days.
    Long,
    /// A rule for repeating that is not read, so its first day alone.
    Rule,
    /// In a time zone nobody here knows, so at that time wherever the person is.
    Zone,
    /// With no day that reads, and left out.
    NoDay,
    /// A day of a repeating event that is made a block of its own.
    Apart,
    /// A day of a repeating event with notes of its own, which a block has one of for all its days.
    Notes,
    /// Somebody's answer to an invitation, which says who is coming and nothing of when.
    Answer,
    /// Something in the file that is no event: a to-do, a journal's entry.
    NoEvent,
    /// Who is invited, or its own reminders, which are not kept.
    LeftOut,
}

impl EventOdd {
    /// It in words, said of `count`.
    #[must_use]
    pub fn words(self, count: usize) -> String {
        let events = if count == 1 { "1 event".to_owned() } else { format!("{count} events") };
        let (has, is) = if count == 1 { ("has", "is") } else { ("have", "are") };
        match self {
            Self::NoEnd => format!("{events} {has} no end, so an hour was given"),
            Self::Long => format!("{events} longer than a day {is} made to last whole days, the times in the notes"),
            Self::Rule => format!("how {events} repeat{} could not be read, so only the first day {is} here", if count == 1 { "s" } else { "" }),
            Self::Zone => format!("{events} {is} in a time zone not known here, so at that time wherever you are"),
            Self::NoDay => format!("left out {events} with no day that could be read"),
            Self::Apart => format!("{} of a repeating event {is} on another day or added, and {is} made {} own", if count == 1 { "1 day".to_owned() } else { format!("{count} days") }, if count == 1 { "a block of its" } else { "blocks of their" }),
            Self::Notes => format!("left out the notes of {} of a repeating event, which has one for them all", if count == 1 { "1 day".to_owned() } else { format!("{count} days") }),
            Self::Answer => format!("left out {count} {} to an invitation", if count == 1 { "answer" } else { "answers" }),
            Self::NoEvent => format!("left out {count} {} no event", if count == 1 { "entry that is" } else { "entries that are" }),
            Self::LeftOut => "who is invited, and an event's own reminders, are not kept".to_owned(),
        }
    }
}

/// Whether `text` is a calendar.
pub(crate) fn is_calendar(text: &str) -> bool {
    text.trim_start().get(..15).is_some_and(|start| start.eq_ignore_ascii_case("BEGIN:VCALENDAR"))
}

/// One line of the file: what it names, what is said of that, and its value as written.
#[derive(Debug, Clone)]
pub(crate) struct Line {
    name: String,
    params: Vec<(String, String)>,
    pub(crate) value: String,
}

impl Line {
    fn read(line: &str) -> Option<Self> {
        let mut parts = Vec::new();
        let (mut quoted, mut from) = (false, 0);
        let mut value = None;
        for (at, c) in line.char_indices() {
            match c {
                '"' => quoted = !quoted,
                ';' | ':' if !quoted => {
                    parts.push(&line[from..at]);
                    from = at + 1;
                    if c == ':' {
                        value = Some(&line[from..]);
                        break;
                    }
                }
                _ => {}
            }
        }
        let value = value?.to_owned();
        let mut parts = parts.into_iter();
        // A group before a name ("item1.URL") is an address book's, and says nothing here.
        let name = parts.next()?.rsplit('.').next()?.trim().to_ascii_uppercase();
        let params = parts
            .filter_map(|part| part.split_once('='))
            .map(|(name, said)| (name.trim().to_ascii_uppercase(), said.trim_matches('"').to_owned()))
            .collect();
        Some(Self { name, params, value })
    }

    pub(crate) fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(param, _)| param == name).map(|(_, said)| said.as_str())
    }

    /// Its value, where it is text (RFC 5545, 3.3.11).
    fn text(&self) -> String {
        let mut text = String::with_capacity(self.value.len());
        let mut chars = self.value.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n' | 'N') => text.push('\n'),
                    Some(other) => text.push(other),
                    None => {}
                },
                c => text.push(c),
            }
        }
        text.trim().to_owned()
    }
}

/// What stands between a `BEGIN` and its `END`.
#[derive(Debug, Clone, Default)]
pub(crate) struct Part {
    /// Whether the file goes no further than something in it, its last calendar never ended.
    pub(crate) cut_short: bool,
    pub(crate) kind: String,
    lines: Vec<Line>,
    pub(crate) parts: Vec<Part>,
}

impl Part {
    /// The calendar `text` holds, or several one after another, as one part of parts. One never ended
    /// ends with the file, and nothing further in than [`DEEPEST`] is read.
    pub(crate) fn read(text: &str) -> Self {
        // Folded lines are one line: what follows begins with a space.
        let text = text.replace("\r\n", "\n").replace('\r', "\n").replace("\n ", "").replace("\n\t", "");
        let mut open = vec![Self::default()];
        let mut whole = false;
        let mut deeper = 0_usize;
        for line in text.lines().filter_map(Line::read) {
            match line.name.as_str() {
                "BEGIN" if open.len() > DEEPEST => deeper += 1,
                "END" if deeper > 0 => deeper -= 1,
                _ if deeper > 0 => {}
                "BEGIN" => open.push(Self { kind: line.value.trim().to_ascii_uppercase(), ..Self::default() }),
                "END" if open.len() > 1 => {
                    whole = open.len() == 2 && line.value.trim().eq_ignore_ascii_case("VCALENDAR");
                    let ended = open.pop().unwrap_or_default();
                    open.last_mut().expect("the first is never ended").parts.push(ended);
                }
                "END" => {}
                _ => open.last_mut().expect("the first is never ended").lines.push(line),
            }
        }
        let cut_short = open.len() > 1 || deeper > 0 || !whole;
        while open.len() > 1 {
            let ended = open.pop().unwrap_or_default();
            open.last_mut().expect("the first is never ended").parts.push(ended);
        }
        Self { cut_short, ..open.remove(0) }
    }

    pub(crate) fn line(&self, name: &str) -> Option<&Line> {
        self.lines.iter().find(|line| line.name == name)
    }

    fn lines<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Line> {
        self.lines.iter().filter(move |line| line.name == name)
    }

    pub(crate) fn text(&self, name: &str) -> String {
        self.line(name).map(Line::text).unwrap_or_default()
    }
}

/// When something is, as written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum At {
    Day(Date),
    Time(DateTime, Zone),
}

/// The clock a time is by.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Zone {
    /// Whatever the person's is.
    Floating,
    /// Greenwich's: a moment, whose place is not said.
    Utc,
    Named(TzName, TimeZone),
}

impl At {
    /// Whether it is a moment, the same wherever the person is.
    pub(crate) fn has_place(&self) -> bool {
        matches!(self, Self::Time(_, Zone::Utc | Zone::Named(..)))
    }

    pub(crate) fn date(&self) -> Date {
        match self {
            Self::Day(date) => *date,
            Self::Time(at, _) => at.date(),
        }
    }

    /// The moment it is, by its own clock, or by that of `zone` where it floats.
    fn moment(&self, zone: &TimeZone) -> Option<Timestamp> {
        match self {
            Self::Time(at, Zone::Utc) => TimeZone::UTC.to_timestamp(*at),
            Self::Time(at, Zone::Named(_, own)) => own.to_timestamp(*at),
            Self::Time(at, Zone::Floating) => zone.to_timestamp(*at),
            Self::Day(date) => zone.to_timestamp(date.at(0, 0, 0, 0)),
        }
        .ok()
    }

    /// By the clock of `zone`, or as it is written where either floats.
    pub(crate) fn by(&self, zone: Option<&TimeZone>) -> DateTime {
        match self {
            Self::Day(date) => date.at(0, 0, 0, 0),
            Self::Time(at, own) => {
                let own = match own {
                    Zone::Floating => return *at,
                    Zone::Utc => TimeZone::UTC,
                    Zone::Named(_, own) => own.clone(),
                };
                let Some(zone) = zone else { return *at };
                own.to_timestamp(*at).map_or(*at, |moment| zone.to_datetime(moment))
            }
        }
    }
}

/// The zones a file explains, and what each name it uses turned out to be.
pub(crate) struct Zones<'a> {
    explained: BTreeMap<String, &'a Part>,
    clock: &'a Clock,
    /// Each name asked about already: every time in a file names its zone.
    found: RefCell<HashMap<String, Option<Zone>>>,
}

impl Zones<'_> {
    /// The zone the file calls `name`: by that name, by what Windows calls it, or by the rules the file
    /// explains it with.
    fn find(&self, name: &str) -> Option<Zone> {
        if let Some(found) = self.found.borrow().get(name) {
            return found.clone();
        }
        let found = self.look_for(name);
        self.found.borrow_mut().insert(name.to_owned(), found.clone());
        found
    }

    fn look_for(&self, name: &str) -> Option<Zone> {
        let known = |name: &str| TimeZone::get(name).ok().map(|zone| Zone::Named(TzName::new(zone.iana_name().unwrap_or(name)), zone));
        let name = name.trim();
        if let Some(zone) = known(name).or_else(|| known(windows_zones::zone_of(name)?)) {
            return Some(zone);
        }
        // Behind a name of the program's own: "/mozilla.org/20070129_1/Europe/London".
        let parts: Vec<&str> = name.split('/').collect();
        if let Some(zone) = (1..parts.len()).find_map(|from| known(&parts[from..].join("/")).filter(|_| parts.len() - from > 1)) {
            return Some(zone);
        }
        let explained = self.explained.get(name)?;
        if let Some(zone) = explained.line("X-LIC-LOCATION").and_then(|line| known(line.value.trim())) {
            return Some(zone);
        }
        self.by_rules(explained)
    }

    /// The zone whose clocks go as `explained` says: the person's own where it does, else one most
    /// people live by.
    fn by_rules(&self, explained: &Part) -> Option<Zone> {
        let last = |kind: &str| {
            let of_kind = explained.parts.iter().filter(|part| part.kind == kind);
            let read = of_kind.filter_map(|part| Some((offset(&part.line("TZOFFSETTO")?.value)?, month_of(part), part.text("DTSTART"))));
            read.max_by(|a, b| a.2.cmp(&b.2))
        };
        let standard = last("STANDARD").or_else(|| last("DAYLIGHT"))?;
        let summer = last("DAYLIGHT");
        let year = self.clock.now.year();
        let alike = |zone: &TimeZone| {
            // In the middle of a month its summer time is in, and of one it is not; next year too, since
            // a place may give summer time up.
            let holds = |month: i8, is: Offset| {
                [year, year.saturating_add(1)].into_iter().all(|year| {
                    let noon = Date::new(year, month, 15).ok().map(|day| day.at(12, 0, 0, 0));
                    noon.and_then(|at| zone.to_timestamp(at).ok()).is_some_and(|moment| zone.to_offset(moment) == is)
                })
            };
            match &summer {
                Some((is, Some(begins), _)) => {
                    let after = |months: i8| (begins - 1 + months).rem_euclid(12) + 1;
                    holds(after(1), *is) && holds(after(11), standard.0)
                }
                _ => holds(1, standard.0) && holds(7, standard.0),
            }
        };
        let own = self.clock.now.time_zone();
        let own = own.iana_name().map(|name| (name.to_owned(), own.clone()));
        let others = windows_zones::all().filter_map(|name| Some((name.to_owned(), TimeZone::get(name).ok()?)));
        own.into_iter().chain(others).find(|(_, zone)| alike(zone)).map(|(name, zone)| Zone::Named(TzName::new(name), zone))
    }
}

/// The month `part` of a zone's explanation begins in each year.
fn month_of(part: &Part) -> Option<i8> {
    let by_rule = part.line("RRULE").and_then(|rule| rule_part(&rule.value, "BYMONTH")?.parse().ok());
    by_rule.or_else(|| part.line("DTSTART")?.value.get(4..6)?.parse().ok()).filter(|month| (1..=12).contains(month))
}

/// "-0500", "+0530", "+005328".
fn offset(text: &str) -> Option<Offset> {
    let text = text.trim();
    let (sign, digits) = (if text.starts_with('-') { -1 } else { 1 }, text.trim_start_matches(['+', '-']));
    let two = |at: usize| digits.get(at..at + 2).map_or(Some(0), |two| two.parse::<i32>().ok());
    digits.get(..4)?;
    Offset::from_seconds(sign * (two(0)? * 3600 + two(2)? * 60 + two(4)?)).ok()
}

/// What `rule` says of `name`.
fn rule_part<'a>(rule: &'a str, name: &str) -> Option<&'a str> {
    rule.split(';').filter_map(|part| part.split_once('=')).find(|(part, _)| part.trim().eq_ignore_ascii_case(name)).map(|(_, said)| said.trim())
}

/// "P1D", "PT1H30M", "P2W", in minutes, no more of them than a block can last, and whether it is of whole
/// days alone.
fn length(text: &str) -> Option<(i64, bool)> {
    let text = text.trim().trim_start_matches('+').strip_prefix('P')?;
    let (mut minutes, mut number, mut days) = (0_i64, String::new(), true);
    for c in text.chars() {
        let each = match c {
            '0'..='9' => {
                number.push(c);
                continue;
            }
            'T' => {
                days = false;
                continue;
            }
            'W' => 7 * 24 * 60,
            'D' => 24 * 60,
            'H' => 60,
            'M' => 1,
            'S' => 0,
            _ => return None,
        };
        minutes = minutes.checked_add(number.parse::<i64>().ok()?.checked_mul(each)?)?;
        number.clear();
    }
    number.is_empty().then_some((minutes.min(i64::from(BlockSeries::LONGEST_DAYS) * 24 * 60), days))
}

/// A value naming a day, or a time on it.
fn at(value: &str, zone: &Zone) -> Option<At> {
    let value = value.trim();
    // A period's start, in an `RDATE`.
    let value = value.split('/').next()?;
    let (day, time) = value.split_once(['T', 't']).map_or((value, None), |(day, time)| (day, Some(time)));
    let day = Date::strptime("%Y%m%d", day).ok()?;
    let Some(time) = time else { return Some(At::Day(day)) };
    let (time, utc) = time.strip_suffix(['Z', 'z']).map_or((time, false), |time| (time, true));
    let two = |at: usize| time.get(at..at + 2)?.parse::<i8>().ok();
    let time = Time::new(two(0)?, two(2)?, 0, 0).ok()?;
    Some(At::Time(day.to_datetime(time), if utc { Zone::Utc } else { zone.clone() }))
}

/// Reads a calendar.
pub(crate) fn read(text: &str, clock: &Clock) -> Result<Events, Refusal> {
    read_but(&Part::read(text), clock, |_, _| Ok(false))
}

/// Reads a calendar, but for each part of it that `other` takes, and says it took, as something else than
/// an event.
pub(crate) fn read_but(file: &Part, clock: &Clock, mut other: impl FnMut(&Reader, &Part) -> Result<bool, Refusal>) -> Result<Events, Refusal> {
    let mut events = Events::default();
    for calendar in file.parts.iter().filter(|part| part.kind == "VCALENDAR") {
        let explained = calendar.parts.iter().filter(|part| part.kind == "VTIMEZONE").map(|part| (part.text("TZID"), part)).collect();
        let zones = Zones { explained, clock, found: RefCell::default() };
        let reader = Reader { zones, clock, ours: calendar.text("PRODID").contains("//Lumenna//") };
        let method = calendar.text("METHOD").to_ascii_uppercase();
        let off = method == "CANCEL";
        let answers = matches!(method.as_str(), "REPLY" | "REFRESH" | "COUNTER" | "DECLINECOUNTER");

        // An event and its days that are otherwise come under one name, in any order.
        let mut named: Vec<(String, Vec<&Part>)> = Vec::new();
        let mut places: HashMap<String, usize> = HashMap::new();
        for part in &calendar.parts {
            if part.kind != "VTIMEZONE" && other(&reader, part)? {
                continue;
            }
            match part.kind.as_str() {
                "VEVENT" if answers => events.odd(EventOdd::Answer),
                "VEVENT" => {
                    let uid = Some(part.text("UID")).filter(|uid| !uid.is_empty());
                    let uid = uid.unwrap_or_else(|| format!("{} {}", part.text("DTSTART"), part.text("SUMMARY")));
                    if let Some(at) = places.get(&uid) {
                        named[*at].1.push(part);
                    } else {
                        places.insert(uid.clone(), named.len());
                        named.push((uid, vec![part]));
                    }
                }
                "VTIMEZONE" => {}
                _ => events.odd(EventOdd::NoEvent),
            }
        }
        events.room_for(named.len())?;
        for (uid, parts) in named {
            reader.event(&uid, &parts, off, &mut events)?;
            events.room_for(0)?;
        }
    }
    Ok(events)
}

impl Events {
    fn odd(&mut self, odd: EventOdd) {
        *self.odd.entry(odd).or_default() += 1;
    }

    /// Refuses `more` beside what there is than are taken in at once.
    fn room_for(&self, more: usize) -> Result<(), Refusal> {
        if self.blocks.len() + self.days.len() + more > MOST_TASKS { Err(too_many()) } else { Ok(()) }
    }

    /// [`room_for`](Self::room_for), asked before each day of an event is made a block: a short line can
    /// ask for thousands, each with the event's notes over again.
    fn few_enough(&mut self, more: usize, uid: &str, copied: &BlockSeries) -> Result<(), Refusal> {
        self.room_for(more)?;
        let texts = [Some(&copied.title), Some(&copied.notes), copied.location.as_ref(), copied.link.as_ref()];
        self.copied += uid.len() + texts.into_iter().flatten().map(String::len).sum::<usize>();
        if self.copied > MOST_COPIED { Err(too_many()) } else { Ok(()) }
    }
}

fn too_many() -> Refusal {
    Refusal::new(format!("it holds more events than Lumenna takes in at once, which is {MOST_TASKS}, or fewer with long notes"))
}

fn is_off(part: &Part) -> bool {
    part.text("STATUS").eq_ignore_ascii_case("CANCELLED")
}

pub(crate) struct Reader<'a> {
    zones: Zones<'a>,
    pub(crate) clock: &'a Clock,
    /// Whether Lumenna wrote the file, whose blocks' kinds are then said.
    ours: bool,
}

impl Reader<'_> {
    /// What `line` says of when, and whether its zone is one nobody knows.
    pub(crate) fn at(&self, line: &Line) -> Option<(At, bool)> {
        self.each(line).next()
    }

    /// Each day or time `line` lists.
    fn each<'l>(&self, line: &'l Line) -> impl Iterator<Item = (At, bool)> + use<'l> {
        let named = line.param("TZID").map(|name| self.zones.find(name));
        let unknown = matches!(named, Some(None));
        let zone = named.flatten().unwrap_or(Zone::Floating);
        line.value.split(',').filter_map(move |value| Some((at(value, &zone)?, unknown)))
    }

    /// Reads what the file says of the event `uid`.
    fn event(&self, uid: &str, parts: &[&Part], off: bool, events: &mut Events) -> Result<(), Refusal> {
        // Said twice, the later version is the one that counts, of the event as of each of its days.
        let version = |part: &Part| part.text("SEQUENCE").parse::<u64>().unwrap_or(0);
        let mut whole: Option<&Part> = None;
        let mut days: Vec<&Part> = Vec::new();
        let mut places: HashMap<String, usize> = HashMap::new();
        for part in parts.iter().copied() {
            let held = match part.line("RECURRENCE-ID") {
                None => whole.get_or_insert(part),
                Some(line) => {
                    // One day is one day, whichever clock each says it by.
                    let day = self.at(line).map_or_else(|| line.value.clone(), |(at, _)| at.by(Some(&TimeZone::UTC)).to_string());
                    let place = *places.entry(day).or_insert(days.len());
                    if place == days.len() {
                        days.push(part);
                    }
                    &mut days[place]
                }
            };
            if version(part) >= version(held) {
                *held = part;
            }
        }
        if parts.iter().any(|part| part.line("ATTENDEE").is_some() || part.parts.iter().any(|part| part.kind == "VALARM")) {
            *events.odd.entry(EventOdd::LeftOut).or_default() = 1;
        }
        let Some(whole) = whole else {
            for day in days {
                self.lone_day(uid, day, off, events);
                events.room_for(0)?;
            }
            return Ok(());
        };
        if off || is_off(whole) {
            events.cancelled.push(uid.to_owned());
            return Ok(());
        }
        let Some(mut series) = self.block(whole, events) else {
            events.odd(EventOdd::NoDay);
            return Ok(());
        };
        let zone = series.timezone.as_ref().and_then(|zone| zone.get().ok());
        let mut told = BTreeMap::new();
        // Its days that are to be blocks of their own, by what each is known by.
        let mut apart: BTreeMap<String, BlockSeries> = BTreeMap::new();

        if let Some(rule) = whole.line("RRULE") {
            match repeats(&rule.value, &series, zone.as_ref()) {
                Some((rule, end)) => (series.rrule, series.end_date) = (Some(rule), end),
                None => events.odd(EventOdd::Rule),
            }
        }
        let rule = series.rrule.as_deref().and_then(|rule| Rule::parse(rule).ok());
        let first = rule.as_ref().and_then(|rule| rule.first_from(series.start_date).ok());
        if first.is_some_and(|first| first != Some(series.start_date)) {
            // Its first day is one of its days whatever its rule says (RFC 5545, 3.8.5.3).
            apart.insert(apart_id(uid, &At::Day(series.start_date), None, None), alone(&series, series.start_date));
        }
        let added = || whole.lines("RDATE").flat_map(|line| self.each(line)).map(|(added, _)| added);
        // Those of the days added that its rule gives already, each of which is one day and not two.
        let on = added().map(|added| added.by(zone.as_ref()).date()).filter(|day| series.end_date.is_none_or(|end| *day <= end)).collect();
        let given = rule.and_then(|rule| rule.given(series.start_date, &on).ok()).unwrap_or_default();
        for added in added() {
            let at = added.by(zone.as_ref());
            // One that names a day alone is at the event's own time.
            let timed = series.days.is_none() && matches!(added, At::Time(..));
            let time = if timed { at.time() } else { series.start_time };
            if time == series.start_time && (at.date() == series.start_date || given.contains(&at.date())) {
                continue;
            }
            events.few_enough(apart.len() + 2, uid, &series)?;
            apart.insert(apart_id(uid, &added, zone.as_ref(), Some(&series)), BlockSeries { start_time: time, ..alone(&series, at.date()) });
        }
        // One the file added, else one its rule gives, else the event itself, which has no other.
        let mut its_own = true;
        let mut cancel = |day: Date, id: &str, apart: &mut BTreeMap<String, BlockSeries>, told: &mut BTreeMap<Date, ExceptionAction>| {
            if apart.remove(id).is_none() {
                its_own &= series.is_recurring() || day != series.start_date;
                told.insert(day, ExceptionAction::Cancelled);
            }
        };
        for (off, _) in whole.lines("EXDATE").flat_map(|line| self.each(line)) {
            cancel(off.by(zone.as_ref()).date(), &apart_id(uid, &off, zone.as_ref(), Some(&series)), &mut apart, &mut told);
        }
        let mut itself = None;
        for part in days {
            let Some((was, _)) = part.line("RECURRENCE-ID").and_then(|line| self.at(line)) else { continue };
            let day = was.by(zone.as_ref()).date();
            let id = apart_id(uid, &was, zone.as_ref(), Some(&series));
            if is_off(part) {
                cancel(day, &id, &mut apart, &mut told);
            } else if let Some(one) = self.block(part, events) {
                if let Some(added) = apart.get_mut(&id) {
                    *added = one;
                    continue;
                }
                if !series.is_recurring() && day == series.start_date {
                    itself = Some(one);
                    continue;
                }
                let (action, moved) = change(&series, &one, day);
                if moved {
                    events.few_enough(apart.len() + 2, uid, &one)?;
                    apart.insert(id, one);
                } else if has_own_notes(&series, &one) {
                    events.odd(EventOdd::Notes);
                }
                told.insert(day, action);
            }
        }
        if !series.is_recurring() {
            told.clear();
        }
        if its_own {
            events.blocks.push(Told { external_id: uid.to_owned(), record: itself.unwrap_or(series), says: SAYS, days: told });
        }
        for (id, one) in apart {
            events.odd(EventOdd::Apart);
            events.blocks.push(by_itself(id, one));
        }
        Ok(())
    }

    /// One day of a repeating event, sent without it.
    fn lone_day(&self, uid: &str, part: &Part, off: bool, events: &mut Events) {
        let Some((was, _)) = part.line("RECURRENCE-ID").and_then(|line| self.at(line)) else { return events.odd(EventOdd::NoDay) };
        let now = if off || is_off(part) { None } else { self.block(part, events) };
        if now.is_none() && !(off || is_off(part)) {
            return events.odd(EventOdd::NoDay);
        }
        events.days.push(LoneDay { uid: uid.to_owned(), was, now });
    }

    /// The event `part` as a block that happens once; none where it says no day.
    fn block(&self, part: &Part, events: &mut Events) -> Option<BlockSeries> {
        let (starts, unknown) = self.at(part.line("DTSTART")?)?;
        if unknown {
            events.odd(EventOdd::Zone);
        }
        let repeats = part.line("RRULE").is_some();
        let own = self.clock.now.time_zone();
        // A moment that names no place is on the person's clock; one that repeats keeps its own, or it
        // would be an hour out half the year.
        let zone = match &starts {
            At::Day(_) | At::Time(_, Zone::Floating) => None,
            At::Time(_, Zone::Named(name, zone)) => Some((name.clone(), zone.clone())),
            At::Time(_, Zone::Utc) if repeats => Some((TzName::new("UTC"), TimeZone::UTC)),
            At::Time(_, Zone::Utc) => Some((TzName::new(own.iana_name().unwrap_or("UTC")), if own.iana_name().is_some() { own.clone() } else { TimeZone::UTC })),
        };
        let from = starts.by(zone.as_ref().map(|(_, zone)| zone));
        let ends = part.line("DTEND").and_then(|line| self.at(line)).map(|(ends, _)| ends);
        let lasts = part.line("DURATION").and_then(|line| length(&line.value));

        // As Lumenna's own calendar file writes it (`lumenna_store::export`).
        let kind = match part.text("CATEGORIES").as_str() {
            "work" if self.ours => BlockKind::Work,
            "break" if self.ours => BlockKind::Break,
            _ => BlockKind::Event,
        };
        let mut block = BlockSeries::one_off(title(part), kind, from.date(), from.time(), NO_END_MINS).ok()?;
        block.notes = part.text("DESCRIPTION");
        block.location = outside::place(&part.text("LOCATION"));
        block.link = link(part);
        block.timezone = zone.as_ref().map(|(name, _)| name.clone());

        if let At::Day(day) = starts {
            let days = match (&ends, lasts) {
                (Some(ends), _) => days_between(day, ends.date()),
                (None, Some((minutes, _))) => minutes / (24 * 60),
                (None, None) => 1,
            };
            block.days = Some(whole_days(days));
            return Some(block);
        }
        let minutes = match (&ends, lasts) {
            // A real length: over a night the clocks change, an hour more or less. Each by its own clock,
            // since the person's has one hour of that night twice.
            (Some(to @ At::Time(at, _)), _) => match &zone {
                Some((_, zone)) => starts.moment(zone).zip(to.moment(zone)).map(|(from, to)| to.duration_since(from).as_mins()),
                None => Some(from.duration_until(*at).as_mins()),
            },
            (Some(At::Day(day)), _) => Some(days_between(from.date(), *day) * 24 * 60),
            (None, lasts) => lasts.map(|(minutes, _)| minutes),
        };
        match minutes {
            Some(minutes) if minutes > i64::from(BlockSeries::LONGEST_MINS) => {
                events.odd(EventOdd::Long);
                let ends = ends.as_ref().map(|ends| ends.by(zone.as_ref().map(|(_, zone)| zone)));
                let to = ends.or_else(|| from.checked_add(SignedDuration::from_mins(minutes)).ok()).unwrap_or(from);
                // One ending as a day begins has nothing of that day.
                let last = if to.time() == Time::midnight() { to.date().yesterday().unwrap_or(to.date()) } else { to.date() };
                block.days = Some(whole_days(days_between(from.date(), last) + 1));
                let when = format!("{} to {}", said(from), said(to));
                block.notes = if block.notes.is_empty() { when } else { format!("{when}\n\n{}", block.notes) };
                block.timezone = None;
            }
            Some(minutes @ 1..) => block.duration_mins = u32::try_from(minutes).unwrap_or(NO_END_MINS),
            _ => events.odd(EventOdd::NoEnd),
        }
        Some(block)
    }
}

/// A moment as it is written in an event's notes, the same whatever the clock it is read by.
fn said(at: DateTime) -> String {
    format!("{} at {}", lumenna_core::time::long_date(at.date()), lumenna_core::time::time_text(at.time()))
}

fn days_between(from: Date, to: Date) -> i64 {
    from.duration_until(to).as_hours() / 24
}

fn whole_days(days: i64) -> u32 {
    u32::try_from(days.clamp(1, i64::from(BlockSeries::LONGEST_DAYS))).unwrap_or(1)
}

fn title(part: &Part) -> String {
    let title = summary(part);
    if title.is_empty() { "Event with no name".to_owned() } else { title }
}

/// What it is called, on one line.
pub(crate) fn summary(part: &Part) -> String {
    part.text("SUMMARY").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The link that joins it: where a calendar says one, else where the place is one, else its own page.
fn link(part: &Part) -> Option<String> {
    const JOINS: [&str; 5] = ["CONFERENCE", "X-GOOGLE-CONFERENCE", "X-MICROSOFT-SKYPETEAMSMEETINGURL", "LOCATION", "URL"];
    JOINS.iter().flat_map(|name| part.lines(name)).map(Line::text).find(|link| outside::opens(link))
}

/// `rule` as a block keeps it, and the last day it says; none where it does not read. A rule's end is a
/// day of the block's own, however it is written.
fn repeats(rule: &str, series: &BlockSeries, zone: Option<&TimeZone>) -> Option<(String, Option<Date>)> {
    let rule: String = rule.trim().trim_end_matches(';').to_ascii_uppercase();
    let until = rule_part(&rule, "UNTIL").map(|until| at(until, &Zone::Floating));
    let end = match until {
        Some(None) => return None,
        Some(Some(until)) => {
            let end = until.by(zone);
            // Ended before that day's.
            let before = matches!(until, At::Time(..)) && series.days.is_none() && end.time() < series.start_time;
            Some(if before { end.date().yesterday().ok()? } else { end.date() })
        }
        None => None,
    };
    let kept: Vec<&str> = rule.split(';').filter(|part| !part.starts_with("UNTIL=")).collect();
    let rule = kept.join(";");
    let first = Rule::parse(&rule).ok()?.first_from(series.start_date).ok()?;
    first.is_some().then_some((rule, end))
}

/// `series` on `day` alone.
fn alone(series: &BlockSeries, day: Date) -> BlockSeries {
    BlockSeries { start_date: day, end_date: Some(day), rrule: None, ..series.clone() }
}

/// A day of an event as a source tells of it by itself, known by `id` ([`apart_id`]).
fn by_itself(id: String, record: BlockSeries) -> Told<BlockSeries> {
    Told { external_id: id, record, says: SAYS, days: BTreeMap::new() }
}

/// What `one`, the day `day` of `series` as it is to be, changes of it, and whether that is more than a
/// block can have otherwise of a day: another day, another clock, or a time where it has none.
fn change(series: &BlockSeries, one: &BlockSeries, day: Date) -> (ExceptionAction, bool) {
    // By the clock of the event it is a day of, which may be written in another.
    let zones = |block: &BlockSeries| block.timezone.as_ref().and_then(|zone| zone.get().ok());
    let mut starts = one.start_date.to_datetime(one.start_time);
    if one.timezone != series.timezone {
        let moment = zones(one).and_then(|zone| zone.to_timestamp(starts).ok());
        let Some((moment, zone)) = moment.zip(zones(series)) else { return (ExceptionAction::Cancelled, true) };
        starts = zone.to_datetime(moment);
    }
    if starts.date() != day || one.days != series.days {
        return (ExceptionAction::Cancelled, true);
    }
    let differs = |here: &Option<String>, there: &Option<String>| (here != there).then(|| here.clone().unwrap_or_default());
    let change = DayChange {
        start_time: (starts.time() != series.start_time).then_some(starts.time()),
        duration_mins: (one.duration_mins != series.duration_mins).then_some(one.duration_mins),
        title: (one.title != series.title).then(|| one.title.clone()),
        location: differs(&one.location, &series.location),
        link: differs(&one.link, &series.link),
        ..DayChange::default()
    };
    (ExceptionAction::Modified(change), false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};

    /// Reads `events`, in a calendar of nobody's in particular, in New York.
    fn events(text: &str) -> Events {
        let now = "2026-12-29T10:00:00[America/New_York]".parse().unwrap();
        let clock = Clock { now, week_start: jiff::civil::Weekday::Monday, day_first: None };
        let text = if text.contains("VCALENDAR") { text.to_owned() } else { format!("BEGIN:VCALENDAR\r\nPRODID:-//Test//EN\r\n{text}\r\nEND:VCALENDAR\r\n") };
        read(&text, &clock).unwrap()
    }

    fn event(lines: &str) -> String {
        format!("BEGIN:VEVENT\nUID:a@example.com\nSUMMARY:Review\n{lines}\nEND:VEVENT")
    }

    fn only(text: &str) -> BlockSeries {
        let read = events(text);
        assert_eq!(read.blocks.len(), 1, "{read:?}");
        read.blocks[0].record.clone()
    }

    fn shown(text: &str) -> Vec<String> {
        let mut shown: Vec<String> = events(text)
            .blocks
            .iter()
            .flat_map(|told| {
                let but = |day: Date| told.days.get(&day);
                let days = lumenna_core::recur::expand(&told.record, but, &(date(2027, 1, 1)..=date(2027, 1, 31))).unwrap();
                days.into_iter().map(|day| format!("{} {}", day.date.day(), day.start_time.hour())).collect::<Vec<_>>()
            })
            .collect();
        shown.sort();
        shown
    }

    #[test]
    fn a_day_taken_out_is_not_there_however_it_came_to_be() {
        // Added by the file, or the first of a rule that does not have it.
        assert_eq!(shown(&event("DTSTART:20270104T090000\nRDATE:20270106T090000,20270107T090000\nEXDATE:20270106T090000")), ["4 9", "7 9"]);
        assert_eq!(shown(&event("DTSTART:20270105T090000\nRRULE:FREQ=WEEKLY;BYDAY=MO;COUNT=2\nEXDATE:20270105T090000")), ["11 9", "18 9"]);
        // One the file adds that its rule gives already is that day, once.
        let twice = "DTSTART:20270104T090000\nRRULE:FREQ=DAILY;COUNT=3\nRDATE:20270105T090000,20270106T150000";
        assert_eq!(shown(&event(twice)), ["4 9", "5 9", "6 15", "6 9"]);
        assert_eq!(shown(&event(&format!("{twice}\nEXDATE:20270105T090000"))), ["4 9", "6 15", "6 9"]);
        // However far apart they are.
        let far = "DTSTART:20270104T090000\nRRULE:FREQ=DAILY\nRDATE:20270105T090000,20670105T090000\nEXDATE:20270105T090000,20670105T090000";
        let far = events(&event(far));
        assert_eq!((far.blocks.len(), far.blocks[0].days.len()), (1, 2));
        // The event itself, whose other days are only added.
        assert_eq!(shown(&event("DTSTART:20270104T090000\nRDATE:20270106T090000\nEXDATE:20270104T090000")), ["6 9"]);
        let days = event("DTSTART:20270104T090000\nRDATE:20270106T090000");
        let moved = event("RECURRENCE-ID:20270104T090000\nDTSTART:20270105T110000");
        assert_eq!(shown(&format!("{days}\n{moved}")), ["5 11", "6 9"]);
        let off = event("RECURRENCE-ID:20270104T090000\nDTSTART:20270104T090000\nSTATUS:CANCELLED");
        assert_eq!(shown(&format!("{days}\n{off}")), ["6 9"]);
    }

    #[test]
    fn a_day_said_by_two_clocks_is_as_the_later_version_has_it() {
        let every = event("DTSTART;TZID=Europe/Berlin:20270104T090000\nRRULE:FREQ=DAILY;COUNT=2");
        let later = event("RECURRENCE-ID;TZID=Europe/Berlin:20270105T090000\nSEQUENCE:2\nDTSTART;TZID=Europe/Berlin:20270105T150000");
        let sooner = event("RECURRENCE-ID:20270105T080000Z\nSEQUENCE:1\nDTSTART;TZID=Europe/Berlin:20270105T120000");
        assert_eq!(shown(&format!("{every}\n{later}\n{sooner}")), ["4 9", "5 15"]);
    }

    #[test]
    fn an_event_over_the_hour_there_is_twice_lasts_as_long_as_it_does() {
        // In New York on 1 November 2026, one o'clock is at 05:00 and at 06:00 of Greenwich's.
        for (from, to, minutes) in [("050000", "063000", 90), ("050000", "060000", 60), ("053000", "061500", 45)] {
            let block = only(&event(&format!("DTSTART:20261101T{from}Z\nDTEND:20261101T{to}Z")));
            assert_eq!(block.duration_mins, minutes, "{from} to {to}");
        }
        let day = only(&event("DTSTART;TZID=America/New_York:20261101T000000\nDTEND;TZID=America/New_York:20261102T000000"));
        assert_eq!(day.days, Some(1));
    }

    #[test]
    fn what_a_file_goes_too_far_in_or_on_for_is_no_harm() {
        let deep = "BEGIN:A\n".repeat(200_000);
        assert!(Part::read(&format!("BEGIN:VCALENDAR\n{deep}")).cut_short);
        let closed = format!("BEGIN:VCALENDAR\n{deep}{}{}\nEND:VCALENDAR", "END:A\n".repeat(200_000), event("DTSTART:20270108T090000"));
        assert_eq!(only(&closed).start_date, date(2027, 1, 8));
        let long = only(&event("DTSTART:20270108T090000\nDURATION:PT1000000000000000000M"));
        assert_eq!(long.days, Some(BlockSeries::LONGEST_DAYS));
    }

    #[test]
    fn a_time_is_kept_on_the_clock_it_is_written_by() {
        let outlook = only(&event("DTSTART;TZID=W. Europe Standard Time:20270108T090000\nDTEND;TZID=W. Europe Standard Time:20270108T094500"));
        assert_eq!(outlook.timezone, Some(TzName::new("Europe/Berlin")));
        assert_eq!((outlook.start_date, outlook.start_time, outlook.duration_mins), (date(2027, 1, 8), time(9, 0, 0, 0), 45));
        assert_eq!(outlook.kind, BlockKind::Event);

        let moment = only(&event("DTSTART:20270108T200000Z\nDURATION:PT1H30M"));
        assert_eq!((moment.start_time, moment.duration_mins, moment.timezone), (time(15, 0, 0, 0), 90, Some(TzName::new("America/New_York"))));

        let floating = only(&event("DTSTART:20270108T090000\nDTEND:20270108T100000"));
        assert_eq!((floating.start_time, floating.timezone), (time(9, 0, 0, 0), None));

        let mozilla = only(&event("DTSTART;TZID=/mozilla.org/20070129_1/Europe/London:20270108T090000\nDTEND:20270108T100000Z"));
        assert_eq!((mozilla.timezone, mozilla.duration_mins), (Some(TzName::new("Europe/London")), 60));
    }

    #[test]
    fn a_zone_of_a_name_nobody_knows_is_found_by_the_rules_it_comes_with() {
        let zone = "BEGIN:VTIMEZONE\nTZID:Customized Time Zone\nBEGIN:STANDARD\nDTSTART:16010101T020000\nTZOFFSETFROM:-0600\nTZOFFSETTO:-0700\nRRULE:FREQ=YEARLY;BYDAY=1SU;BYMONTH=11\nEND:STANDARD\nBEGIN:DAYLIGHT\nDTSTART:16010101T020000\nTZOFFSETFROM:-0700\nTZOFFSETTO:-0600\nRRULE:FREQ=YEARLY;BYDAY=2SU;BYMONTH=3\nEND:DAYLIGHT\nEND:VTIMEZONE\n";
        let start = "DTSTART;TZID=Customized Time Zone:20270108T090000\nDURATION:PT1H";
        let held = only(&format!("{zone}{}", event(start))).timezone.unwrap().get().unwrap();
        let noon = |month| held.to_timestamp(date(2027, month, 15).at(12, 0, 0, 0)).unwrap();
        assert_eq!(held.to_offset(noon(1)), Offset::from_hours(-7).unwrap());
        assert_eq!(held.to_offset(noon(7)), Offset::from_hours(-6).unwrap());

        let unknown = events(&event(start));
        assert_eq!(unknown.blocks[0].record.timezone, None);
        assert_eq!(unknown.odd.get(&EventOdd::Zone), Some(&1));
    }

    #[test]
    fn a_day_with_no_time_ends_the_day_before_its_end() {
        assert_eq!(only(&event("DTSTART;VALUE=DATE:20270108\nDTEND;VALUE=DATE:20270111")).days, Some(3));
        assert_eq!(only(&event("DTSTART;VALUE=DATE:20270108")).days, Some(1));
        let long = events(&event("DTSTART:20270108T180000\nDTEND:20270110T120000"));
        assert_eq!(long.blocks[0].record.days, Some(3));
        assert_eq!(long.odd.get(&EventOdd::Long), Some(&1));
        assert_eq!(long.blocks[0].record.notes, "Friday 8 January 2027 at 18:00 to Sunday 10 January 2027 at 12:00");
    }

    #[test]
    fn a_repeating_event_brings_its_days_that_are_otherwise() {
        let weekly = "DTSTART;TZID=America/New_York:20270104T090000\nDURATION:PT30M\nRRULE:FREQ=WEEKLY;BYDAY=MO;UNTIL=20270329T130000Z\nEXDATE;TZID=America/New_York:20270111T090000";
        let day = |of: &str, lines: &str| format!("BEGIN:VEVENT\nUID:a@example.com\nRECURRENCE-ID;TZID=America/New_York:{of}T090000\nSUMMARY:Review\n{lines}\nEND:VEVENT");
        let read = events(&format!(
            "{}\n{}\n{}\n{}",
            day("20270118", "DTSTART;TZID=America/New_York:20270118T100000\nDURATION:PT30M"),
            event(weekly),
            day("20270125", "DTSTART;TZID=America/New_York:20270126T090000\nDURATION:PT30M"),
            day("20270201", "STATUS:CANCELLED\nDTSTART;TZID=America/New_York:20270201T090000"),
        ));
        let series = &read.blocks[0];
        assert_eq!(series.record.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO"));
        assert_eq!(series.record.end_date, Some(date(2027, 3, 29)), "it ends at that day's own start, which summer time has moved");
        assert_eq!(series.days[&date(2027, 1, 11)], ExceptionAction::Cancelled);
        let later = DayChange { start_time: Some(time(10, 0, 0, 0)), ..DayChange::default() };
        assert_eq!(series.days[&date(2027, 1, 18)], ExceptionAction::Modified(later));
        assert_eq!(series.days[&date(2027, 1, 25)], ExceptionAction::Cancelled, "it is on another day");
        assert_eq!(series.days[&date(2027, 2, 1)], ExceptionAction::Cancelled);
        assert_eq!(read.blocks.len(), 2);
        assert_eq!((read.blocks[1].external_id.as_str(), read.blocks[1].record.start_date), ("a@example.com#lumenna-day=20270125", date(2027, 1, 26)));
    }

    #[test]
    fn a_day_added_keeps_its_time_midnight_too_and_one_with_notes_of_its_own_is_said() {
        let read = events(&format!(
            "{}\nBEGIN:VEVENT\nUID:a@example.com\nRECURRENCE-ID:20270118T090000\nSUMMARY:Review\nDTSTART:20270118T090000\nDURATION:PT30M\nDESCRIPTION:Bring figures\nEND:VEVENT",
            event("DTSTART:20270104T090000\nDURATION:PT30M\nRRULE:FREQ=WEEKLY;BYDAY=MO\nRDATE:20270102T000000,20270104T090000,20270102T150000,20270102T150000")
        ));
        let apart: Vec<_> = read.blocks[1..].iter().map(|told| (told.external_id.as_str(), told.record.start_time)).collect();
        assert_eq!(apart, [("a@example.com#lumenna-day=20270102T0000", Time::midnight()), ("a@example.com#lumenna-day=20270102T1500", time(15, 0, 0, 0))]);
        assert_eq!(read.odd.get(&EventOdd::Notes), Some(&1));
        assert_eq!((apart_of("a@example.com#lumenna-day=20270102T1500"), apart_of("a@example.com/20270102")), (Some("a@example.com"), None));
        for theirs in ["a#lumenna-day=notes", "a#lumenna-day=2027", "a#lumenna-day=20270102T15", "a#lumenna-day="] {
            assert_eq!(apart_of(theirs), None, "{theirs}");
        }
    }

    #[test]
    fn an_added_day_that_is_otherwise_is_one_block_as_it_is_now() {
        let added = event("DTSTART:20270104T090000\nDURATION:PT30M\nRRULE:FREQ=WEEKLY;BYDAY=MO\nRDATE:20270102T150000");
        let otherwise = |lines: &str| events(&format!("{added}\nBEGIN:VEVENT\nUID:a@example.com\nRECURRENCE-ID:20270102T150000\nSUMMARY:Longer\n{lines}\nEND:VEVENT"));
        let read = otherwise("DTSTART:20270102T160000\nDURATION:PT2H");
        assert!(read.blocks[0].days.is_empty());
        assert_eq!((read.blocks.len(), read.blocks[1].record.title.as_str()), (2, "Longer"));
        assert_eq!(otherwise("DTSTART:20270102T150000\nSTATUS:CANCELLED").blocks.len(), 1);
    }

    #[test]
    fn a_file_whose_days_would_repeat_its_notes_without_end_is_refused() {
        let now = "2026-12-29T10:00:00[America/New_York]".parse().unwrap();
        let clock = Clock { now, week_start: jiff::civil::Weekday::Monday, day_first: None };
        let day = |at: usize| Date::constant(2027, 1, 1).saturating_add(jiff::Span::new().days(i64::try_from(at).unwrap())).strftime("%Y%m%d").to_string();
        for (title, notes, days) in [(0, LARGEST / 100, 200), (LARGEST / 100, 0, 200), (0, 0, MOST_TASKS + 1)] {
            let added = (0..days).map(day).collect::<Vec<_>>().join(",");
            let text = format!("BEGIN:VCALENDAR\n{}\nEND:VCALENDAR", event(&format!("DTSTART:20260104T090000\nDURATION:PT30M\nLOCATION:{}\nDESCRIPTION:{}\nRDATE;VALUE=DATE:{added}", "p".repeat(title), "n".repeat(notes))));
            assert!(read(&text, &clock).is_err(), "{days}");
        }
    }

    #[test]
    fn a_file_of_more_events_or_days_than_are_taken_in_is_refused_before_they_are_made() {
        let now = "2026-12-29T10:00:00[America/New_York]".parse().unwrap();
        let clock = Clock { now, week_start: jiff::civil::Weekday::Monday, day_first: None };
        let day = |at: usize| date(2027, 1, 1).saturating_add(jiff::Span::new().days(i64::try_from(at).unwrap())).strftime("%Y%m%d").to_string();
        for alone in [false, true] {
            let one = |at: usize| {
                let of = if alone { format!("UID:a\nRECURRENCE-ID:{}\n", day(at)) } else { String::new() };
                format!("BEGIN:VEVENT\n{of}DTSTART:20270119\nSUMMARY:{at}\nEND:VEVENT\n")
            };
            let text = format!("BEGIN:VCALENDAR\n{}END:VCALENDAR", (0..=MOST_TASKS).map(one).collect::<String>());
            assert!(read(&text, &clock).is_err(), "{alone}");
        }
        // Few enough events, but a day added to one makes one too many.
        let each = |at: usize| format!("BEGIN:VEVENT\nUID:{at}\nDTSTART:20270119\nSUMMARY:{at}\n{}END:VEVENT\n", if at == 0 { "RDATE;VALUE=DATE:20270201\n" } else { "" });
        let of = |events: usize| read(&format!("BEGIN:VCALENDAR\n{}END:VCALENDAR", (0..events).map(each).collect::<String>()), &clock);
        assert!(of(MOST_TASKS).is_err());
        assert_eq!(of(MOST_TASKS - 1).unwrap().blocks.len(), MOST_TASKS);
    }

    #[test]
    fn of_one_day_said_twice_the_later_version_counts() {
        let day = |sequence: u8, hour: u8| event(&format!("RECURRENCE-ID:20270118T090000\nSEQUENCE:{sequence}\nDTSTART:20270118T{hour}0000\nDURATION:PT30M"));
        let alone = events(&format!("{}\n{}", day(2, 14), day(1, 11)));
        assert_eq!(alone.days.len(), 1);
        assert_eq!(alone.days[0].now.as_ref().unwrap().start_time, time(14, 0, 0, 0));
        let weekly = event("DTSTART:20270104T090000\nDURATION:PT30M\nRRULE:FREQ=WEEKLY;BYDAY=MO");
        let read = events(&format!("{}\n{weekly}\n{}", day(2, 14), day(1, 11)));
        let later = DayChange { start_time: Some(time(14, 0, 0, 0)), ..DayChange::default() };
        assert_eq!(read.blocks[0].days[&date(2027, 1, 18)], ExceptionAction::Modified(later));
    }

    #[test]
    fn a_first_day_its_rule_leaves_out_is_kept_as_one_of_its_own() {
        let read = events(&event("DTSTART:20270105T090000\nDURATION:PT30M\nRRULE:FREQ=WEEKLY;BYDAY=MO"));
        let days: Vec<_> = read.blocks.iter().map(|told| (told.record.start_date, told.record.rrule.is_some())).collect();
        assert_eq!(days, [(date(2027, 1, 5), true), (date(2027, 1, 5), false)]);
        let unread = events(&event("DTSTART:20270105T090000\nDURATION:PT30M\nRRULE:FREQ=HOURLY"));
        assert_eq!((unread.blocks[0].record.rrule.clone(), unread.odd.get(&EventOdd::Rule)), (None, Some(&1)));
    }

    #[test]
    fn a_day_sent_by_itself_is_told_by_the_clock_of_the_event_it_is_of() {
        let read = events(&event("RECURRENCE-ID:20270119T000000Z\nDTSTART:20270119T010000Z\nDURATION:PT30M"));
        assert!(read.blocks.is_empty());
        let series = BlockSeries {
            timezone: Some(TzName::new("America/New_York")),
            rrule: Some("FREQ=WEEKLY".to_owned()),
            ..BlockSeries::one_off("Review", BlockKind::Event, date(2027, 1, 4), time(19, 0, 0, 0), 30).unwrap()
        };
        let (day, action, apart) = read.days[0].of(&series);
        let later = DayChange { start_time: Some(time(20, 0, 0, 0)), ..DayChange::default() };
        assert_eq!((day, action), (date(2027, 1, 18), ExceptionAction::Modified(later)));
        assert!(apart.is_none());
        assert_eq!(read.days[0].alone().unwrap().external_id, "a@example.com#lumenna-day=20270118");
    }

    #[test]
    fn text_is_unfolded_and_unescaped_and_only_a_link_that_opens_is_one() {
        let read = only(&event("DTSTART:20270108T090000\nDURATION:PT1H\nDESCRIPTION:Bring\\, please\\;\\nthe \n draft\nLOCATION:https://meet.example.com/a\nURL:file:///etc/passwd"));
        assert_eq!(read.notes, "Bring, please;\nthe draft");
        assert_eq!(read.link.as_deref(), Some("https://meet.example.com/a"));
    }

    #[test]
    fn a_calling_off_and_an_answer_make_nothing() {
        let of = |method: &str| events(&format!("BEGIN:VCALENDAR\nMETHOD:{method}\n{}\nEND:VCALENDAR", event("DTSTART:20270108T090000\nDURATION:PT1H")));
        let off = of("CANCEL");
        assert!(off.blocks.is_empty());
        assert_eq!(off.cancelled, ["a@example.com"]);
        let answer = of("REPLY");
        assert!(answer.blocks.is_empty() && answer.cancelled.is_empty());
        assert_eq!(answer.odd.get(&EventOdd::Answer), Some(&1));
    }

    #[test]
    fn anything_at_all_is_read_without_a_panic() {
        for text in [
            "BEGIN:VCALENDAR", "BEGIN:VCALENDAR\nEND:VEVENT\nEND:VCALENDAR\nEND:VCALENDAR", "BEGIN:VCALENDAR\n:\n;:\n\"\nBEGIN:VEVENT",
        ] {
            events(text);
        }
        for lines in [
            "DTSTART:9999", "DTSTART:99991231T235959\nDURATION:P99999999W", "DTSTART:99991231\nDTEND:00010101", "DTSTART:20270108T0é00",
            "DTSTART:20270108T090000\nDTEND:20270108T080000", "DTSTART;TZID=:20270108T090000", "DTSTART;TZID=/:20270108T090000\nRRULE:UNTIL=;FREQ=DAILY",
            "DTSTART:20270108T090000\nRRULE:FREQ=DAILY;UNTIL=00000101\nRDATE:99991231T235959Z\nEXDATE:-1", "DURATION:PT99999999999999999999H\nDTSTART:20270108T090000",
            "DTSTART:-99990101T000000Z",
        ] {
            events(&event(lines));
        }
    }
}
