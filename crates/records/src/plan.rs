//! The day as it is lived, and the blocks it is made of: a function of the snapshot and the
//! moment, for every screen that shows a day and for `lum plan`.

use jiff::ZonedDateTime;
use lumenna_core::dayplan::SHORTEST_SITTING;
use lumenna_core::edit::EditError;
use lumenna_core::model::{AssignmentStatus, BlockAssignment, BlockKind, BlockRef, BlockSeries, ExceptionAction};
use lumenna_core::recur::Occurrence;
use lumenna_core::row::{Role, Row, RowId};
use lumenna_core::snapshot::Snapshot;

use crate::error::Result;
use crate::resolve;
use crate::types::{TaskDetail, TaskShown, WorkBlock, WorkBlocks, BlockShown, CancelledBlock, Plan, PlanAssignment, PlanBlock, PlanItem, Rows, repetition_phrase};
use crate::words::{block_details, count_line, duration, sitting_details, time_text, to_u32};


/// The sittings in `block`, in order.
pub(crate) fn assigned_to(snapshot: &Snapshot, block: BlockRef) -> Vec<&BlockAssignment> {
    let mut assigned: Vec<&BlockAssignment> = snapshot.assignments.values().filter(|a| a.block_ref == block).collect();
    assigned.sort_by(|a, b| a.order.cmp_with(&a.id, &b.order, &b.id));
    assigned
}

/// The title of the task a sitting is of, which this device may not have yet.
pub(crate) fn task_title(snapshot: &Snapshot, sitting: &BlockAssignment) -> String {
    snapshot.tasks.get(&sitting.task_id).map_or_else(|| "(not loaded)".to_owned(), |t| t.title.clone())
}

/// A day's blocks and what is assigned to them, as it stands at `now`: what a day's screen
/// shows and `lum plan` says. Which blocks are in it, and when each starts and ends, is
/// `lumenna_core::lived`'s, on this device's clock. A block whose days cannot be worked out is not among them, and a
/// notice names it.
///
/// # Errors
///
/// Never; a `Result` as every listing is.
pub fn plan(snapshot: &Snapshot, day: jiff::civil::Date, now: &ZonedDateTime) -> Result<Plan> {
    let zone = now.time_zone();
    let held = snapshot.spans(&(day..=day), zone);
    let spans = held.held(day, now);
    let blocks = blocks_of(snapshot, day, &spans, now);

    let overdue = (day == now.date()).then(|| {
        let facts = snapshot.facts();
        snapshot
            .tasks
            .values()
            .filter(|t| !t.is_deleted())
            .filter(|t| facts.notable_states_of(t, now).contains(&lumenna_core::State::Overdue))
            .count()
    });
    let window = snapshot.settings.day_window;
    let timeline = timeline(
        // Those with no time of day are before everything that has one.
        &spans.iter().map(|span| if span.occurrence.days.is_some() { i64::MIN } else { span.minutes(day, zone).0 }).collect::<Vec<_>>(),
        &held.free(day, minutes_of(window.0), minutes_of(window.1), FREE_THRESHOLD_MINS),
        // Inside a block, that block is where now is, and says so in its `when`.
        (day == now.date() && !spans.iter().any(|span| span.occurrence.days.is_none() && span.holds(now.timestamp()))).then(|| now.time()),
    );
    let mut cancelled: Vec<CancelledBlock> = snapshot
        .exceptions
        .values()
        .filter(|e| e.action == ExceptionAction::Cancelled)
        .filter_map(|e| snapshot.series.get(&e.series_id).map(|series| (series, e.original_date)))
        .filter(|(series, _)| series.deleted_at.is_none())
        .filter_map(|(series, date)| {
            let block = series.reference(date);
            let starts = snapshot.block_starts(block, zone)?;
            let all_day = series.days.is_some();
            let is_on = if all_day { snapshot.block_days(block)?.contains(&day) } else { starts.date() == day };
            is_on.then(|| CancelledBlock {
                series: series.id.to_string(),
                date: date.to_string(),
                title: series.title.clone(),
                start: (!all_day).then(|| time_text(starts.time())),
                details: vec!["cancelled for this day".to_owned()],
                actions: Vec::new(),
            })
        })
        .collect();
    cancelled.sort_by(|a, b| (&a.start, &a.title).cmp(&(&b.start, &b.title)));
    let energy = lumenna_core::energy::checked_in(&snapshot.settings, day);
    let mut plan = Plan {
        // The day in words: a screen reader reads "2026-10-26" as numbers.
        announcement: format!(
            "{}, {}",
            crate::words::capitalised(&lumenna_core::time::day_words(day, now.date())),
            count_line(blocks.len(), "block")
        ),
        notices: held.unreadable.iter().map(|series| left_out_words(snapshot, *series)).collect(),
        date: day.to_string(),
        count: to_u32(blocks.len()),
        summary: summary(&blocks, overdue, energy),
        summary_braille: summary_braille(&blocks, overdue),
        timeline,
        blocks,
        cancelled,
        actions: Vec::new(),
        energy: energy.map(|e| e.as_str().to_owned()),
    };
    let carries = crate::day::carries(snapshot, &plan, now);
    let what_now = what_now_offered(snapshot, now);
    crate::actions::fill_plan(snapshot, &mut plan, &carries, what_now);
    Ok(plan)
}

