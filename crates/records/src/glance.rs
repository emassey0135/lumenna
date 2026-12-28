//! A glance: what a widget, a complication, a tile or a Smart Stack shows, worked out once from
//! the store for every platform, so none decides for itself what the day looks like at a
//! glance. A platform words it with `lumenna_app::glance` in its own clock and draws it.
//!
//! Widget systems ask for a day ahead, not a redraw every minute, so a glance is a
//! [`timeline`]: one [`GlanceMoment`] from now, then one at each moment what it shows changes
//! (a block starts or ends, a due time passes, midnight), each whole. A running timer needs no
//! moment of its own: its start is given, and the platform counts from it, or down to when its
//! planned length runs out.

use std::collections::BTreeSet;

use jiff::civil::Date;
use jiff::{Timestamp, ZonedDateTime};
use lumenna_core::model::{BlockRef, BlockSeries};
use lumenna_core::recur::Occurrence;
use lumenna_core::snapshot::Snapshot;
use serde::{Deserialize, Serialize};

use crate::Result;

/// How many of the tasks due a glance names; the rest are counted.
pub const TASKS_NAMED: usize = 3;

/// A block, as a glance shows it.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlanceBlock {
    /// `<series>@<date>`, which addresses this occurrence.
    pub id: String,
    /// Its name.
    pub title: String,
    /// When it starts, `HH:MM`, for the platform's clock.
    pub start: String,
    /// When it ends, `HH:MM`.
    pub end: String,
    /// When it starts, as an instant, for a platform that counts down or draws progress.
    pub starts_at: String,
    /// When it ends, as an instant.
    pub ends_at: String,
    /// `work`, `break` or `event`.
    pub kind: String,
    /// Its colour, by name, drawn beside its name, never in place of it.
    pub colour: Option<String>,
    /// Its emoji, drawn beside its name and never said: no line of the glance holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// The titles of the tasks in it, in order.
    pub tasks: Vec<String>,
}

/// A sitting whose timer runs.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlanceTimer {
    /// The sitting's identifier.
    pub sitting: String,
    /// The task's title.
    pub task: String,
    /// The block it is in.
    pub block: String,
    /// The instant counting from which gives everything logged: when the timer started, less
    /// what was logged before. A platform shows the time since, and needs no other moment.
    pub counting_from: String,
    /// The sitting's planned length, when it has one: what a countdown counts down from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned_mins: Option<u32>,
    /// When the planned length runs out, RFC 3339, while some of it is left as the timer
    /// started: a platform counts down to it (a Live Activity, an ongoing notification), and
    /// counts up from `counting_from` without one. The core says once when it comes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs_out_at: Option<String>,
    /// The task's emoji, drawn beside its title and never said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
}

/// A task a glance names.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlanceTask {
    /// Its identifier.
    pub id: String,
    /// Its title.
    pub title: String,
    /// When it is due, in words without the time ("due today").
    pub due: Option<String>,
    /// Its time, `HH:MM`, when it has one.
    pub due_time: Option<String>,
    /// Whether it is overdue.
    pub overdue: bool,
    /// A repeating task's streak, in words: "done 12 times running", "missed Tuesday".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak: Option<String>,
    /// Its emoji, drawn beside its title and never said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
}

/// What a glance shows from one moment until the next.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlanceMoment {
    /// When it starts being true, as an instant.
    pub at: String,
    /// The day it is of, as an ISO date.
    pub date: String,
    /// The block under way, if one is.
    pub current: Option<GlanceBlock>,
    /// The next block that day, if there is one.
    pub next: Option<GlanceBlock>,
    /// The timer running, if one is.
    pub timer: Option<GlanceTimer>,
    /// The most urgent of the tasks due by that day or overdue, at most [`TASKS_NAMED`].
    pub tasks: Vec<GlanceTask>,
    /// How many tasks are due by that day or overdue.
    pub due: u32,
    /// How many of those are overdue.
    pub overdue: u32,
    /// How many blocks that day are still to come, the one under way included.
    pub blocks_left: u32,
    /// How the person said their energy is that day, `low`, `medium` or `high`; empty if they
    /// did not say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub energy: String,
}

/// A part of a worded glance (`lumenna_app::glance::GlanceEntry`) a widget shows.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlancePart {
    /// What is happening now: the timer running, the block under way, free time.
    Headline,
    /// The next block.
    Next,
    /// How many tasks are due, and how many overdue.
    Due,
    /// The tasks due named, each with its Mark Done.
    Tasks,
    /// How the person said their energy is today, and a button opening the app on the day's
    /// check-in: the `energy-today` launch shortcut, in its words.
    Energy,
    /// A button opening the app on quick add: the `new-task` launch shortcut, in its words.
    /// Last, so a size short of room drops it first; never the whole widget's tap, which opens
    /// the day.
    NewTask,
}

