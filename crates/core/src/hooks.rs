//! What happens that a hook of the person's can wait for: what changed between two readings of the
//! store, whoever changed it, and the moments the day itself brings.
//!
//! A hook is told after the fact and can refuse nothing: a change may have arrived whole from another
//! device. So everything here compares what was with what is, and none of it is asked as a change is
//! made. Two changes that undid each other between readings are no change at all.

use std::collections::{BTreeMap, BTreeSet};

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Timestamp, civil};

use crate::id::{AssignmentId, SeriesId, TaskId};
use crate::model::{BlockAssignment, BlockRef, BlockSeries, Task};
use crate::snapshot::Snapshot;

/// Something that happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Event {
    /// A task was added, or taken back out of the trash.
    TaskAdded,
    /// A task was completed: this time round, for one that repeats.
    TaskCompleted,
    /// A task's completion was taken back.
    TaskReopened,
    /// Something else about a task changed.
    TaskChanged,
    /// A task went to the trash.
    TaskDeleted,
    /// A task falls due.
    TaskDue,
    /// A task was put in a block, or moved to another.
    TaskAssigned,
    /// A task was taken out of a block.
    TaskUnassigned,
    /// A sitting's timer started.
    TimerStarted,
    /// A sitting's timer stopped, or was paused.
    TimerStopped,
    /// A block was added, by the person or a calendar followed.
    BlockAdded,
    /// A block changed, or one day of it.
    BlockChanged,
    /// A block went to the trash.
    BlockDeleted,
    /// A block is so many minutes away.
    BlockUpcoming,
    /// A block starts.
    BlockStarted,
    /// A block ends.
    BlockEnded,
    /// The person's day starts, as their settings have it.
    DayStarted,
    /// It ends.
    DayEnded,
}

/// What an event is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A task, and its block where it is in one.
    Task,
    /// A block.
    Block,
    /// The day alone.
    Day,
}

impl Event {
    /// Every one there is, in the order they are offered.
    pub const ALL: [Self; 18] = [
        Self::TaskAdded,
        Self::TaskCompleted,
        Self::TaskReopened,
        Self::TaskChanged,
        Self::TaskDeleted,
        Self::TaskDue,
        Self::TaskAssigned,
        Self::TaskUnassigned,
        Self::TimerStarted,
        Self::TimerStopped,
        Self::BlockUpcoming,
        Self::BlockStarted,
        Self::BlockEnded,
        Self::BlockAdded,
        Self::BlockChanged,
        Self::BlockDeleted,
        Self::DayStarted,
        Self::DayEnded,
    ];

    /// What it is called in a file and on a command line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TaskAdded => "task-added",
            Self::TaskCompleted => "task-completed",
            Self::TaskReopened => "task-reopened",
            Self::TaskChanged => "task-changed",
            Self::TaskDeleted => "task-deleted",
            Self::TaskDue => "task-due",
            Self::TaskAssigned => "task-assigned",
            Self::TaskUnassigned => "task-unassigned",
            Self::TimerStarted => "timer-started",
            Self::TimerStopped => "timer-stopped",
            Self::BlockAdded => "block-added",
            Self::BlockChanged => "block-changed",
            Self::BlockDeleted => "block-deleted",
            Self::BlockUpcoming => "block-upcoming",
            Self::BlockStarted => "block-started",
            Self::BlockEnded => "block-ended",
            Self::DayStarted => "day-started",
            Self::DayEnded => "day-ended",
        }
    }

    /// The one so called.
    #[must_use]
    pub fn read(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|event| event.as_str().eq_ignore_ascii_case(text.trim()))
    }

    /// What it is about.
    #[must_use]
    pub const fn kind(self) -> Kind {
        match self {
            Self::TaskAdded
            | Self::TaskCompleted
            | Self::TaskReopened
            | Self::TaskChanged
            | Self::TaskDeleted
            | Self::TaskDue
            | Self::TaskAssigned
            | Self::TaskUnassigned
            | Self::TimerStarted
            | Self::TimerStopped => Kind::Task,
            Self::BlockAdded | Self::BlockChanged | Self::BlockDeleted | Self::BlockUpcoming | Self::BlockStarted | Self::BlockEnded => Kind::Block,
            Self::DayStarted | Self::DayEnded => Kind::Day,
        }
    }

    /// Whether it comes with the clock, not with a change: one told of too late is worth nothing.
    #[must_use]
    pub const fn is_of_the_clock(self) -> bool {
        matches!(self, Self::TaskDue | Self::BlockUpcoming | Self::BlockStarted | Self::BlockEnded | Self::DayStarted | Self::DayEnded)
    }
}

