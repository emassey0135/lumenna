//! The day: blocks, what is assigned to them, and the time spent.

use jiff::ZonedDateTime;
use lumenna_core::edit::{self, EditError};
use lumenna_core::id::AssignmentId;
use lumenna_core::model::{AssignmentStatus, BlockKind, BlockSeries, DayChange, ExceptionAction, ReminderAck};
use lumenna_core::outside;
use lumenna_core::snapshot::Snapshot;
use lumenna_core::time::minutes_words;

use crate::error::{LumennaError, Result};
use crate::resolve::{self, block_kind};
use crate::tasks::{record, record_or};
use crate::types::{
    Announced, BlockEdit, BlockScope, BlockShown, Change, Direction, NewBlock, Plan, Rows, Timer, WorkBlocks,
};
use crate::words::{count_line, duration, time_text};
use crate::{Lumenna, named, repaired};


pub use lumenna_records::plan::WORK_BLOCK_DAYS;

impl Lumenna {
    /// The work blocks a task could go in, over `days` days from `from`: what putting
    /// a task in a block offers from the task itself, rather than from a day. `from` is a date
    /// phrase, today when absent; `days` is [`WORK_BLOCK_DAYS`] when absent, and at most 31.
    /// Breaks and events are left out: only work blocks take tasks.
    ///
    /// # Errors
    ///
    /// If the date cannot be read, or a block's rule cannot be expanded.
    pub fn work_blocks(&self, from: Option<String>, days: Option<u32>) -> Result<WorkBlocks> {
        let now = ZonedDateTime::now();
        let first = resolve::date(from.as_deref(), &now, self.with(|store| Ok(repaired(store).settings.week_start))?)?;
        self.told(|store| {
            store.load_all_years()?;
            crate::plan::work_blocks(&repaired(store), first, days.unwrap_or(WORK_BLOCK_DAYS), &now)
        })
    }

