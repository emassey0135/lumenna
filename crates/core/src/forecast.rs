//! Looking ahead: with the blocks as they are, when each task would be done, and with it a task's
//! subtasks and a project; and how full the weeks ahead are.
//!
//! The planner's own reckoning ([`crate::dayplan`]) carried on past today: each day is planned as Plan the
//! Day would plan it, its sittings taken to be worked as planned, and the next day planned with what is
//! left. So the first day is what Plan the Day proposes, and nothing here decides what goes where. Only
//! told, never written: no date is set by it, since each would be wrong as soon as another moved.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::{Date, Time};
use jiff::{Span, Timestamp, ZonedDateTime};

use crate::dayplan::{needs, propose_in, spent_mins};
use crate::filter::Expr;
use crate::id::{SeriesId, TaskId};
use crate::lived::Spans;
use crate::model::{AssignmentStatus, BlockAssignment, BlockRef, Task, TaskCompletion};
use crate::order::OrderKey;
use crate::recur::{Advanced, advance};
use crate::snapshot::Snapshot;
use crate::state::Facts;

/// How many days are looked at, today the first: half a year.
pub const LOOK_DAYS: u32 = 182;

/// How many weeks [`load`] counts, this week the first.
pub const LOAD_WEEKS: u32 = 4;

/// How many days' blocks are worked out at once.
const AT_ONCE: i64 = 28;

/// How many days a task is passed over, for want of a block with room for all of it once the more urgent
/// are in, before it is taken to be worked in the room there is. Plan the Day leaves it to the person, who
/// would not leave it for good.
const PASSED_OVER: u32 = 7;

/// What is foreseen of one task.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Foreseen {
    /// The day it and every subtask of it would be done. None where it would not be by
    /// [`Forecast::until`].
    pub done: Option<Date>,
    /// The day its own work would be.
    pub own: Option<Date>,
    /// The first day it could be begun, where it waits for something not done, and what it then waited for
    /// last. None while that is not foreseen either.
    pub from: Option<(Date, TaskId)>,
    /// Its place among all of them in the order their own work is done.
    pub nth: Option<usize>,
    /// Whether it has no estimate, or has used it up, and so is counted as
    /// [`crate::dayplan::UNESTIMATED_MINS`].
    pub assumed: bool,
}

/// When the tasks still to do would be done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forecast {
    /// Every task it is about: open, and neither repeating nor put off to Someday, which have no end.
    pub tasks: BTreeMap<TaskId, Foreseen>,
    /// The last day looked at.
    pub until: Date,
}

/// Why something would not be done sooner: a task, and what that one waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hold {
    /// The task.
    pub task: TaskId,
    /// What it waits for last, and how many days after that is done.
    pub after: Option<(TaskId, u32)>,
}

impl Forecast {
    /// When all of `tasks` would be done: the last of them. `None` with none of them foreseen, and
    /// `Some(None)` where one would not be by [`until`](Self::until).
    #[must_use]
    pub fn all_done(&self, tasks: impl Iterator<Item = TaskId>) -> Option<Option<Date>> {
        let found: Vec<Option<Date>> = tasks.filter_map(|id| self.tasks.get(&id)).map(|foreseen| foreseen.done).collect();
        if found.is_empty() {
            return None;
        }
        Some(found.into_iter().collect::<Option<Vec<Date>>>().and_then(|days| days.into_iter().max()))
    }

    /// What holds back the finish of `tasks`: the last of them to be done, then what each waits for, back to
    /// one that waits for nothing.
    #[must_use]
    pub fn holds(&self, snapshot: &Snapshot, tasks: impl Iterator<Item = TaskId>) -> Vec<Hold> {
        // One never done is later than any day. The first made of several, the same on every device.
        let nth = |foreseen: &Foreseen| foreseen.nth.unwrap_or(usize::MAX);
        let last = tasks.filter_map(|id| Some((id, nth(self.tasks.get(&id)?)))).min_by_key(|(id, nth)| (std::cmp::Reverse(*nth), *id));
        let mut holds = Vec::new();
        let mut next = last.map(|(id, _)| id);
        while let Some(task) = next.and_then(|id| snapshot.tasks.get(&id)) {
            let foreseen = self.tasks.get(&task.id);
            // What it waited for last, or, where that is never done, the first of those.
            let on = foreseen.and_then(|f| f.from).map(|(_, on)| on).or_else(|| self.never(snapshot, task));
            holds.push(Hold { task: task.id, after: on.map(|on| (on, task.gap_after(on))) });
            next = on.filter(|on| holds.iter().all(|hold| hold.task != *on));
        }
        holds
    }