/// A widget every platform offers, as its widget picker or gallery lists it: Android's widget
/// list, Windows' Widgets board, Apple's widget gallery, the complications a watch face offers.
/// The same kinds everywhere, in these words, each showing these parts of the glance, so no
/// platform names or fills a widget its own way. A platform whose list is a file written ahead
/// (Android's strings, Windows' package manifest) keeps it as this says, which a test of the
/// core checks; the rest set it at run time.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlanceWidget {
    /// What the platform knows it by: "now".
    pub id: String,
    /// Its name in the picker: "Now".
    pub name: String,
    /// What it shows, for the picker's second line.
    pub description: String,
    /// The parts it shows, in order. A smaller size shows the first of them that fit.
    pub parts: Vec<GlancePart>,
}

/// Every widget, smallest first.
#[must_use]
pub fn widgets() -> Vec<GlanceWidget> {
    use GlancePart::{Due, Energy, Headline, NewTask, Next, Tasks};
    [
        ("now", "Now", "What is happening now, and the timer running", vec![Headline]),
        ("today", "Today", "What is happening now, what is next, and the tasks due", vec![Headline, Next, Due, Tasks, Energy, NewTask]),
    ]
    .into_iter()
    .map(|(id, name, description, parts)| GlanceWidget {
        id: id.to_owned(),
        name: name.to_owned(),
        description: description.to_owned(),
        parts,
    })
    .collect()
}

/// The watch's tile, as Wear OS's tile picker lists it: what is happening now and what is next,
/// with no room for the tasks due. Its complications are [`watch_complications`]. Wear OS's manifest
/// names both ahead, which a test of the core checks.
#[must_use]
pub fn watch_tile() -> GlanceWidget {
    GlanceWidget {
        id: "today".to_owned(),
        name: "Today".to_owned(),
        description: "What is happening now, what is next, and the timer running".to_owned(),
        parts: vec![GlancePart::Headline, GlancePart::Next],
    }
}

/// A complication a watch offers of the glance, as its face's picker lists it.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchComplication {
    /// What the platform knows it by, and what it shows: "now", the glance's headline
    /// (`GlanceEntry::headline`); "timer", the timer alone (`lumenna_app::glance::timer_line`).
    pub id: String,
    /// Its name in the picker, the same in either capitals: "Timer".
    pub name: String,
    /// What it shows, for the picker's second line.
    pub description: String,
}

/// The complications a watch offers of the glance: the [`widgets`]' Now, and Timer, for a face
/// that keeps the timer in one place where Now shows the block or the free time while none runs.
/// Beside those that only open the app (`controls`). Each draws the glance's own timeline, and
/// opens the app on today, where the sitting is.
#[must_use]
pub fn watch_complications() -> Vec<WatchComplication> {
    let now = widgets().into_iter().filter(|widget| widget.id == "now");
    now.map(|widget| WatchComplication { id: widget.id, name: widget.name, description: widget.description })
        .chain([WatchComplication {
            id: "timer".to_owned(),
            name: "Timer".to_owned(),
            description: "The task the timer runs on, and how long is left".to_owned(),
        }])
        .collect()
}

/// What a glance shows from `now` until `until`: the moment now, then one wherever that
/// changes.
///
/// # Errors
///
/// If a day's blocks cannot be worked out.
pub fn timeline(snapshot: &Snapshot, now: &ZonedDateTime, until: Timestamp) -> Result<Vec<GlanceMoment>> {
    let last = until.to_zoned_datetime(now.time_zone().clone()).date();
    let spans = spans(snapshot, now, last)?;
    let mut changes: BTreeSet<Timestamp> = spans.iter().flat_map(|span| [span.starts, span.ends]).collect();
    let mut day = now.date();
    while let Ok(next) = day.tomorrow() {
        let Ok(midnight) = next.to_zoned_datetime(now.time_zone().clone()) else { break };
        if midnight.timestamp() > until {
            break;
        }
        changes.insert(midnight.timestamp());
        day = next;
    }
    for due in snapshot.tasks.values().filter(|t| !t.is_deleted()).filter_map(|t| t.due.as_ref()) {
        if let Some(time) = due.time {
            let zone = lumenna_core::remind::zone_of(due.timezone.as_ref(), now.time_zone());
            // A task is overdue once its time has passed, not at it: the moment is the one after.
            changes.insert(lumenna_core::remind::instant(due.date, time, &zone).saturating_add(jiff::SignedDuration::from_secs(1)).unwrap_or(until));
        }
    }
    let mut moments = vec![moment(snapshot, &spans, now)?];
    for at in changes.into_iter().filter(|at| *at > now.timestamp() && *at <= until) {
        moments.push(moment(snapshot, &spans, &at.to_zoned_datetime(now.time_zone().clone()))?);
    }
    Ok(moments)
}