    /// A day's blocks and what is assigned to them. `date` is a date phrase; today when
    /// absent.
    ///
    /// Blocks and assignments are each numbered across the day, which is what lets a terminal
    /// say `lum start 1` straight afterwards.
    ///
    /// # Errors
    ///
    /// If the date cannot be read, or a block's rule cannot be expanded.
    pub fn plan(&self, date: Option<String>) -> Result<Plan> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            let day = resolve::date(date.as_deref(), &now, repaired(store).settings.week_start)?;
            // Year documents load only when a year is viewed, which is what keeps the watch
            // viable. This is that moment.
            store.load_year(day.year())?;
            crate::plan::plan(&repaired(store), day, &now)
        })
    }

    /// What a widget, complication or tile shows from now for `hours`, at most two days: the
    /// moment now, then one wherever that changes (`lumenna_records::glance`), for a platform
    /// to word with `lumenna_app::glance` and hand its widget system whole.
    ///
    /// # Errors
    ///
    /// If a day's blocks cannot be worked out.
    pub fn glance(&self, hours: u32) -> Result<Vec<lumenna_records::glance::GlanceMoment>> {
        let now = ZonedDateTime::now();
        let ahead = jiff::SignedDuration::from_hours(i64::from(hours.min(48)));
        let until = now.timestamp().checked_add(ahead).unwrap_or_else(|_| now.timestamp());
        self.with(|store| {
            store.load_year(now.date().year())?;
            if let Ok(tomorrow) = now.date().tomorrow() {
                store.load_year(tomorrow.year())?;
            }
            lumenna_records::glance::timeline(&repaired(store), &now, until)
        })
    }

    /// Adds a block, once or repeating.
    ///
    /// A repeating block whose start date the rule never lands on starts on the rule's first
    /// real occurrence instead — a series anchored on a day it never occurs is a trap.
    ///
    /// # Errors
    ///
    /// If the time, date, kind or repetition cannot be read, or the block is malformed.
    pub fn add_block(&self, block: NewBlock) -> Result<Change> {
        let now = ZonedDateTime::now();
        named("block", "a name", &block.title)?;
        self.told(|store| {
            let day = resolve::date(block.date.as_deref(), &now, repaired(store).settings.week_start)?;
            let all_day = block.days.is_some_and(|days| days > 0);
            // With no time of day it still has one written, for going back to and for a build that
            // knows no other kind of block.
            let start = if all_day && block.at.trim().is_empty() { jiff::civil::time(9, 0, 0, 0) } else { resolve::time(&block.at)? };
            let minutes = if all_day && block.minutes == 0 { 60 } else { block.minutes };
            let kind = block_kind(&block.kind)?;
            let mut moved = None;
            let mut series = BlockSeries::one_off(&block.title, kind, day, start, minutes)
                .map_err(|e| LumennaError::new(e.to_string()))?;

            if let Some(repeat) = &block.repeat {
                let rrule = repetition(repeat)?;
                let rule = lumenna_core::recur::Rule::parse(&rrule)?;
                if let Some(first) = rule.first_from(day)? {
                    if first != day {
                        moved = Some(first);
                    }
                    series.start_date = first;
                }
                series.rrule = Some(rrule);
                series.end_date = None;
            }
            apply_extras(
                &repaired(store),
                &mut series,
                &Extras {
                    notes: block.notes.as_deref(),
                    notes_from: None,
                    days: block.days,
                    day_minutes: block.day_minutes,
                    location: block.location.as_deref(),
                    travel_minutes: block.travel_minutes,
                    link: block.link.as_deref(),
                    accepts_tasks: block.accepts_tasks,
                    counts_capacity: block.counts_capacity,
                    anchored: block.anchored,
                    min_minutes: block.min_minutes,
                    task_filter: block.task_filter.as_deref(),
                    until: block.until.as_deref(),
                    colour: block.colour.as_deref(),
                    hours: block.hours.as_deref(),
                    emoji: block.emoji.as_deref(),
                    fields: block.fields.as_deref(),
                },
                &now,
            )?;

            store.load_year(series.start_date.year())?;
            let first = series.start_date;
            let when = match series.all_day() {
                Some(1) => format!("all day on {first}"),
                Some(days) => format!("for {} from {first}", lumenna_records::words::whole_days(days)),
                None => format!("at {} on {first}", time_text(series.start_time)),
            };
            let change = edit::create_series(series);
            store.apply_recorded(&change)?;
            let terse = repaired(store).settings.verbosity == lumenna_core::model::Verbosity::Terse;
            let mut said = Change::announced(
                if terse { format!("Added block {}", block.title) } else { format!("Added block {} {when}", block.title) },
                &change,
            );
            said.notices.extend(moved.map(|first| starts_on(first, now.date())));
            Ok(said)
        })
    }

    /// Changes a block: every occurrence, or only the one on a given day (always
    /// asked of a repeating block, never guessed).
    ///
    /// A day's change is an exception; the series stays as it was, and later changes to the
    /// series leave the overridden fields alone.
    ///
    /// # Errors
    ///
    /// If no block matches `id`, a field cannot be read, the day is not one the block
    /// happens on, a single day is asked to repeat differently, or a block that happens once
    /// is asked about a single day.
    pub fn edit_block(&self, id: &str, edit: BlockEdit, scope: BlockScope) -> Result<Change> {
        let now = ZonedDateTime::now();
        if let Some(title) = &edit.title {
            named("block", "a name", title)?;
        }
        self.told(|store| {
            // Looked up by identifier, so every year is opened (CLAUDE.md, `load_all_years`).
            store.load_all_years()?;
            let snapshot = repaired(store);
            let series_id = resolve::series_id(&snapshot, id)?;
            // A start moved to the first day the repetition falls on, which is said.
            let mut moved = None;
            let before =
                snapshot.series.get(&series_id).ok_or(EditError::NotFound { kind: "block" })?.clone();
            let start = edit.at.as_deref().map(resolve::time).transpose()?;
            let kind = edit.kind.as_deref().map(block_kind).transpose()?;
            // The length it has, sent back, sets none: a longer block than may be made keeps its own.
            let length = |minutes: u32, had: u32| if minutes == had { Ok(minutes) } else { set_length(minutes) };

            let change = match scope {
                BlockScope::Series => {
                    let mut after = before.clone();
                    if let Some(title) = edit.title {
                        after.title = title;
                    }
                    if let Some(start) = start {
                        after.start_time = start;
                        // Given a time of day, it has one.
                        after.days = after.days.filter(|_| edit.days.is_some());
                    }
                    if edit.minutes.is_some() && edit.days.map_or(after.days.is_some(), |days| days > 0) {
                        return Err(LumennaError::new(NO_LENGTH));
                    }
                    if let Some(minutes) = edit.minutes {
                        after.duration_mins = length(minutes, before.duration_mins)?;
                    }
                    if let Some(kind) = kind {
                        after.kind = kind;
                        after.flags = kind.default_flags();
                    }
                    if let Some(repeat) = &edit.repeat {
                        if repeat.eq_ignore_ascii_case("none") {
                            after.rrule = None;
                            after.end_date = Some(after.start_date);
                        } else {
                            let rrule = repetition(repeat)?;
                            // A series anchored on a day it never occurs is a trap.
                            let rule = lumenna_core::recur::Rule::parse(&rrule)?;
                            if let Some(first) = rule.first_from(after.start_date)? {
                                if first != after.start_date {
                                    moved = Some(first);
                                }
                                after.start_date = first;
                            }
                            // One that happened once ended on its own day; one that repeated
                            // already keeps the last day it has.
                            if before.rrule.is_none() {
                                after.end_date = None;
                            }
                            after.rrule = Some(rrule);
                        }
                    }
                    apply_extras(
                        &snapshot,
                        &mut after,
                        &Extras {
                            notes: edit.notes.as_deref(),
                            notes_from: edit.notes_from.as_deref(),
                            days: edit.days,
                            day_minutes: edit.day_minutes,
                            location: edit.location.as_deref(),
                            travel_minutes: edit.travel_minutes,
                            link: edit.link.as_deref(),
                            accepts_tasks: edit.accepts_tasks,
                            counts_capacity: edit.counts_capacity,
                            anchored: edit.anchored,
                            min_minutes: edit.min_minutes,
                            task_filter: edit.task_filter.as_deref(),
                            until: edit.until.as_deref(),
                            colour: edit.colour.as_deref(),
                            hours: edit.hours.as_deref(),
                            emoji: edit.emoji.as_deref(),
                            fields: edit.fields.as_deref(),
                        },
                        &now,
                    )?;
                    edit::change_series(&snapshot, before, after)
                }
                BlockScope::Occurrence { date } => {
                    if edit.repeat.is_some() {
                        return Err(LumennaError::new(
                            "one day of a block cannot repeat differently; change every \
                             occurrence to change how it repeats",
                        ));
                    }
                    // An exception holds the time, length, title, kind, flags, place, travel and
                    // link; the rest belongs to the series.
                    if edit.notes.is_some()
                        || edit.days.is_some()
                        || edit.day_minutes.is_some()
                        || edit.min_minutes.is_some()
                        || edit.task_filter.is_some()
                        || edit.until.is_some()
                        || edit.colour.is_some()
                        || edit.hours.is_some()
                        || edit.emoji.is_some()
                        || edit.fields.is_some()
                    {
                        return Err(LumennaError::new(
                            "notes, how many days it lasts, a task filter, a shortest length, a last day, a colour, an \
                             emoji, its hours and your own fields belong to every occurrence; change every occurrence to change them",
                        ));
                    }
                    if before.days.is_some() && (start.is_some() || edit.minutes.is_some() || edit.travel_minutes.is_some()) {
                        return Err(LumennaError::new(
                            "one day of a block with no time of day cannot have one; change every occurrence to give it a time",
                        ));
                    }
                    let day = resolve::date(Some(&date), &now, repaired(store).settings.week_start)?;
                    // Overrides already written for that day are kept unless replaced here.
                    let earlier = crate::day::changed(&snapshot, series_id, day);
                    // Flags start from the kind chosen now, else what the day already had, else
                    // the series', and take any flag set here.
                    let base = kind.map(BlockKind::default_flags).or(earlier.flags);
                    let flags = if edit.accepts_tasks.is_some() || edit.counts_capacity.is_some() || edit.anchored.is_some() {
                        let mut flags = base.unwrap_or(before.flags);
                        if let Some(value) = edit.accepts_tasks {
                            flags.accepts_tasks = value;
                        }
                        if let Some(value) = edit.counts_capacity {
                            flags.counts_capacity = value;
                        }
                        if let Some(value) = edit.anchored {
                            flags.anchored = value;
                        }
                        Some(flags)
                    } else {
                        base
                    };
                    let action = ExceptionAction::Modified(DayChange {
                        start_time: start.or(earlier.start_time),
                        duration_mins: match edit.minutes {
                            Some(minutes) => Some(length(minutes, earlier.duration_mins.unwrap_or(before.duration_mins))?),
                            None => earlier.duration_mins,
                        },
                        title: edit.title.or(earlier.title),
                        kind: kind.or(earlier.kind),
                        flags,
                        // Empty and none for that day are said, over what every other day has.
                        location: edit.location.map(|given| outside::place(&given).unwrap_or_default()).or(earlier.location),
                        travel_mins: edit.travel_minutes.map(travel).transpose()?.or(earlier.travel_mins),
                        link: match edit.link {
                            Some(given) => Some(link(&given)?.unwrap_or_default()),
                            None => earlier.link,
                        },
                    });
                    edit::except_occurrence(&snapshot, series_id, day, action)?
                }
            };
            let mut said = record_or(store, &change, "nothing changed")?;
            said.notices.extend(moved.map(|first| starts_on(first, now.date())));
            Ok(said)
        })
    }

    /// Which occurrences a change to block `id` is for, where the person says so with a day or
    /// with "every one" rather than being asked, as on a command line: one day's when `date`
    /// is given, every one's when `every` is set, and with neither, every one's only for a
    /// block that happens once. `how` is how this client says the two, for the refusal.
    ///
    /// # Errors
    ///
    /// If no block matches `id`, or it repeats and neither was said: which occurrences a
    /// change means is never guessed.
    pub fn block_scope(&self, id: &str, date: Option<String>, every: bool, how: &str) -> Result<BlockScope> {
        if let Some(date) = date {
            return Ok(BlockScope::Occurrence { date });
        }
        if !every && self.show_block(id)?.repeats {
            return Err(LumennaError::new(format!(
                "that block repeats; say which day to change, or that every occurrence changes ({how})"
            )));
        }
        Ok(BlockScope::Series)
    }

    /// Holds a block to one place's time zone, by its name, or lets it float with `None`:
    /// every occurrence, since a zone is the series'.
    ///
    /// # Errors
    ///
    /// If no block matches `id`, or this device does not know the zone.
    pub fn set_block_zone(&self, id: &str, zone: Option<String>) -> Result<Change> {
        let zone = crate::tasks::zone_named(zone)?;
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let series_id = resolve::series_id(&snapshot, id)?;
            let before = snapshot.series.get(&series_id).ok_or(EditError::NotFound { kind: "block" })?.clone();
            let mut after = before.clone();
            after.timezone = zone;
            let change = edit::update_series(before, after);
            record_or(store, &change, "it is already in that zone")
        })
    }

    /// Cancels one occurrence of a repeating block, leaving every other day alone.
    ///
    /// # Errors
    ///
    /// If no block matches `id`, it does not happen that day, or it happens only once —
    /// which is deleting it.
    pub fn cancel_occurrence(&self, id: &str, date: &str) -> Result<Change> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let series_id = resolve::series_id(&snapshot, id)?;
            let day = resolve::date(Some(date), &now, snapshot.settings.week_start)?;
            let change =
                edit::except_occurrence(&snapshot, series_id, day, ExceptionAction::Cancelled)?;
            record_or(store, &change, "that day is already cancelled")
        })
    }

    /// Puts one occurrence of a repeating block back as its series has it, undoing a
    /// cancellation or a change made to that day alone.
    ///
    /// # Errors
    ///
    /// If no block matches `id`.
    pub fn restore_occurrence(&self, id: &str, date: &str) -> Result<Change> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let series_id = resolve::series_id(&snapshot, id)?;
            let day = resolve::date(Some(date), &now, snapshot.settings.week_start)?;
            let change = edit::restore_occurrence(&snapshot, series_id, day)?;
            record_or(store, &change, "that day is already as the series has it")
        })
    }

    /// One block series: what an editor starts from.
    ///
    /// # Errors
    ///
    /// If no block matches `id`.
    pub fn show_block(&self, id: &str) -> Result<BlockShown> {
        self.told(|store| {
            store.load_all_years()?;
            crate::plan::block_shown(&repaired(store), id)
        })
    }

    /// Every block series, by when it starts.
    ///
    /// # Errors
    ///
    /// If a year's document cannot be loaded.
    pub fn list_blocks(&self) -> Result<Rows> {
        let today = ZonedDateTime::now().date();
        self.told(|store| {
            store.load_all_years()?;
            crate::plan::blocks(&repaired(store), today)
        })
    }

    /// Deletes a block series, every occurrence of it.
    ///
    /// # Errors
    ///
    /// If no block matches `id`.
    pub fn delete_block(&self, id: &str) -> Result<Change> {
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let change = edit::trash_series(&snapshot, resolve::series_id(&snapshot, id)?)?;
            record_or(store, &change, "that block is already in the trash")
        })
    }

    /// Copies a block, the copy starting as the original ends. Named by its series it is copied
    /// with every day still to come; of `date`, or named by one day (`<series>@<date>`), only that
    /// day, as a block of its own that happens once.
    ///
    /// # Errors
    ///
    /// If no block matches `id`, or it does not happen that day.
    pub fn duplicate_block(&self, id: &str, date: Option<String>) -> Result<Change> {
        let now = ZonedDateTime::now();
        let date = date.or_else(|| id.split_once('@').map(|(_, day)| day.to_owned()));
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let series = resolve::series_id(&snapshot, id)?;
            let change = match &date {
                Some(date) => {
                    let day = resolve::date(Some(date), &now, snapshot.settings.week_start)?;
                    let of = snapshot.series.get(&series).ok_or(EditError::NotFound { kind: "block" })?;
                    lumenna_core::copy::duplicate_day(&snapshot, of.reference(day), &now)?
                }
                None => lumenna_core::copy::duplicate_block(&snapshot, series, &now)?,
            };
            record(store, &change)
        })
    }

    /// Puts a task into a block for one sitting. `date` picks the day of a repeating
    /// block, today when absent; `minutes` is how long the sitting is meant to take.
    ///
    /// # Errors
    ///
    /// If the task or block cannot be found, or the block does not take tasks.
    pub fn assign(
        &self,
        task: &str,
        block: &str,
        date: Option<String>,
        minutes: Option<u32>,
    ) -> Result<Change> {
        if minutes == Some(0) {
            return Err(LumennaError::new("a sitting has to be planned for at least a minute"));
        }
        let now = ZonedDateTime::now();
        // An occurrence's own identifier, `<series>@<date>`, names its day — what `lum plan
        // friday` lists — so it is not quietly put into today's instead.
        let date = date.or_else(|| block.split_once('@').map(|(_, day)| day.to_owned()));
        self.told(|store| {
            let day = resolve::date(date.as_deref(), &now, repaired(store).settings.week_start)?;
            // Looking a block up by identifier cannot know which year to open, so it opens
            // them all rather than failing to find one that is on disk.
            store.load_all_years()?;
            let snapshot = repaired(store);

            let task_id = resolve::task_id(&snapshot, task)?;
            let series_id = resolve::series_id(&snapshot, block)?;
            let series =
                snapshot.series.get(&series_id).ok_or(EditError::NotFound { kind: "block" })?;

            let (block_ref, year) = series.place(day);
            // The day it starts here, as the day it is on is shown.
            let day = snapshot.block_starts(block_ref, now.time_zone()).map_or(day, |starts| starts.date());
            let change = edit::assign_task_with(&snapshot, task_id, block_ref, year, |sitting| sitting.planned_mins = minutes)?;
            let announcement = if snapshot.settings.verbosity == lumenna_core::model::Verbosity::Terse {
                format!("{} into {}", change.description, series.title)
            } else {
                format!("{} into {} on {day}", change.description, series.title)
            };
            // Before what it waits for: allowed, and said.
            let waits = snapshot.tasks.get(&task_id).map(|task| lumenna_records::waits::said(&snapshot, task, block_ref, &now)).unwrap_or_default();
            store.apply_recorded(&change)?;
            let mut said = Change::announced(announcement, &change);
            said.notices.extend(waits);
            Ok(said)
        })
    }

    /// Takes a task back out of a block.
    ///
    /// # Errors
    ///
    /// If no assignment matches `assignment`.
    pub fn unassign(&self, assignment: &str) -> Result<Change> {
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let id = resolve::assignment_id(&snapshot, assignment)?;
            let change = edit::unassign(&snapshot, id, assignment_year(&snapshot, id)?)?;
            record(store, &change)
        })
    }

    /// Skips a sitting not yet started, or plans a skipped one again with `skip` false.
    ///
    /// # Errors
    ///
    /// If no assignment matches `assignment`, or it has been worked on.
    pub fn skip_sitting(&self, assignment: &str, skip: bool) -> Result<Change> {
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let id = resolve::assignment_id(&snapshot, assignment)?;
            let change = edit::skip_sitting(&snapshot, id, assignment_year(&snapshot, id)?, skip)?;
            record_or(store, &change, if skip { "it is already skipped" } else { "it is already planned" })
        })
    }

    /// Moves a sitting one place up or down among its block's.
    ///
    /// # Errors
    ///
    /// If no assignment matches `assignment`.
    pub fn reorder_sitting(&self, assignment: &str, direction: Direction) -> Result<Change> {
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let id = resolve::assignment_id(&snapshot, assignment)?;
            let block = snapshot.assignments[&id].block_ref;
            let siblings: Vec<(AssignmentId, lumenna_core::order::OrderKey)> = snapshot
                .assignments
                .values()
                .filter(|a| a.block_ref == block)
                .map(|a| (a.id, a.order.clone()))
                .collect();
            let Some(order) = crate::organise::moved(&siblings, id, direction)? else {
                return Ok(Change::unchanged(crate::organise::edge(direction)));
            };
            let change = edit::reorder_sitting(&snapshot, id, assignment_year(&snapshot, id)?, order, direction == Direction::Up)?;
            record(store, &change)
        })
    }

    /// Sets how long a sitting is meant to take, or clears it with `None`. What was
    /// logged is left alone.
    ///
    /// # Errors
    ///
    /// If no assignment matches `assignment`, or `minutes` is zero.
    pub fn plan_minutes(&self, assignment: &str, minutes: Option<u32>) -> Result<Change> {
        if minutes == Some(0) {
            return Err(LumennaError::new("a sitting has to be planned for at least a minute"));
        }
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let id = resolve::assignment_id(&snapshot, assignment)?;
            let change =
                edit::plan_minutes(&snapshot, id, assignment_year(&snapshot, id)?, minutes)?;
            record_or(store, &change, "that is already the plan")
        })
    }

    /// Starts the timer on a sitting.
    ///
    /// # Errors
    ///
    /// If no assignment matches `assignment`.
    pub fn start_timer(&self, assignment: &str) -> Result<Change> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let id = resolve::assignment_id(&snapshot, assignment)?;
            let change =
                edit::start_timer(&snapshot, id, assignment_year(&snapshot, id)?, &now)?;
            if change.is_empty() {
                return Ok(Change::unchanged("that timer is already running"));
            }
            let resumed = snapshot.assignments[&id].status == AssignmentStatus::InProgress;
            store.apply_recorded(&change)?;
            Ok(Change::announced(if resumed { "Resumed timer" } else { "Started timer" }, &change))
        })
    }

    /// Pauses the timer: the time so far is kept and the sitting stays in progress, to be
    /// resumed with [`start_timer`](Self::start_timer) or ended with
    /// [`stop_timer`](Self::stop_timer).
    ///
    /// # Errors
    ///
    /// If no assignment matches `assignment`.
    pub fn pause_timer(&self, assignment: &str) -> Result<Timer> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let id = resolve::assignment_id(&snapshot, assignment)?;
            let year = assignment_year(&snapshot, id)?;
            let cap = edit::timer_cap(&snapshot, snapshot.assignments[&id].block_ref);
            let (change, elapsed) = edit::pause_timer(&snapshot, id, year, cap, &now)?;
            let timer = Timer {
                announcement: change.description.clone(),
                notices: Vec::new(),
                changed: !change.is_empty(),
                assignment: id.to_string(),
                minutes: elapsed.mins,
                capped: elapsed.capped,
                running: false,
                planned_mins: None,
                left_secs: None,
                runs_out_at: None,
            };
            if change.is_empty() {
                return Ok(Timer {
                    announcement: format!(
                        "that timer is not running; {} logged",
                        count_line(elapsed.mins as usize, "minute")
                    ),
                    ..timer
                });
            }
            store.apply_recorded(&change)?;
            Ok(if elapsed.capped {
                timer.note(capped_words(elapsed.mins))
            } else {
                timer
            })
        })
    }

    /// Stops the timer and logs the minutes — or, with `minutes`, records that figure as the
    /// whole of the sitting instead, which is how time is logged without a timer and how a
    /// capped figure is put right.
    ///
    /// A timer that ran past the end of its block is capped at the block's length and says
    /// so: a truncated figure is not a fact.
    ///
    /// # Errors
    ///
    /// If no assignment matches `assignment`.
    pub fn stop_timer(&self, assignment: &str, minutes: Option<u32>) -> Result<Timer> {
        self.stop_timer_answering(assignment, minutes, &[])
    }

    /// [`stop_timer`](Self::stop_timer), answering the reminders `acks` acknowledges in the same
    /// change: one that is not running any more is still answered.
    pub(crate) fn stop_timer_answering(&self, assignment: &str, minutes: Option<u32>, acks: &[ReminderAck]) -> Result<Timer> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let id = resolve::assignment_id(&snapshot, assignment)?;
            let year = assignment_year(&snapshot, id)?;
            let timer = |announcement: String, changed: bool, minutes: u32, capped: bool| Timer {
                announcement,
                notices: Vec::new(),
                changed,
                assignment: id.to_string(),
                minutes,
                capped,
                running: false,
                planned_mins: None,
                left_secs: None,
                runs_out_at: None,
            };

            if let Some(minutes) = minutes {
                let change = edit::log_minutes(&snapshot, id, year, minutes)?;
                if change.is_empty() {
                    return Ok(timer(
                        format!("{} {} already logged", minutes_words(minutes), if minutes == 1 { "was" } else { "were" }),
                        false,
                        minutes,
                        false,
                    ));
                }
                store.apply_recorded(&change)?;
                return Ok(timer(change.description, true, minutes, false));
            }

            let cap = edit::timer_cap(&snapshot, snapshot.assignments[&id].block_ref);

            let (change, elapsed) = edit::stop_timer(&snapshot, id, year, cap, &now)?;
            let stopped = !change.is_empty();
            store.apply_recorded(&crate::reminders::answering(&snapshot, change, acks))?;
            if !stopped {
                return Ok(timer(
                    format!(
                        "that timer is not running; {} logged",
                        count_line(elapsed.mins as usize, "minute")
                    ),
                    false,
                    elapsed.mins,
                    elapsed.capped,
                ));
            }

            let stopped =
                timer(format!("Logged {}", minutes_words(elapsed.mins)), true, elapsed.mins, elapsed.capped);
            Ok(if elapsed.capped {
                // Recorded so the sitting is not lost, and said so that it can be replaced
                // with the real figure.
                stopped.note(capped_words(elapsed.mins))
            } else {
                stopped
            })
        })
    }
}