    /// The first of what `task` waits for that is not foreseen to be done.
    fn never(&self, snapshot: &Snapshot, task: &Task) -> Option<TaskId> {
        let facts = snapshot.facts();
        task.depends.iter().copied().find(|id| {
            let open = snapshot.tasks.get(id).is_some_and(|dep| !dep.is_deleted() && !facts.is_completed(dep));
            open && self.tasks.get(id).is_none_or(|foreseen| foreseen.done.is_none())
        })
    }
}

/// When each task would be done, the blocks as they are, from `now` for [`LOOK_DAYS`]. `filters` are what
/// each block takes, read by the caller, as for [`crate::dayplan::propose_day`].
#[must_use]
pub fn forecast(snapshot: &Snapshot, now: &ZonedDateTime, filters: &BTreeMap<SeriesId, Expr>) -> Forecast {
    let today = now.date();
    let until = today.saturating_add(Span::new().days(i64::from(LOOK_DAYS) - 1));
    let mut ahead = Ahead::new(snapshot, now);
    let mut blocks: Option<(Date, Spans)> = None;
    let mut day = today;
    while day <= until && !ahead.left.is_empty() {
        let (last, spans) = match blocks.take().filter(|(last, _)| day <= *last) {
            Some(kept) => kept,
            None => {
                let last = day.saturating_add(Span::new().days(AT_ONCE - 1));
                (last, ahead.snapshot.spans(&(day..=last), now.time_zone()))
            }
        };
        ahead.live(day, &spans, filters);
        blocks = Some((last, spans));
        let Ok(next) = day.tomorrow() else { break };
        day = next;
    }
    // Not known where something is waited for still.
    for id in ahead.waits.keys() {
        if let Some(foreseen) = ahead.tasks.get_mut(id) {
            foreseen.from = None;
        }
    }
    Forecast { tasks: ahead.tasks, until }
}

/// The days as they would go, worked out one after another.
struct Ahead {
    /// The store as it would stand.
    snapshot: Snapshot,
    now: ZonedDateTime,
    tasks: BTreeMap<TaskId, Foreseen>,
    /// Those of `tasks` not done yet.
    left: BTreeSet<TaskId>,
    /// What each task waits for that is not done yet.
    waits: BTreeMap<TaskId, BTreeSet<TaskId>>,
    /// The day each task may be planned from: past its gaps, or, of a repeating one, its next time round.
    held_until: BTreeMap<TaskId, Date>,
    /// How many days each has lately been passed over, and those that are now worked in parts.
    passed_over: BTreeMap<TaskId, u32>,
    in_parts: BTreeSet<TaskId>,
    /// How many have been done.
    finished: usize,
    /// How many times round each repeating one has been done here, beside those its completions count.
    rounds: BTreeMap<TaskId, u32>,
    /// Those done a time round today, whose work today still takes of the day.
    round_done: BTreeSet<TaskId>,
}

impl Ahead {
    fn new(snapshot: &Snapshot, now: &ZonedDateTime) -> Self {
        let facts = snapshot.facts();
        let open = |task: &&Task| !task.is_deleted() && !facts.is_completed(task);
        let mut tasks = BTreeMap::new();
        let mut waits: BTreeMap<TaskId, BTreeSet<TaskId>> = BTreeMap::new();
        let mut held_until = BTreeMap::new();
        for task in snapshot.tasks.values().filter(open) {
            if has_an_end(snapshot, task) {
                let assumed = needs(task, spent_mins(&facts, task, now)).1;
                tasks.insert(task.id, Foreseen { assumed, ..Foreseen::default() });
            }
            for dep in task.depends.iter().filter_map(|id| snapshot.tasks.get(id)).filter(|dep| !dep.is_deleted()) {
                if !facts.is_completed(dep) {
                    waits.entry(task.id).or_default().insert(dep.id);
                } else if let Some(ends) = facts.gap_ends(task, dep, now) {
                    hold(&mut held_until, task.id, ends);
                    if ends > now.date()
                        && let Some(foreseen) = tasks.get_mut(&task.id)
                    {
                        foreseen.from = foreseen.from.max(Some((ends, dep.id)));
                    }
                }
            }
        }
        let left = tasks.keys().copied().collect();
        Self { snapshot: only_what_counts(snapshot, &facts, now), now: now.clone(), tasks, left, waits, held_until, passed_over: BTreeMap::new(), in_parts: BTreeSet::new(), finished: 0, rounds: BTreeMap::new(), round_done: BTreeSet::new() }
    }

