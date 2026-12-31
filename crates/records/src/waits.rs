//! Planning against a dependency: a task put in a block before the task it waits for is done,
//! or is planned to be. Allowed, since a plan is only a plan; said, since a list does not show
//! the order the way a timeline does.

use jiff::ZonedDateTime;
use jiff::civil::DateTime;
use lumenna_core::model::{AssignmentStatus, BlockRef, Task};
use lumenna_core::snapshot::Snapshot;

/// When a block starts, by this device's clock; none for one cancelled, deleted or not here.
fn starts(snapshot: &Snapshot, block: BlockRef, now: &ZonedDateTime) -> Option<DateTime> {
    snapshot.block_starts(block, now.time_zone()).filter(|_| snapshot.stands(block))
}

/// What a gap takes.
pub const GAP_HINT: &str = "Such as 5 days or 2 weeks. Empty to start as soon as it is done.";

/// How many days a gap is, from words: "5 days", "2 weeks", "5"; none of them, 0.
///
/// # Errors
///
/// If the words say no number of days.
pub fn parse_gap(text: &str) -> crate::error::Result<u32> {
    let words = text.trim().to_lowercase();
    if matches!(words.as_str(), "" | "0" | "none" | "0 days") {
        return Ok(0);
    }
    crate::review::parse_days(&words).ok_or_else(|| crate::error::LumennaError::new(GAP_HINT))
}

/// What a task waits for, with the days after it: "Order part", "5 days after Order part".
#[must_use]
pub fn wait_line(title: &str, days: u32) -> String {
    match days {
        0 => title.to_owned(),
        days => format!("{} after {title}", crate::words::count_line(days as usize, "day")),
    }
}

