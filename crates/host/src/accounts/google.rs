//! Google Calendar, by its own interface (Calendar API v3).
//!
//! A repeating event comes with its rule and the days taken out of it or added, as iCalendar has them, and
//! each day that is otherwise as an event of its own that says which it is.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use lumenna_core::model::ExternalProvider;
use lumenna_records::device::DeviceEvent;
use serde::Deserialize;
use url::Url;

use super::dav::Listed;
use super::device::{By, Mend, one_line, written};
use super::online::Online;
use crate::error::Result;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    next_page_token: Option<String>,
    #[serde(default = "Vec::new")]
    items: Vec<T>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Entry {
    id: String,
    summary: String,
    summary_override: Option<String>,
    background_color: Option<String>,
    time_zone: Option<String>,
    access_role: String,
    primary: bool,
    selected: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Event {
    id: String,
    status: String,
    summary: String,
    description: String,
    location: Option<String>,
    #[serde(rename = "iCalUID")]
    uid: String,
    start: Moment,
    end: Moment,
    recurrence: Vec<String>,
    recurring_event_id: Option<String>,
    original_start_time: Moment,
    hangout_link: Option<String>,
    conference_data: Conference,
    attendees: Vec<Attendee>,
    event_type: String,
}

/// When something is: a day, or a moment and the zone it is kept in.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Moment {
    date: Option<Date>,
    date_time: Option<Timestamp>,
    time_zone: Option<String>,
}

impl Moment {
    fn at(&self) -> Option<i64> {
        let day = || self.date?.to_zoned_datetime(TimeZone::UTC).ok().map(|day| day.timestamp());
        self.date_time.or_else(day).map(Timestamp::as_millisecond)
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Conference {
    entry_points: Vec<EntryPoint>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct EntryPoint {
    entry_point_type: String,
    uri: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Attendee {
    #[serde(rename = "self")]
    is_me: bool,
    response_status: String,
}

/// Where the page after `page`, at `at`, is.
fn next<T>(page: &Page<T>, at: &Url) -> Option<Url> {
    let token = page.next_page_token.as_ref()?;
    let mut next = at.clone();
    let query: Vec<(String, String)> = at.query_pairs().filter(|(name, _)| name != "pageToken").map(|(name, value)| (name.into(), value.into())).collect();
    next.query_pairs_mut().clear().extend_pairs(query).append_pair("pageToken", token);
    Some(next)
}

pub(super) async fn calendars(online: &Online) -> Result<(String, Vec<Listed>)> {
    let fields = "nextPageToken,items(id,summary,summaryOverride,backgroundColor,timeZone,accessRole,primary,selected)";
    let first = online.at(&["users", "me", "calendarList"], &[("maxResults", "250"), ("fields", fields)]);
    let mut entries: Vec<Entry> = Vec::new();
    online.pages(first, &[], next, |page: Page<Entry>| entries.extend(page.items)).await?;
    let whose = entries.iter().find(|entry| entry.primary).map(|entry| entry.id.clone()).unwrap_or_default();
    // One that says only when somebody is busy has nothing to be told.
    let listed = entries.into_iter().filter(|entry| entry.access_role != "freeBusyReader").map(|entry| Listed {
        provider: ExternalProvider::Google,
        name: entry.summary_override.unwrap_or(entry.summary),
        at: entry.id,
        colour: entry.background_color,
        zone: entry.time_zone,
        tag: None,
        kinds: Vec::new(),
        hidden: !entry.selected,
    });
    Ok((whose, listed.collect()))
}

pub(super) async fn holds(online: &Online, calendar: &Listed, from: Timestamp, to: Timestamp) -> Result<String> {
    let (from, to) = (from.to_string(), to.to_string());
    let fields = "nextPageToken,items(id,status,summary,description,location,iCalUID,start,end,recurrence,recurringEventId,originalStartTime,hangoutLink,\
                  conferenceData/entryPoints(entryPointType,uri),attendees(self,responseStatus),eventType)";
    let query = [("singleEvents", "false"), ("showDeleted", "false"), ("maxAttendees", "1"), ("maxResults", "1000"), ("timeMin", &from), ("timeMax", &to), ("fields", fields)];
    let mut events: Vec<Event> = Vec::new();
    online.pages(online.at(&["calendars", &calendar.at, "events"], &query), &[], next, |page: Page<Event>| events.extend(page.items)).await?;
    // Only of one called off is no more said than that. Any other left out would look removed.
    if events.iter().any(|event| event.status != "cancelled" && event.start.at().is_none()) {
        return Err(online.unread());
    }
    Ok(as_icalendar(events, calendar.zone.as_deref(), online.clock.now.time_zone()))
}

fn as_icalendar(events: Vec<Event>, zone: Option<&str>, own: &TimeZone) -> String {
    let whole: BTreeMap<String, (DeviceEvent, Mend)> = events
        .iter()
        .filter(|event| event.recurring_event_id.is_none())
        .filter_map(|event| {
            let mut lines = event.recurrence.iter().map(|line| one_line(line)).collect::<Vec<_>>();
            // The first rule is the event's; what else there is goes along as it came.
            let rule = lines.iter().position(|line| line.starts_with("RRULE")).map(|at| lines.remove(at));
            Some((event.id.clone(), (DeviceEvent { rule, ..event.told(zone)? }, Mend { lines, ..Mend::default() })))
        })
        .collect();
    let mut mends: BTreeMap<String, Mend> = BTreeMap::new();
    let mut told: Vec<DeviceEvent> = Vec::new();
    let mut off: Vec<(&str, i64)> = Vec::new();
    for event in events.iter().filter(|event| event.recurring_event_id.is_some()) {
        let was = event.original_start_time.at();
        match event.told(zone) {
            Some(day) if !day.off => told.push(DeviceEvent { instead_of: was, ..day }),
            // Called off, no more may be said of it than which day of what it was.
            _ => off.extend(event.recurring_event_id.as_deref().zip(was)),
        }
    }
    for (id, (event, mut mend)) in whole {
        if event.off {
            continue;
        }
        let by = By::of(&event, own);
        mend.left_out.extend(off.iter().filter(|(of, _)| *of == id).filter_map(|(_, at)| by.date(*at)));
        mends.insert(event.uid.clone(), mend);
        told.push(event);
    }
    written(&told.iter().collect::<Vec<_>>(), own, &mends)
}

impl Event {
    /// It as any device tells one, but for how it repeats; none where it says no time.
    fn told(&self, zone: Option<&str>) -> Option<DeviceEvent> {
        // Where somebody works that day is nothing they go to.
        if self.event_type == "workingLocation" {
            return None;
        }
        let starts = self.start.at()?;
        let meeting = || self.conference_data.entry_points.iter().find(|one| one.entry_point_type == "video").map(|one| one.uri.clone());
        Some(DeviceEvent {
            uid: if self.uid.is_empty() { self.id.clone() } else { self.uid.clone() },
            // One kept private is told with no name.
            title: if self.summary.trim().is_empty() { "Busy".to_owned() } else { self.summary.clone() },
            notes: self.description.clone(),
            location: self.location.clone(),
            link: self.hangout_link.clone().or_else(meeting),
            starts,
            ends: self.end.at().unwrap_or(starts),
            all_day: self.start.date.is_some(),
            zone: self.start.time_zone.clone().or_else(|| zone.map(ToOwned::to_owned)),
            off: self.status == "cancelled" || self.attendees.iter().any(|one| one.is_me && one.response_status == "declined"),
            ..DeviceEvent::default()
        })
    }
}