    /// Lives through `day`: plans it, works what is planned, and, where that frees a task to be begun the
    /// same day, plans the rest of it again from there.
    fn live(&mut self, day: Date, blocks: &Spans, filters: &BTreeMap<SeriesId, Expr>) {
        let midnight = |day: Date| crate::remind::instant(day, Time::midnight(), self.now.time_zone()).to_zoned_datetime(self.now.time_zone().clone());
        let mut at = if day == self.now.date() { self.now.clone() } else { midnight(day) };
        let ends = day.tomorrow().map_or_else(|_| at.timestamp(), |next| midnight(next).timestamp());
        // The sittings each has had today, and the most the planner would give it: one, but where its due date
        // leaves too few days. Planned again from later on, it is given no more than that.
        let mut worked: BTreeMap<TaskId, u32> = BTreeMap::new();
        let mut most: BTreeMap<TaskId, u32> = BTreeMap::new();
        loop {
            let mut out: BTreeSet<TaskId> = worked.iter().filter(|(id, had)| most.get(id).is_none_or(|most| *had >= most)).map(|(id, _)| *id).collect();
            out.extend(self.waits.keys());
            out.extend(self.held_until.iter().filter(|(_, from)| **from > day).map(|(id, _)| *id));
            let sittings = self.sittings(day, &at, ends, blocks, filters, &out);
            let mut would: BTreeMap<TaskId, u32> = worked.clone();
            sittings.iter().for_each(|sitting| *would.entry(sitting.task).or_default() += 1);
            for (id, count) in would {
                let kept = most.entry(id).or_default();
                *kept = (*kept).max(count);
            }
            let mut freed = None;
            for sitting in sittings {
                *worked.entry(sitting.task).or_default() += 1;
                if self.work(&sitting, day, &at) && sitting.ends < ends {
                    freed = Some(sitting.ends);
                    break;
                }
            }
            match freed {
                // Never the same moment twice, so a day ends.
                Some(then) if then > at.timestamp() => at = then.to_zoned_datetime(self.now.time_zone().clone()),
                Some(_) => {}
                None => break,
            }
        }
        for id in self.left.iter().filter(|id| !self.waits.contains_key(id) && self.held_until.get(id).is_none_or(|from| *from <= day)) {
            let days = self.passed_over.entry(*id).or_default();
            *days = if worked.contains_key(id) { 0 } else { *days + 1 };
            if *days >= PASSED_OVER {
                self.in_parts.insert(*id);
            }
        }
        let over = std::mem::take(&mut self.round_done);
        if !over.is_empty() {
            self.snapshot.assignments.retain(|_, a| !over.contains(&a.task_id) || a.status != AssignmentStatus::Worked);
        }
    }

