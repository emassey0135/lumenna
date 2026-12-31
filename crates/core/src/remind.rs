//! When reminders fire: every firing between two instants, from the synced records alone.
//!
//! Every device asks this of its own copy of the store and schedules its own notifications;
//! nothing coordinates them. A firing dismissed on one device is an acknowledgement that
//! syncs, so the others stop too, as soon as they hear of it.
//!
//! **Where a civil time meets a real one** is decided here, once: [`instant`]. A time that a
//! daylight-saving change skips (2:30 on the spring day) is moved forward by the gap, to 3:30;
//! a time that happens twice (1:30 in autumn) is the first of the two. That is RFC 5545's
//! rule, so a calendar export agrees. A block keeps its real length across a change: its end
//! is its start plus its minutes, not a civil time read again. Expansion itself stays in UTC
//! ([`crate::recur`]); only here does an occurrence become an instant.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, civil};
use uuid::Uuid;

use crate::id::{NodeId, ReminderId};
use crate::model::{Delivery, ReminderAction, ReminderAnchor, ReminderTarget, SetFor, Trigger, TzName};
use crate::snapshot::Snapshot;

/// One time a reminder goes off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Firing {
    /// The reminder: its own identifier, or for a default, one derived from what it is about,
    /// so a dismissal of it holds on every device.
    pub key: ReminderId,
    /// Whether it is the target's own reminder, rather than a default from settings.
    pub own: bool,
    /// What it is about.
    pub target: ReminderTarget,
    /// Which occurrence: the block's day, or the task's due date.
    pub occurrence: civil::Date,
    /// What it counts from, and by how much.
    pub trigger: Trigger,
    /// When the thing itself happens: the block's start or end, the task's due time.
    pub anchor_at: Timestamp,
    /// When it goes off, after any snooze.
    pub at: Timestamp,
    /// What it is set for, as the person set it, before any snooze: for one that goes off by a
    /// time they set and can move.
    pub set_for: Option<SetFor>,
    /// Whether this firing is a snooze coming due.
    pub snoozed: bool,
    /// Whether what it is about has no time of day (a due date alone, an all-day block), so
    /// `anchor_at` is a time of the settings'.
    pub all_day: bool,
    /// Whether, at a block's end, sittings in it fell short of their time with their tasks
    /// still open, so the rest can be carried forward: said with the end, or fired by itself.
    pub carry: bool,
    /// Whether this is a block's work outrunning its time, and by how much at `at`.
    pub overrun: Option<Overrun>,
    /// Whether this is a sitting's planned length used up by its timer running: said once, as
    /// the countdown reaches nothing.
    pub time_up: Option<TimeUp>,
    /// Whether this is the time to leave for a block it takes time to get to, `anchor_at` being
    /// when the block starts.
    pub leave: bool,
    /// Whether this is the day's question of how the person's energy is
    /// ([`ReminderTarget::Day`]), at the `energy_check_in` setting's time, while they have not
    /// said for that day.
    pub check_in: bool,
    /// Whether this is the day's briefing, at the `briefing` setting's time.
    pub briefing: bool,
}

impl Firing {
    /// A plain reminder under `key`, going off at its own moment: each kind sets what differs.
    fn new(key: ReminderId, target: ReminderTarget, occurrence: civil::Date, trigger: Trigger, at: Timestamp) -> Self {
        Self {
            key,
            own: false,
            target,
            occurrence,
            trigger,
            anchor_at: at,
            at,
            set_for: None,
            snoozed: false,
            all_day: false,
            carry: false,
            overrun: None,
            time_up: None,
            leave: false,
            check_in: false,
            briefing: false,
        }
    }

    /// One that goes off by a time the person set and can move, counted from `anchor` on the
    /// clock of `zone`: a task's due time, a block's start or end. An overrun, a planned length
    /// used up and the energy check-in go off when the day's own state says. A moment of its own is
    /// the same everywhere, so it is held to one zone, UTC, whatever zone it was given in.
    fn set_for(self, anchor: civil::DateTime, zone: Option<&TzName>) -> Self {
        let clock = anchor.saturating_add(SignedDuration::from_mins(i64::from(self.trigger.offset_mins)));
        Self { set_for: Some(SetFor { clock, zone: zone.cloned() }), ..self }
    }

    /// Whether it is set for a moment of its own rather than counted from its target.
    fn is_a_moment(&self) -> bool {
        self.own && matches!(self.trigger.anchor, ReminderAnchor::Absolute(_))
    }
}

/// A sitting's planned length used up by its timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeUp {
    /// The sitting.
    pub sitting: crate::id::AssignmentId,
    /// The minutes it was planned for.
    pub planned: u32,
}

