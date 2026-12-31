//! What this device's own apps hold, read as if from a service (`lumenna_records::device`): its
//! calendars and its contacts' birthdays, followed as those of an account are, and Apple's Reminders,
//! imported.
//!
//! A calendar here is written as iCalendar and read as any other is, so an event means the same
//! wherever it comes from. A platform says a repeating event's rule and each day it is on, and not
//! which its rule gives that are left out: those are found by reading it once and writing it again.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::ops::RangeInclusive;
use std::sync::{Arc, PoisonError};

use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use lumenna_core::model::{Due, ExternalProvider, Recurrence, TzName};
use lumenna_core::recur::{self, Rule};
use lumenna_import::{Clock, Found, FoundProject, FoundTask, Known, Odd, System, read_feed};
use lumenna_records::device::{BIRTHDAYS, DeviceCalendar, DeviceEvent, DevicePerson, DeviceReminder, YearlyDay, not_let, priority};

use super::dav::Listed;
use crate::Lumenna;
use crate::error::{LumennaError, Result};
use crate::types::{Change, ImportDone};

/// What a device hands over of what its own apps hold. Each is none where the person has not let
/// Lumenna read it; `may_ask` is whether they can be asked now, being there to ask.
pub trait DeviceData: Send + Sync {
    /// Its calendars, with what each holds between `from` and `to`.
    fn calendars(&self, from: Timestamp, to: Timestamp, may_ask: bool) -> Option<Vec<DeviceCalendar>>;
    /// The people in its contacts with a day to be remembered.
    fn people(&self, may_ask: bool) -> Option<Vec<DevicePerson>>;
    /// Its reminders.
    fn reminders(&self, may_ask: bool) -> Option<Vec<DeviceReminder>>;
}

/// The calendars this device has, each with what it holds as iCalendar.
pub(super) type Books = Vec<(Listed, Vec<u8>)>;

impl Lumenna {
    /// Says how what this device's own apps hold is read, where the platform hands it over.
    pub fn read_device_with(&self, data: impl DeviceData + 'static) {
        *self.device_data.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(data));
    }

    /// Whether this process hands over what this device's own apps hold.
    pub(super) fn reads_device(&self) -> bool {
        self.device_data.lock().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    /// What `read` gives of what this device holds, off the thread that asks: a platform may ask the
    /// person first.
    async fn read_here<T: Send + 'static>(&self, what: &str, read: impl FnOnce(&dyn DeviceData) -> Option<T> + Send + 'static) -> Result<T> {
        let data = self.device_data.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let data = data.ok_or_else(|| LumennaError::new(format!("Lumenna does not read this device's {what}")))?;
        #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
        let read = tokio::task::spawn_blocking(move || read(data.as_ref())).await.ok().flatten();
        #[cfg(all(target_family = "wasm", target_os = "unknown"))]
        let read = read(data.as_ref());
        read.ok_or_else(|| LumennaError::new(not_let(what)))
    }

    /// What this device holds that `service` is.
    pub(super) async fn books(&self, service: &str, (from, to): (Timestamp, Timestamp), clock: &Clock, may_ask: bool) -> Result<Books> {
        let device = crate::sync::this_node(&self.shared())?;
        let listed = |id: &str, name: String, colour: Option<String>| Listed {
            provider: ExternalProvider::Device,
            at: format!("{device}/{id}"),
            name,
            colour,
            zone: None,
            tag: None,
            kinds: Vec::new(),
            hidden: false,
        };
        if service == BIRTHDAYS {
            let people = self.read_here("contacts", move |data| data.people(may_ask)).await?;
            return Ok(vec![(listed("birthdays", "Birthdays".to_owned(), None), birthdays(&people, clock.now.date()).into_bytes())]);
        }
        let calendars = self.read_here("calendars", move |data| data.calendars(from, to, may_ask)).await?;
        let own = clock.now.time_zone();
        let whole = days_whole(from, to, own);
        let one = |calendar: &DeviceCalendar| {
            // Two accounts can each have a calendar of one name.
            let alike = calendars.iter().filter(|other| other.name == calendar.name).count() > 1;
            let name = if alike && !calendar.account.is_empty() { format!("{} ({})", calendar.name, calendar.account) } else { calendar.name.clone() };
            let holds = calendar.icalendar.clone().unwrap_or_else(|| icalendar(&calendar.events, clock, &whole));
            (listed(&calendar.id, name, calendar.colour.clone()), holds.into_bytes())
        };
        Ok(calendars.iter().map(one).collect())
    }

    /// Brings the reminders of this device's own app in, as a file of another app's is imported.
    pub(super) async fn import_reminders(&self) -> Result<Change> {
        let reminders = self.read_here("reminders", |data| data.reminders(true)).await?;
        let ImportDone { announcement, notices, created, .. } = self.take_found("Reminders", &found(&reminders), &ZonedDateTime::now())?;
        let mut change = Change { changed: created > 0, ..Change::unchanged(announcement) };
        change.notices.extend(notices);
        Ok(change)
    }
}