/// What it happened to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum About {
    /// A task, and the sitting it is about, where it is about one.
    Task(TaskId, Option<(AssignmentId, BlockRef)>),
    /// A block, and which day of it, where it is about one.
    Block(SeriesId, Option<civil::Date>),
    /// A day.
    Day(civil::Date),
}

/// Something that happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Happened {
    /// What.
    pub event: Event,
    /// How many minutes before its block, for [`Event::BlockUpcoming`]; 0 for all else.
    pub ahead_mins: u32,
    /// When: the moment itself for one of the clock's, and for a change when it was noticed.
    pub at: Timestamp,
    /// To what.
    pub about: About,
}

/// A task as a change of it is told by: without what moves by itself, or says nothing of the task.
fn told_task(task: &Task, done: bool) -> Task {
    let mut told = Task { order: crate::order::OrderKey::middle(), kept_at: None, kept_put_off: None, external: None, ..task.clone() };
    if done {
        // Completing one that repeats moves it on, which is no change of the person's.
        (told.due, told.start) = (None, None);
    }
    told
}

fn told_block(series: &BlockSeries) -> BlockSeries {
    BlockSeries { external: None, ..series.clone() }
}

/// What changed from `before` to `after`, noticed at `at`: tasks first, then their sittings, then
/// blocks, each by when it was made. A block only a hidden calendar has is not told of, nor is one
/// for being hidden or shown.
#[must_use]
pub fn changes(before: &Snapshot, after: &Snapshot, at: Timestamp) -> Vec<Happened> {
    let mut found = Vec::new();
    let mut tell = |event, about| found.push(Happened { event, ahead_mins: 0, at, about });

    let mut finished: BTreeMap<TaskId, i32> = BTreeMap::new();
    for completion in after.completions.values().filter(|c| !before.completions.contains_key(&c.id)) {
        *finished.entry(completion.task_id).or_default() += 1;
    }
    for completion in before.completions.values().filter(|c| !after.completions.contains_key(&c.id)) {
        *finished.entry(completion.task_id).or_default() -= 1;
    }
    let live = |snapshot: &Snapshot, id: &TaskId| snapshot.tasks.get(id).is_some_and(|task| !task.is_deleted());
    let ids: BTreeSet<TaskId> = before.tasks.keys().chain(after.tasks.keys()).copied().collect();
    for id in ids {
        let about = About::Task(id, None);
        match (live(before, &id), live(after, &id)) {
            (false, false) => {}
            (true, false) => tell(Event::TaskDeleted, about),
            (false, true) => {
                tell(Event::TaskAdded, about);
                // One added and done in the same breath was still done.
                if !before.tasks.contains_key(&id) && finished.get(&id).is_some_and(|by| *by > 0) {
                    tell(Event::TaskCompleted, about);
                }
            }
            (true, true) => {
                let by = finished.get(&id).copied().unwrap_or(0);
                if told_task(&before.tasks[&id], by != 0) != told_task(&after.tasks[&id], by != 0) {
                    tell(Event::TaskChanged, about);
                }
                match by.signum() {
                    1 => tell(Event::TaskCompleted, about),
                    -1 => tell(Event::TaskReopened, about),
                    _ => {}
                }
            }
        }
    }

    let of = |sitting: &BlockAssignment| About::Task(sitting.task_id, Some((sitting.id, sitting.block_ref)));
    let sittings: BTreeSet<AssignmentId> = before.assignments.keys().chain(after.assignments.keys()).copied().collect();
    for id in sittings {
        let (was, is) = (before.assignments.get(&id), after.assignments.get(&id));
        let running = |sitting: Option<&BlockAssignment>| sitting.and_then(|sitting| sitting.running_since);
        if let Some(is) = is
            && was.is_none_or(|was| was.block_ref != is.block_ref)
        {
            tell(Event::TaskAssigned, of(is));
        }
        match (running(was), running(is)) {
            (Some(_), None) => tell(Event::TimerStopped, of(is.or(was).expect("one of them ran"))),
            (was, Some(since)) if was != Some(since) => tell(Event::TimerStarted, of(is.expect("it runs"))),
            _ => {}
        }
        if let (Some(was), None) = (was, is) {
            tell(Event::TaskUnassigned, of(was));
        }
    }

    // One day of a repeating block changed by itself is a change of that day.
    let days: BTreeSet<(SeriesId, civil::Date)> = before.exceptions.keys().chain(after.exceptions.keys()).copied().collect();
    let mut changed_days: BTreeMap<SeriesId, Vec<civil::Date>> = BTreeMap::new();
    for key in days {
        if before.exceptions.get(&key).map(|e| &e.action) != after.exceptions.get(&key).map(|e| &e.action) {
            changed_days.entry(key.0).or_default().push(key.1);
        }
    }
    let live = |snapshot: &Snapshot, id: &SeriesId| snapshot.series.get(id).is_some_and(|series| series.deleted_at.is_none());
    let ids: BTreeSet<SeriesId> = before.series.keys().chain(after.series.keys()).copied().collect();
    for id in ids {
        // By what it is now, else what it was: showing a calendar adds nothing.
        let shown = after.series.get(&id).map(|series| (after, series)).or_else(|| before.series.get(&id).map(|series| (before, series)));
        if !shown.is_some_and(|(snapshot, series)| crate::calendars::is_shown(snapshot, series)) {
            continue;
        }
        match (live(before, &id), live(after, &id)) {
            (false, false) => {}
            (true, false) => tell(Event::BlockDeleted, About::Block(id, None)),
            (false, true) => tell(Event::BlockAdded, About::Block(id, None)),
            (true, true) => {
                if told_block(&before.series[&id]) != told_block(&after.series[&id]) {
                    tell(Event::BlockChanged, About::Block(id, None));
                }
                for day in changed_days.get(&id).into_iter().flatten() {
                    tell(Event::BlockChanged, About::Block(id, Some(*day)));
                }
            }
        }
    }
    found
}