/// A block's planned work outrunning the time left in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overrun {
    /// The minutes left in the block.
    pub left: u32,
    /// The minutes of planned work still to do in it.
    pub work: u32,
}

/// Below this, an overrun is not worth saying: a few minutes over is ordinary.
pub const FEW_MINS: i64 = 5;

/// The instant a civil date and time name in `zone`: forward across a skipped hour, the
/// first of a repeated one (RFC 5545).
#[must_use]
pub fn instant(date: civil::Date, time: civil::Time, zone: &TimeZone) -> Timestamp {
    // jiff's `to_zoned` is the "compatible" disambiguation: later in a gap, earlier in a fold.
    let civil = date.to_datetime(time);
    // Only a day past either end of what an instant can say fails: it is that end.
    let end = if date.year() < 0 { Timestamp::MIN } else { Timestamp::MAX };
    civil.to_zoned_datetime(zone.clone()).map_or(end, |zoned| zoned.timestamp())
}

/// The zone a due time or a block is held to, else the device's own: what every instant
/// made of one is made in.
#[must_use]
pub fn zone_of(held: Option<&crate::model::TzName>, local: &TimeZone) -> TimeZone {
    held.and_then(|name| name.get().ok()).unwrap_or_else(|| local.clone())
}

/// What the reminder `id` is for: an explicit reminder's target, or the task or block whose
/// default reminder, carried-forward offer, overrun warning or time to leave fires under `id`, or the task whose
/// sitting's running out does, with the default reminders as they are now. `None` when nothing in
/// `snapshot` fires under it.
#[must_use]
pub fn target_of(snapshot: &Snapshot, id: ReminderId) -> Option<ReminderTarget> {
    if let Some(reminder) = snapshot.reminders.get(&id) {
        return Some(reminder.target);
    }
    if let Some(sitting) = snapshot.assignments.values().find(|a| time_up_key(a.id) == id) {
        return Some(ReminderTarget::Task(sitting.task_id));
    }
    if id == check_in_key() || id == briefing_key() {
        return Some(ReminderTarget::Day);
    }
    let settings = &snapshot.settings;
    let task = snapshot
        .tasks
        .keys()
        .map(|task| ReminderTarget::Task(*task))
        .find(|target| settings.default_task_reminders.iter().any(|trigger| default_key(target, trigger) == id));
    task.or_else(|| {
        snapshot.series.keys().find_map(|series| {
            let target = ReminderTarget::Block(*series);
            let fires = carry_key(*series) == id
                || overrun_key(*series) == id
                || leave_key(*series) == id
                || settings.default_block_reminders.iter().any(|trigger| default_key(&target, trigger) == id);
            fires.then_some(target)
        })
    })
}

/// How far before a block's start its reminder to leave is, for one that takes `travel` minutes to
/// get to.
fn leave_offset(travel: u32) -> i32 {
    i32::try_from(travel).map_or(i32::MIN + 1, |mins| -mins)
}

/// The key a default reminder fires under: stable on every device, from the target and the
/// trigger, so dismissing it anywhere dismisses it everywhere.
#[must_use]
pub fn default_key(target: &ReminderTarget, trigger: &Trigger) -> ReminderId {
    let (kind, id): (&[u8], _) = match target {
        ReminderTarget::Task(id) => (b"task", Some(id.as_uuid())),
        ReminderTarget::Block(id) => (b"block", Some(id.as_uuid())),
        ReminderTarget::Day => (b"day", None),
    };
    let anchor: &[u8] = match &trigger.anchor {
        ReminderAnchor::Due => b"due",
        ReminderAnchor::BlockStart => b"start",
        ReminderAnchor::BlockEnd => b"end",
        ReminderAnchor::Absolute(_) => b"absolute",
    };
    key_of(&[kind, id.as_ref().map_or(&[], |id| id.as_bytes()), anchor, &trigger.offset_mins.to_le_bytes()])
}