/// The people in `vcards` who have a day to be remembered, where a platform hands its contacts over so.
#[must_use]
pub fn people_in(vcards: &str) -> Vec<DevicePerson> {
    let day = |day: Option<lumenna_import::Yearly>| day.map(|(year, month, day)| YearlyDay { year, month, day });
    let people = lumenna_import::read_contacts(vcards).into_iter();
    people
        .map(|contact| DevicePerson { name: contact.name, birthday: day(contact.birthday), anniversary: day(contact.anniversary) })
        .filter(|person| person.birthday.is_some() || person.anniversary.is_some())
        .collect()
}

/// The days between `from` and `to` that are asked for whole: the first and the last are in part.
pub(super) fn days_whole(from: Timestamp, to: Timestamp, own: &TimeZone) -> RangeInclusive<Date> {
    let day = |at: Timestamp| at.to_zoned_datetime(own.clone()).date();
    day(from).tomorrow().unwrap_or(Date::MAX)..=day(to).yesterday().unwrap_or(Date::MIN)
}

/// `text` as a value of iCalendar's.
fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace('\r', "").replace('\n', "\\n")
}

/// `text` on one line: a value that is no text ends with its line.
pub(super) fn one_line(text: &str) -> String {
    text.split(['\r', '\n']).next().unwrap_or_default().trim().to_owned()
}

/// What an event's moments are written by.
pub(super) struct By {
    all_day: bool,
    zone: Option<(String, TimeZone)>,
}

impl By {
    /// How those of `event` are: one that repeats keeps a place's time, or it would be an hour out half
    /// the year.
    pub(super) fn of(event: &DeviceEvent, own: &TimeZone) -> Self {
        let named = event.zone.as_ref().and_then(|name| Some((name.clone(), TzName::new(name).get().ok()?)));
        let repeats = event.rule.is_some() || event.instead_of.is_some();
        let own = || own.iana_name().map(|name| (name.to_owned(), own.clone()));
        Self { all_day: event.all_day, zone: named.or_else(|| repeats.then(own).flatten()) }
    }

    pub(super) fn date(&self, moment: i64) -> Option<Date> {
        let zone = if self.all_day { TimeZone::UTC } else { self.zone.as_ref().map_or(TimeZone::UTC, |(_, zone)| zone.clone()) };
        Some(Timestamp::from_millisecond(moment).ok()?.to_zoned_datetime(zone).date())
    }

    /// The line `name` for `moment`; none where there is no such moment.
    fn line(&self, name: &str, moment: i64) -> Option<String> {
        if self.all_day {
            return Some(format!("{name};VALUE=DATE:{}\r\n", self.date(moment)?.strftime("%Y%m%d")));
        }
        let at = Timestamp::from_millisecond(moment).ok()?;
        Some(match &self.zone {
            Some((zone, tz)) => format!("{name};TZID={zone}:{}\r\n", at.to_zoned_datetime(tz.clone()).strftime("%Y%m%dT%H%M%S")),
            None => format!("{name}:{}\r\n", at.strftime("%Y%m%dT%H%M%SZ")),
        })
    }
}