    /// The sittings of `day` from `at` on, by when each would end: those there already, and those Plan the
    /// Day would add.
    fn sittings(
        &self,
        day: Date,
        at: &ZonedDateTime,
        midnight: Timestamp,
        blocks: &Spans,
        filters: &BTreeMap<SeriesId, Expr>,
        out: &BTreeSet<TaskId>,
    ) -> Vec<Sitting> {
        let proposal = propose_in(&self.snapshot, blocks, day, at, filters, out, &BTreeSet::new(), &self.in_parts);
        let facts = self.snapshot.facts();
        let mut found = Vec::new();
        for span in blocks.held(day, at) {
            let all_day = span.occurrence.days.is_some();
            if !all_day && span.ends <= at.timestamp() {
                continue;
            }
            let mut there: Vec<&BlockAssignment> = self
                .snapshot
                .assignments
                .values()
                .filter(|a| a.block_ref == span.block && matches!(a.status, AssignmentStatus::Planned | AssignmentStatus::InProgress))
                .filter(|a| self.snapshot.tasks.get(&a.task_id).is_some_and(|task| !facts.is_completed(task)))
                .collect();
            there.sort_by(|a, b| a.order.cmp_with(&a.id, &b.order, &b.id));
            let mut clock = span.starts.max(at.timestamp());
            let there = there.into_iter().map(|a| {
                let estimate = || self.snapshot.tasks.get(&a.task_id).map(|task| needs(task, spent_mins(&facts, task, at)).0);
                (a.task_id, a.planned_mins.map(|mins| mins.saturating_sub(a.accumulated_mins)).or_else(estimate).unwrap_or(0), Some(a.clone()))
            });
            let planned = proposal.sittings.iter().filter(|s| s.block == span.block).map(|s| (s.task, s.minutes, None));
            for (task, minutes, there) in there.chain(planned) {
                clock = if all_day { midnight } else { clock.saturating_add(Span::new().minutes(i64::from(minutes))).unwrap_or(clock) };
                found.push(Sitting { block: span.block, task, minutes, there, ends: clock });
            }
        }
        // In the order they were found where they end together, which is the day's.
        found.sort_by_key(|sitting| sitting.ends);
        found
    }

    /// Takes `sitting` to be worked as planned, and says whether that lets another task be begun today.
    fn work(&mut self, sitting: &Sitting, day: Date, at: &ZonedDateTime) -> bool {
        let Some(task) = self.snapshot.tasks.get(&sitting.task) else { return false };
        let rest = {
            let facts = self.snapshot.facts();
            needs(task, spent_mins(&facts, task, at)).0
        };
        let mut worked = sitting.there.clone().unwrap_or_else(|| BlockAssignment::new(sitting.block, sitting.task, OrderKey::middle()));
        worked.status = AssignmentStatus::Worked;
        worked.running_since = None;
        worked.accumulated_mins = worked.accumulated_mins.saturating_add(sitting.minutes);
        self.snapshot.assignments.insert(worked.id, worked);
        if sitting.minutes >= rest {
            return self.finish(sitting.task, day, at);
        }
        // One worked in parts goes on so, though what is left of it would fit a block with nothing else in it.
        self.in_parts.insert(sitting.task);
        false
    }

    /// `task`'s own work is done on `day`: the round of it, where it repeats.
    fn finish(&mut self, id: TaskId, day: Date, at: &ZonedDateTime) -> bool {
        let Some(task) = self.snapshot.tasks.get(&id) else { return false };
        let rounds = self.rounds.get(&id).copied().unwrap_or(0).saturating_add(1);
        let next = task.due.as_ref().and_then(|due| advance(due, day, self.snapshot.completion_count(id).saturating_add(rounds)).ok());
        if let Some(Advanced::Next(due)) = next {
            self.rounds.insert(id, rounds);
            // Its next time round is planned once it has come, with nothing done of it.
            self.held_until.insert(id, due.date);
            self.round_done.insert(id);
            if let Some(task) = self.snapshot.tasks.get_mut(&id) {
                task.due = Some(due);
            }
            return false;
        }
        let done = TaskCompletion { completed_at: at.timestamp(), ..TaskCompletion::new(id, self.snapshot.occurrence_of(task)) };
        self.snapshot.completions.insert(done.id, done);
        if let Some(foreseen) = self.tasks.get_mut(&id) {
            foreseen.own = Some(day);
            foreseen.nth = Some(self.finished);
            self.finished += 1;
            return self.settle(id, day);
        }
        // One that repeats is over with its last time round, which nothing is foreseen of but what waited for it.
        self.free(id, day)
    }

    /// Where `id` and all beneath it are done, says so of it, of what it is part of, and of what waits for it.
    fn settle(&mut self, id: TaskId, day: Date) -> bool {
        let mut freed = false;
        let mut next = Some(id);
        while let Some(id) = next.take() {
            let own = self.tasks.get(&id).is_some_and(|foreseen| foreseen.own.is_some());
            let beneath = self.left.iter().any(|other| self.snapshot.tasks.get(other).is_some_and(|task| task.parent_id == Some(id)));
            if !own || beneath || !self.left.remove(&id) {
                break;
            }
            if let Some(foreseen) = self.tasks.get_mut(&id) {
                foreseen.done = Some(day);
            }
            freed |= self.free(id, day);
            next = self.snapshot.tasks.get(&id).and_then(|task| task.parent_id);
        }
        freed
    }

