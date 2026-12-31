//! The calendars the person follows, as they are told of them: each as a place in the sidebar with
//! what can be done to it, what is coming in one, and what adding one asks.
//!
//! Which there are, which are shown and the sets they are in are the store's, the same on every
//! device (`lumenna_core::calendars`). The address one is fetched from is this device's alone, among
//! what it signs in with (`crate::accounts`), so whether one can be fetched here is the host's to say.

use jiff::{ToSpan, ZonedDateTime};
use jiff::civil::Date;
use lumenna_core::calendars::{followed, has, is_in, of, sets};
use lumenna_core::model::{BlockSeries, Calendar, ExternalRef, Task};
use lumenna_core::row::{Role, Row, RowId, task_row};
use lumenna_core::snapshot::Snapshot;
use lumenna_core::words::listed;
use serde::{Deserialize, Serialize};

use crate::actions::{Action, ActionKind, Choice, Choices, Question, Subject};
use crate::error::Result;
use crate::types::{Rows, Swatch};
use crate::words::{count_line, to_u32};

/// What a pick that shows a set offers for every calendar there is.
pub const EVERY: &str = "every";

/// How far ahead a repeating event's next day is looked for.
const AHEAD: i64 = 366;

/// What an address typed is to be.
const ADDRESS: &str = "The address of a calendar that is published, such as one that ends in .ics. Google Calendar has it in a calendar's settings as its secret address in iCal format, Outlook under Shared calendars, and a school's or an airline's site as a feed or a subscription.";

/// What the sets a calendar is in are for.
const SETS: &str = "Names separated by commas, such as Work, Travel. Show Only a Set shows the calendars in one and hides the rest. Empty for none.";

/// A calendar followed.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarView {
    /// Its position in this listing, counting from one.
    pub row: u32,
    /// Its identifier.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// What is in it and how it is shown: "12 events", "hidden".
    pub detail: String,
    /// Whether its events are left out of everything.
    pub hidden: bool,
    /// The sets it is in.
    pub sets: Vec<String>,
    /// The colour its events are drawn in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    /// The same, to draw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swatch: Option<Swatch>,
    /// How this device fetches it, or that it does not, in a sentence. None where nothing asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched: Option<String>,
    /// What can be done to it.
    pub actions: Vec<Action>,
}

/// The calendars followed.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendars {
    /// How many there are.
    pub announcement: String,
    /// Anything else worth saying.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// Each, by name.
    pub calendars: Vec<CalendarView>,
    /// What to say with none.
    pub empty: String,
}

crate::announced!(Calendars);

/// The blocks a calendar gave that are still there, hidden or not: `snapshot` leaves a hidden one's out.
fn events<'a>(snapshot: &'a Snapshot, calendar: &'a Calendar) -> impl Iterator<Item = &'a BlockSeries> {
    snapshot.series.values().filter(|series| series.deleted_at.is_none() && has(calendar.id, series))
}

/// Every calendar followed, by name.
#[must_use]
pub fn calendars(snapshot: &Snapshot) -> Calendars {
    let views: Vec<CalendarView> = followed(snapshot)
        .into_iter()
        .enumerate()
        .map(|(index, calendar)| {
            let held = if calendar.hidden { "hidden".to_owned() } else { count_line(events(snapshot, calendar).count(), "event") };
            let within = (!calendar.sets.is_empty()).then(|| format!("in {}", listed(&calendar.sets.iter().cloned().collect::<Vec<_>>())));
            let parts: Vec<String> = std::iter::once(held).chain(within).chain(calendar.color.clone()).collect();
            CalendarView {
                row: to_u32(index + 1),
                id: calendar.id.to_string(),
                name: calendar.name.clone(),
                detail: parts.join(", "),
                hidden: calendar.hidden,
                sets: calendar.sets.iter().cloned().collect(),
                colour: calendar.color.clone(),
                swatch: Swatch::of(calendar.color.as_deref()),
                fetched: None,
                actions: actions(calendar),
            }
        })
        .collect();
    Calendars {
        announcement: count_line(views.len(), "calendar"),
        notices: Vec::new(),
        calendars: views,
        empty: crate::places::SidebarGroup::Calendars.empty(),
    }
}