/// What a repeating event's rule says of its days that the platform does not: those left out, and those
/// added, by when each starts.
#[derive(Default)]
pub(super) struct Mend {
    pub(super) left_out: BTreeSet<Date>,
    pub(super) added: BTreeSet<i64>,
    /// More of its lines, as what has it writes them.
    pub(super) lines: Vec<String>,
}

/// `events` as iCalendar, each repeating one on the days `whole` holds that the platform has it on.
pub(super) fn icalendar(events: &[DeviceEvent], clock: &Clock, whole: &RangeInclusive<Date>) -> String {
    let own = clock.now.time_zone();
    let events: Vec<&DeviceEvent> = events.iter().filter(|event| !event.off).collect();
    let text = written(&events, own, &BTreeMap::new());
    let Ok(feed) = read_feed(text.as_bytes(), clock, *whole.start()) else { return text };
    let read: BTreeMap<&str, _> = feed.blocks.iter().map(|told| (told.external_id.as_str(), told)).collect();
    let mut mends: BTreeMap<String, Mend> = BTreeMap::new();
    for event in events.iter().filter(|event| event.rule.is_some()) {
        let Some(told) = read.get(event.uid.as_str()) else { continue };
        let by = By::of(event, own);
        let Ok(days) = recur::expand(&told.record, |_| None, whole) else { continue };
        let given: BTreeSet<Date> = days.iter().map(|day| day.date).collect();
        let seen: BTreeMap<Date, i64> = event.seen.iter().filter_map(|at| Some((by.date(*at)?, *at))).filter(|(day, _)| whole.contains(day)).collect();
        // A day that is otherwise is told by itself.
        let otherwise: BTreeSet<Date> = events.iter().filter(|one| one.uid == event.uid).filter_map(|one| by.date(one.instead_of?)).collect();
        let mend = Mend {
            left_out: given.iter().filter(|day| !seen.contains_key(day) && !otherwise.contains(day)).copied().collect(),
            added: seen.iter().filter(|(day, _)| !given.contains(day)).map(|(_, at)| *at).collect(),
            lines: Vec::new(),
        };
        mends.insert(event.uid.clone(), mend);
    }
    written(&events, own, &mends)
}

/// `events` as iCalendar, each repeating one with what `mends` has for it, by its `uid`.
pub(super) fn written(events: &[&DeviceEvent], own: &TimeZone, mends: &BTreeMap<String, Mend>) -> String {
    let mut text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n".to_owned();
    for event in events {
        let by = By::of(event, own);
        // A day that is otherwise is named as the event it is a day of writes its days.
        let whole = events.iter().find(|one| one.uid == event.uid && one.instead_of.is_none());
        let was = event.instead_of.map(|at| whole.map_or(By::of(event, own), |whole| By::of(whole, own)).line("RECURRENCE-ID", at));
        let (Some(starts), Some(ends)) = (by.line("DTSTART", event.starts), by.line("DTEND", event.ends)) else { continue };
        let _ = write!(text, "BEGIN:VEVENT\r\nUID:{}\r\nSUMMARY:{}\r\n{starts}{ends}", escaped(&event.uid), escaped(&event.title));
        text.extend(was.flatten());
        if !event.notes.trim().is_empty() {
            let _ = write!(text, "DESCRIPTION:{}\r\n", escaped(event.notes.trim()));
        }
        if let Some(location) = &event.location {
            let _ = write!(text, "LOCATION:{}\r\n", escaped(location));
        }
        if let Some(link) = &event.link {
            let _ = write!(text, "URL:{}\r\n", one_line(link));
        }
        if event.instead_of.is_none() {
            if let Some(rule) = &event.rule {
                let _ = write!(text, "RRULE:{}\r\n", one_line(rule).trim_start_matches("RRULE:"));
            }
            let mend = mends.get(&event.uid);
            for day in mend.into_iter().flat_map(|mend| &mend.left_out) {
                let _ = write!(text, "EXDATE;VALUE=DATE:{}\r\n", day.strftime("%Y%m%d"));
            }
            text.extend(mend.into_iter().flat_map(|mend| &mend.added).filter_map(|at| by.line("RDATE", *at)));
            for line in mend.into_iter().flat_map(|mend| &mend.lines) {
                let _ = write!(text, "{line}\r\n");
            }
        }
        text += "END:VEVENT\r\n";
    }
    text + "END:VCALENDAR\r\n"
}

