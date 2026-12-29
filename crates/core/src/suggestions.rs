//! What to work on in a block: the tasks its filter admits, by urgency, with a task whose
//! estimate fits the time left raised, and the reasons kept, since the reasons are what a
//! person hears ("suggested because overdue by two days, priority 1, and its 30-minute
//! estimate fits your remaining 35 minutes"). Nothing is excluded for not fitting or for being
//! in a block elsewhere today; it is only ranked lower.

use jiff::{Timestamp, ZonedDateTime};

use crate::filter::{Context, Expr};
use crate::id::TaskId;
use crate::model::{AssignmentStatus, BlockRef};
use crate::snapshot::Snapshot;
use crate::state::State;
use crate::urgency::{Term, days_until_due, urgency};

/// What fitting the time left adds to a task's score.
const FITS: f32 = 2.0;

/// One reason a task is suggested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// Overdue by this many days (zero: due earlier today).
    Overdue(i64),
    /// Due in this many days (zero: today).
    DueIn(i64),
    /// Its deadline is in this many days (zero: today; below zero: passed).
    Deadline(i64),
    /// Its priority, when above the lowest.
    Priority(u8),
    /// Time has gone into it already.
    Started,
    /// This many open tasks wait on it.
    Blocking(usize),
    /// Its estimate fits the minutes left in the block.
    Fits {
        /// The estimate.
        estimate: u32,
        /// What is left.
        remaining: u32,
    },
    /// Its estimate is longer than what is left: still offered, lower.
    Longer {
        /// The estimate.
        estimate: u32,
        /// What is left.
        remaining: u32,
    },
    /// It waits on another task, so it cannot be finished yet.
    Blocked,
    /// It is in a block already today.
    AssignedToday,
    /// How its energy meets the block's hours or the day's check-in ([`crate::energy`]).
    Energy(crate::energy::Fit),
}

/// A task suggested for a block.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    /// The task.
    pub task: TaskId,
    /// Its rank: urgency, plus fitting the time left.
    pub score: f32,
    /// Why, in the order they matter.
    pub reasons: Vec<Reason>,
}

/// The minutes left in `block` (of `length` minutes) once the time still owed in it is
/// counted: each sitting planned or under way, of a task still open, at its planned length,
/// else its task's estimate, less what has been worked in it by `now`, a running timer's time
/// too.
///
/// A sitting skipped, moved on or worked, or one whose task is done, takes no room; and the
/// minutes already worked are not counted again, since for the block under way they are in
/// the time already gone.
#[must_use]
pub fn remaining(snapshot: &Snapshot, block: BlockRef, length: u32, now: Timestamp) -> u32 {
    let owed = snapshot
        .assignments
        .values()
        .filter(|a| a.block_ref == block && matches!(a.status, AssignmentStatus::Planned | AssignmentStatus::InProgress))
        .filter_map(|a| {
            let task = snapshot.tasks.get(&a.task_id).filter(|t| !t.is_deleted() && !snapshot.is_completed(t))?;
            Some(a.planned_mins.or(task.estimate_mins).unwrap_or(0).saturating_sub(crate::edit::time_had(snapshot, a, now).mins))
        });
    length.saturating_sub(crate::time::total_mins(owed))
}

/// The tasks to suggest for `block` (of `length` minutes), best first, at most `limit`:
/// open ones `filter` admits (every open one when absent), none already in it.
///
/// A task worked in the block and still open is not in it any more: a task takes as many
/// sittings as it needs, so once its timer stops it can be suggested again.
#[must_use]
pub fn suggest(
    snapshot: &Snapshot,
    filter: Option<&Expr>,
    block: BlockRef,
    length: u32,
    now: &ZonedDateTime,
    limit: usize,
) -> Vec<Suggestion> {
    let day = snapshot.block_day(block, now).unwrap_or_else(|| now.date());
    suggest_in(snapshot, filter, block, day, remaining(snapshot, block, length, now.timestamp()), now, limit)
}

/// [`suggest`] for `day`, which a block of several days is one of, where `left` is what the block has
/// free already: its time less its sittings.
#[must_use]
pub fn suggest_in(
    snapshot: &Snapshot,
    filter: Option<&Expr>,
    block: BlockRef,
    day: jiff::civil::Date,
    left: u32,
    now: &ZonedDateTime,
    limit: usize,
) -> Vec<Suggestion> {
    let cx = Context::new(snapshot, now);
    let facts = snapshot.facts();
    let inside: std::collections::BTreeSet<TaskId> =
        snapshot.assignments.values().filter(|a| a.block_ref == block && a.status != AssignmentStatus::Worked).map(|a| a.task_id).collect();
    let coefficients = snapshot.settings.urgency;
    // When energy is good, and how the person said it is that day: weighed only for a task rated.
    let hours = crate::energy::hours_of(snapshot, block, now.time_zone());
    let level = crate::energy::checked_in(&snapshot.settings, day);
    let mut found: Vec<Suggestion> = snapshot
        .tasks
        .values()
        .filter(|t| !t.is_deleted() && !facts.is_completed(t) && !inside.contains(&t.id))
        // Nothing is offered before its start, nor while it is Someday.
        .filter(|t| crate::when::offered_on(t, day))
        .filter(|t| filter.is_none_or(|expr| expr.matches(t, &cx)))
        .map(|task| {
            let scored = urgency(snapshot, &facts, task, now, &coefficients);
            let mut reasons = Vec::new();
            let mut score = scored.score;
            for (term, _) in &scored.terms {
                match term {
                    Term::Due => {
                        if let Some(days) = days_until_due(task, now) {
                            // Due at nine and now noon is overdue, by no whole day.
                            let overdue = days < 0 || facts.has_state(task, State::Overdue, now);
                            reasons.push(if overdue { Reason::Overdue(-days.min(0)) } else { Reason::DueIn(days) });
                        }
                        if let Some(deadline) = task.deadline
                            && let Ok(span) = now.date().until(deadline)
                        {
                            reasons.push(Reason::Deadline(i64::from(span.get_days())));
                        }
                    }
                    Term::Priority if task.priority.as_u8() < 4 => reasons.push(Reason::Priority(task.priority.as_u8())),
                    Term::Started => reasons.push(Reason::Started),
                    Term::Blocking => reasons.push(Reason::Blocking(
                        facts
                            .waiters_of(task.id)
                            .iter()
                            .filter_map(|id| snapshot.tasks.get(id))
                            .filter(|t| !t.is_deleted() && !facts.is_completed(t))
                            .count(),
                    )),
                    _ => {}
                }
            }
            if let Some(estimate) = task.estimate_mins {
                if estimate <= left {
                    score += FITS;
                    reasons.push(Reason::Fits { estimate, remaining: left });
                } else {
                    reasons.push(Reason::Longer { estimate, remaining: left });
                }
            }
            for fit in crate::energy::fits(task, hours, level) {
                score += fit.score();
                reasons.push(Reason::Energy(fit));
            }
            for (term, _) in &scored.terms {
                match term {
                    Term::Blocked => reasons.push(Reason::Blocked),
                    Term::AssignedToday => reasons.push(Reason::AssignedToday),
                    _ => {}
                }
            }
            Suggestion { task: task.id, score, reasons }
        })
        .collect();
    // Best first; ties by creation order, the same on every device.
    found.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.task.cmp(&b.task)));
    found.truncate(limit);
    found
}
