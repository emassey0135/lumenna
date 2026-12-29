//! Planning a whole day in one go: the core's greedy plan said in full. Applying it is the
//! host's.

use std::collections::{BTreeMap, BTreeSet};

use jiff::ZonedDateTime;
use lumenna_core::dayplan::propose_day;
use lumenna_core::filter::Expr;
use lumenna_core::snapshot::Snapshot;

use crate::error::{LumennaError, Result};
use crate::plan::minutes_of;
use crate::proposals::{DayPins, DayPlan, ProposedSitting, TimeStyle};
use crate::replan::clock;
use crate::resolve;
use crate::words::{count_line, duration, listed, suggested_because};

/// "second", "third": which sitting of a day.
fn ordinal(n: u32) -> String {
    match n {
        1 => "first".to_owned(),
        2 => "second".to_owned(),
        3 => "third".to_owned(),
        4 => "fourth".to_owned(),
        5 => "fifth".to_owned(),
        n => format!("{n}th"),
    }
}

/// What planning `date` (a date phrase; today when absent) proposes: each work block still to
/// come given the tasks it is suggested, until their estimates fill it, keeping to `pins`.
///
/// # Errors
///
/// If the date or a pinned task cannot be read.
pub fn propose(snapshot: &Snapshot, date: Option<&str>, style: TimeStyle, pins: &DayPins, now: &ZonedDateTime) -> Result<DayPlan> {
    let day = resolve::date(date, now, snapshot.settings.week_start)?;
    let mut excluded = BTreeSet::new();
    for task in &pins.exclude {
        excluded.insert(resolve::task_id(snapshot, task)?);
    }
    let mut declined = BTreeSet::new();
    for pair in &pins.declined {
        let (task, series) =
            pair.split_once('@').ok_or_else(|| LumennaError::new(format!("'{pair}' is not <task>@<block>")))?;
        declined.insert((resolve::task_id(snapshot, task)?, resolve::series_id(snapshot, series)?));
    }
    // A filter that no longer reads admits nothing, as Put in a Block treats it.
    let mut filters = BTreeMap::new();
    for series in snapshot.series.values() {
        match series.task_filter.as_deref().map(str::trim) {
            None | Some("") => {}
            Some(text) => match resolve::query(snapshot, text) {
                Ok(expr) => {
                    filters.insert(series.id, expr);
                }
                Err(_) => {
                    filters.insert(series.id, Expr::Not(Box::new(Expr::All)));
                }
            },
        }
    }
    let proposal = propose_day(snapshot, day, now, &filters, &excluded, &declined);
    let mut sittings = Vec::new();
    for planned in &proposal.sittings {
        let series = planned.block.series_id();
        let block = snapshot.series.get(&series).map(|s| s.title.clone()).unwrap_or_default();
        // On this device's clock, as the day has it, where it has a time of day, and the day its series
        // has it on, which names it.
        let timed = snapshot.series.get(&series).is_some_and(|s| s.days.is_none());
        let start = snapshot.block_starts(planned.block, now.time_zone()).filter(|_| timed).map(|starts| minutes_of(starts.time()));
        let dated = snapshot.block_date(planned.block).unwrap_or(day);
        let found = snapshot.tasks.get(&planned.task);
        let estimated = found.is_some_and(|t| t.estimate_mins.is_some());
        let in_sittings = found.and_then(|t| t.sitting_mins).filter(|s| *s > 0);
        let task = found.map(|t| t.title.clone()).unwrap_or_default();
        let at = start.map_or_else(String::new, |start| format!(" at {}", clock(start, style)));
        let length = if planned.minutes < planned.rest {
            // A part: a sitting of the length the task chose, or all the room a block has for a
            // task bigger than any.
            let of = format!("for {} of the {} it still needs", duration(planned.minutes), duration(planned.rest));
            let why = match (in_sittings, planned.sitting) {
                (_, 1) if in_sittings.is_some() => "in sittings of that length".to_owned(),
                (_, 1) => "all the room there is; the rest is left for another sitting".to_owned(),
                (_, n) => format!("its {} sitting today, since it is due too soon for one a day", ordinal(n)),
            };
            format!("{of}, {why}")
        } else {
            let whole = match (planned.assumed, estimated, planned.spent > 0) {
                (true, true, _) => format!("for {}, since its estimate is used up", duration(planned.minutes)),
                (true, false, _) => format!("for {}, since it has no estimate", duration(planned.minutes)),
                (false, _, true) => format!("for {}, what is left of its estimate", duration(planned.minutes)),
                (false, _, false) => format!("for {}", duration(planned.minutes)),
            };
            if planned.sitting > 1 {
                format!("{whole}, its last sitting today, since it is due too soon for one a day")
            } else {
                whole
            }
        };
        sittings.push(ProposedSitting {
            sentence: format!("{task} goes in {block}{at}, {length}"),
            reason: suggested_because(&planned.reasons, snapshot.settings.verbosity == lumenna_core::model::Verbosity::Terse),
            task: planned.task.to_string(),
            block: format!("{series}@{dated}"),
            minutes: planned.minutes,
        });
    }
    let unfit: Vec<String> =
        proposal.unfit.iter().filter_map(|t| snapshot.tasks.get(t).map(|t| t.title.clone())).collect();
    // Of those, the ones a block had room for but the day's energy did not: said apart, since
    // the person can do something about that (rate them, or say they are not low).
    let (spent_out, unfit): (Vec<String>, Vec<String>) = unfit.into_iter().partition(|title| {
        proposal.spared.iter().any(|id| snapshot.tasks.get(id).is_some_and(|t| &t.title == title))
    });
    let mut said = Vec::new();
    if sittings.is_empty() {
        said.push("There is nothing to plan: no work block still to come has room for a task that fits it.".to_owned());
    } else {
        // Grouped by block, in the order of the day: "Report and Email in Morning".
        let mut by_block: Vec<(String, Vec<String>)> = Vec::new();
        for planned in &proposal.sittings {
            let block = snapshot.series.get(&planned.block.series_id()).map(|s| s.title.clone()).unwrap_or_default();
            let task = snapshot.tasks.get(&planned.task).map(|t| t.title.clone()).unwrap_or_default();
            match by_block.last_mut() {
                Some((last, tasks)) if *last == block => tasks.push(task),
                _ => by_block.push((block, vec![task])),
            }
        }
        let groups: Vec<String> =
            by_block.iter().map(|(block, tasks)| format!("{} in {block}", listed(tasks))).collect();
        said.push(format!("Plans {}: {}.", count_line(proposal.sittings.iter().map(|s| s.task).collect::<BTreeSet<_>>().len(), "task"), listed(&groups)));
    }
    match unfit.as_slice() {
        [] => {}
        [one] => said.push(format!("{one} is due and fits in no block.")),
        many => said.push(format!("{} are due and fit in no block.", listed(many))),
    }
    for (task, minutes) in &proposal.short {
        if let Some(task) = snapshot.tasks.get(task) {
            said.push(format!("{} is due, and {} of it fits in no block.", task.title, duration(*minutes)));
        }
    }
    match spent_out.as_slice() {
        [] => {}
        [one] => said.push(format!("{one} is due, but today's energy has no room for it.")),
        many => said.push(format!("{} are due, but today's energy has no room for them.", listed(many))),
    }
    if let Some(energy) = crate::energy::plan_words(proposal.capacity.as_ref(), proposal.spent, proposal.planned, proposal.spared.len()) {
        said.push(format!("{energy}."));
    }
    let unfit: Vec<String> = unfit.into_iter().chain(spent_out).collect();
    Ok(DayPlan {
        announcement: said.join(" "),
        notices: Vec::new(),
        date: day.to_string(),
        sittings,
        unfit,
        pins: pins.clone(),
        style,
    })
}
