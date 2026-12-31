//! A whole day planned in one go: each work block still to come is given the tasks its
//! suggestions rank first, greedily, until their estimates fill it. A proposal, always
//! optional, never applied by itself. Greedy and editable is worth more than optimal packing:
//! a person can follow why each task went where it did, and change it.
//!
//! A block with no time of day is filled last, with what the day's timed blocks leave free, or with
//! the length the person gave it: its work is done at any time, so it takes what no other can.

use std::collections::{BTreeMap, BTreeSet};

use jiff::ZonedDateTime;

use crate::filter::{Context, Expr};
use crate::id::{SeriesId, TaskId};
use crate::model::{AssignmentStatus, BlockRef};
use crate::lived::Span;
use crate::snapshot::Snapshot;
use crate::suggestions::{Reason, remaining, suggest_in};

/// What a task without an estimate is taken to need: something has to be counted, and a
/// task with no estimate is planned as one sitting of this.
pub const UNESTIMATED_MINS: u32 = 30;

/// A block with less than this left is full: a sitting shorter than this is not worth having.
pub const SHORTEST_SITTING: u32 = 15;

/// One sitting the plan proposes.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedSitting {
    /// The block, as a sitting names it.
    pub block: BlockRef,
    /// The task.
    pub task: TaskId,
    /// Its planned length: what is left of the task's estimate, or [`UNESTIMATED_MINS`].
    pub minutes: u32,
    /// Whether the task had no estimate, or has used it up, so `minutes` is assumed.
    pub assumed: bool,
    /// The minutes already worked on the task, from its earlier sittings.
    pub spent: u32,
    /// What the task still needed when this sitting was planned: `minutes` is a part of it
    /// when less.
    pub rest: u32,
    /// Which of the task's sittings this plan gives it that day, from 1: a second is there
    /// because its due date leaves too few days for one a day.
    pub sitting: u32,
    /// Why it was chosen, as suggestions say it.
    pub reasons: Vec<Reason>,
}

/// What a whole-day plan proposes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DayProposal {
    /// The sittings, in the order of the day.
    pub sittings: Vec<PlannedSitting>,
    /// Tasks due by the day planned that no block could take: the planner cannot make time.
    pub unfit: Vec<TaskId>,
    /// Tasks due by the day planned that were given only part of what they need, with the
    /// minutes no block had room for.
    pub short: Vec<(TaskId, u32)>,
    /// What the day has room for ([`crate::energy::capacity`]), if it has a limit.
    pub capacity: Option<crate::energy::Capacity>,
    /// What the day had spent of it before this plan, in its sittings already there.
    pub spent: u32,
    /// What this plan's sittings spend of it, each weighed by its task's energy.
    pub planned: u32,
    /// Tasks a block would have taken but the day's energy had no room for, in the order they
    /// were left out: the plan stops before the day's capacity is spent.
    pub spared: Vec<TaskId>,
}

/// A plan for `day`'s work blocks still to come at `now`, each given what its filter (from
/// `filters`, read by the caller; a block absent from it takes any task) admits, best first,
/// leaving out `excluded` (tasks the person said not to plan today) and each of `declined`
/// in that block (a sitting the person turned down, which may still go elsewhere).
///
/// Energy ([`crate::energy`]) is weighed where the person rated it: the blocks in their best
/// hours are filled first, so demanding work goes there, and their worst last; and the plan
/// stops before the day's capacity is spent, a sitting of a demanding task counting double and
/// of a light one half. Rating nothing changes nothing.
#[must_use]
pub fn propose_day(
    snapshot: &Snapshot,
    day: jiff::civil::Date,
    now: &ZonedDateTime,
    filters: &BTreeMap<SeriesId, Expr>,
    excluded: &BTreeSet<TaskId>,
    declined: &BTreeSet<(TaskId, SeriesId)>,
) -> DayProposal {
    propose_in(snapshot, &snapshot.spans(&(day..=day), now.time_zone()), day, now, filters, excluded, declined, &BTreeSet::new())
}