/// `spans`, what [`lumenna_core::lived::Spans::held`] has in `day` as it stands at `now`, each as a
/// plan holds it with what is assigned to it, but for what can be done to it.
pub(crate) fn blocks_of(snapshot: &Snapshot, day: jiff::civil::Date, spans: &[lumenna_core::lived::Span], now: &ZonedDateTime) -> Vec<PlanBlock> {
    let zone = now.time_zone();
    let mut assignment_row = 0;
    let mut blocks = Vec::new();
    for (index, span) in spans.iter().enumerate() {
        let occurrence = &span.occurrence;
        let series = snapshot.series.get(&occurrence.series_id);
        let (starts, ends) = span.local(zone);
        let assigned = assigned_to(snapshot, span.block);

        let assignments = assigned
            .iter()
            .map(|assignment| {
                let elapsed = lumenna_core::edit::time_had(snapshot, assignment, now.timestamp());
                assignment_row += 1;
                // A sitting in progress whose timer is off is paused: it ran, and has
                // not been ended.
                let paused = assignment.status == AssignmentStatus::InProgress
                    && !assignment.is_running();
                let mut sitting = PlanAssignment {
                    row: assignment_row,
                    id: assignment.id.to_string(),
                    task: assignment.task_id.to_string(),
                    title: task_title(snapshot, assignment),
                    status: if paused { "paused" } else { assignment.status.speech() }.to_owned(),
                    planned_mins: assignment.planned_mins,
                    minutes: elapsed.mins,
                    capped: elapsed.capped,
                    running: assignment.is_running(),
                    left_secs: (assignment.status == AssignmentStatus::InProgress)
                        .then(|| assignment.left_secs(now.timestamp()))
                        .flatten(),
                    details: Vec::new(),
                    emoji: lumenna_core::emoji::shown(
                        snapshot.tasks.get(&assignment.task_id).and_then(|t| t.emoji.as_deref()),
                    ),
                    actions: Vec::new(),
                };
                sitting.details = sitting_details(&sitting);
                sitting
            })
            .collect();

        let all_day = occurrence.days.is_some();
        let when = if day != now.date() || all_day {
            ""
        } else if span.ends <= now.timestamp() {
            "past"
        } else if span.starts <= now.timestamp() {
            "now"
        } else {
            "upcoming"
        };
        let mut block = PlanBlock {
            row: to_u32(index + 1),
            id: format!("{}@{}", occurrence.series_id, occurrence.date),
            series: occurrence.series_id.to_string(),
            // One with no time of day is said of the day asked, whichever of its days that is.
            date: if all_day { day } else { starts.date() }.to_string(),
            title: occurrence.title.clone(),
            start: (!all_day).then(|| time_text(starts.time())),
            end: (!all_day).then(|| time_text(ends.time())),
            days: occurrence.days,
            day: occurrence.days.map(|_| to_u32(occurrence.date.until(day).map_or(0, |span| usize::try_from(span.get_days()).unwrap_or(0)) + 1)),
            location: occurrence.location.clone(),
            travel_mins: occurrence.travel_mins,
            link: occurrence.link.clone().filter(|link| lumenna_core::outside::opens(link)),
            own_start: (!all_day && !span.is_at_its_own_time(zone)).then(|| time_text(occurrence.start_time)),
            duration_mins: occurrence.duration_mins,
            kind: kind_word(occurrence.kind).to_owned(),
            when: when.to_owned(),
            repeats: series.is_some_and(BlockSeries::is_recurring),
            changed_for_this_day: occurrence.modified,
            assignments,
            accepts_tasks: occurrence.flags.accepts_tasks,
            counts_capacity: occurrence.flags.counts_capacity,
            anchored: occurrence.flags.anchored,
            colour: series.and_then(|s| s.color.clone()),
            swatch: crate::types::Swatch::of(series.and_then(|s| crate::calendars::colour_of(snapshot, s)).as_deref()),
            calendar: series.and_then(|s| crate::calendars::said_of(snapshot, s)),
            emoji: lumenna_core::emoji::shown(series.and_then(|s| s.emoji.as_deref())),
            timezone: series.and_then(|s| s.timezone.as_ref()).map(ToString::to_string),
            hours: lumenna_core::energy::hours_of(snapshot, span.block, zone).map(|h| h.as_str().to_owned()),
            notes: series.map(|s| s.notes.clone()).unwrap_or_default(),
            details: Vec::new(),
            actions: Vec::new(),
        };
        block.details = block_details(&block);
        blocks.push(block);
    }

    blocks
}