/// The key made of `parts` in order: FNV-1a, defined to the bit, so every build and device
/// agrees.
fn key_of(parts: &[&[u8]]) -> ReminderId {
    let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for byte in parts.iter().copied().flatten() {
        hash ^= u128::from(*byte);
        hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    ReminderId::from_uuid(Uuid::from_u128(hash))
}

/// The key a block's end fires under when it fires only to offer carrying work forward: fixed
/// forever, as [`default_key`] is.
#[must_use]
pub fn carry_key(series: crate::id::SeriesId) -> ReminderId {
    default_key(&ReminderTarget::Block(series), &Trigger { anchor: ReminderAnchor::BlockEnd, offset_mins: i32::MIN })
}

/// The key a block's overrun warning fires under: fixed forever, as [`default_key`] is.
#[must_use]
pub fn overrun_key(series: crate::id::SeriesId) -> ReminderId {
    default_key(&ReminderTarget::Block(series), &Trigger { anchor: ReminderAnchor::BlockEnd, offset_mins: i32::MIN + 1 })
}

/// The key the time to leave for a block fires under, however long it takes to get there: fixed
/// forever, as [`default_key`] is.
#[must_use]
pub fn leave_key(series: crate::id::SeriesId) -> ReminderId {
    default_key(&ReminderTarget::Block(series), &Trigger { anchor: ReminderAnchor::BlockStart, offset_mins: i32::MIN })
}

/// The key a sitting's running out fires under (`Firing::time_up`): fixed forever, from the
/// sitting alone, so a dismissal holds on every device and the next sitting in the same block
/// fires its own.
#[must_use]
pub fn time_up_key(sitting: crate::id::AssignmentId) -> ReminderId {
    // A prefix of its own, so it can never meet a default's key.
    key_of(&[b"time-up", sitting.as_uuid().as_bytes()])
}

/// The key the day's energy check-in fires under, the same every day (its occurrence is the
/// day): fixed forever, so a dismissal holds on every device.
#[must_use]
pub fn check_in_key() -> ReminderId {
    key_of(&[b"energy-check-in"])
}

/// The key the day's briefing fires under, as [`check_in_key`] is: fixed forever.
#[must_use]
pub fn briefing_key() -> ReminderId {
    key_of(&[b"briefing"])
}

/// When `block` (from `start` to `end`) first has more planned work left than time, by more
/// than `threshold` minutes, and by how much then; `None` when it never does.
///
/// The work left is each open sitting's planned time less what is logged. With no timer
/// running the shortfall grows a minute a minute, so its moment is fixed by the records;
/// with one running, work and time shrink together and the shortfall holds, so it either
/// already outruns from when the timer started or never does. A plan too big from the start
/// is said as the block starts.
#[must_use]
pub fn overrun_at(
    snapshot: &Snapshot,
    facts: &crate::state::Facts<'_>,
    block: crate::model::BlockRef,
    start: Timestamp,
    end: Timestamp,
    threshold_mins: i64,
) -> Option<(Timestamp, Overrun)> {
    use crate::model::AssignmentStatus as S;
    let sittings: Vec<_> = snapshot
        .assignments
        .values()
        .filter(|a| {
            a.block_ref == block
                && matches!(a.status, S::Planned | S::InProgress)
                && snapshot.tasks.get(&a.task_id).is_some_and(|t| !t.is_deleted() && !facts.is_completed(t))
        })
        .collect();
    let work: i64 = sittings
        .iter()
        .map(|a| i64::from(a.planned_mins.unwrap_or(0).saturating_sub(a.accumulated_mins)))
        .sum();
    if work == 0 {
        return None;
    }
    let mins = |minutes: i64| SignedDuration::from_mins(minutes);
    let at = match sittings.iter().filter_map(|a| a.running_since).min() {
        None => end.checked_sub(mins(work - threshold_mins)).ok()?.max(start),
        Some(since) => {
            let since = since.max(start);
            let shortfall = work - end.duration_since(since).as_mins();
            if shortfall <= threshold_mins {
                return None;
            }
            since
        }
    };
    if at >= end {
        return None;
    }
    let left = end.duration_since(at).as_mins();
    let done_since = sittings.iter().filter_map(|a| a.running_since).min().map_or(0, |since| at.duration_since(since.max(start)).as_mins());
    let overrun = Overrun {
        left: u32::try_from(left).unwrap_or(0),
        work: u32::try_from((work - done_since).max(0)).unwrap_or(0),
    };
    Some((at, overrun))
}

/// Whether `block`'s sittings include one left short of its planned time at `end`, its task
/// still open; a timer running until then counts.
#[must_use]
pub fn falls_short(snapshot: &Snapshot, facts: &crate::state::Facts<'_>, block: crate::model::BlockRef, end: Timestamp) -> bool {
    use crate::model::AssignmentStatus as S;
    snapshot.assignments.values().any(|a| {
        a.block_ref == block
            && matches!(a.status, S::Planned | S::InProgress | S::Worked)
            && a.planned_mins.is_some_and(|planned| crate::edit::time_had(snapshot, a, end).mins < planned)
            && snapshot.tasks.get(&a.task_id).is_some_and(|t| !t.is_deleted() && !facts.is_completed(t))
    })
}

/// The days whose blocks can fire in `(from, until]`: for each offset a block's reminder has, the
/// days that far from the window (the time it takes to get to a block being an offset too), with two
/// either side for zones and blocks that run past midnight, and as far again before it as each block
/// longer than a day is long, for its end; and each day a snooze carries into it. Runs of days that never meet, not one run from the first to
/// the last: one offset of a thousand years, or one old snooze, would otherwise have every
/// repeating block expanded across all of them, past what a rule may be.
fn days_to_look(snapshot: &Snapshot, from: Timestamp, until: Timestamp, local: &TimeZone) -> Vec<RangeInclusive<civil::Date>> {
    const DAY_MINS: u32 = 24 * 60;
    let day = |at: Timestamp| at.to_zoned_datetime(local.clone()).date();
    let slack = SignedDuration::from_hours(48);
    let travels = snapshot
        .series
        .values()
        .filter(|s| s.deleted_at.is_none())
        .filter_map(|s| s.travel_mins)
        .chain(snapshot.exceptions.values().filter_map(|e| e.change()?.travel_mins));
    let offsets: BTreeSet<i32> = snapshot
        .reminders
        .values()
        .filter(|r| r.deleted_at.is_none() && matches!(r.target, ReminderTarget::Block(_)))
        .map(|r| &r.trigger)
        .chain(&snapshot.settings.default_block_reminders)
        .map(|t| t.offset_mins)
        // What a block's end says by itself, and the day's check-in.
        .chain([0])
        .chain(travels.map(leave_offset))
        .collect();
    let changed = snapshot.exceptions.values().filter_map(|e| e.change()?.duration_mins);
    let lengths: BTreeSet<u32> = snapshot
        .series
        .values()
        .filter(|s| s.deleted_at.is_none())
        .map(|s| s.all_day().map_or(s.duration_mins, |days| days * DAY_MINS))
        .chain(changed)
        .filter(|mins| *mins > DAY_MINS)
        .chain([0])
        .collect();
    let after_start = offsets.iter().flat_map(|offset| lengths.iter().map(|length| i64::from(*offset) + i64::from(*length)));
    let within = after_start.map(|mins| {
        let offset = SignedDuration::from_mins(mins);
        let first = from.saturating_sub(offset + slack).unwrap_or(Timestamp::MIN);
        let last = until.saturating_sub(offset - slack).unwrap_or(Timestamp::MAX);
        (day(first), day(last))
    });
    let snoozed = snapshot.acks.values().filter_map(|ack| match &ack.action {
        ReminderAction::Snoozed { until: again } if again.timestamp() > from && again.timestamp() <= until => {
            Some((ack.occurrence_date, ack.occurrence_date))
        }
        _ => None,
    });
    let mut runs: Vec<(civil::Date, civil::Date)> = within.chain(snoozed).collect();
    runs.sort_unstable();
    let mut days: Vec<RangeInclusive<civil::Date>> = Vec::new();
    for (first, last) in runs {
        match days.last_mut() {
            Some(run) if first <= *run.end() => *run = *run.start()..=last.max(*run.end()),
            _ => days.push(first..=last),
        }
    }
    days
}

/// What `key`'s firing on `occurrence` is set for ([`crate::model::ReminderAck::set_for`]), dealt
/// with or not.
#[must_use]
pub fn set_for(snapshot: &Snapshot, key: ReminderId, occurrence: civil::Date) -> Option<SetFor> {
    // Set by a clock, it is the same in any zone.
    set_moments(snapshot, key, &[occurrence], &TimeZone::UTC).remove(&occurrence).and_then(|(_, set)| set)
}

/// When `key` goes off on each of `occurrences` as it is set, before any snooze and dealt with or
/// not, by this device's clock (`local`), with what it is set for. An occurrence it does not go off
/// on is left out.
#[must_use]
pub fn set_moments(
    snapshot: &Snapshot,
    key: ReminderId,
    occurrences: &[civil::Date],
    local: &TimeZone,
) -> BTreeMap<civil::Date, (Timestamp, Option<SetFor>)> {
    // What is on those days is asked for alone.
    let days: Vec<_> = occurrences.iter().map(|day| *day..=*day).collect();
    let mut set = BTreeMap::new();
    every_firing(snapshot, &days, local, |_| true, |firing| {
        if firing.key == key && occurrences.contains(&firing.occurrence) {
            set.insert(firing.occurrence, (firing.at, firing.set_for));
        }
    });
    set
}

/// The moment to record for dealing `now` with `key`'s firing on `occurrence`
/// ([`crate::model::ReminderAck::acked_at`]): the firing's own where it is dealt with ahead of
/// time, so what is dismissed before it goes off never does.
#[must_use]
pub fn dealt_with_at(
    snapshot: &Snapshot,
    key: ReminderId,
    occurrence: civil::Date,
    now: Timestamp,
    local: &TimeZone,
    device: Option<NodeId>,
) -> Timestamp {
    let before = snapshot.acks.get(&(key, occurrence)).map(|ack| ack.acked_at);
    let ahead = firings_of(snapshot, now, Timestamp::MAX, &[occurrence..=occurrence], local, device)
        .firings
        .into_iter()
        .find(|firing| firing.key == key && firing.occurrence == occurrence)
        // As set, before any snooze.
        .and_then(|firing| firing.anchor_at.saturating_add(SignedDuration::from_mins(i64::from(firing.trigger.offset_mins))).ok());
    [before, ahead].into_iter().flatten().fold(now, std::cmp::Ord::max)
}

/// What fires in a window, and what could not be looked at.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Firings {
    /// Every firing, in time order.
    pub firings: Vec<Firing>,
    /// Each block series whose rule cannot be expanded: none of its reminders are in
    /// `firings`, and the person is told so rather than left to wonder.
    pub unreadable: Vec<crate::id::SeriesId>,
}