/// The colour a block is drawn in: its own, else its calendar's.
#[must_use]
pub fn colour_of(snapshot: &Snapshot, series: &BlockSeries) -> Option<String> {
    series.color.clone().or_else(|| of(snapshot, series)?.color.clone())
}

/// What a record of `external` comes from, in words: "the calendar Work".
#[must_use]
pub fn named(snapshot: &Snapshot, external: &ExternalRef) -> String {
    let calendar = external.source.parse().ok().and_then(|id| snapshot.calendars.get(&id));
    calendar.map_or_else(|| external.provider.called().to_owned(), |calendar| format!("the calendar {}", calendar.name))
}

/// The calendar a block is said to be from: none where there is one calendar alone, which every block
/// not the person's is from.
#[must_use]
pub fn said_of(snapshot: &Snapshot, series: &BlockSeries) -> Option<String> {
    let calendar = of(snapshot, series)?;
    (followed(snapshot).len() > 1).then(|| calendar.name.clone())
}

/// What is coming in the calendar `id`: its events, each once at the next day it happens, with the
/// tasks it gave that are not done, by when they are; and what of either has no day after them.
///
/// # Errors
///
/// If it is not followed.
pub fn coming(snapshot: &Snapshot, id: &str, now: &ZonedDateTime) -> Result<Rows> {
    let calendar = crate::resolve::calendar(snapshot, id)?;
    let today = now.date();
    let cx = lumenna_core::filter::Context::new(snapshot, now);
    let far = today.saturating_add(jiff::Span::new().days(AHEAD));
    let mut rows: Vec<(Option<Date>, Option<jiff::civil::Time>, Row)> = Vec::new();
    for series in events(snapshot, calendar) {
        // One of several days is found by the day it starts on, and may have started before today; one
        // with a time by the day it is where it is held, which may still be yesterday there.
        let before = series.days.map_or(1, |days| days.saturating_sub(1));
        let since = today.saturating_sub(jiff::Span::new().days(i64::from(before)));
        let comes = |day: &lumenna_core::recur::Occurrence| {
            let starts = snapshot.block_starts(crate::plan::block_ref(snapshot, day), now.time_zone());
            series.days.is_some() || starts.is_none_or(|starts| starts.saturating_add(i64::from(day.duration_mins).minutes()) > today.at(0, 0, 0, 0))
        };
        let exception = |date| snapshot.exceptions.get(&(series.id, date)).map(|exception| &exception.action);
        let next = if series.start_date > far {
            Some((series.start_date, series.start_time))
        } else {
            // One whose rule cannot be read is listed as it began rather than not at all.
            lumenna_core::recur::expand(series, exception, &(since..=far))
                .map_or(Some((series.start_date, series.start_time)), |days| days.iter().find(|day| comes(day)).map(|day| (day.date, day.start_time)))
        };
        let Some((date, time)) = next else { continue };
        let (when, about) = crate::plan::happens(series, today);
        let row = Row {
            due: Some(when),
            due_time: series.days.is_none().then_some(series.start_time),
            value: Some(about.join(", ")),
            ..Row::new(RowId::Occurrence(series.id, date), Role::Block, 0, 0, series.title.clone())
        };
        rows.push((Some(date), series.days.is_none().then_some(time), row));
    }
    let events = rows.len();
    let source = calendar.id.to_string();
    let theirs = |task: &&Task| !task.is_deleted() && !cx.facts().is_completed(task) && task.external.as_ref().is_some_and(|external| external.source == source || external.also.contains(&source));
    for task in snapshot.tasks.values().filter(theirs) {
        let due = task.due.as_ref();
        rows.push((due.map(|due| due.date), due.and_then(|due| due.time), task_row(&cx, task, 0, 0, 0, None)));
    }
    rows.sort_by(|(a, at, x), (b, bt, y)| (a.is_none(), a, at, &x.title).cmp(&(b.is_none(), b, bt, &y.title)));
    let count = to_u32(rows.len());
    let rows: Vec<Row> = rows.into_iter().enumerate().map(|(index, (_, _, row))| Row { index: to_u32(index + 1), count, ..row }).collect();
    let mut listing = Rows::new(&rows, "event");
    let tasks = rows.len() - events;
    if tasks > 0 {
        let parts: Vec<String> = [(events, "event"), (tasks, "task")].into_iter().filter(|(n, _)| *n > 0).map(|(n, noun)| count_line(n, noun)).collect();
        listing.announcement = listed(&parts);
    }
    listing.empty = if calendar.hidden { format!("{} is hidden, and its events with it. Show it to see them.", calendar.name) } else { "Nothing is coming up in this calendar.".to_owned() };
    crate::actions::fill_rows(&mut listing, snapshot);
    for row in listing.rows.iter_mut().filter(|row| row.role == "block") {
        row.actions.insert(0, crate::actions::show_day(Subject::Block, &row.id));
    }
    Ok(listing)
}