/// What a day says of a block left out of it, since no device can work out which days it repeats
/// on: a rule that does not read, or one begun centuries ago.
pub(crate) fn left_out_words(snapshot: &Snapshot, series: lumenna_core::id::SeriesId) -> String {
    format!(
        "{} is left out: the days it repeats on cannot be worked out. Blocks lists it, to change or delete.",
        crate::reminders::target_name(snapshot, lumenna_core::model::ReminderTarget::Block(series))
    )
}

/// One block series: what an editor starts from.
///
/// # Errors
///
/// If no block matches `id`.
pub fn block_shown(snapshot: &Snapshot, id: &str) -> Result<BlockShown> {
    let series_id = resolve::series_id(snapshot, id)?;
    let series =
        snapshot.series.get(&series_id).ok_or(EditError::NotFound { kind: "block" })?;
    Ok(BlockShown {
        announcement: series.title.clone(),
        notices: Vec::new(),
        id: series.id.to_string(),
        title: series.title.clone(),
        start: time_text(series.start_time),
        minutes: series.duration_mins,
        days: series.all_day(),
        day_minutes: series.day_mins,
        location: series.location.clone(),
        travel_minutes: series.travel_mins,
        link: series.link.clone(),
        kind: kind_word(series.kind).to_owned(),
        start_date: series.start_date.to_string(),
        repeats: series.is_recurring(),
        rrule: series.rrule.clone(),
        repetition: series.rrule.as_deref().and_then(|rule| repetition_phrase(rule, false)),
        notes: series.notes.clone(),
        accepts_tasks: series.flags.accepts_tasks,
        counts_capacity: series.flags.counts_capacity,
        anchored: series.flags.anchored,
        min_minutes: series.min_duration_mins,
        task_filter: series.task_filter.clone(),
        until: series.is_recurring().then_some(series.end_date).flatten().map(|d| d.to_string()),
        colour: series.color.clone(),
        hours: series.hours.map(|h| h.as_str().to_owned()),
        emoji: series.emoji.clone(),
        fields: crate::custom::custom_fields(&series.custom),
    })
}