/// A moment waited for: which of the clock's events, and how many minutes before its block.
pub type Awaited = (Event, u32);

/// Those of `awaited` that come after `after` and no later than `until`, on `zone`'s clock, as the
/// store has them now, in order.
#[must_use]
pub fn moments(snapshot: &Snapshot, awaited: &BTreeSet<Awaited>, after: Timestamp, until: Timestamp, zone: &TimeZone) -> Vec<Happened> {
    let mut found = Vec::new();
    if until <= after || awaited.is_empty() {
        return found;
    }
    let mut tell = |(event, ahead_mins): Awaited, at: Timestamp, about| {
        if after < at && at <= until {
            found.push(Happened { event, ahead_mins, at, about });
        }
    };
    let waits = |event| awaited.iter().filter(move |(one, _)| *one == event).copied();
    let on = |at: Timestamp| at.to_zoned_datetime(zone.clone()).date();
    let (first, last) = (on(after).saturating_sub(Span::new().days(1)), on(until).saturating_add(Span::new().days(1)));

    if waits(Event::DayStarted).chain(waits(Event::DayEnded)).next().is_some() {
        for day in first.series(Span::new().days(1)).take_while(|day| *day <= last) {
            let (starts, ends) = snapshot.settings.day_window;
            for (event, time) in [(Event::DayStarted, starts), (Event::DayEnded, ends)] {
                // One that ends at or before it starts ends the next day.
                let on = if event == Event::DayEnded && ends <= starts { day.saturating_add(Span::new().days(1)) } else { day };
                waits(event).for_each(|one| tell(one, crate::remind::instant(on, time, zone), About::Day(day)));
            }
        }
    }

    if waits(Event::TaskDue).next().is_some() {
        let facts = snapshot.facts();
        for task in snapshot.tasks.values().filter(|task| !task.is_deleted()) {
            let Some(due) = &task.due else { continue };
            // Its day first, which is cheap: most are nowhere near.
            if due.date < first.saturating_sub(Span::new().days(1)) || due.date > last.saturating_add(Span::new().days(1)) || facts.is_completed(task) {
                continue;
            }
            let at = match due.time {
                Some(time) => crate::remind::instant(due.date, time, &crate::remind::zone_of(due.timezone.as_ref(), zone)),
                None => crate::remind::instant(due.date, snapshot.settings.all_day_reminder_hour, zone),
            };
            waits(Event::TaskDue).for_each(|one| tell(one, at, About::Task(task.id, None)));
        }
    }

    let furthest = awaited.iter().filter(|(event, _)| event.kind() == Kind::Block).map(|(_, ahead)| *ahead).max();
    if let Some(furthest) = furthest {
        let ahead = |mins: u32| SignedDuration::from_mins(i64::from(mins));
        let last = on(until.saturating_add(ahead(furthest)).unwrap_or(until)).saturating_add(Span::new().days(1));
        let spans = snapshot.spans(&(first..=last), zone);
        for span in spans.all.iter().chain(&spans.all_day) {
            let id = span.occurrence.series_id;
            if !snapshot.series.get(&id).is_some_and(|series| crate::calendars::is_shown(snapshot, series)) {
                continue;
            }
            let about = About::Block(id, Some(span.occurrence.date));
            waits(Event::BlockStarted).for_each(|one| tell(one, span.starts, about));
            waits(Event::BlockEnded).for_each(|one| tell(one, span.ends, about));
            waits(Event::BlockUpcoming).for_each(|one| tell(one, span.starts.saturating_sub(ahead(one.1)).unwrap_or(span.starts), about));
        }
    }
    // What ends at a moment comes before what starts at it.
    found.sort_by_key(|one| (one.at, !matches!(one.event, Event::BlockEnded | Event::DayEnded), one.event, one.about));
    found
}