/// Every firing in `(from, until]`, in time order, for `device` (`None` for a device with no
/// key of its own, such as the Apple Watch, which fires only what every device does).
///
/// What fires: each open task's own reminders, or the default task reminders if it has
/// none; each block occurrence's series' own, or the default block reminders; and each
/// reminder at a fixed moment. A cancelled occurrence fires nothing, a completed or trashed
/// task nothing, a dismissed firing nothing (until its task or block is moved later that day),
/// and a snoozed one when its snooze ends. A block it takes time to get to says when to leave,
/// whatever reminders it has. One with no time of day starts, for a reminder, at the hour an
/// all-day task's go off (`all_day_reminder_hour`) and ends as the day does (`day_window`), never
/// at midnight. A series
/// whose rule cannot be expanded fires nothing and is named in [`Firings::unreadable`]; every
/// other block's reminders still fire.
#[must_use]
pub fn firings(
    snapshot: &Snapshot,
    from: Timestamp,
    until: Timestamp,
    local: &TimeZone,
    device: Option<NodeId>,
) -> Firings {
    firings_of(snapshot, from, until, &days_to_look(snapshot, from, until, local), local, device)
}

/// [`firings`], those of the blocks on `days` alone.
fn firings_of(
    snapshot: &Snapshot,
    from: Timestamp,
    until: Timestamp,
    days: &[RangeInclusive<civil::Date>],
    local: &TimeZone,
    device: Option<NodeId>,
) -> Firings {
    let delivered = |delivery: &Delivery| match device {
        Some(device) => delivery.includes(&device),
        None => matches!(delivery, Delivery::AllDevices),
    };
    let mut found = Vec::new();
    let unreadable = every_firing(snapshot, days, local, delivered, |mut firing| {
        if let Some(ack) = snapshot.acks.get(&(firing.key, firing.occurrence)) {
            match &ack.action {
                ReminderAction::Dismissed if firing.set_for.is_none() || ack.answers(firing.at, firing.set_for.as_ref()) => return,
                // Moved later since it was dismissed: this is another moment, not yet given.
                ReminderAction::Dismissed => {}
                // A moment of its own moves only when the person changes it: a snooze of the one it
                // was, made where that was not known yet, is not of this one.
                ReminderAction::Snoozed { .. } if firing.is_a_moment() && ack.set_for.is_some() && ack.set_for != firing.set_for => {}
                ReminderAction::Snoozed { until: again } => {
                    firing.at = again.timestamp();
                    firing.snoozed = true;
                }
            }
        }
        if firing.at > from && firing.at <= until {
            found.push(firing);
        }
    });
    found.sort_by_key(|f| (f.at, f.key));
    Firings { firings: found, unreadable }
}