    /// What waits for `on` waits for it no more, but for its gap. Whether one can be begun today.
    fn free(&mut self, on: TaskId, day: Date) -> bool {
        let mut freed = false;
        let waiting: Vec<TaskId> = self.waits.iter().filter(|(_, on_what)| on_what.contains(&on)).map(|(id, _)| *id).collect();
        for id in waiting {
            let Some(task) = self.snapshot.tasks.get(&id) else { continue };
            let from = day.saturating_add(Span::new().days(i64::from(task.gap_after(on))));
            hold(&mut self.held_until, id, from);
            if let Some(foreseen) = self.tasks.get_mut(&id) {
                foreseen.from = foreseen.from.max(Some((from, on)));
            }
            let Some(rest) = self.waits.get_mut(&id) else { continue };
            rest.remove(&on);
            if rest.is_empty() {
                self.waits.remove(&id);
                freed |= self.held_until.get(&id).is_none_or(|from| *from <= day);
            }
        }
        freed
    }
}

/// One sitting as the day would have it.
struct Sitting {
    block: BlockRef,
    task: TaskId,
    minutes: u32,
    /// The one that is there already.
    there: Option<BlockAssignment>,
    ends: Timestamp,
}

fn hold(held: &mut BTreeMap<TaskId, Date>, id: TaskId, until: Date) {
    let kept = held.entry(id).or_insert(until);
    *kept = (*kept).max(until);
}

/// Whether `task` is one that can be done for good: it neither repeats nor comes round with what it is part
/// of, and is not put off to Someday, nor any it is part of.
fn has_an_end(snapshot: &Snapshot, task: &Task) -> bool {
    let mut seen = BTreeSet::new();
    let mut next = Some(task);
    while let Some(task) = next.filter(|task| seen.insert(task.id)) {
        if crate::when::is_someday(task) || task.due.as_ref().is_some_and(|due| due.recurrence.is_some()) {
            return false;
        }
        next = task.parent_id.and_then(|id| snapshot.tasks.get(&id));
    }
    true
}

/// `snapshot` with what says nothing of the days ahead left out, since every day of them reads it.
fn only_what_counts(snapshot: &Snapshot, facts: &Facts<'_>, now: &ZonedDateTime) -> Snapshot {
    let mut open: BTreeSet<TaskId> = snapshot.tasks.values().filter(|t| !t.is_deleted() && !facts.is_completed(t)).map(|t| t.id).collect();
    // What was waited for says when its gap is over, though it is done.
    let waited: Vec<TaskId> = open.iter().filter_map(|id| snapshot.tasks.get(id)).flat_map(|t| t.gaps.keys().copied()).collect();
    open.extend(waited);
    // What was worked today takes of the day, though it is done.
    open.extend(snapshot.assignments.values().filter(|a| snapshot.is_in(a.block_ref, now.date(), now)).map(|a| a.task_id));
    // What takes no tasks counts only for a block with no time of day, which has what the rest leave.
    let live = || snapshot.series.values().filter(|series| series.deleted_at.is_none());
    let shares = live().any(|series| series.flags.accepts_tasks && series.days.is_some() && series.day_mins.is_none());
    let series: BTreeMap<_, _> = live()
        .filter(|series| shares || series.flags.accepts_tasks)
        .filter(|series| series.is_recurring() || snapshot.block_days(BlockRef::OneOff(series.id)).is_none_or(|days| days.end().saturating_add(Span::new().days(1)) >= now.date()))
        .map(|series| (series.id, series.clone()))
        .collect();
    Snapshot {
        tasks: snapshot.tasks.iter().filter(|(id, _)| open.contains(id)).map(|(id, task)| (*id, task.clone())).collect(),
        completions: snapshot.completions.iter().filter(|(_, c)| open.contains(&c.task_id)).map(|(id, c)| (*id, c.clone())).collect(),
        projects: snapshot.projects.clone(),
        labels: snapshot.labels.clone(),
        sections: snapshot.sections.clone(),
        exceptions: snapshot.exceptions.iter().filter(|((id, _), _)| series.contains_key(id)).map(|(key, e)| (*key, e.clone())).collect(),
        assignments: snapshot.assignments.iter().filter(|(_, a)| open.contains(&a.task_id)).map(|(id, a)| (*id, a.clone())).collect(),
        settings: snapshot.settings.clone(),
        series,
        ..Snapshot::default()
    }
}