/// How far ahead the next moment is looked for, in days: a little way first, since the nearest is
/// nearly always near.
const LOOKED: [i64; 3] = [2, 40, 400];

/// When the next of `awaited` comes after `after`, as the store has it now: none within a year or so.
#[must_use]
pub fn next(snapshot: &Snapshot, awaited: &BTreeSet<Awaited>, after: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
    LOOKED.iter().find_map(|days| {
        let until = after.saturating_add(SignedDuration::from_hours(24 * days)).ok()?;
        moments(snapshot, awaited, after, until, zone).first().map(|one| one.at)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BlockException, BlockKind, Due, ExceptionAction, Project, TaskCompletion};
    use crate::order::OrderKey;

    fn day(d: i8) -> civil::Date {
        civil::date(2026, 6, d)
    }

    fn utc(d: i8, h: i8, m: i8) -> Timestamp {
        crate::remind::instant(day(d), civil::time(h, m, 0, 0), &TimeZone::UTC)
    }

    fn block(title: &str, d: i8, h: i8, mins: u32) -> BlockSeries {
        BlockSeries::one_off(title, BlockKind::Work, day(d), civil::time(h, 0, 0, 0), mins).unwrap()
    }

    fn store() -> (Snapshot, Task, BlockSeries) {
        let mut snapshot = Snapshot::default();
        let project = Project::inbox();
        let task = Task::new(project.id, "Write", OrderKey::middle());
        let series = block("Deep work", 10, 9, 60);
        snapshot.projects.insert(project.id, project);
        snapshot.tasks.insert(task.id, task.clone());
        snapshot.series.insert(series.id, series.clone());
        (snapshot, task, series)
    }

    fn told(before: &Snapshot, after: &Snapshot) -> Vec<Event> {
        changes(before, after, utc(10, 8, 0)).into_iter().map(|one| one.event).collect()
    }

    #[test]
    fn each_thing_done_to_a_task_is_told_once_and_moving_it_about_is_not() {
        let (before, task, _) = store();
        assert!(told(&before, &before).is_empty());
        assert_eq!(told(&Snapshot::default(), &before), [Event::TaskAdded, Event::BlockAdded]);

        let changed = |change: fn(&mut Task)| {
            let mut after = before.clone();
            change(after.tasks.get_mut(&task.id).unwrap());
            after
        };
        assert_eq!(told(&before, &changed(|task| task.title = "Rewrite".to_owned())), [Event::TaskChanged]);
        assert!(told(&before, &changed(|task| task.order = OrderKey::after(&task.order))).is_empty());
        let deleted = changed(|task| task.deleted_at = Some(crate::time::now()));
        assert_eq!(told(&before, &deleted), [Event::TaskDeleted]);
        assert_eq!(told(&deleted, &before), [Event::TaskAdded]);
        let mut purged = deleted.clone();
        purged.tasks.clear();
        assert!(told(&deleted, &purged).is_empty(), "erasing what is in the trash is nothing new");
    }

    #[test]
    fn completing_a_task_that_repeats_is_no_change_of_its_date_and_taking_it_back_is_told() {
        let (mut before, task, _) = store();
        before.tasks.get_mut(&task.id).unwrap().due = Some(Due::on(day(10)));
        let mut after = before.clone();
        after.tasks.get_mut(&task.id).unwrap().due = Some(Due::on(day(11)));
        let done = TaskCompletion::new(task.id, Some(day(10)));
        after.completions.insert(done.id, done);
        assert_eq!(told(&before, &after), [Event::TaskCompleted]);
        assert_eq!(told(&after, &before), [Event::TaskReopened]);
    }

    #[test]
    fn a_sitting_is_put_in_moved_timed_and_taken_out() {
        let (before, task, series) = store();
        let mut assigned = before.clone();
        let sitting = BlockAssignment::new(BlockRef::OneOff(series.id), task.id, OrderKey::middle());
        assigned.assignments.insert(sitting.id, sitting.clone());
        assert_eq!(told(&before, &assigned), [Event::TaskAssigned]);
        let mut running = assigned.clone();
        running.assignments.get_mut(&sitting.id).unwrap().start(utc(10, 9, 0));
        assert_eq!(told(&assigned, &running), [Event::TimerStarted]);
        assert_eq!(told(&running, &assigned), [Event::TimerStopped]);
        assert_eq!(told(&running, &before), [Event::TimerStopped, Event::TaskUnassigned]);
        let mut moved = assigned.clone();
        moved.assignments.get_mut(&sitting.id).unwrap().block_ref = BlockRef::OneOff(SeriesId::new());
        assert_eq!(told(&assigned, &moved), [Event::TaskAssigned]);
    }

    #[test]
    fn one_day_of_a_block_called_off_is_a_change_of_that_day() {
        let (mut before, _, series) = store();
        before.tasks.clear();
        let mut after = before.clone();
        let off = BlockException { series_id: series.id, original_date: day(10), action: ExceptionAction::Cancelled };
        after.exceptions.insert((series.id, day(10)), off);
        let found = changes(&before, &after, utc(10, 8, 0));
        assert_eq!(found.iter().map(|one| (one.event, one.about)).collect::<Vec<_>>(), [(Event::BlockChanged, About::Block(series.id, Some(day(10))))]);
    }

    #[test]
    fn a_calendar_hidden_or_shown_tells_nothing_of_its_blocks() {
        use crate::model::{Calendar, ExternalProvider, ExternalRef};
        let (mut shown, _, series) = store();
        let calendar = Calendar {
            id: crate::external::calendar_id("ics", "School"),
            provider: ExternalProvider::IcsUrl,
            name: "School".to_owned(),
            zone: None,
            color: None,
            hidden: false,
            sets: BTreeSet::new(),
            deleted_at: None,
        };
        shown.series.get_mut(&series.id).unwrap().external = Some(ExternalRef {
            provider: ExternalProvider::IcsUrl,
            source: calendar.id.to_string(),
            also: BTreeSet::new(),
            external_id: "one".to_owned(),
            read_only: true,
            said: BTreeMap::new(),
            gone: false,
            last_synced: utc(1, 0, 0),
        });
        let mut hidden = shown.clone();
        shown.calendars.insert(calendar.id, calendar.clone());
        hidden.calendars.insert(calendar.id, Calendar { hidden: true, ..calendar });
        assert!(told(&shown, &hidden).is_empty() && told(&hidden, &shown).is_empty());
        let awaited = BTreeSet::from([(Event::BlockStarted, 0)]);
        let starts = |snapshot: &Snapshot| moments(snapshot, &awaited, utc(10, 8, 0), utc(10, 12, 0), &TimeZone::UTC).len();
        assert_eq!((starts(&shown), starts(&hidden)), (1, 0));
    }

    #[test]
    fn the_clocks_moments_come_once_each_in_order_and_the_next_is_known() {
        let (mut snapshot, task, _) = store();
        let second = block("Lunch", 10, 10, 30);
        snapshot.series.insert(second.id, second);
        snapshot.tasks.get_mut(&task.id).unwrap().due = Some(Due::at(day(10), civil::time(9, 30, 0, 0)));
        let awaited = BTreeSet::from([
            (Event::BlockUpcoming, 15),
            (Event::BlockStarted, 0),
            (Event::BlockEnded, 0),
            (Event::TaskDue, 0),
            (Event::DayStarted, 0),
            (Event::DayEnded, 0),
        ]);
        let all = moments(&snapshot, &awaited, utc(9, 23, 0), utc(10, 23, 0), &TimeZone::UTC);
        let said: Vec<String> = all.iter().map(|one| format!("{} {}", one.at.strftime("%H:%M"), one.event.as_str())).collect();
        assert_eq!(
            said,
            [
                "08:00 day-started",
                "08:45 block-upcoming",
                "09:00 block-started",
                "09:30 task-due",
                "09:45 block-upcoming",
                "10:00 block-ended",
                "10:00 block-started",
                "10:30 block-ended",
                "22:00 day-ended",
            ]
        );
        // Looked at a piece at a time, each is found once.
        let (mut at, mut pieces) = (utc(9, 23, 0), Vec::new());
        while at < utc(10, 23, 0) {
            let until = at.saturating_add(SignedDuration::from_mins(7)).unwrap().min(utc(10, 23, 0));
            pieces.extend(moments(&snapshot, &awaited, at, until, &TimeZone::UTC));
            at = until;
        }
        assert_eq!(pieces, all);
        assert_eq!(next(&snapshot, &awaited, utc(10, 9, 0), &TimeZone::UTC), Some(utc(10, 9, 30)));
        assert_eq!(next(&snapshot, &BTreeSet::from([(Event::BlockStarted, 0)]), utc(10, 10, 0), &TimeZone::UTC), None);
        assert_eq!(next(&snapshot, &BTreeSet::from([(Event::BlockUpcoming, 3 * 24 * 60)]), utc(1, 0, 0), &TimeZone::UTC), Some(utc(7, 9, 0)));
    }

    #[test]
    fn every_event_has_a_name_that_reads_back() {
        for event in Event::ALL {
            assert_eq!(Event::read(event.as_str()), Some(event));
        }
        assert_eq!(Event::read("task-eaten"), None);
    }
}