/// `minutes` as the length a person gives a block, or why it cannot be one ([`BlockSeries::length`]).
pub(crate) fn set_length(minutes: u32) -> Result<u32> {
    BlockSeries::length(minutes).map_err(|e| LumennaError::new(e.to_string()))
}

/// What a length given to a block with no time of day is refused with.
const NO_LENGTH: &str = "a block that lasts all day has no length in minutes; give it a start time too, or how much of each day is for it";

/// `given` as minutes it takes to get somewhere, at most a day.
fn travel(given: u32) -> Result<u32> {
    if given > BlockSeries::LONGEST_MINS {
        return Err(LumennaError::new("the time to get there cannot be more than a day"));
    }
    Ok(given)
}

/// `given` as a link a block can open, or none.
fn link(given: &str) -> Result<Option<String>> {
    outside::link(given).map_err(LumennaError::new)
}

/// What a block can be given beyond its time, length, kind and repetition.
struct Extras<'a> {
    notes: Option<&'a str>,
    notes_from: Option<&'a str>,
    days: Option<u32>,
    day_minutes: Option<u32>,
    location: Option<&'a str>,
    travel_minutes: Option<u32>,
    link: Option<&'a str>,
    accepts_tasks: Option<bool>,
    counts_capacity: Option<bool>,
    anchored: Option<bool>,
    min_minutes: Option<u32>,
    task_filter: Option<&'a str>,
    until: Option<&'a str>,
    colour: Option<&'a str>,
    hours: Option<&'a str>,
    emoji: Option<&'a str>,
    fields: Option<&'a [String]>,
}