/// Every block series, by when it starts.
///
/// # Errors
///
/// Never; a `Result` as every listing is.
pub fn blocks(snapshot: &Snapshot, today: jiff::civil::Date) -> Result<Rows> {
    let mut live: Vec<&BlockSeries> =
        snapshot.series.values().filter(|s| s.deleted_at.is_none() && lumenna_core::calendars::of(snapshot, s).is_none()).collect();
    live.sort_by_key(|s| (s.start_date, s.start_time, s.id));
    let count = to_u32(live.len());
    let rows: Vec<Row> = live
        .iter()
        .enumerate()
        .map(|(index, series)| {
            let (when, about) = happens(series, today);
            Row {
                due: Some(when),
                due_time: series.days.is_none().then_some(series.start_time),
                value: Some(about.join(", ")),
                ..Row::new(RowId::Occurrence(series.id, series.start_date), Role::Block, index, count, series.title.clone())
            }
        })
        .collect();
    let mut rows = Rows::new(&rows, "block");
    crate::actions::fill_rows(&mut rows, snapshot);
    Ok(rows)
}

/// When a block is, as a task's due date is said: in words, for its start to follow in the client's
/// clock ("every weekday" at 9:00 AM), never digits a screen reader reads as numbers. Then what else
/// there is to say of it: how long it lasts, from when, where.
#[must_use]
pub fn happens(series: &BlockSeries, today: jiff::civil::Date) -> (String, Vec<String>) {
    let day = lumenna_core::time::day_words(series.start_date, today);
    let mut about = vec![lasts(series)];
    let when = match &series.rrule {
        // In words where the grammar can say it; a rule from outside is given as it is rather than
        // approximated.
        Some(rrule) => repetition_phrase(rrule, false).unwrap_or_else(|| format!("repeats by the rule {rrule}")),
        None if matches!(day.as_str(), "today" | "tomorrow" | "yesterday") => day.clone(),
        None => format!("on {day}"),
    };
    if series.rrule.is_some() && series.start_date > today {
        about.push(format!("from {day}"));
    }
    about.extend(series.location.as_deref().map(crate::words::at_place));
    (when, about)
}

/// How long a block lasts, in words: "1 hour", or "all day" or "3 days" with no time of day.
#[must_use]
pub fn lasts(series: &BlockSeries) -> String {
    series.all_day().map_or_else(|| duration(series.duration_mins), crate::words::whole_days)
}

/// Free time shorter than this is a seam between two blocks, not time to plan into, and a
/// row for every one would be noise.
const FREE_THRESHOLD_MINS: i64 = 15;

/// The day as it is lived: the blocks starting at `starts` (in minutes from its midnight), the time
/// within its window that is `free`, and where now falls, given outside every block.
fn timeline(starts: &[i64], free: &[(i64, i64)], now: Option<jiff::civil::Time>) -> Vec<PlanItem> {
    let mut items: Vec<(i64, PlanItem)> =
        starts.iter().enumerate().map(|(index, start)| (*start, PlanItem::Block { row: to_u32(index + 1) })).collect();
    for &(from, to) in free {
        let minutes = u32::try_from(to - from).unwrap_or(u32::MAX);
        items.push((
            from,
            PlanItem::Free {
                start: clock(from),
                end: clock(to),
                minutes,
                title: "Free".to_owned(),
                details: vec![crate::words::duration(minutes)],
                actions: Vec::new(),
            },
        ));
    }
    if let Some(now) = now {
        // After whatever starts at this very minute.
        items.push((minutes_of(now), PlanItem::Now { time: clock(minutes_of(now)), title: "Now".to_owned() }));
    }
    // Stable, so what starts together keeps the order it was put in.
    items.sort_by_key(|(at, _)| *at);
    items.into_iter().map(|(_, item)| item).collect()
}

/// The length of the blocks that count as work. The flag, not the kind: a kind only presets it,
/// and any block can be set apart.
fn work_mins(blocks: &[PlanBlock]) -> u32 {
    lumenna_core::time::total_mins(blocks.iter().filter(|b| b.counts_capacity).map(|b| b.duration_mins))
}