/// Hands `consider` every firing there is on `days`, dealt with or not, in no order, but those
/// `delivered` says are not to be given here, and answers which series could not be read
/// ([`Firings::unreadable`]).
fn every_firing(
    snapshot: &Snapshot,
    days: &[RangeInclusive<civil::Date>],
    local: &TimeZone,
    delivered: impl Fn(&Delivery) -> bool,
    mut consider: impl FnMut(Firing),
) -> Vec<crate::id::SeriesId> {
    let facts = snapshot.facts();
    // Each target's own reminders, live and for this device.
    let mut own: BTreeMap<ReminderTarget, Vec<(ReminderId, &Trigger)>> = BTreeMap::new();
    let mut absolute = Vec::new();
    for reminder in snapshot.reminders.values().filter(|r| r.deleted_at.is_none()) {
        if !delivered(&reminder.delivery) {
            // Not this device's to fire, but still the target's own: it keeps the defaults off.
            own.entry(reminder.target).or_default();
            continue;
        }
        match &reminder.trigger.anchor {
            ReminderAnchor::Absolute(at) => {
                own.entry(reminder.target).or_default();
                absolute.push((reminder.id, reminder.target, &reminder.trigger, at.timestamp(), at.date()));
            }
            _ => own.entry(reminder.target).or_default().push((reminder.id, &reminder.trigger)),
        }
    }
    let triggers = |target: ReminderTarget, defaults: &[Trigger]| -> Vec<(ReminderId, Trigger, bool)> {
        match own.get(&target) {
            Some(list) => list.iter().map(|(id, t)| (*id, (*t).clone(), true)).collect(),
            None => defaults.iter().map(|t| (default_key(&target, t), t.clone(), false)).collect(),
        }
    };

    let offset = |trigger: &Trigger| SignedDuration::from_mins(i64::from(trigger.offset_mins));

    // Tasks: each open one with a due date, at its current occurrence.
    for task in snapshot.tasks.values().filter(|t| !t.is_deleted() && !facts.is_completed(t)) {
        let Some(due) = &task.due else { continue };
        let zone = zone_of(due.timezone.as_ref(), local);
        let (time, all_day) = due.time.map_or((snapshot.settings.all_day_reminder_hour, true), |t| (t, false));
        let anchor_at = instant(due.date, time, &zone);
        let target = ReminderTarget::Task(task.id);
        for (key, trigger, is_own) in triggers(target, &snapshot.settings.default_task_reminders) {
            if !matches!(trigger.anchor, ReminderAnchor::Due) {
                continue;
            }
            let at = anchor_at.saturating_add(offset(&trigger)).unwrap_or(anchor_at);
            let firing = Firing {
                anchor_at,
                own: is_own,
                all_day,
                ..Firing::new(key, target, due.date, trigger, at)
            };
            consider(firing.set_for(due.date.to_datetime(time), due.timezone.as_ref()));
        }
    }

    // Blocks: every occurrence on the days looked at; a cancelled one is not expanded at all.
    let mut occurrences = Vec::new();
    // Named only where none of its days can be worked out: a rule that cannot be followed to a
    // reminder's day thousands of years off still has those about now.
    let mut unreadable: Option<BTreeSet<crate::id::SeriesId>> = None;
    for run in days {
        let (found, unread) = crate::recur::expand_readable(&snapshot.series, &snapshot.exceptions, run);
        occurrences.extend(found);
        let unread: BTreeSet<_> = unread.into_iter().map(|(id, _)| id).collect();
        unreadable = Some(match unreadable {
            Some(before) => &before & &unread,
            None => unread,
        });
    }
    // When each starts and ends for a reminder, and those by the clock they are held to.
    let settings = &snapshot.settings;
    let clocks: Vec<(civil::DateTime, civil::DateTime)> = occurrences
        .iter()
        .map(|o| match o.last_day() {
            Some(last) => (o.date.to_datetime(settings.all_day_reminder_hour), last.to_datetime(settings.day_window.1)),
            None => (o.starts(), o.set_to_end()),
        })
        .collect();
    let spans: Vec<(Timestamp, Timestamp)> = occurrences
        .iter()
        .zip(&clocks)
        .map(|(o, (start, end))| match o.days {
            Some(_) => (instant(start.date(), start.time(), local), instant(end.date(), end.time(), local)),
            None => snapshot.span(o, local),
        })
        .collect();
    // When each timed block starts, and when it takes the person from what came before it: then, or
    // as they leave for it.
    let travel = |mins: u32| SignedDuration::from_mins(i64::from(mins));
    let calls: Vec<(Timestamp, Timestamp)> = occurrences
        .iter()
        .zip(&spans)
        .filter(|(o, _)| o.days.is_none())
        .map(|(o, (start, _))| (*start, start.saturating_sub(travel(o.travel_mins.unwrap_or(0))).unwrap_or(*start)))
        .collect();
    let on = |at: Timestamp| at.to_zoned_datetime(local.clone()).date();
    for ((occurrence, &(start, end)), &(set_start, set_end)) in occurrences.iter().zip(&spans).zip(&clocks) {
        let Some(series) = snapshot.series.get(&occurrence.series_id) else { continue };
        if series.deleted_at.is_some() {
            continue;
        }
        let target = ReminderTarget::Block(occurrence.series_id);
        let all_day = occurrence.days.is_some();
        let zone = series.timezone.as_ref().filter(|_| !all_day);
        // Work left short is offered on at the end: with the first reminder at or after the
        // end, or, without one, by a firing of its own then. A scheduling device arms it from
        // the sittings as they stand, and re-arms as they change.
        let reference = occurrence.block_ref(series);
        let mut carry = series.flags.accepts_tasks && falls_short(snapshot, &facts, reference, end);
        // The earliest reminder at or after the end carries it, whatever order they were made
        // in: "at end" before "10m after end", never the other way round.
        let mut triggers = triggers(target, &snapshot.settings.default_block_reminders);
        triggers.sort_by_key(|(key, trigger, _)| (!matches!(trigger.anchor, ReminderAnchor::BlockEnd), trigger.offset_mins, *key));
        for (key, trigger, is_own) in triggers {
            let (anchor_at, set) = match trigger.anchor {
                ReminderAnchor::BlockStart => (start, set_start),
                ReminderAnchor::BlockEnd => (end, set_end),
                _ => continue,
            };
            let at = anchor_at.saturating_add(offset(&trigger)).unwrap_or(anchor_at);
            let carries = carry && matches!(trigger.anchor, ReminderAnchor::BlockEnd) && trigger.offset_mins >= 0;
            carry &= !carries;
            let firing = Firing {
                anchor_at,
                own: is_own,
                all_day,
                carry: carries,
                ..Firing::new(key, target, occurrence.date, trigger, at)
            };
            consider(firing.set_for(set, zone));
        }
        if let Some(mins) = occurrence.travel_mins {
            let trigger = Trigger { anchor: ReminderAnchor::BlockStart, offset_mins: leave_offset(mins) };
            let at = start.saturating_sub(travel(mins)).unwrap_or(start);
            let firing =
                Firing { anchor_at: start, leave: true, ..Firing::new(leave_key(occurrence.series_id), target, occurrence.date, trigger, at) };
            consider(firing.set_for(set_start, zone));
        }
        // Planned work outrunning its time is said before the clock says it, unless the
        // overrun fits in the free time after the block, or is only a few minutes. One with no time
        // of day has no time to outrun.
        if series.flags.accepts_tasks && !all_day {
            // The free time after it, in the day it starts on by this device's clock, as Today has it:
            // until a block of that day, or the way to an early one of the next.
            let day = on(start);
            let next = calls.iter().filter(|(start, call)| *start >= end && (on(*start) == day || on(*call) == day)).map(|(_, call)| *call).min();
            let day_end = instant(day, snapshot.settings.day_window.1, local);
            let gap = next.unwrap_or(day_end).duration_since(end).as_mins().max(0);
            if let Some((at, overrun)) = overrun_at(snapshot, &facts, reference, start, end, gap.max(FEW_MINS)) {
                consider(Firing {
                    anchor_at: end,
                    overrun: Some(overrun),
                    ..Firing::new(overrun_key(occurrence.series_id), target, occurrence.date, Trigger::at(ReminderAnchor::BlockEnd), at)
                });
            }
        }
        if carry {
            let firing = Firing {
                all_day,
                carry: true,
                ..Firing::new(carry_key(occurrence.series_id), target, occurrence.date, Trigger::at(ReminderAnchor::BlockEnd), end)
            };
            consider(firing.set_for(set_end, zone));
        }
    }

    // Reminders at a fixed moment, while what they are about still stands.
    for (key, target, trigger, at, date) in absolute {
        let stands = match target {
            ReminderTarget::Task(id) => snapshot.tasks.get(&id).is_some_and(|t| !t.is_deleted() && !facts.is_completed(t)),
            ReminderTarget::Block(id) => snapshot.series.get(&id).is_some_and(|s| s.deleted_at.is_none()),
            // Never a reminder record's: nothing stands behind it.
            ReminderTarget::Day => false,
        };
        if stands {
            let firing = Firing { own: true, ..Firing::new(key, target, date, trigger.clone(), at) };
            consider(firing.set_for(at.to_zoned_datetime(TimeZone::UTC).datetime(), Some(&TzName::new("UTC"))));
        }
    }

    // A sitting's planned length used up while its timer runs: once, as it runs out. Paused or
    // stopped, it never does; resumed already over, it says nothing again (`runs_out_at`).
    for sitting in snapshot.assignments.values() {
        let Some(at) = sitting.runs_out_at() else { continue };
        let (Some(planned), Some(task), Some(date)) =
            (sitting.planned_mins, snapshot.tasks.get(&sitting.task_id), snapshot.assignment_date(sitting))
        else {
            continue;
        };
        if task.is_deleted() || facts.is_completed(task) {
            continue;
        }
        consider(Firing {
            time_up: Some(TimeUp { sitting: sitting.id, planned }),
            ..Firing::new(time_up_key(sitting.id), ReminderTarget::Task(task.id), date, Trigger::at(ReminderAnchor::Due), at)
        });
    }

    // The day's own, at their times each day: its briefing, and its energy check-in until the person says for
    // that day.
    let settings = &snapshot.settings;
    for date in days.iter().flat_map(|run| run.start().series(jiff::Span::new().days(1)).take_while(|date| date <= run.end())) {
        let of_the_day = |key, time| {
            let at = instant(date, time, local);
            Firing::new(key, ReminderTarget::Day, date, Trigger::at(ReminderAnchor::Absolute(at.to_zoned_datetime(local.clone()))), at)
        };
        if let Some(time) = settings.energy_check_in.filter(|_| crate::energy::checked_in(settings, date).is_none()) {
            consider(Firing { check_in: true, ..of_the_day(check_in_key(), time) });
        }
        if let Some(time) = settings.briefing {
            consider(Firing { briefing: true, ..of_the_day(briefing_key(), time) });
        }
    }

    unreadable.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    #[test]
    fn a_skipped_time_moves_forward_by_the_gap_and_a_repeated_one_is_the_first() {
        let new_york = zone("America/New_York");
        // 8 March 2026: 2:00 becomes 3:00.
        let spring = instant(civil::date(2026, 3, 8), civil::time(2, 30, 0, 0), &new_york);
        assert_eq!(spring.to_zoned_datetime(new_york.clone()).time(), civil::time(3, 30, 0, 0));
        // 1 November 2026: 1:00 to 2:00 happens twice; the first is daylight time.
        let autumn = instant(civil::date(2026, 11, 1), civil::time(1, 30, 0, 0), &new_york);
        assert_eq!(autumn.to_zoned_datetime(new_york).offset().seconds(), -4 * 3600);
    }

    #[test]
    fn a_defaults_key_is_the_same_wherever_it_is_worked_out() {
        let target = ReminderTarget::Block(crate::id::SeriesId::from_uuid(Uuid::from_u128(7)));
        let trigger = Trigger::before(ReminderAnchor::BlockStart, 5);
        assert_eq!(default_key(&target, &trigger), default_key(&target, &trigger));
        assert_ne!(default_key(&target, &trigger), default_key(&target, &Trigger::at(ReminderAnchor::BlockEnd)));
        assert_eq!(
            default_key(&target, &trigger).to_string(),
            "c3c295f8-4bf6-c7d5-91c8-920a7ca0b8e1",
            "fixed forever: a dismissal synced from an older build must still match"
        );
    }

    #[test]
    fn every_key_a_reminder_is_dismissed_by_is_fixed_to_the_bit() {
        let id = Uuid::from_u128(7);
        let series = crate::id::SeriesId::from_uuid(id);
        let task = ReminderTarget::Task(crate::id::TaskId::from_uuid(id));
        let absolute = "2026-05-06T09:00:00[UTC]".parse::<jiff::ZonedDateTime>().unwrap();
        let keys = [
            default_key(&task, &Trigger::before(ReminderAnchor::Due, 10)),
            default_key(&ReminderTarget::Block(series), &Trigger::at(ReminderAnchor::BlockEnd)),
            default_key(&ReminderTarget::Day, &Trigger::at(ReminderAnchor::Absolute(absolute))),
            carry_key(series),
            overrun_key(series),
            leave_key(series),
            time_up_key(crate::id::AssignmentId::from_uuid(id)),
            check_in_key(),
            briefing_key(),
        ];
        assert_eq!(
            keys.map(|key| key.to_string()),
            [
                "74bedb56-c54c-2c00-45a2-9e6141235c4c",
                "4ac1b9a9-97ac-e54b-ba94-cf739f324ee8",
                "16494f93-3a42-8acd-e1e5-669f15ce93f4",
                "4ac1b9aa-17ac-e54b-ba94-cf739f32ec68",
                "4ac92d5f-23ac-e54b-ba94-cf75ea0addd9",
                "be5da505-f1f6-c7d5-91c8-906172776711",
                "77d6fadb-7015-1508-2ef6-1a7af6f0c1af",
                "917e14fa-c76f-d1af-cca8-eb9b98dc889c",
                "4132481f-7165-9b60-3e00-c679da3d4899",
            ]
        );
    }
}