/// Sets what `extras` gives on `series`, after its kind, so a flag given here overrides the
/// kind's default rather than being reset by it.
fn apply_extras(snapshot: &Snapshot, series: &mut BlockSeries, extras: &Extras<'_>, now: &ZonedDateTime) -> Result<()> {
    if let Some(notes) = extras.notes {
        series.notes = crate::tasks::notes_over(extras.notes_from, notes.to_owned(), &series.notes);
    }
    if let Some(days) = extras.days {
        if days > BlockSeries::LONGEST_DAYS {
            return Err(LumennaError::new(format!("a block cannot last more than {} days", BlockSeries::LONGEST_DAYS)));
        }
        series.days = (days > 0).then_some(days);
    }
    if let Some(minutes) = extras.day_minutes {
        if minutes > BlockSeries::LONGEST_MINS {
            return Err(LumennaError::new("the time for it each day cannot be more than a day"));
        }
        series.day_mins = (minutes > 0).then_some(minutes);
    }
    if let Some(given) = extras.location {
        series.location = outside::place(given);
    }
    if let Some(minutes) = extras.travel_minutes {
        series.travel_mins = Some(travel(minutes)?).filter(|minutes| *minutes > 0);
    }
    if let Some(given) = extras.link {
        series.link = link(given)?;
    }
    if let Some(value) = extras.accepts_tasks {
        series.flags.accepts_tasks = value;
    }
    if let Some(value) = extras.counts_capacity {
        series.flags.counts_capacity = value;
    }
    if let Some(value) = extras.anchored {
        series.flags.anchored = value;
    }
    if let Some(minutes) = extras.min_minutes {
        if minutes > series.duration_mins {
            return Err(LumennaError::new(format!(
                "a block of {} cannot be kept to at least {}",
                duration(series.duration_mins),
                duration(minutes)
            )));
        }
        series.min_duration_mins = (minutes > 0).then_some(minutes);
    }
    if let Some(filter) = extras.task_filter.map(str::trim) {
        series.task_filter = if filter.is_empty() {
            None
        } else {
            // Read now, so a filter that means nothing is said when it is set rather than
            // when it is first used.
            resolve::query(snapshot, filter)?;
            Some(filter.to_owned())
        };
    }
    if let Some(until) = extras.until.map(str::trim) {
        if until.eq_ignore_ascii_case("none") {
            if series.is_recurring() {
                series.end_date = None;
            }
        } else {
            if !series.is_recurring() {
                return Err(LumennaError::new(
                    "a block that happens once has no last day; make it repeat first",
                ));
            }
            let day = resolve::date(Some(until), now, snapshot.settings.week_start)?;
            if day < series.start_date {
                return Err(LumennaError::new(format!(
                    "it would end on {day}, before it starts on {}",
                    series.start_date
                )));
            }
            series.end_date = Some(day);
        }
    }
    if let Some(colour) = extras.colour {
        series.color = lumenna_records::colours::colour_named(colour)?;
    }
    if let Some(hours) = extras.hours {
        series.hours = resolve::hours(hours)?;
    }
    if let Some(emoji) = extras.emoji {
        series.emoji = lumenna_records::colours::emoji_given(emoji)?;
    }
    if let Some(fields) = extras.fields {
        series.custom = lumenna_records::custom::given(snapshot, &series.custom, fields)?;
    }
    Ok(())
}