/// The day's opening summary row, in words.
fn summary(blocks: &[PlanBlock], overdue: Option<usize>, energy: Option<lumenna_core::energy::Energy>) -> String {
    let work = work_mins(blocks);
    let assigned: usize = blocks.iter().map(|b| b.assignments.len()).sum();
    if blocks.is_empty() {
        return "No blocks".to_owned();
    }
    let mut parts = vec![count_line(blocks.len(), "block")];
    if work > 0 {
        parts.push(format!("{} of work", duration(work)));
    }
    parts.push(format!("{} assigned", count_line(assigned, "task")));
    if let Some(overdue) = overdue.filter(|n| *n > 0) {
        parts.push(format!("{overdue} overdue"));
    }
    // What the person said of the day, where it is not the usual.
    match energy {
        Some(lumenna_core::energy::Energy::Low) => parts.push("you are low today".to_owned()),
        Some(lumenna_core::energy::Energy::High) => parts.push("you are high on energy today".to_owned()),
        _ => {}
    }
    let sentence = parts.join(", ");
    sentence[..1].to_uppercase() + &sentence[1..]
}

/// [`summary`] as a braille display shows it: each count with its short form, the work in
/// hours and minutes, no capital to spend a cell on.
fn summary_braille(blocks: &[PlanBlock], overdue: Option<usize>) -> String {
    use lumenna_core::row::Role;
    if blocks.is_empty() {
        return format!("0 {}", Role::Block.abbreviation());
    }
    let work = work_mins(blocks);
    let assigned: usize = blocks.iter().map(|b| b.assignments.len()).sum();
    let mut parts = vec![format!("{} {}", blocks.len(), Role::Block.abbreviation())];
    if work > 0 {
        parts.push(format!("{} {}", crate::words::duration_braille(work), BlockKind::Work.abbreviation()));
    }
    parts.push(format!("{assigned} {}", Role::Task.abbreviation()));
    if let Some(overdue) = overdue.filter(|n| *n > 0) {
        parts.push(format!("{overdue} {}", lumenna_core::state::State::Overdue.abbreviation()));
    }
    parts.join(", ")
}

/// A block kind as its word: work, break or event.
pub const fn kind_word(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Work => "work",
        BlockKind::Break => "break",
        BlockKind::Event => "event",
    }
}

/// Minutes since midnight.
pub fn minutes_of(time: jiff::civil::Time) -> i64 {
    lumenna_core::time::minutes_of_day(time)
}

/// Minutes since midnight as `HH:MM`, the time it is then on the clock.
pub fn clock(minutes: i64) -> String {
    lumenna_core::time::clock_of_minutes(minutes, false)
}

/// Where now falls in today: in a block, or in the free time before the next one.
pub enum Now {
    /// A block under way, and the minutes left of it.
    Block(Occurrence, u32),
    /// Free time: its minutes until the next block or the day's end, and whether a block is next.
    Free(u32, bool),
    /// The time it takes to get to a block still to start, and the minutes until it does: time to
    /// be on the way.
    Leaving(Occurrence, u32),
}

/// Where `now` falls in its day.
#[must_use]
pub fn where_now(snapshot: &Snapshot, now: &ZonedDateTime) -> Now {
    let spans = snapshot.spans(&(now.date()..=now.date()), now.time_zone());
    if let Some(current) = spans.on(now.date(), now).iter().find(|span| span.holds(now.timestamp())) {
        // A minute begun is still left.
        let left = u64::try_from(current.ends.duration_since(now.timestamp()).as_secs()).unwrap_or(0).div_ceil(60);
        return Now::Block(current.occurrence.clone(), u32::try_from(left).unwrap_or(u32::MAX));
    }
    let at = minutes_of(now.time());
    // One early tomorrow too, where the way to it begins today.
    let next = spans.all.iter().filter(|span| span.starts > now.timestamp()).min_by_key(|span| span.leaves().unwrap_or(span.starts));
    if let Some(next) = next.filter(|next| next.leaves().is_some_and(|leaves| leaves <= now.timestamp())) {
        let left = next.starts.duration_since(now.timestamp()).as_mins().max(1);
        return Now::Leaving(next.occurrence.clone(), u32::try_from(left).unwrap_or(u32::MAX));
    }
    // As it goes by, which the clock does not where it is put forward or back on the way.
    let until = next.map(|span| (span.leaves().unwrap_or(span.starts).duration_since(now.timestamp()).as_secs() + 59) / 60);
    // With nothing after, free time runs to the day's end, or past it to midnight.
    let window = minutes_of(snapshot.settings.day_window.1);
    let day_end = if at < window { window } else { 24 * 60 };
    let left = until.unwrap_or(day_end - at);
    Now::Free(u32::try_from(left).unwrap_or(0), until.is_some())
}