/// The year each birthday is said to repeat from, where who has it was not born later: one that never
/// moves, since a block is kept with those of the year it starts in.
const SINCE: i16 = 2000;

/// The days `people` are remembered on as iCalendar, each of every year, as they are on `today`.
fn birthdays(people: &[DevicePerson], today: Date) -> String {
    let mut text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n".to_owned();
    let mut seen = BTreeSet::new();
    for person in people {
        let name = person.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            continue;
        }
        for (what, said, day) in [("birthday", "Born", person.birthday), ("anniversary", "Since", person.anniversary)] {
            let Some(YearlyDay { year, month, day }) = day else { continue };
            // Contacts give a year none knows as one long ago.
            let year = year.filter(|year| (1800..=today.year()).contains(year));
            // The last of February, most years, for who was born on the 29th.
            let leaps = (month, day) == (2, 29);
            let first = Date::new(year.unwrap_or(SINCE).max(SINCE), month, if leaps { 28 } else { day });
            // One person twice in the contacts is one.
            let uid = format!("{what}:{}:{month}-{day}", name.to_lowercase());
            let Some(first) = first.ok().filter(|_| seen.insert(uid.clone())) else { continue };
            let first = if leaps { first.last_of_month() } else { first };
            let rule = if leaps { "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=-1" } else { "FREQ=YEARLY" };
            let _ = write!(
                text,
                "BEGIN:VEVENT\r\nUID:{}\r\nSUMMARY:{}\r\nDTSTART;VALUE=DATE:{}\r\nRRULE:{rule}\r\n",
                escaped(&uid),
                escaped(&format!("{name}\u{2019}s {what}")),
                first.strftime("%Y%m%d")
            );
            if let Some(year) = year {
                let _ = write!(text, "DESCRIPTION:{said} {year}\r\n");
            }
            text += "END:VEVENT\r\n";
        }
    }
    text + "END:VCALENDAR\r\n"
}