/// What can be done to a calendar.
#[must_use]
pub fn actions(calendar: &Calendar) -> Vec<Action> {
    use ActionKind as K;
    let name = &calendar.name;
    let target = calendar.id.to_string();
    let a = |kind, title: &str| Action::new(kind, Subject::Calendar, title, target.clone());
    let hide = if calendar.hidden { a(K::Show, "Show") } else { a(K::Hide, "Hide") };
    let line = |title: String, label: &str, initial: String, hint: &str, optional, yes: &str| Question::Text {
        sentence: title.clone(),
        title,
        label: label.to_owned(),
        initial,
        hint: hint.to_owned(),
        optional,
        yes: yes.to_owned(),
    };
    let sets = listed_plainly(&calendar.sets.iter().cloned().collect::<Vec<_>>());
    vec![
        hide,
        a(K::Update, "Update Now").with(name.clone()),
        a(K::Rename, "Rename").asking(line(format!("Rename {name}"), "Name", name.clone(), "What your devices call it. The calendar itself keeps its name.", false, "Rename")),
        a(K::Colour, "Colour").asking(Question::Pick { title: format!("Colour of {name}"), length: None, yes: "Set Colour".to_owned() }),
        a(K::Sets, "Sets").asking(line(format!("Sets {name} is in"), "Sets", sets, SETS, true, "Save")),
        a(K::Delete, "Remove").asking(Question::Confirm {
            title: format!("Remove {name}?"),
            message: "Its events go with it, on all your devices, and what it gave you to do that is not done goes to the trash. The calendar itself is not touched.".to_owned(),
            yes: "Remove Calendar".to_owned(),
        }),
    ]
}

/// Names as they are typed: separated by commas alone.
fn listed_plainly(names: &[String]) -> String {
    names.join(", ")
}

/// Add Calendar, which asks for its address.
#[must_use]
pub fn add() -> Action {
    let title = "Add Calendar";
    let asks = Question::Text {
        title: title.to_owned(),
        label: "Address".to_owned(),
        initial: String::new(),
        hint: ADDRESS.to_owned(),
        optional: false,
        yes: "Add".to_owned(),
        sentence: "Add calendar".to_owned(),
    };
    Action::new(ActionKind::New, Subject::Calendar, title, String::new()).asking(asks)
}

/// What the Calendars heading offers: adding one, and, once there is a set or one is hidden, which
/// are shown.
#[must_use]
pub fn heading(snapshot: &Snapshot) -> Vec<Action> {
    let mut offered = vec![add(), crate::calendar_accounts::add()];
    offered.extend(crate::device::follow());
    let hidden = followed(snapshot).iter().any(|calendar| calendar.hidden);
    if !sets(snapshot).is_empty() {
        let title = "Show Only a Set";
        offered.push(
            Action::new(ActionKind::ShowOnly, Subject::Calendar, title, String::new())
                .asking(Question::Pick { title: "Show which calendars?".to_owned(), length: None, yes: "Show".to_owned() }),
        );
    }
    if hidden {
        offered.push(Action::new(ActionKind::Show, Subject::Calendar, "Show Every Calendar", String::new()));
    }
    offered
}

