//! When the day slips: a proposal for the rest of it, never a change by itself.
//!
//! **Move the work before moving the day.** A block holding more planned work than the time
//! it has left gives up its last sittings first: an assignment is only a plan, a block a
//! commitment. Then the walk, forward from now: an anchored block (or one the person pinned)
//! stays where it is and the rest route around it; a movable block that is pushed later
//! shrinks if it has time above its minimum, keeping its end, and moves later at its minimum
//! if not, carrying the slip on; a break's minimum is its whole length, so it moves rather
//! than being squeezed. The time it takes to get to a block is kept free before it, wherever it
//! goes. Nothing moves before now or past the day's end. What does not fit is said: the planner
//! cannot make time.
//!
//! **A day the person said they are low is lightened first** ([`crate::energy`]): while what
//! is planned for it spends more than its capacity, the sittings still to come leave it, the most
//! demanding first and then the latest, for the caller to find another day for. Only then is the
//! work moved and the walk made.
//!
//! Times here are minutes from midnight on the day, civil: the day as the person reads it
//! ([`crate::lived`]). A block held to a place whose clock differs stays where it is, since its
//! time is not this day's to choose, and one begun the day before is only ever the block under way.
//! One with no time of day takes none of it, so the walk never meets it: only a day lightened takes
//! work out of it.

use std::collections::{BTreeMap, BTreeSet};

use crate::dayplan::SHORTEST_SITTING;
use crate::id::{AssignmentId, SeriesId, TaskId};
use crate::model::{AssignmentStatus, BlockRef};
use crate::lived::Span;
use crate::snapshot::Snapshot;

/// What the person decided about one block, which the next proposal keeps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pin {
    /// Leave it where and as long as it is.
    Keep(SeriesId),
    /// Skip it today, freeing its time.
    Skip(SeriesId),
    /// Leave this sitting in its block, though the block cannot hold it all.
    KeepSitting(AssignmentId),
    /// Let this block shorten to as little as these minutes, below its own minimum: what an
    /// alternative offers, its cost said, and the person chose.
    Floor(SeriesId, u32),
}

/// One change a proposal makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proposed {
    /// A block starts later, and maybe is shorter.
    Block {
        /// Which.
        series: SeriesId,
        /// Its start before, minutes from midnight.
        from_start: i64,
        /// Its start after.
        to_start: i64,
        /// Its length before.
        from_mins: u32,
        /// Its length after.
        to_mins: u32,
    },
    /// A block the person chose to skip today.
    Skip {
        /// Which.
        series: SeriesId,
    },
    /// A sitting leaves a block that cannot hold it; where it goes is the caller's to find.
    MoveSitting {
        /// The sitting.
        assignment: AssignmentId,
        /// Its task.
        task: TaskId,
        /// The block it leaves.
        from: SeriesId,
    },
    /// A sitting keeps the part its block still has room for, and the rest leaves it; where
    /// the rest goes is the caller's to find.
    SplitSitting {
        /// The sitting.
        assignment: AssignmentId,
        /// Its task.
        task: TaskId,
        /// The block it is in.
        from: SeriesId,
        /// The minutes it keeps there.
        keep: u32,
        /// The minutes that leave.
        moved: u32,
    },
    /// A sitting leaves a day the person said they are low, which planned more than its
    /// capacity; where it goes, on another day, is the caller's to find.
    Lighten {
        /// The sitting.
        assignment: AssignmentId,
        /// Its task.
        task: TaskId,
        /// The block it leaves.
        from: SeriesId,
    },
}

/// What a re-flow proposes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Proposal {
    /// The changes, in the order they happen in the day.
    pub changes: Vec<Proposed>,
    /// Blocks that do not fit before the day's end, even at their shortest.
    pub unplaceable: Vec<SeriesId>,
    /// What the day has room for, on a day the person said they are low; None on any other.
    pub capacity: Option<crate::energy::Capacity>,
}

/// Whether re-flow may move `span` at all, its flags aside: not one held to a place whose clock
/// differs, whose time is that place's to keep.
#[must_use]
pub fn may_move(span: &Span, zone: &jiff::tz::TimeZone) -> bool {
    span.is_at_its_own_time(zone)
}

