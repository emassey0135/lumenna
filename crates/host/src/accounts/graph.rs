//! Microsoft's calendars, Outlook.com's and Microsoft 365's, by its own interface (Microsoft Graph).
//!
//! It gives each day there is something on, and of a repeating event says only which it is: how that
//! repeats is asked of the event itself. A day called off is left out, so the rule is mended by the days
//! there are, as with this device's own calendars.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use lumenna_core::model::ExternalProvider;
use lumenna_records::device::DeviceEvent;
use serde::Deserialize;
use url::Url;

use super::dav::Listed;
use super::device::{days_whole, icalendar};
use super::online::Online;
use crate::error::Result;

/// Moments by one clock whatever each event is kept in, and notes as they read.
const PREFER: (&str, &str) = ("Prefer", "outlook.timezone=\"UTC\", outlook.body-content-type=\"text\"");

/// What is asked of an event.
const EVENT: &str = "id,iCalUId,subject,body,location,start,end,isAllDay,isCancelled,responseStatus,onlineMeeting,type,seriesMasterId,originalStart,originalStartTimeZone";

#[derive(Deserialize)]
struct Page<T> {
    #[serde(rename = "@odata.nextLink")]
    next: Option<String>,
    #[serde(default = "Vec::new")]
    value: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    name: Option<String>,
    hex_color: Option<String>,
    is_default_calendar: Option<bool>,
    owner: Option<Owner>,
}

#[derive(Deserialize)]
struct Owner {
    address: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    id: String,
    #[serde(rename = "iCalUId")]
    uid: Option<String>,
    subject: Option<String>,
    body: Option<Body>,
    location: Option<Location>,
    start: Moment,
    end: Moment,
    #[serde(default)]
    is_all_day: bool,
    is_cancelled: Option<bool>,
    response_status: Option<Response>,
    online_meeting: Option<Meeting>,
    #[serde(rename = "type")]
    kind: Option<String>,
    series_master_id: Option<String>,
    original_start: Option<Timestamp>,
    original_start_time_zone: Option<String>,
    recurrence: Option<Recurrence>,
}