/// [`propose_day`], `blocks` being those of `day`, and of any days around it. Any of `in_parts` may be given
/// part of what it needs, as one bigger than every block is.
#[expect(clippy::too_many_arguments, reason = "the proposal's own, and what looking ahead adds")]
pub(crate) fn propose_in(
    snapshot: &Snapshot,
    blocks: &crate::lived::Spans,
    day: jiff::civil::Date,
    now: &ZonedDateTime,
    filters: &BTreeMap<SeriesId, Expr>,
    excluded: &BTreeSet<TaskId>,
    declined: &BTreeSet<(TaskId, SeriesId)>,
    in_parts: &BTreeSet<TaskId>,
) -> DayProposal {
    let spans = blocks.held(day, now);
    let today = now.date();
    let cx = Context::new(snapshot, now);
    // How long each block still has: all of one to come, none of a day gone, what is left of
    // the one under way, by the clock its reminders go by.
    let usable = |span: &Span| {
        if day < today {
            return 0;
        }
        if span.occurrence.days.is_some() {
            return all_day_room(snapshot, span, blocks, day, now);
        }
        u32::try_from(span.ends.duration_since(span.starts.max(now.timestamp())).as_mins().max(0)).unwrap_or(0)
    };
    // One with no time of day is to come until its last day ends, however full.
    let to_come: BTreeSet<BlockRef> =
        spans.iter().filter(|span| day >= today && span.occurrence.days.is_some() || usable(span) > 0).map(|span| span.block).collect();
    let mut taken: BTreeSet<TaskId> = excluded.clone();
    // A task with a sitting still to come that day is planned already. One worked earlier and
    // still open is not, nor one whose sitting's block went by, was cancelled or was deleted: a
    // task takes as many sittings as it needs. A block not loaded here may still be to come.
    for assignment in snapshot.assignments.values() {
        if matches!(assignment.status, AssignmentStatus::Planned | AssignmentStatus::InProgress)
            && snapshot.is_in(assignment.block_ref, day, now)
            && (assignment.is_running()
                || to_come.contains(&assignment.block_ref)
                || !snapshot.series.contains_key(&assignment.block_ref.series_id()))
        {
            taken.insert(assignment.task_id);
        }
    }
    let facts = snapshot.facts();
    let work = crate::energy::work_mins(snapshot, blocks, day, now);
    let capacity = crate::energy::capacity(&snapshot.settings, day, work);
    let spent = crate::energy::spent(snapshot, day, now);
    let mut energy_left = capacity.map(|c| c.minutes.saturating_sub(spent));
    // Each block that takes tasks, with the time it has free: the time still to come, less the
    // work already in it.
    let mut rooms: Vec<(&Span, BlockRef, u32)> = Vec::new();
    for span in &spans {
        if !span.occurrence.flags.accepts_tasks {
            continue;
        }
        let left = remaining(snapshot, span.block, usable(span), now.timestamp());
        if left >= SHORTEST_SITTING {
            rooms.push((span, span.block, left));
        }
    }
    // The best hours are filled first, so demanding work goes there before an ordinary block
    // takes it, and the worst last; the plan is said in the order of the day all the same.
    let place: BTreeMap<BlockRef, usize> = rooms.iter().enumerate().map(|(i, (_, block, _))| (*block, i)).collect();
    rooms.sort_by_key(|(span, block, _)| {
        let hours = match crate::energy::hours_of(snapshot, *block, now.time_zone()) {
            Some(crate::energy::Hours::Best) => 0,
            None => 1,
            Some(crate::energy::Hours::Worst) => 2,
        };
        (span.occurrence.days.is_some(), hours)
    });
    // What the timed blocks leave free is one time, however many blocks may be worked in it.
    let mut free = free_mins(blocks, day, now, snapshot.settings.day_window).saturating_sub(all_day_owed(snapshot, &spans, now));
    let mut spared: Vec<TaskId> = Vec::new();
    // The most room there is for a task in the blocks from one on, among those that take it.
    let room_for = |task: &crate::model::Task, from: usize| {
        rooms[from..]
            .iter()
            .filter(|(_, block, _)| !declined.contains(&(task.id, block.series_id())))
            .filter(|(_, block, _)| filters.get(&block.series_id()).is_none_or(|filter| filter.matches(task, &cx)))
            .map(|(_, _, left)| *left)
            .max()
            .unwrap_or(0)
    };
    // What each task has been given so far: its sittings and their minutes.
    let mut given: BTreeMap<TaskId, (u32, u32)> = BTreeMap::new();
    let mut proposal = DayProposal::default();
    for (index, &(span, block, room)) in rooms.iter().enumerate() {
        let shares = span.occurrence.days.is_some() && span.occurrence.duration_mins == 0;
        let mut left = if shares { room.min(free) } else { room };
        let filter = filters.get(&span.occurrence.series_id);
        for suggestion in suggest_in(snapshot, filter, block, day, left, now, usize::MAX) {
            if left < SHORTEST_SITTING {
                break;
            }
            if taken.contains(&suggestion.task) || declined.contains(&(suggestion.task, span.occurrence.series_id)) {
                continue;
            }
            // What cannot be finished yet is not planned; it is still offered by hand.
            let Some(task) = snapshot.tasks.get(&suggestion.task).filter(|t| !facts.is_blocked(t, day, now)) else { continue };
            let spent = spent_mins(&facts, task, now);
            let (rest, assumed) = needs(task, spent);
            let (sittings, planned) = given.get(&task.id).copied().unwrap_or_default();
            let need = rest.saturating_sub(planned);
            // A task bigger than every block is given its first part where there is the most
            // room, not a scrap of whichever block comes first: only where no later block has
            // more free.
            let most_room = room_for(task, 0);
            if need == 0 || sittings >= sittings_today(task, rest, most_room, day) {
                continue;
            }
            let chosen = task.sitting_mins.filter(|s| *s > 0);
            let too_big = chosen.is_none() && (rest > most_room || in_parts.contains(&task.id));
            // A sitting of the length chosen, or the whole of what is left where it fits.
            let mut length = need.min(chosen.unwrap_or(need));
            if length > left {
                // A task too big for any block takes all the room there is: where no later
                // block has more for its first part, in any block for another its due date needs.
                if too_big && (sittings > 0 || left >= room_for(task, index + 1)) {
                    length = left;
                } else {
                    continue;
                }
            }
            // The day's energy: what it has room for, a demanding task's minutes counting double.
            let cost = crate::energy::cost(task, length);
            if let Some(room) = energy_left {
                if cost > room {
                    if !spared.contains(&task.id) {
                        spared.push(task.id);
                    }
                    continue;
                }
                energy_left = Some(room - cost);
            }
            proposal.planned = proposal.planned.saturating_add(cost);
            left -= length;
            if span.occurrence.days.is_some() {
                free = free.saturating_sub(length);
            }
            given.insert(task.id, (sittings + 1, planned + length));
            let reasons = suggestion
                .reasons
                .into_iter()
                // Longer than the block is no reason against what is planned to fit it: a part,
                // or the rest of a task worked on before.
                .filter(|reason| !matches!(reason, Reason::Longer { .. }))
                .map(|reason| match reason {
                    // Said against the time left when it was chosen, not the block's whole.
                    Reason::Fits { estimate, .. } => Reason::Fits { estimate, remaining: left + length },
                    other => other,
                })
                .collect();
            proposal.sittings.push(PlannedSitting {
                block,
                task: task.id,
                minutes: length,
                assumed,
                spent,
                rest: rest - planned,
                sitting: sittings + 1,
                reasons,
            });
        }
    }
    proposal.sittings.sort_by_key(|s| place.get(&s.block).copied().unwrap_or(usize::MAX));
    // A task given a sitting after all was not left out.
    spared.retain(|id| !given.contains_key(id));
    proposal.capacity = capacity;
    proposal.spent = spent;
    proposal.spared = spared;
    for task in snapshot.tasks.values() {
        if task.is_deleted()
            || facts.is_completed(task)
            || taken.contains(&task.id)
            || day < today
            || !crate::when::offered_on(task, day)
            || !crate::when::done_by(task).is_some_and(|by| by <= day)
        {
            continue;
        }
        let (rest, _) = needs(task, spent_mins(&facts, task, now));
        match given.get(&task.id) {
            None => proposal.unfit.push(task.id),
            Some((_, planned)) if *planned < rest => proposal.short.push((task.id, rest - planned)),
            Some(_) => {}
        }
    }
    proposal
}