/// A block of the day as the re-flow reads it: when it starts and ends there, in minutes from the
/// day's midnight ([`Span::minutes`]).
struct Block<'a> {
    span: &'a Span,
    start: i64,
    finish: i64,
}

impl Block<'_> {
    /// Which series it is of.
    const fn series(&self) -> SeriesId {
        self.span.occurrence.series_id
    }

    /// Whether it is the day's own. One begun the day before is under way and nothing more: the
    /// pins name the day's, so none skips or moves it.
    const fn is_the_days(&self) -> bool {
        self.start >= 0
    }
}

/// A block as the walk sees it.
#[derive(Debug, Clone)]
struct Slot {
    series: SeriesId,
    start: i64,
    length: u32,
    floor: u32,
    /// How long it takes to get there.
    travel: i64,
    fixed: bool,
}

/// A re-flow of the day it is, from `moment` to `end` (the day window's end, in minutes from
/// midnight), keeping to `pins`.
#[must_use]
pub fn propose_reflow(
    snapshot: &Snapshot,
    moment: &jiff::ZonedDateTime,
    end: i64,
    pins: &[Pin],
) -> Proposal {
    let (day, now) = (moment.date(), crate::time::minutes_of_day(moment.time()));
    let zone = moment.time_zone();
    let open = |a: &crate::model::BlockAssignment| {
        snapshot.tasks.get(&a.task_id).is_some_and(|t| !t.is_deleted() && !snapshot.is_completed(t))
    };
    let kept: BTreeSet<SeriesId> = pins.iter().filter_map(|p| if let Pin::Keep(s) = p { Some(*s) } else { None }).collect();
    let skipped: BTreeSet<SeriesId> = pins.iter().filter_map(|p| if let Pin::Skip(s) = p { Some(*s) } else { None }).collect();
    let floors: BTreeMap<SeriesId, u32> =
        pins.iter().filter_map(|p| if let Pin::Floor(s, m) = p { Some((*s, *m)) } else { None }).collect();
    let staying: BTreeSet<AssignmentId> =
        pins.iter().filter_map(|p| if let Pin::KeepSitting(a) = p { Some(*a) } else { None }).collect();
    let of_day = snapshot.spans(&(day..=day), zone);
    let spans = of_day.on(day, moment);
    let all_day = of_day.all_day_on(day);
    let blocks: Vec<Block<'_>> = spans
        .iter()
        .map(|span| {
            let (start, finish) = span.minutes(day, zone);
            Block { span, start, finish }
        })
        .collect();
    let leaves = |block: &Block<'_>| block.is_the_days() && skipped.contains(&block.series());

    // The block under way, if any: started, not yet over.
    let current = blocks.iter().find(|b| b.span.holds(moment.timestamp()));
    let mut proposal = Proposal::default();

    // A low day is lightened first: what leaves it frees its block's time too.
    let mut lightened: BTreeSet<AssignmentId> = BTreeSet::new();
    let work = crate::energy::work_mins(&spans).saturating_add(crate::energy::work_mins(&all_day));
    if let Some(capacity) = crate::energy::capacity(&snapshot.settings, day, work)
        .filter(|c| c.level == Some(crate::energy::Energy::Low))
    {
        proposal.capacity = Some(capacity);
        let mut spent = crate::energy::spent(snapshot, day, moment);
        let to_come: BTreeMap<BlockRef, (i64, SeriesId)> = blocks
            .iter()
            .filter(|b| b.span.ends > moment.timestamp() && !leaves(b))
            .map(|b| (b.span.block, (b.start, b.series())))
            // At no time of day, the last to go of those as demanding.
            .chain(all_day.iter().map(|span| (span.block, (-1, span.occurrence.series_id))))
            .collect();
        // Sittings not begun, in blocks not over: the most demanding first, then the latest.
        let mut candidates: Vec<(&crate::model::BlockAssignment, &crate::model::Task, i64, SeriesId)> = snapshot
            .assignments
            .values()
            .filter(|a| a.status == AssignmentStatus::Planned && a.accumulated_mins == 0 && !staying.contains(&a.id))
            .filter_map(|a| {
                let (start, series) = *to_come.get(&a.block_ref)?;
                let task = snapshot.tasks.get(&a.task_id).filter(|t| !t.is_deleted() && !snapshot.is_completed(t))?;
                Some((a, task, start, series))
            })
            .collect();
        candidates.sort_by(|a, b| {
            crate::energy::of(b.1)
                .cmp(&crate::energy::of(a.1))
                .then(b.2.cmp(&a.2))
                .then_with(|| b.0.order.cmp_with(&b.0.id, &a.0.order, &a.0.id))
        });
        for (sitting, task, _, series) in candidates {
            if spent <= capacity.minutes {
                break;
            }
            let length = sitting.planned_mins.or(task.estimate_mins).unwrap_or(crate::dayplan::UNESTIMATED_MINS);
            spent = spent.saturating_sub(crate::energy::cost(task, length));
            lightened.insert(sitting.id);
            proposal.changes.push(Proposed::Lighten { assignment: sitting.id, task: task.id, from: series });
        }
    }

    // Move the work first: a block whose planned sittings outrun its time gives up the last.
    for of_day in &blocks {
        if of_day.finish <= now || leaves(of_day) {
            continue;
        }
        let available = of_day.finish - of_day.start.max(now);
        let block = of_day.span.block;
        let mut sittings: Vec<_> = snapshot
            .assignments
            .values()
            .filter(|a| a.block_ref == block && a.status == AssignmentStatus::Planned && a.accumulated_mins == 0)
            .filter(|a| !lightened.contains(&a.id) && open(a))
            .collect();
        sittings.sort_by(|a, b| a.order.cmp_with(&a.id, &b.order, &b.id));
        let started_work: i64 = snapshot
            .assignments
            .values()
            .filter(|a| a.block_ref == block && a.status == AssignmentStatus::InProgress && open(a))
            .map(|a| {
                let had = crate::edit::time_had(snapshot, a, moment.timestamp()).mins;
                i64::from(a.planned_mins.unwrap_or(0).saturating_sub(had))
            })
            .sum();
        let length = |a: &&crate::model::BlockAssignment| {
            i64::from(a.planned_mins.or_else(|| snapshot.tasks.get(&a.task_id).and_then(|t| t.estimate_mins)).unwrap_or(0))
        };
        let mut planned: i64 = started_work + sittings.iter().map(length).sum::<i64>();
        // A sitting the person keeps is counted, never moved: the next to go is the last of the rest.
        while planned > available {
            let Some(at) = sittings.iter().rposition(|a| !staying.contains(&a.id)) else { break };
            let last = sittings.remove(at);
            let whole = length(&last);
            // Where the block still has a sitting's worth of room for it, it keeps that part and
            // only the rest goes: a task takes as many sittings as it needs.
            let room = available - (planned - whole);
            if room > 0 && room < whole && room >= i64::from(SHORTEST_SITTING) {
                let keep = u32::try_from(room).unwrap_or(u32::MAX);
                let moved = u32::try_from(whole - room).unwrap_or(u32::MAX);
                proposal.changes.push(Proposed::SplitSitting {
                    assignment: last.id,
                    task: last.task_id,
                    from: of_day.series(),
                    keep,
                    moved,
                });
                break;
            }
            planned -= whole;
            proposal.changes.push(Proposed::MoveSitting { assignment: last.id, task: last.task_id, from: of_day.series() });
        }
    }

    // Then the walk, from the end of the block under way, or now.
    let mut cursor = current.map_or(now, |b| b.finish.max(now));
    // Whether a block holds the person until then, so there is still the way to the next: free, they
    // may have set out already.
    let mut held = current.is_some();
    let mut queue: Vec<Slot> = blocks
        .iter()
        .filter(|b| b.is_the_days() && Some(b.span.block) != current.map(|c| c.span.block))
        // Still to come, or due to have started during the block under way, which it ran over.
        .filter(|b| b.start >= now || current.is_some_and(|c| b.start >= c.start))
        .map(|b| {
            let o = &b.span.occurrence;
            Slot {
                series: o.series_id,
                start: b.start,
                length: o.duration_mins,
                floor: floors.get(&o.series_id).copied().unwrap_or(o.min_duration_mins).min(o.duration_mins).max(1),
                travel: i64::from(o.travel_mins.unwrap_or(0)),
                fixed: o.flags.anchored || kept.contains(&o.series_id) || !may_move(b.span, zone),
            }
        })
        .collect();
    for slot in queue.iter().filter(|s| skipped.contains(&s.series)) {
        proposal.changes.push(Proposed::Skip { series: slot.series });
    }
    queue.retain(|s| !skipped.contains(&s.series));

    let mut placed: BTreeMap<SeriesId, (i64, u32)> = BTreeMap::new();
    // Movables placed since the last fixed block, which a fixed one can push past itself, each with
    // where the walk stood before it.
    let mut stretch: Vec<(SeriesId, i64, bool)> = Vec::new();
    let originals: BTreeMap<SeriesId, Slot> = queue.iter().map(|s| (s.series, s.clone())).collect();
    let mut pending: std::collections::VecDeque<Slot> = queue.into_iter().collect();
    while let Some(slot) = pending.pop_front() {
        if slot.fixed {
            // Movables crowding it, or the way to it, go after it, latest first, keeping their order.
            while cursor > slot.start - slot.travel {
                let Some((series, before, was_held)) = stretch.pop() else { break };
                placed.remove(&series);
                (cursor, held) = (before, was_held);
                pending.push_front(originals[&series].clone());
            }
            if cursor > if held { slot.start - slot.travel } else { slot.start } {
                // The block before runs into it, or into the way there: a conflict to say, not a
                // move to pretend. It stays where it is, so nothing goes on top of it.
                proposal.unplaceable.push(slot.series);
            } else {
                placed.insert(slot.series, (slot.start, slot.length));
            }
            cursor = cursor.max(slot.start + i64::from(slot.length));
            held = true;
            stretch.clear();
            continue;
        }
        let start = slot.start.max(if held { cursor + slot.travel } else { cursor });
        let mut length = if start == slot.start {
            slot.length
        } else {
            // Pushed later: shrink, keeping the end, down to its floor; past that, move later.
            let natural_end = slot.start + i64::from(slot.length);
            u32::try_from((natural_end - start).max(i64::from(slot.floor))).unwrap_or(slot.floor).min(slot.length)
        };
        // A fixed block still to come that this would run into: it shrinks to the gap before
        // it if its floor allows, and is placed after that one if not.
        let next_fixed = pending.iter().find(|s| s.fixed).map(|s| s.start - s.travel);
        if let Some(fixed) = next_fixed.filter(|fixed| start + i64::from(length) > *fixed && start < *fixed)
            && let Ok(room) = u32::try_from(fixed - start)
            && room >= slot.floor
        {
            length = room;
        }
        if next_fixed.is_some_and(|fixed| start + i64::from(length) > fixed && start < fixed) {
            let at = pending.iter().position(|s| s.fixed).map_or(pending.len(), |i| i + 1);
            pending.insert(at, slot);
            continue;
        }
        // A day's block starts within the day; past the day's end, or past midnight, it does not fit.
        if start + i64::from(length) > end || start >= 24 * 60 {
            proposal.unplaceable.push(slot.series);
            continue;
        }
        placed.insert(slot.series, (start, length));
        stretch.push((slot.series, cursor, held));
        cursor = start + i64::from(length);
        held = true;
    }

    let mut moved: Vec<(i64, Proposed)> = placed
        .iter()
        .filter_map(|(series, &(to_start, to_mins))| {
            let (from_start, from_mins) = (originals[series].start, originals[series].length);
            (to_start != from_start || to_mins != from_mins).then_some((
                to_start,
                Proposed::Block { series: *series, from_start, to_start, from_mins, to_mins },
            ))
        })
        .collect();
    moved.sort_by_key(|(start, _)| *start);
    proposal.changes.extend(moved.into_iter().map(|(_, change)| change));
    proposal
}