#[derive(Deserialize)]
struct Body {
    content: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Location {
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct Response {
    response: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meeting {
    join_url: Option<String>,
}

/// A moment by UTC, as [`PREFER`] asks for; of whole days, the midnight each begins with.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Moment {
    date_time: DateTime,
}

impl Moment {
    fn at(&self) -> Option<i64> {
        self.date_time.to_zoned_datetime(TimeZone::UTC).ok().map(|at| at.timestamp().as_millisecond())
    }
}

#[derive(Deserialize)]
struct Recurrence {
    pattern: Pattern,
    range: Range,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pattern {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    interval: u32,
    #[serde(default)]
    month: u8,
    #[serde(default)]
    day_of_month: u8,
    #[serde(default)]
    days_of_week: Vec<String>,
    first_day_of_week: Option<String>,
    index: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Range {
    #[serde(rename = "type")]
    kind: String,
    end_date: Option<Date>,
    #[serde(default)]
    number_of_occurrences: u32,
}

/// The day of the week `name` is, as a rule has it: "MO".
fn weekday(name: &str) -> String {
    name.get(..2).unwrap_or_default().to_uppercase()
}

impl Recurrence {
    /// It as an `RRULE`; none for a pattern there was none of when this was written.
    fn rule(&self) -> Option<String> {
        let Pattern { kind, interval, month, day_of_month, days_of_week, first_day_of_week, index } = &self.pattern;
        let days = || days_of_week.iter().map(|day| weekday(day)).collect::<Vec<_>>();
        // Which of the month's: one day of the week by its number, any of several by its place among them.
        let nth = || {
            let nth = match index.as_deref() {
                Some("second") => 2,
                Some("third") => 3,
                Some("fourth") => 4,
                Some("last") => -1,
                _ => 1,
            };
            match days().as_slice() {
                [day] => format!("BYDAY={nth}{day}"),
                every if every.len() == 7 => format!("BYMONTHDAY={nth}"),
                several => format!("BYDAY={};BYSETPOS={nth}", several.join(",")),
            }
        };
        let when = match kind.as_str() {
            "daily" => "DAILY".to_owned(),
            "weekly" => format!("WEEKLY;BYDAY={};WKST={}", days().join(","), weekday(first_day_of_week.as_deref().unwrap_or("sunday"))),
            "absoluteMonthly" => format!("MONTHLY;BYMONTHDAY={day_of_month}"),
            "relativeMonthly" => format!("MONTHLY;{}", nth()),
            "absoluteYearly" => format!("YEARLY;BYMONTH={month};BYMONTHDAY={day_of_month}"),
            "relativeYearly" => format!("YEARLY;BYMONTH={month};{}", nth()),
            _ => return None,
        };
        let ends = match (self.range.kind.as_str(), self.range.end_date) {
            ("endDate", Some(last)) => format!(";UNTIL={}", last.strftime("%Y%m%d")),
            ("numbered", _) => format!(";COUNT={}", self.range.number_of_occurrences),
            _ => String::new(),
        };
        Some(format!("FREQ={when};INTERVAL={}{ends}", (*interval).max(1)))
    }
}

pub(super) async fn calendars(online: &Online) -> Result<(String, Vec<Listed>)> {
    let first = online.at(&["me", "calendars"], &[("$top", "100"), ("$select", "id,name,hexColor,isDefaultCalendar,owner")]);
    let mut entries: Vec<Entry> = Vec::new();
    online.pages(first, &[], next(online), |page: Page<Entry>| entries.extend(page.value)).await?;
    let whose = entries.iter().find(|entry| entry.is_default_calendar == Some(true)).and_then(|entry| entry.owner.as_ref()?.address.clone());
    let listed = entries.into_iter().map(|entry| {
        let named = entry.name.filter(|name| !name.trim().is_empty());
        Listed {
            provider: ExternalProvider::Microsoft,
            // The first of everybody's is called Calendar, which among others' says nothing.
            name: named.filter(|name| entry.is_default_calendar != Some(true) || name != "Calendar").unwrap_or_else(|| "Outlook".to_owned()),
            at: entry.id,
            colour: entry.hex_color.filter(|colour| !colour.is_empty()),
            zone: None,
            tag: None,
            kinds: Vec::new(),
            hidden: false,
        }
    });
    Ok((whose.unwrap_or_default(), listed.collect()))
}

/// Where the page after one is.
fn next<T>(online: &Online) -> impl Fn(&Page<T>, &Url) -> Option<Url> {
    |page, _| online.on(page.next.as_deref()?)
}

pub(super) async fn holds(online: &Online, calendar: &Listed, from: Timestamp, to: Timestamp) -> Result<String> {
    let (starts, ends) = (from.to_string(), to.to_string());
    let query = [("startDateTime", starts.as_str()), ("endDateTime", &ends), ("$top", "500"), ("$select", EVENT)];
    let mut days: Vec<Event> = Vec::new();
    online.pages(online.at(&["me", "calendars", &calendar.at, "calendarView"], &query), &[PREFER], next(online), |page: Page<Event>| days.extend(page.value)).await?;
    days.retain(|day| !day.is_off());
    let repeating: BTreeSet<&String> = days.iter().filter_map(|day| day.series_master_id.as_ref()).collect();
    let mut series: Vec<Event> = Vec::new();
    for id in repeating {
        series.push(online.ask(online.at(&["me", "events", id], &[("$select", &format!("{EVENT},recurrence"))]), &[PREFER]).await?);
    }
    let events = told(&days, &series);
    Ok(icalendar(&events, &online.clock, &days_whole(from, to, online.clock.now.time_zone())))
}

/// `days`, those of a repeating event as the one of `series` each is of.
fn told(days: &[Event], series: &[Event]) -> Vec<DeviceEvent> {
    let mut whole: BTreeMap<&str, DeviceEvent> = BTreeMap::new();
    for one in series {
        let Some(event) = one.told(one.zone()) else { continue };
        whole.insert(&one.id, DeviceEvent { rule: one.recurrence.as_ref().and_then(Recurrence::rule), ..event });
    }
    let mut events = Vec::new();
    for day in days {
        let of = day.series_master_id.as_deref().and_then(|id| whole.get_mut(id));
        match of {
            // As its event is.
            Some(event) if day.kind.as_deref() == Some("occurrence") => event.seen.extend(day.start.at()),
            Some(event) => {
                let otherwise = day.told(event.zone.clone());
                events.extend(otherwise.map(|told| DeviceEvent { uid: event.uid.clone(), instead_of: day.was(event), ..told }));
            }
            None => events.extend(day.told(day.zone())),
        }
    }
    events.extend(whole.into_values());
    events
}

impl Event {
    fn is_off(&self) -> bool {
        let declined = self.response_status.as_ref().and_then(|status| status.response.as_deref()) == Some("declined");
        self.is_cancelled == Some(true) || declined
    }

    /// The zone it is kept in, which Windows has a name of its own for.
    fn zone(&self) -> Option<String> {
        self.original_start_time_zone.as_deref().map(|zone| lumenna_import::zone_called(zone).unwrap_or(zone).to_owned())
    }

    /// It as any device tells one, kept in `zone`, but for how it repeats.
    fn told(&self, zone: Option<String>) -> Option<DeviceEvent> {
        let text = |text: &Option<String>| text.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(ToOwned::to_owned);
        Some(DeviceEvent {
            uid: text(&self.uid).unwrap_or_else(|| self.id.clone()),
            title: text(&self.subject).unwrap_or_else(|| "Busy".to_owned()),
            notes: self.body.as_ref().and_then(|body| text(&body.content)).unwrap_or_default(),
            location: self.location.as_ref().and_then(|location| text(&location.display_name)),
            link: self.online_meeting.as_ref().and_then(|meeting| text(&meeting.join_url)),
            starts: self.start.at()?,
            ends: self.end.at()?,
            all_day: self.is_all_day,
            zone,
            ..DeviceEvent::default()
        })
    }

    /// When this day of `event` would have started.
    fn was(&self, event: &DeviceEvent) -> Option<i64> {
        let was = self.original_start?;
        if !event.all_day {
            return Some(was.as_millisecond());
        }
        // The midnight it began with where it was made, or by UTC: the nearest, where no zone says.
        let by_utc = was.to_zoned_datetime(TimeZone::UTC);
        let zone = event.zone.as_deref().and_then(|zone| TimeZone::get(zone).ok());
        let day = match zone {
            _ if by_utc.time() == jiff::civil::Time::midnight() => by_utc.date(),
            Some(zone) => was.to_zoned_datetime(zone).date(),
            None => was.checked_add(SignedDuration::from_hours(12)).ok()?.to_zoned_datetime(TimeZone::UTC).date(),
        };
        day.to_zoned_datetime(TimeZone::UTC).ok().map(|day| day.timestamp().as_millisecond())
    }
}

#[cfg(test)]
mod tests {
    use jiff::ToSpan;
    use jiff::civil::date;
    use lumenna_import::read_feed;
    use serde_json::json;

    use super::*;

    fn rule(pattern: serde_json::Value, range: serde_json::Value) -> Option<String> {
        serde_json::from_value::<Recurrence>(json!({ "pattern": pattern, "range": range })).unwrap().rule()
    }

    #[test]
    fn how_an_event_repeats_is_a_rule() {
        let no_end = || json!({ "type": "noEnd", "startDate": "2027-01-04", "endDate": "0001-01-01", "numberOfOccurrences": 0 });
        let weekly = json!({ "type": "weekly", "interval": 2, "daysOfWeek": ["monday", "thursday"], "firstDayOfWeek": "monday", "index": "first" });
        assert_eq!(rule(weekly, json!({ "type": "endDate", "endDate": "2027-03-01" })).unwrap(), "FREQ=WEEKLY;BYDAY=MO,TH;WKST=MO;INTERVAL=2;UNTIL=20270301");
        assert_eq!(rule(json!({ "type": "absoluteMonthly", "interval": 1, "dayOfMonth": 15 }), json!({ "type": "numbered", "numberOfOccurrences": 4 })).unwrap(), "FREQ=MONTHLY;BYMONTHDAY=15;INTERVAL=1;COUNT=4");
        assert_eq!(rule(json!({ "type": "relativeMonthly", "interval": 1, "daysOfWeek": ["friday"], "index": "last" }), no_end()).unwrap(), "FREQ=MONTHLY;BYDAY=-1FR;INTERVAL=1");
        assert_eq!(rule(json!({ "type": "absoluteYearly", "interval": 1, "month": 5, "dayOfMonth": 12 }), no_end()).unwrap(), "FREQ=YEARLY;BYMONTH=5;BYMONTHDAY=12;INTERVAL=1");
        assert_eq!(rule(json!({ "type": "relativeYearly", "interval": 1, "month": 11, "daysOfWeek": ["thursday"], "index": "fourth" }), no_end()).unwrap(), "FREQ=YEARLY;BYMONTH=11;BYDAY=4TH;INTERVAL=1");
        assert_eq!(rule(json!({ "type": "hourly", "interval": 1 }), no_end()), None);
    }

    #[test]
    fn the_months_last_working_day_goes_on_past_the_days_it_was_told_of() {
        let last = [date(2027, 1, 29), date(2027, 2, 26), date(2027, 3, 31), date(2027, 4, 30)];
        let at = |day: Date| day.at(9, 0, 0, 0).to_zoned_datetime(TimeZone::UTC).unwrap().timestamp().as_millisecond();
        let pattern = json!({ "type": "relativeMonthly", "interval": 1, "daysOfWeek": ["monday", "tuesday", "wednesday", "thursday", "friday"], "index": "last" });
        let event = DeviceEvent {
            uid: "a".to_owned(),
            title: "Accounts".to_owned(),
            starts: at(last[0]),
            ends: at(last[0]) + 3_600_000,
            zone: Some("UTC".to_owned()),
            rule: rule(pattern, json!({ "type": "noEnd" })),
            seen: last[..3].iter().copied().map(at).collect(),
            ..DeviceEvent::default()
        };
        let clock = lumenna_import::Clock { now: date(2027, 1, 4).at(8, 0, 0, 0).to_zoned_datetime(TimeZone::UTC).unwrap(), week_start: jiff::civil::Weekday::Monday, day_first: None };
        let text = icalendar(&[event], &clock, &(date(2027, 1, 1)..=date(2027, 4, 15)));
        let feed = read_feed(text.as_bytes(), &clock, date(2027, 1, 1)).unwrap();
        let mut on: Vec<Date> = feed.blocks.iter().flat_map(|told| lumenna_core::recur::expand(&told.record, |_| None, &(date(2027, 1, 1)..=date(2027, 1, 1) + 120.days())).unwrap()).map(|day| day.date).collect();
        on.sort_unstable();
        assert_eq!(on, last, "{text}");
    }
}