/// `reminders` as a file of theirs would hold them.
fn found(reminders: &[DeviceReminder]) -> Found {
    let mut found = Found { system: System::AppleReminders, projects: Vec::new(), sections: Vec::new(), tasks: Vec::new(), odd: BTreeMap::new() };
    let mut lists: BTreeMap<&str, usize> = BTreeMap::new();
    for reminder in reminders {
        let project = *lists.entry(&reminder.list_id).or_insert_with(|| {
            found.projects.push(FoundProject { id: Some(reminder.list_id.clone()), name: reminder.list.clone(), ..FoundProject::default() });
            found.projects.len() - 1
        });
        let moment = |at: Option<i64>| Timestamp::from_millisecond(at?).ok();
        let mut notes = reminder.notes.trim().to_owned();
        let mut also = |text: &str| {
            if !text.is_empty() && !notes.contains(text) {
                notes = if notes.is_empty() { text.to_owned() } else { format!("{notes}\n\n{text}") };
            }
        };
        also(reminder.link.as_deref().unwrap_or_default().trim());
        let recurrence = reminder.rule.as_ref().and_then(|rule| {
            let rrule = one_line(rule).trim_start_matches("RRULE:").trim_end_matches(';').to_ascii_uppercase();
            if Rule::parse(&rrule).is_ok() {
                return Some(Recurrence { rrule, from_completion: false });
            }
            also(&format!("Repeats: {rrule}"));
            *found.odd.entry(Odd::Repeat).or_default() += 1;
            None
        });
        let due = reminder.due.as_ref().and_then(|day| day.parse::<Date>().ok()).map(|date| Due {
            time: reminder.due_time.as_ref().and_then(|time| Time::strptime("%H:%M", time).ok()),
            recurrence,
            ..Due::on(date)
        });
        found.tasks.push(FoundTask {
            known: Known::Theirs(reminder.id.clone()),
            title: reminder.title.split_whitespace().collect::<Vec<_>>().join(" "),
            notes,
            project: Some(project),
            priority: priority(reminder.priority),
            due,
            created: moment(reminder.made_at),
            done: reminder.done,
            done_at: moment(reminder.done_at),
            ..FoundTask::default()
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn clock() -> Clock {
        Clock { now: "2027-01-06T12:00:00[America/New_York]".parse().unwrap(), week_start: jiff::civil::Weekday::Monday, day_first: None }
    }

    fn at(text: &str) -> i64 {
        text.parse::<ZonedDateTime>().unwrap().timestamp().as_millisecond()
    }

    #[test]
    fn a_repeating_event_is_on_the_days_the_device_has_it_on_and_no_other() {
        let on = |day: &str| at(&format!("{day}T09:00:00[Europe/London]"));
        let event = |starts: i64| DeviceEvent {
            uid: "standup".to_owned(),
            title: "Stand-up; all, of us".to_owned(),
            starts,
            ends: starts + 30 * 60_000,
            zone: Some("Europe/London".to_owned()),
            ..DeviceEvent::default()
        };
        let weekly = DeviceEvent {
            rule: Some("RRULE:FREQ=WEEKLY".to_owned()),
            // Not on the 18th, moved on the 25th, and added on Thursday the 28th.
            seen: ["2027-01-04", "2027-01-11", "2027-01-28", "2027-02-01"].map(on).to_vec(),
            ..event(on("2026-12-07"))
        };
        let moved = DeviceEvent { instead_of: Some(on("2027-01-25")), starts: on("2027-01-26"), ends: on("2027-01-26") + 60_000 * 60, ..event(0) };
        let declined = DeviceEvent { uid: "dinner".to_owned(), off: true, ..event(on("2027-01-08")) };
        let whole = date(2027, 1, 2)..=date(2027, 2, 6);
        let text = icalendar(&[weekly, moved, declined], &clock(), &whole);
        let feed = read_feed(text.as_bytes(), &clock(), *whole.start()).unwrap();
        let mut days: Vec<(Date, String)> = Vec::new();
        for told in &feed.blocks {
            assert_eq!((told.record.title.as_str(), told.record.timezone.as_ref().map(|zone| zone.as_str())), ("Stand-up; all, of us", Some("Europe/London")));
            let expanded = recur::expand(&told.record, |day| told.days.get(&day), &whole).unwrap();
            days.extend(expanded.iter().map(|day| (day.date, format!("{} {}", day.start_time, day.duration_mins))));
        }
        days.sort();
        let said: Vec<String> = days.iter().map(|(day, at)| format!("{day} {at}")).collect();
        assert_eq!(said, ["2027-01-04 09:00:00 30", "2027-01-11 09:00:00 30", "2027-01-26 09:00:00 60", "2027-01-28 09:00:00 30", "2027-02-01 09:00:00 30"]);
    }

    #[test]
    fn an_event_of_whole_days_is_on_those_days_wherever_the_device_is() {
        let day = |text: &str| at(&format!("{text}T00:00:00[UTC]"));
        let trip = DeviceEvent { uid: "trip".to_owned(), title: "Trip".to_owned(), starts: day("2027-01-08"), ends: day("2027-01-11"), all_day: true, ..DeviceEvent::default() };
        let text = icalendar(&[trip], &clock(), &(date(2027, 1, 2)..=date(2027, 2, 6)));
        let feed = read_feed(text.as_bytes(), &clock(), date(2027, 1, 2)).unwrap();
        assert_eq!((feed.blocks[0].record.start_date, feed.blocks[0].record.days), (date(2027, 1, 8), Some(3)));
    }

    #[test]
    fn birthdays_are_days_of_each_year_and_the_last_of_february_for_the_29th() {
        let person = |name: &str, year, month, day| DevicePerson { name: name.to_owned(), birthday: Some(YearlyDay { year, month, day }), anniversary: None };
        let mut people = vec![person("Kim Lee", Some(1990), 5, 12), person("kim lee", None, 5, 12), person("Leap", Some(1604), 2, 29), person(" ", None, 1, 1), person("Odd", None, 13, 1)];
        people[0].anniversary = Some(YearlyDay { year: None, month: 6, day: 1 });
        let text = birthdays(&people, date(2027, 1, 6));
        assert_eq!(text, birthdays(&people, date(2028, 1, 1)), "a new year is nothing new");
        let feed = read_feed(text.as_bytes(), &clock(), date(2027, 1, 1)).unwrap();
        let mut said: Vec<String> = Vec::new();
        for told in &feed.blocks {
            let days = recur::expand(&told.record, |_| None, &(date(2027, 1, 1)..=date(2028, 12, 31))).unwrap();
            said.push(format!("{} {:?} {}", told.record.title, told.record.notes, days.iter().map(|day| day.date.to_string()).collect::<Vec<_>>().join(" ")));
        }
        assert_eq!(said, [
            "Kim Lee\u{2019}s birthday \"Born 1990\" 2027-05-12 2028-05-12",
            "Kim Lee\u{2019}s anniversary \"\" 2027-06-01 2028-06-01",
            "Leap\u{2019}s birthday \"\" 2027-02-28 2028-02-29",
        ]);
    }

    #[test]
    fn nobody_has_a_birthday_before_they_were_born() {
        let born = |year, month, day| DevicePerson { name: "Kim".to_owned(), birthday: Some(YearlyDay { year: Some(year), month, day }), anniversary: None };
        for (person, first) in [(born(2020, 5, 12), date(2020, 5, 12)), (born(2024, 2, 29), date(2024, 2, 29)), (born(1990, 5, 12), date(2000, 5, 12))] {
            let feed = read_feed(birthdays(&[person], date(2027, 1, 6)).as_bytes(), &clock(), date(1990, 1, 1)).unwrap();
            assert_eq!(feed.blocks[0].record.start_date, first);
        }
    }

    #[test]
    fn a_reminder_is_a_task_of_its_lists_project() {
        let reminder = DeviceReminder {
            id: "3F2504E0-4F89-11D3-9A0C-0305E82C3301".to_owned(),
            list_id: "a".to_owned(),
            list: "Shopping".to_owned(),
            title: "Buy milk".to_owned(),
            link: Some("https://example.com".to_owned()),
            priority: 1,
            due: Some("2027-01-08".to_owned()),
            due_time: Some("17:30".to_owned()),
            rule: Some("FREQ=WEEKLY".to_owned()),
            ..DeviceReminder::default()
        };
        let other = DeviceReminder { id: "other".to_owned(), due: None, rule: Some("FREQ=SOMETIMES".to_owned()), ..reminder.clone() };
        // Another account's list of the same name.
        let elsewhere = DeviceReminder { id: "elsewhere".to_owned(), list_id: "b".to_owned(), ..reminder.clone() };
        let found = found(&[reminder, other, elsewhere]);
        assert_eq!((found.projects.len(), found.odd.get(&Odd::Repeat)), (2, Some(&1)));
        let due = found.tasks[0].due.clone().unwrap();
        assert_eq!((due.date, due.time, due.recurrence.unwrap().rrule.as_str()), (date(2027, 1, 8), Some(jiff::civil::time(17, 30, 0, 0)), "FREQ=WEEKLY"));
        assert_eq!((found.tasks[0].notes.as_str(), found.tasks[1].notes.as_str()), ("https://example.com", "https://example.com\n\nRepeats: FREQ=SOMETIMES"));
    }
}