/// Whether today offers the question now: not inside a block that takes no tasks.
pub fn what_now_offered(snapshot: &Snapshot, now: &ZonedDateTime) -> bool {
    match where_now(snapshot, now) {
        Now::Block(occurrence, _) => occurrence.flags.accepts_tasks,
        Now::Free(minutes, _) => minutes >= SHORTEST_SITTING,
        Now::Leaving(..) => false,
    }
}

/// Everything about one task.
///
/// # Errors
///
/// If no task matches `id`.
pub fn task_shown(snapshot: &Snapshot, id: &str, now: &ZonedDateTime) -> Result<TaskShown> {
    let id = resolve::task_id(snapshot, id)?;
    let task = snapshot.tasks.get(&id).ok_or(EditError::NotFound { kind: "task" })?;
    let task = TaskDetail::of(task, snapshot, now);
    Ok(TaskShown { announcement: task.title.clone(), notices: Vec::new(), task })
}

/// How far ahead putting a task in a block looks when asked from the task: a week, so the
/// list stays short enough to choose from by ear. The planner reaches any other day.
pub const WORK_BLOCK_DAYS: u32 = 7;

/// The work blocks a task could go in over `days` days from `first`, at most 31: breaks and
/// events left out, since only work blocks take tasks.
///
/// # Errors
///
/// Never; a `Result` as every listing is.
pub fn work_blocks(snapshot: &Snapshot, first: jiff::civil::Date, days: u32, now: &ZonedDateTime) -> Result<WorkBlocks> {
    let days = days.clamp(1, 31);
    let mut blocks = Vec::new();
    for offset in 0..days {
        let Ok(day) = first.checked_add(jiff::Span::new().days(i64::from(offset))) else { break };
        let plan = plan(snapshot, day, now)?;
        // One of several days is offered once, on the first of them.
        let first = |block: &PlanBlock| offset == 0 || block.day.is_none_or(|day| day == 1);
        blocks.extend(plan.blocks.into_iter().filter(|block| block.accepts_tasks && first(block)).map(|block| WorkBlock {
            assigned: to_u32(block.assignments.len()),
            // For one under way since last night, not the day asked of.
            date: block.date,
            id: block.id,
            title: block.title,
            start: block.start,
            end: block.end,
            duration_mins: block.duration_mins,
            when: block.when,
        }));
    }
    Ok(WorkBlocks {
        announcement: format!("{} over {}", count_line(blocks.len(), "work block"), count_line(days as usize, "day")),
        notices: Vec::new(),
        from: first.to_string(),
        days,
        blocks,
    })
}

/// How sittings name the block `id`, `<series>@<date>`, names; none for one not here.
#[must_use]
pub fn block_named(snapshot: &Snapshot, id: &str) -> Option<BlockRef> {
    let (series, date) = id.split_once('@')?;
    Some(snapshot.series.get(&series.parse().ok()?)?.reference(date.parse().ok()?))
}

/// The day the block `id` (`<series>@<date>`) names starts on, by `now`'s clock.
#[must_use]
pub fn starts_on(snapshot: &Snapshot, id: &str, now: &ZonedDateTime) -> Option<jiff::civil::Date> {
    Some(snapshot.block_starts(block_named(snapshot, id)?, now.time_zone())?.date())
}

/// How sittings name an occurrence: a day of a repeating block, or a one-off block itself.
#[must_use]
pub fn block_ref(snapshot: &Snapshot, occurrence: &Occurrence) -> lumenna_core::model::BlockRef {
    snapshot.occurrence_ref(occurrence)
}