/// The minutes of `day` still to come that no timed block takes, within the day's `window`, each
/// stretch long enough for a sitting.
fn free_mins(blocks: &crate::lived::Spans, day: jiff::civil::Date, now: &ZonedDateTime, window: (jiff::civil::Time, jiff::civil::Time)) -> u32 {
    let from = if day == now.date() { window.0.max(now.time()) } else { window.0 };
    free_between(blocks, day, from, window.1)
}

/// The minutes of `day` between `from` and `to` that no timed block takes, each stretch long enough
/// for a sitting.
pub(crate) fn free_between(blocks: &crate::lived::Spans, day: jiff::civil::Date, from: jiff::civil::Time, to: jiff::civil::Time) -> u32 {
    let of = crate::time::minutes_of_day;
    let free = blocks.free(day, of(from), of(to), i64::from(SHORTEST_SITTING));
    u32::try_from(free.iter().map(|(from, to)| to - from).sum::<i64>()).unwrap_or(0)
}

/// What is still owed in `spans`' blocks with no time of day ([`remaining`]).
fn all_day_owed(snapshot: &Snapshot, spans: &[Span], now: &ZonedDateTime) -> u32 {
    let all = spans.iter().filter(|span| span.occurrence.days.is_some());
    crate::time::total_mins(all.map(|span| u32::MAX - remaining(snapshot, span.block, u32::MAX, now.timestamp())))
}