/// What to say of putting `task` in `block`: for each task it waits for that is not done and
/// not in a block before this one, which block holds it, or that none does; and for each whose gap after it
/// is not over by then, from when. Nothing when the order is sound.
#[must_use]
pub fn said(snapshot: &Snapshot, task: &Task, block: BlockRef, now: &ZonedDateTime) -> Vec<String> {
    let today = now.date();
    let facts = snapshot.facts();
    let Some(here) = starts(snapshot, block, now) else { return Vec::new() };
    // At no time of day, it is after whatever is done earlier in any of its days.
    let all_day = snapshot.series.get(&block.series_id()).is_some_and(|series| series.days.is_some());
    let last = snapshot.block_days(block).filter(|_| all_day).map(|days| days.end().to_datetime(jiff::civil::Time::MAX));
    let here = last.unwrap_or(here);
    task.depends
        .iter()
        .filter_map(|id| snapshot.tasks.get(id))
        .filter(|before| before.deleted_at.is_none())
        .filter_map(|before| {
            // Too soon after `done`, the day it was or would be.
            let gap = task.gap_after(before.id);
            let too_soon = |from: jiff::civil::Date| {
                (gap > 0 && here.date() < from).then(|| format!("{} waits until {}, so it can start {}.", task.title, wait_line(&before.title, gap), crate::words::on_day(from, today)))
            };
            if facts.is_completed(before) {
                return facts.gap_ends(task, before, now).and_then(too_soon);
            }
            // Only a sitting still to happen plans it: one skipped, moved on or worked, or on a
            // day gone, says nothing of when it will be done.
            let mut sittings: Vec<(DateTime, BlockRef)> = facts
                .assignments_of(before.id)
                .iter()
                .filter(|a| matches!(a.status, AssignmentStatus::Planned | AssignmentStatus::InProgress))
                .filter_map(|a| Some((starts(snapshot, a.block_ref, now)?, a.block_ref)))
                // One begun on a day gone may be under way yet, last night's or one of several days.
                .filter(|(at, block)| at.date() >= today || snapshot.block_day(*block, now).is_some_and(|day| day >= today))
                .collect();
            sittings.sort_by_key(|(at, _)| *at);
            match sittings.first() {
                // Planned earlier, or in the same block: the plan is in order.
                Some((at, _)) if *at <= here => too_soon(at.date().saturating_add(jiff::Span::new().days(i64::from(gap)))),
                Some((at, later)) => {
                    let name = snapshot.series.get(&later.series_id()).map_or("another block", |s| s.title.as_str());
                    let when = if at.date() == here.date() {
                        "later that day".to_owned()
                    } else {
                        crate::words::on_day(at.date(), today)
                    };
                    Some(format!("{} waits for {}, which is in {name} {when}, after this block.", task.title, before.title))
                }
                None => Some(format!("{} waits for {}, which is not done and in no block yet.", task.title, before.title)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_core::model::{BlockAssignment, BlockKind, BlockSeries, Project};
    use lumenna_core::order::OrderKey;

    #[test]
    fn a_block_too_soon_after_what_it_waits_for_is_said_to_be() {
        let today = jiff::civil::date(2026, 10, 20);
        let mut snapshot = Snapshot::default();
        let inbox = Project::inbox();
        let first = Task::new(inbox.id, "Order part", OrderKey::middle());
        let mut then = Task::new(inbox.id, "Fit it", OrderKey::middle());
        then.depends.insert(first.id);
        then.gaps.insert(first.id, 5);
        let block = |title: &str, days: i64| BlockSeries::one_off(title, BlockKind::Work, today.saturating_add(jiff::Span::new().days(days)), jiff::civil::time(9, 0, 0, 0), 60).unwrap();
        let (morning, soon, later) = (block("Morning", 0), block("Soon", 3), block("Later", 5));
        let sitting = BlockAssignment::new(BlockRef::OneOff(morning.id), first.id, OrderKey::middle());
        let blocks = [soon.id, later.id].map(BlockRef::OneOff);
        snapshot.assignments.insert(sitting.id, sitting);
        for series in [morning, soon, later] {
            snapshot.series.insert(series.id, series);
        }
        let done = lumenna_core::model::TaskCompletion { completed_at: today.at(8, 30, 0, 0).in_tz("UTC").unwrap().timestamp(), ..lumenna_core::model::TaskCompletion::new(first.id, None) };
        snapshot.tasks.insert(first.id, first);
        snapshot.projects.insert(inbox.id, inbox);
        let now = today.at(8, 0, 0, 0).in_tz("UTC").unwrap();
        let said_of = |snapshot: &Snapshot| blocks.map(|block| said(snapshot, &then, block, &now));
        let expected = [vec!["Fit it waits until 5 days after Order part, so it can start on Sunday.".to_owned()], vec![]];
        assert_eq!(said_of(&snapshot), expected, "planned");
        snapshot.completions.insert(done.id, done);
        assert_eq!(said_of(&snapshot), expected, "done");
        assert_eq!(["", "5", "2 weeks", "a day"].map(|text| parse_gap(text).unwrap()), [0, 5, 14, 1]);
        assert!(parse_gap("soon").is_err());
    }

    #[test]
    fn a_skipped_sitting_of_what_it_waits_for_plans_nothing() {
        let today = jiff::civil::date(2026, 10, 20);
        let mut snapshot = Snapshot::default();
        let inbox = Project::inbox();
        let first = Task::new(inbox.id, "Draft", OrderKey::middle());
        let mut then = Task::new(inbox.id, "Send", OrderKey::middle());
        then.depends.insert(first.id);
        let morning = BlockSeries::one_off("Morning", BlockKind::Work, today, jiff::civil::time(9, 0, 0, 0), 60).unwrap();
        let afternoon = BlockSeries::one_off("Afternoon", BlockKind::Work, today, jiff::civil::time(14, 0, 0, 0), 60).unwrap();
        let mut skipped = BlockAssignment::new(BlockRef::OneOff(morning.id), first.id, OrderKey::middle());
        skipped.status = AssignmentStatus::Skipped;
        let block = BlockRef::OneOff(afternoon.id);
        snapshot.assignments.insert(skipped.id, skipped);
        for series in [morning, afternoon] {
            snapshot.series.insert(series.id, series);
        }
        snapshot.tasks.insert(first.id, first);
        snapshot.projects.insert(inbox.id, inbox);
        assert_eq!(said(&snapshot, &then, block, &today.at(8, 0, 0, 0).in_tz("UTC").unwrap()), ["Send waits for Draft, which is not done and in no block yet."]);
    }
}