/// A repetition phrase — `every weekday` — as an RFC 5545 rule.
/// A block's repetition as a rule. A block has no completion to count from, so `every!` is
/// refused rather than quietly read as `every`.
fn repetition(phrase: &str) -> Result<String> {
    let (spec, from_completion) = resolve::repetition(phrase)?;
    if from_completion {
        return Err(LumennaError::new(
            "a block repeats on the calendar; 'every!' is for tasks that count from when \
             they are finished",
        ));
    }
    Ok(spec.to_rrule())
}







/// Said with a figure held to its block's length, which is not a fact.
pub(crate) fn capped_words(mins: u32) -> String {
    format!("that timer ran past the end of its block, so it was capped at {}; if that is wrong, log the real figure in its place", minutes_words(mins))
}

/// Which `blocks-<year>` document an assignment lives in.
///
/// A one-off block's assignment names no date, so its year is its series' — and a series
/// this device has not loaded gives no answer. Guessing would write the edit into a document
/// for the wrong year, holding a fragment of the record, so it is an error instead.
pub(crate) fn assignment_year(snapshot: &Snapshot, id: AssignmentId) -> Result<i16> {
    snapshot
        .assignments
        .get(&id)
        .and_then(|assignment| {
            lumenna_store::doc::assignment_year(
                assignment,
                snapshot.series.get(&assignment.block_ref.series_id()),
            )
        })
        .ok_or_else(|| {
            LumennaError::new(
                "that assignment's block is not in this store, so there is no telling which \
                 year it belongs to",
            )
        })
}

/// What is said of a repeating block whose first day was not one it repeats on: an anchor
/// that does not match the rule is not an occurrence (RFC 5545), so it starts on the first that
/// is.
fn starts_on(first: jiff::civil::Date, today: jiff::civil::Date) -> String {
    format!("It starts {}, the first day it repeats on.", lumenna_records::words::on_day(first, today).replace("later today", "today"))
}