/// How long `span`, a block with no time of day, is on `day`: the length the person gave each of its
/// days, less what was worked in it where it has only the one, else what `day`'s timed blocks leave
/// free. A sitting in a block of several days names the block and not a day of it, so what was
/// worked there says nothing of which.
#[must_use]
pub fn all_day_room(snapshot: &Snapshot, span: &Span, blocks: &crate::lived::Spans, day: jiff::civil::Date, now: &ZonedDateTime) -> u32 {
    match span.occurrence.duration_mins {
        0 => free_mins(blocks, day, now, snapshot.settings.day_window),
        given if span.occurrence.days == Some(1) => {
            let worked = snapshot
                .assignments
                .values()
                .filter(|a| a.block_ref == span.block)
                .map(|a| crate::edit::time_had(snapshot, a, now.timestamp()).mins);
            given.saturating_sub(crate::time::total_mins(worked))
        }
        given => given,
    }
}

/// What `task` still needs, having had `spent` minutes: what is left of its estimate, or
/// [`UNESTIMATED_MINS`] with no estimate or one used up, and whether that length is assumed.
pub(crate) fn needs(task: &crate::model::Task, spent: u32) -> (u32, bool) {
    match task.estimate_mins {
        Some(estimate) if spent < estimate => ((estimate - spent).max(1), false),
        _ => (UNESTIMATED_MINS, true),
    }
}

/// How many sittings `task` may have on `day`: one, unless its due date leaves too few days
/// for the sittings it needs, of the length it chose or (too big for any block) the most room a
/// block has; due by `day`, as many as it needs.
fn sittings_today(task: &crate::model::Task, rest: u32, most_room: u32, day: jiff::civil::Date) -> u32 {
    let length = task.sitting_mins.filter(|s| *s > 0).unwrap_or(if rest <= most_room { rest } else { most_room }).max(1);
    let needed = rest.div_ceil(length);
    // The day it must be done by: its deadline where that comes before its due date.
    let Some(due) = crate::when::done_by(task) else { return 1 };
    if due <= day {
        return needed.max(1);
    }
    // The days after this one, up to and including the day it is due, each take one.
    let after = u32::try_from((due - day).get_days()).unwrap_or(u32::MAX);
    needed.saturating_sub(after).max(1)
}

/// The minutes already worked on `task`'s current occurrence: every sitting of a one-off
/// task, and of a repeating one, those after the day it was last done, since an earlier
/// occurrence's time says nothing about this one's.
#[must_use]
pub fn spent_mins(facts: &crate::state::Facts<'_>, task: &crate::model::Task, now: &ZonedDateTime) -> u32 {
    crate::time::total_mins(facts.sittings_since_done(task, now).map(|a| a.accumulated_mins))
}