/// How full a week is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Load {
    /// Its first day: today, of this week.
    pub first: Date,
    /// Its last.
    pub last: Date,
    /// The minutes its blocks take, each minute once.
    pub booked: u32,
    /// The minutes of those that are for tasks.
    pub for_tasks: u32,
    /// The minutes of the day window that no block takes.
    pub free: u32,
    /// The minutes the tasks still need that are to be done in it, those overdue in this week.
    pub due: u32,
}

/// How full this week and the [`LOAD_WEEKS`] - 1 after it are, from `now` on.
#[must_use]
pub fn load(snapshot: &Snapshot, now: &ZonedDateTime) -> Vec<Load> {
    let today = now.date();
    let mut first = crate::report::week_of(today, snapshot.settings.week_start);
    let mut weeks = Vec::new();
    let end = first.saturating_add(Span::new().days(i64::from(LOAD_WEEKS) * 7 - 1));
    let loads = Loads::new(snapshot, today, end, now);
    while first <= end {
        let last = first.saturating_add(Span::new().days(6));
        weeks.push(loads.of(first.max(today), last));
        let Ok(next) = first.checked_add(Span::new().days(7)) else { break };
        first = next;
    }
    weeks
}

/// How full `day` is, from `now` on where it is today.
#[must_use]
pub fn load_of(snapshot: &Snapshot, day: Date, now: &ZonedDateTime) -> Load {
    Loads::new(snapshot, day, day, now).of(day, day)
}

/// What a stretch's [`Load`] is worked out from.
struct Loads<'a> {
    now: &'a ZonedDateTime,
    blocks: Spans,
    window: (Time, Time),
    /// What each task with a day to be done by still needs.
    owed: Vec<(Date, u32)>,
}

impl<'a> Loads<'a> {
    fn new(snapshot: &Snapshot, from: Date, to: Date, now: &'a ZonedDateTime) -> Self {
        let facts = snapshot.facts();
        let owed = snapshot
            .tasks
            .values()
            .filter(|task| !task.is_deleted() && !crate::when::is_someday(task) && !facts.is_completed(task))
            .filter_map(|task| Some((crate::when::done_by(task)?.max(now.date()), needs(task, spent_mins(&facts, task, now)).0)))
            .collect();
        Self { now, blocks: snapshot.spans(&(from..=to), now.time_zone()), window: snapshot.settings.day_window, owed }
    }

    fn of(&self, first: Date, last: Date) -> Load {
        let minute = crate::time::minutes_of_day;
        let length = |stretches: &[(i64, i64)]| u32::try_from(stretches.iter().map(|(from, to)| to - from).sum::<i64>()).unwrap_or(0);
        let (now, blocks) = (self.now, &self.blocks);
        let mut load = Load { first, last, booked: 0, for_tasks: 0, free: 0, due: 0 };
        for day in crate::period::dates(&(first..=last)) {
            let begins = if day == now.date() { minute(now.time()) } else { 0 };
            let whole = 24 * 60;
            load.booked += u32::try_from(whole - begins).unwrap_or(0).saturating_sub(length(&blocks.free(day, begins, whole, 1)));
            load.free += length(&blocks.free(day, begins.max(minute(self.window.0)), minute(self.window.1), 1));
            // By the same minutes of the day as what is booked. One with no time of day takes none, and a
            // minute two take is one.
            let mut stretches: Vec<_> = blocks.all.iter().filter(|span| span.occurrence.flags.accepts_tasks).map(|span| span.minutes(day, now.time_zone())).collect();
            stretches.sort_unstable();
            let mut counted = begins;
            for (starts, ends) in stretches {
                let ends = ends.min(whole);
                load.for_tasks += u32::try_from(ends - starts.max(counted)).unwrap_or(0);
                counted = counted.max(ends);
            }
        }
        load.due = crate::time::total_mins(self.owed.iter().filter(|(by, _)| (first..=last).contains(by)).map(|(_, mins)| *mins));
        load
    }
}