/// The sets there are, each with the calendars in it, and every calendar after them.
#[must_use]
pub fn set_choices(snapshot: &Snapshot) -> Choices {
    let every = followed(snapshot);
    let mut choices: Vec<Choice> = sets(snapshot)
        .into_iter()
        .map(|set| {
            let names: Vec<&str> = every.iter().filter(|calendar| is_in(calendar, &set)).map(|calendar| calendar.name.as_str()).collect();
            Choice { detail: Some(listed(&names)), id: format!("set:{set}"), title: set, ..Choice::default() }
        })
        .collect();
    let announcement = count_line(choices.len(), "set");
    choices.push(Choice { id: EVERY.to_owned(), title: "Every Calendar".to_owned(), ..Choice::default() });
    Choices { announcement, notices: Vec::new(), choices }
}

/// The set a pick of [`set_choices`] chose, or a name given for one; none for every calendar.
#[must_use]
pub fn set_chosen(id: &str) -> Option<&str> {
    (id != EVERY).then(|| id.strip_prefix("set:").unwrap_or(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_core::external::{Fetched, Source, Told, calendar_id, take_in};
    use lumenna_core::edit::Change;
    use lumenna_core::model::{BlockKind, Due, ExternalProvider};

    fn calendar(name: &str) -> Calendar {
        Calendar {
            id: calendar_id("ics", name),
            provider: ExternalProvider::IcsUrl,
            name: name.to_owned(),
            zone: None,
            color: None,
            hidden: false,
            sets: std::collections::BTreeSet::new(),
            deleted_at: None,
        }
    }

    fn told<R>(external_id: &str, record: R) -> Told<R> {
        Told { external_id: external_id.to_owned(), record, says: &["title"], days: std::collections::BTreeMap::new() }
    }

    fn held(snapshot: &mut Snapshot, of: &Calendar, blocks: Vec<BlockSeries>, tasks: Vec<Task>) {
        snapshot.calendars.insert(of.id, of.clone());
        let name = |kind: &str, at: usize| format!("{}-{kind}-{at}", of.name);
        let fetched = Fetched {
            source: Source { provider: of.provider, id: of.id.to_string(), read_only: true },
            projects: Vec::new(),
            sections: Vec::new(),
            tasks: tasks.into_iter().enumerate().map(|(at, task)| told(&name("task", at), task)).collect(),
            blocks: blocks.into_iter().enumerate().map(|(at, block)| told(&name("block", at), block)).collect(),
            whole: None,
        };
        for change in take_in(snapshot, &fetched, &std::collections::BTreeSet::new(), jiff::Timestamp::UNIX_EPOCH).changes {
            match change {
                Change::Series(change) => snapshot.series.extend(change.after.map(|series| (series.id, series))),
                Change::Task(change) => snapshot.tasks.extend(change.after.map(|task| (task.id, task))),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_calendar_lists_what_is_coming_in_it_by_when_it_next_is() {
        let now: ZonedDateTime = "2030-04-10T12:00:00[UTC]".parse().unwrap();
        let on = |day: i8, title: &str| BlockSeries::one_off(title, BlockKind::Event, jiff::civil::date(2030, 4, day), jiff::civil::time(9, 0, 0, 0), 30).unwrap();
        let weekly = BlockSeries { rrule: Some("FREQ=WEEKLY".to_owned()), end_date: None, ..on(1, "Standup") };
        let essay = Task { due: Some(Due::on(jiff::civil::date(2030, 4, 12))), ..Task::new(lumenna_core::ProjectId::INBOX, "Essay", lumenna_core::order::OrderKey::middle()) };
        let mut snapshot = Snapshot::default();
        let work = calendar("Work");
        held(&mut snapshot, &work, vec![on(20, "Trip"), on(2, "Over"), weekly, on(11, "Dentist")], vec![essay]);
        held(&mut snapshot, &calendar("Family"), vec![on(11, "Dinner")], Vec::new());

        let rows = coming(&snapshot, &work.id.to_string(), &now).unwrap();
        let titles: Vec<&str> = rows.rows.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["Dentist", "Essay", "Standup", "Trip"], "the standup is next on the 15th");
        assert_eq!(rows.announcement, "3 events and 1 task");
        assert!(rows.rows[2].id.ends_with("@2030-04-15"));
        assert_eq!((rows.rows[2].actions[0].kind, rows.rows[1].actions[0].kind), (ActionKind::ShowDay, ActionKind::MarkDone));
        assert!(rows.rows.iter().all(|row| row.count == 4) && rows.rows[3].index == 4);

        // Each is a place, and the person's own blocks are the Blocks list's.
        let mine = on(11, "Deep work");
        snapshot.series.insert(mine.id, mine);
        let blocks = crate::plan::blocks(&snapshot, now.date()).unwrap();
        assert_eq!(blocks.rows.iter().map(|row| row.title.as_str()).collect::<Vec<_>>(), ["Deep work"]);
        let places = crate::places::sidebar(&snapshot, &now);
        let at = places.iter().position(|entry| entry.title == "Calendars").unwrap();
        assert_eq!([&places[at + 1].text, &places[at + 2].text], ["Family, 1 event", "Work, 4 events"]);
    }

    #[test]
    fn an_event_still_to_come_that_is_yesterday_where_it_is_held_is_coming() {
        let now: ZonedDateTime = "2027-01-11T03:00:00[Europe/London]".parse().unwrap();
        let of = |title: &str, hour: i8| {
            let block = BlockSeries::one_off(title, BlockKind::Event, jiff::civil::date(2027, 1, 10), jiff::civil::time(hour, 0, 0, 0), 60).unwrap();
            BlockSeries { timezone: Some(lumenna_core::model::TzName::new("America/Los_Angeles")), ..block }
        };
        let (mut snapshot, work) = (Snapshot::default(), calendar("Work"));
        held(&mut snapshot, &work, vec![of("Tonight", 23), of("Over", 9)], Vec::new());
        let rows = coming(&snapshot, &work.id.to_string(), &now).unwrap().rows;
        assert_eq!(rows.iter().map(|row| row.title.as_str()).collect::<Vec<_>>(), ["Tonight"]);
    }

    #[test]
    fn a_calendars_colour_is_its_events_and_its_name_is_said_where_there_is_another() {
        let now: ZonedDateTime = "2030-04-10T08:00:00[UTC]".parse().unwrap();
        let event = BlockSeries::one_off("Standup", BlockKind::Event, now.date(), jiff::civil::time(9, 0, 0, 0), 30).unwrap();
        let mut snapshot = Snapshot::default();
        let work = Calendar { color: Some("teal".to_owned()), ..calendar("Work") };
        held(&mut snapshot, &work, vec![event], Vec::new());
        let today = |snapshot: &Snapshot| crate::plan::plan(snapshot, now.date(), &now).unwrap().blocks.remove(0);
        let block = today(&snapshot);
        assert_eq!((block.swatch.unwrap().name.as_str(), block.colour.as_deref()), ("teal", None));
        assert!(!block.details.iter().any(|part| part.contains("Work")));
        held(&mut snapshot, &calendar("Family"), Vec::new(), Vec::new());
        assert!(today(&snapshot).details.contains(&"from Work".to_owned()));
        let series = snapshot.series.values_mut().next().unwrap();
        series.color = Some("red".to_owned());
        assert_eq!(today(&snapshot).swatch.unwrap().name, "red");
    }

    #[test]
    fn which_calendars_are_shown_is_offered_once_there_is_something_to_choose() {
        let mut snapshot = Snapshot::default();
        let kinds = |snapshot: &Snapshot| heading(snapshot).into_iter().map(|action| action.title).collect::<Vec<_>>();
        snapshot.calendars.insert(calendar("Work").id, calendar("Work"));
        assert_eq!(kinds(&snapshot), ["Add Calendar", "Add Calendar Account", "Add Calendars on This Device", "Add Birthdays from Contacts"]);
        let family = Calendar { hidden: true, sets: ["Home".to_owned()].into(), ..calendar("Family") };
        snapshot.calendars.insert(family.id, family);
        assert_eq!(kinds(&snapshot), ["Add Calendar", "Add Calendar Account", "Add Calendars on This Device", "Add Birthdays from Contacts", "Show Only a Set", "Show Every Calendar"]);
        let choices = set_choices(&snapshot).choices;
        assert_eq!((choices[0].title.as_str(), choices[0].detail.as_deref(), set_chosen(&choices[0].id)), ("Home", Some("Family"), Some("Home")));
        assert_eq!(set_chosen(&choices[1].id), None);
    }
}