/// The glance at `now` of a day with nothing in it: no block, no timer, nothing due. What a
/// widget shows before any glance has been written for it (the app not yet opened, a build with
/// nowhere to write one), so even that is the core's words, not the platform's.
#[must_use]
pub fn empty(now: &ZonedDateTime) -> GlanceMoment {
    GlanceMoment {
        at: now.timestamp().to_string(),
        date: now.date().to_string(),
        current: None,
        next: None,
        timer: None,
        tasks: Vec::new(),
        due: 0,
        overdue: 0,
        blocks_left: 0,
        energy: String::new(),
    }
}

/// The glance at `now`, its blocks among `spans`.
fn moment(snapshot: &Snapshot, spans: &[Span<'_>], now: &ZonedDateTime) -> Result<GlanceMoment> {
    let today = now.date();
    let at = now.timestamp();
    let current = spans.iter().find(|span| span.starts <= at && at < span.ends);
    // What is still to start today, by this device's day, whatever zone a block is held to.
    let upcoming: Vec<&Span<'_>> = spans
        .iter()
        .filter(|span| span.starts > at && span.starts.to_zoned_datetime(now.time_zone().clone()).date() == today)
        .collect();
    let timer = snapshot.assignments.values().find_map(|a| {
        let since = a.running_since?;
        let counting_from = since.saturating_sub(jiff::SignedDuration::from_mins(i64::from(a.accumulated_mins))).ok()?;
        let in_block = spans.iter().find(|span| span.block == a.block_ref);
        Some(GlanceTimer {
            sitting: a.id.to_string(),
            task: snapshot.tasks.get(&a.task_id).map(|t| t.title.clone()).unwrap_or_default(),
            block: in_block.map(|span| span.occurrence.title.clone()).unwrap_or_default(),
            counting_from: counting_from.to_string(),
            planned_mins: a.planned_mins,
            runs_out_at: a.runs_out_at().map(|at| at.to_string()),
            emoji: lumenna_core::emoji::shown(snapshot.tasks.get(&a.task_id).and_then(|t| t.emoji.as_deref())),
        })
    });
    let rows = crate::lists::tasks_selected(snapshot, "overdue | today", now)?;
    // Overdue as every list says it: in the zone a due time is held to, and only once it has
    // passed, not at the minute it falls due.
    let facts = snapshot.facts();
    let overdue_of = |id: &str| {
        id.parse()
            .ok()
            .and_then(|id| snapshot.tasks.get(&id))
            .is_some_and(|task| facts.has_state(task, lumenna_core::state::State::Overdue, now))
    };
    let tasks: Vec<GlanceTask> = rows
        .rows
        .iter()
        .map(|row| GlanceTask {
            id: row.id.clone(),
            title: row.title.clone(),
            due: row.due.clone(),
            due_time: row.due_time.clone(),
            overdue: overdue_of(&row.id),
            streak: row.id.parse().ok().and_then(|id| snapshot.tasks.get(&id)).and_then(|task| crate::review::streak_of(snapshot, task, now)),
            emoji: row.emoji.clone(),
        })
        .collect();
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    Ok(GlanceMoment {
        at: now.timestamp().to_string(),
        date: today.to_string(),
        current: current.map(|span| span.shown(snapshot)),
        next: upcoming.first().map(|span| span.shown(snapshot)),
        timer,
        due: count(tasks.len()),
        overdue: count(tasks.iter().filter(|t| t.overdue).count()),
        tasks: tasks.into_iter().take(TASKS_NAMED).collect(),
        blocks_left: count(upcoming.len() + usize::from(current.is_some())),
        energy: lumenna_core::energy::checked_in(&snapshot.settings, today).map(|e| e.as_str().to_owned()).unwrap_or_default(),
    })
}

/// A block's occurrence with when it starts and ends, as instants, made as its reminders are: its
/// start in the zone it is held to, else `now`'s, through `remind::instant`, and its end its
/// start plus its minutes. So one that runs past midnight ends the next day, and one across a
/// change of the clocks keeps its real length; read from its `HH:MM` end, either ended before it
/// began. What a glance changes at and what it says is under way are both read from this.
struct Span<'a> {
    series: &'a BlockSeries,
    occurrence: Occurrence,
    block: BlockRef,
    starts: Timestamp,
    ends: Timestamp,
}

