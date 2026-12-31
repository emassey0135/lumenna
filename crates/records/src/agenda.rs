//! What each of some days holds: its blocks as a plan holds them, and the tasks that fall on it.
//! Upcoming lists it, and a week, a month or a quarter is drawn, printed and embossed from it.

use std::ops::RangeInclusive;

use jiff::ZonedDateTime;
use jiff::civil::Date;
use lumenna_core::model::Task;
use lumenna_core::snapshot::Snapshot;

use crate::types::PlanBlock;

/// One day.
pub struct AgendaDay<'a> {
    /// Which.
    pub date: Date,
    /// Its blocks: those with no time of day, then the timed, by when they start. None carries what
    /// can be done to it.
    pub blocks: Vec<PlanBlock>,
    /// The tasks not done that are due, start or have their deadline on it: those with a time due
    /// that day in its order, then the most urgent first.
    pub tasks: Vec<&'a Task>,
}

/// Each of `days` as it stands at `now`, and what is left out of them, each said once.
#[must_use]
pub fn agenda<'a>(snapshot: &'a Snapshot, days: &RangeInclusive<Date>, now: &ZonedDateTime) -> (Vec<AgendaDay<'a>>, Vec<String>) {
    let spans = snapshot.spans(days, now.time_zone());
    let facts = snapshot.facts();
    let open: Vec<&Task> = snapshot
        .tasks
        .values()
        .filter(|task| !task.is_deleted() && lumenna_core::when::days_of(task).any(|day| days.contains(&day)) && !facts.is_completed(task))
        .collect();
    let urgency = |task: &Task| lumenna_core::urgency::urgency(snapshot, &facts, task, now, &snapshot.settings.urgency).score;
    let agenda = lumenna_core::period::dates(days)
        .map(|date| {
            let timed = |task: &Task| task.due.as_ref().filter(|due| due.date == date).and_then(|due| due.time);
            let mut tasks: Vec<(&Task, f32)> =
                open.iter().filter(|task| lumenna_core::when::falls_on(task, date)).map(|task| (*task, urgency(task))).collect();
            tasks.sort_by(|(a, urgent_a), (b, urgent_b)| match (timed(a), timed(b)) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => urgent_b.total_cmp(urgent_a).then(a.id.cmp(&b.id)),
            });
            AgendaDay {
                date,
                blocks: crate::plan::blocks_of(snapshot, date, &spans.held(date, now), now),
                tasks: tasks.into_iter().map(|(task, _)| task).collect(),
            }
        })
        .collect();
    (agenda, spans.unreadable.iter().map(|series| crate::plan::left_out_words(snapshot, *series)).collect())
}