/// Every block that can be under way or start from `now` to the end of `last`, as it is lived:
/// from two days before, for one that runs past midnight in a zone behind this one, to the day
/// after, for one held to a zone ahead.
fn spans<'a>(snapshot: &'a Snapshot, now: &ZonedDateTime, last: Date) -> Result<Vec<Span<'a>>> {
    let first = now.date().saturating_sub(jiff::Span::new().days(2));
    let last = last.saturating_add(jiff::Span::new().days(1));
    let mut spans: Vec<Span<'a>> = snapshot
        .occurrences(&(first..=last))?
        .into_iter()
        .filter_map(|occurrence| {
            let series = snapshot.series.get(&occurrence.series_id)?;
            let (starts, ends) = snapshot.span(&occurrence, now.time_zone());
            Some(Span { series, block: occurrence.block_ref(series), occurrence, starts, ends })
        })
        .collect();
    // Stable, so blocks starting together keep the day's order.
    spans.sort_by_key(|span| span.starts);
    Ok(spans)
}

impl Span<'_> {
    /// The block as a glance shows it.
    fn shown(&self, snapshot: &Snapshot) -> GlanceBlock {
        GlanceBlock {
            id: format!("{}@{}", self.occurrence.series_id, self.occurrence.date),
            title: self.occurrence.title.clone(),
            start: crate::words::time_text(self.occurrence.start_time),
            end: crate::words::time_text(self.occurrence.end_time()),
            starts_at: self.starts.to_string(),
            ends_at: self.ends.to_string(),
            kind: crate::plan::kind_word(self.occurrence.kind).to_owned(),
            colour: self.series.color.clone(),
            emoji: lumenna_core::emoji::shown(self.series.emoji.as_deref()),
            tasks: crate::plan::assigned_to(snapshot, self.block).into_iter().map(|a| crate::plan::task_title(snapshot, a)).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The repository's root, from this crate.
    fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// The value of `attribute="…"` in `element`, XML's escapes undone.
    fn attribute(element: &str, attribute: &str) -> Option<String> {
        let start = element.find(&format!(" {attribute}=\""))? + attribute.len() + 3;
        let end = start + element[start..].find('"')?;
        Some(element[start..end].replace("&apos;", "'").replace("&quot;", "\"").replace("&amp;", "&"))
    }

    #[test]
    fn an_empty_glance_is_of_the_day_it_is_asked_on_with_nothing_in_it() {
        let now: ZonedDateTime = "2026-10-20T09:30:00[Europe/London]".parse().unwrap();
        let moment = empty(&now);
        assert_eq!((moment.date.as_str(), moment.at.as_str()), ("2026-10-20", "2026-10-20T08:30:00Z"));
        assert!(moment.current.is_none() && moment.next.is_none() && moment.timer.is_none() && moment.tasks.is_empty());
    }

    #[test]
    fn a_block_past_midnight_ends_the_next_day_and_one_held_to_a_zone_starts_at_its_moment() {
        use lumenna_core::model::{BlockKind, BlockSeries, TzName};
        let now: ZonedDateTime = "2026-10-20T21:30:00[America/New_York]".parse().unwrap();
        let mut snapshot = Snapshot::default();
        let late = BlockSeries::one_off("Late shift", BlockKind::Work, now.date(), jiff::civil::time(23, 0, 0, 0), 120).unwrap();
        snapshot.series.insert(late.id, late);
        let next = timeline(&snapshot, &now, now.timestamp()).unwrap().remove(0).next.unwrap();
        assert_eq!((next.starts_at.as_str(), next.ends_at.as_str()), ("2026-10-21T03:00:00Z", "2026-10-21T05:00:00Z"));

        let mut snapshot = Snapshot::default();
        let mut call = BlockSeries::one_off("Call London", BlockKind::Event, now.date(), jiff::civil::time(23, 30, 0, 0), 30).unwrap();
        call.timezone = Some(TzName::new("Europe/London"));
        snapshot.series.insert(call.id, call);
        let moment = timeline(&snapshot, &"2026-10-20T09:00:00[America/New_York]".parse().unwrap(), now.timestamp()).unwrap().remove(0);
        let call = moment.next.unwrap();
        assert_eq!((call.starts_at.as_str(), call.ends_at.as_str()), ("2026-10-20T22:30:00Z", "2026-10-20T23:00:00Z"));
    }

    #[test]
    fn a_task_due_this_minute_is_not_yet_overdue() {
        use lumenna_core::model::{Due, Project, Task};
        let now: ZonedDateTime = "2026-10-20T09:00:00[America/New_York]".parse().unwrap();
        let mut snapshot = Snapshot::default();
        let inbox = Project::inbox();
        let mut task = Task::new(inbox.id, "Call", lumenna_core::order::OrderKey::middle());
        task.due = Some(Due::at(now.date(), jiff::civil::time(9, 0, 0, 0)));
        snapshot.projects.insert(inbox.id, inbox);
        snapshot.tasks.insert(task.id, task);
        let moment = timeline(&snapshot, &now, now.timestamp()).unwrap().remove(0);
        assert_eq!((moment.due, moment.overdue), (1, 0));
    }

    #[test]
    fn a_glance_is_not_overdue_at_the_due_instant_and_is_overdue_after_it_without_another_event() {
        use lumenna_core::model::{Due, Project, Task};
        let now: ZonedDateTime = "2026-10-20T08:00:00[America/New_York]".parse().unwrap();
        let mut snapshot = Snapshot::default();
        let inbox = Project::inbox();
        let mut task = Task::new(inbox.id, "Call", lumenna_core::order::OrderKey::middle());
        task.due = Some(Due::at(now.date(), jiff::civil::time(9, 0, 0, 0)));
        snapshot.projects.insert(inbox.id, inbox);
        snapshot.tasks.insert(task.id, task);
        let until = now.timestamp() + jiff::SignedDuration::from_hours(6);
        let moments = timeline(&snapshot, &now, until).unwrap();
        let shown = |at: &str| {
            let at: Timestamp = at.parse().unwrap();
            moments.iter().rev().find(|m| m.at.parse::<Timestamp>().unwrap() <= at).unwrap().overdue
        };
        assert_eq!((shown("2026-10-20T13:00:00Z"), shown("2026-10-20T13:01:00Z"), shown("2026-10-20T14:00:00Z")), (0, 1, 1));
    }

    /// The titles of the block under way and the next at each moment from `now` for `hours`.
    fn blocks(snapshot: &Snapshot, now: &str, hours: i64) -> Vec<(String, String, String, u32)> {
        let now: ZonedDateTime = now.parse().unwrap();
        let title = |block: Option<GlanceBlock>| block.map(|b| b.title).unwrap_or_default();
        timeline(snapshot, &now, now.timestamp() + jiff::SignedDuration::from_hours(hours))
            .unwrap()
            .into_iter()
            .map(|m| (m.at, title(m.current), title(m.next), m.blocks_left))
            .collect()
    }

    fn said(at: &str, current: &str, next: &str, left: u32) -> (String, String, String, u32) {
        (at.to_owned(), current.to_owned(), next.to_owned(), left)
    }

    #[test]
    fn a_block_held_to_another_zone_becomes_current_at_its_actual_start() {
        use lumenna_core::model::{BlockKind, BlockSeries, TzName};
        let day = jiff::civil::date(2026, 10, 20);
        let mut call = BlockSeries::one_off("Call London", BlockKind::Event, day, jiff::civil::time(23, 30, 0, 0), 30).unwrap();
        call.timezone = Some(TzName::new("Europe/London"));
        let mut snapshot = Snapshot::default();
        snapshot.series.insert(call.id, call);
        assert_eq!(
            blocks(&snapshot, "2026-10-20T18:00:00[America/New_York]", 2),
            [
                said("2026-10-20T22:00:00Z", "", "Call London", 1),
                said("2026-10-20T22:30:00Z", "Call London", "", 1),
                said("2026-10-20T23:00:00Z", "", "", 0),
            ]
        );
        // In Sydney it is the next morning's, whatever day its own zone has.
        assert_eq!(
            blocks(&snapshot, "2026-10-20T23:00:00[Australia/Sydney]", 12),
            [
                said("2026-10-20T12:00:00Z", "", "", 0),
                said("2026-10-20T13:00:00Z", "", "Call London", 1),
                said("2026-10-20T22:30:00Z", "Call London", "", 1),
                said("2026-10-20T23:00:00Z", "", "", 0),
            ]
        );
    }

    #[test]
    fn a_glance_keeps_an_overnight_block_current_until_its_end() {
        use lumenna_core::model::{BlockKind, BlockSeries};
        let day = jiff::civil::date(2026, 10, 20);
        let mut snapshot = Snapshot::default();
        let late = BlockSeries::one_off("Late shift", BlockKind::Work, day, jiff::civil::time(23, 0, 0, 0), 120).unwrap();
        snapshot.series.insert(late.id, late);
        assert_eq!(
            blocks(&snapshot, "2026-10-20T22:00:00[UTC]", 5),
            [
                said("2026-10-20T22:00:00Z", "", "Late shift", 1),
                said("2026-10-20T23:00:00Z", "Late shift", "", 1),
                said("2026-10-21T00:00:00Z", "Late shift", "", 1),
                said("2026-10-21T01:00:00Z", "", "", 0),
            ]
        );
        assert_eq!(blocks(&snapshot, "2026-10-21T00:15:00[UTC]", 2)[1].0, "2026-10-21T01:00:00Z", "asked for after midnight, its end is still a moment");
    }

    #[test]
    fn only_today_offers_new_task_last_and_it_is_a_launch_shortcut() {
        for widget in widgets() {
            let at = widget.parts.iter().position(|part| *part == GlancePart::NewTask);
            if widget.id == "today" {
                assert_eq!(at, Some(widget.parts.len() - 1), "last, so a small size drops it first");
            } else {
                assert_eq!(at, None, "{}'s one tap is its own", widget.id);
            }
        }
        assert!(crate::launch::launch_shortcuts().iter().any(|s| s.id == "new-task"));
    }

    #[test]
    fn a_watch_offers_the_timer_named_as_its_control_is_beside_now() {
        let offered = watch_complications();
        assert_eq!(offered.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["now", "timer"]);
        let control = crate::controls::controls().into_iter().find(|c| c.id == "timer").unwrap();
        assert_eq!(offered[1].name, control.name);
    }

    #[test]
    fn every_widget_shows_what_is_happening_now_first() {
        for widget in widgets() {
            assert_eq!(widget.parts.first(), Some(&GlancePart::Headline), "{}", widget.id);
        }
    }

    /// The text of `<string name="{name}">` in the Android resources at `path`.
    fn android_string(path: &str, name: &str) -> String {
        let strings = std::fs::read_to_string(root().join(path)).unwrap();
        let element = format!("<string name=\"{name}\">");
        let start = strings.find(&element).unwrap_or_else(|| panic!("no {name} in {path}")) + element.len();
        strings[start..start + strings[start..].find("</string>").unwrap()].replace(r"\'", "'")
    }

    #[test]
    fn wear_os_names_its_tile_and_complication_as_the_core_words_them() {
        let wear = |name: &str| android_string("apps/android/wear/src/main/res/values/strings.xml", name);
        let tile = watch_tile();
        assert_eq!(wear(&format!("tile_{}", tile.id)), tile.name);
        assert_eq!(wear(&format!("tile_{}_description", tile.id)), tile.description);
        let now = watch_complications().into_iter().find(|c| c.id == "now").unwrap();
        assert_eq!(wear("complication_now"), now.name);
    }

    #[test]
    fn android_offers_every_widget_as_the_core_words_it() {
        let string = |name: &str| android_string("apps/android/app/src/main/res/values/strings.xml", name);
        for widget in widgets() {
            assert_eq!(string(&format!("widget_{}", widget.id)), widget.name);
            assert_eq!(string(&format!("widget_{}_description", widget.id)), widget.description);
            let info = root().join(format!("apps/android/app/src/main/res/xml/widget_{}.xml", widget.id));
            assert!(info.exists(), "{}", info.display());
        }
    }

    #[test]
    fn the_windows_package_declares_every_widget_as_the_core_words_it() {
        let manifest = std::fs::read_to_string(root().join("apps/windows/installer/msix/AppxManifest.xml")).unwrap();
        let declared: Vec<(String, String, String)> = manifest
            .split("<Definition ")
            .skip(1)
            .map(|element| {
                let element = format!(" {}", &element[..element.find('>').unwrap()]);
                let get = |name| attribute(&element, name).unwrap_or_default();
                (get("Id"), get("DisplayName"), get("Description"))
            })
            .collect();
        let wanted: Vec<(String, String, String)> =
            widgets().into_iter().map(|w| (w.id, w.name, w.description)).collect();
        assert_eq!(declared, wanted);
    }
}
