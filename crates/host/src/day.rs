//! Changing the day as it goes: ending the block under way now or giving it longer, ending
//! the day or clearing the rest of it, and carrying the rest of a sitting forward. Each is the
//! person's own decision, so none is a proposal; each is one change, which one undo takes back.


use jiff::ZonedDateTime;
use lumenna_core::edit::{self, Edit};
use lumenna_core::id::SeriesId;
use lumenna_core::lived::Span;
use lumenna_core::model::{DayChange, ExceptionAction};
use lumenna_core::snapshot::Snapshot;

use crate::error::{LumennaError, Result};
use crate::types::{Announced, Change};
use crate::words::count_line;
use crate::{Lumenna, repaired, resolve};

pub use lumenna_records::day::{EXTEND_MINS, carries, day_actions};




/// The edit that makes one day of a block `minutes` long: an exception for a repeating one,
/// keeping what the day already changed; the block itself for one that happens once. What ends a
/// block is as long as it ran, however long; what the person gives it is checked first
/// ([`crate::planning::set_length`]).
fn length_edit(snapshot: &Snapshot, series: SeriesId, day: jiff::civil::Date, minutes: u32) -> Result<Edit> {
    let block = snapshot.series.get(&series).ok_or_else(|| LumennaError::new("that block is not here"))?;
    if !block.is_recurring() {
        let mut after = block.clone();
        after.duration_mins = minutes;
        return Ok(edit::update_series(block.clone(), after));
    }
    let action = ExceptionAction::Modified(DayChange { duration_mins: Some(minutes), ..changed(snapshot, series, day) });
    Ok(edit::except_occurrence(snapshot, series, day, action)?)
}

/// What `day` of a repeating block already has apart from the rest: nothing where it is as the
/// series has it, or cancelled. What a further change to that day is made over.
pub(crate) fn changed(snapshot: &Snapshot, series: SeriesId, day: jiff::civil::Date) -> DayChange {
    snapshot.exceptions.get(&(series, day)).and_then(lumenna_core::model::BlockException::change).cloned().unwrap_or_default()
}

/// The occurrence a block's identifier names: that day's of it, or, naming no day, today's, the
/// one under way before one still to come.
fn occurrence_named(snapshot: &Snapshot, series: SeriesId, id: &str, now: &ZonedDateTime) -> Result<Span> {
    let not_there = || LumennaError::new("that block does not happen that day");
    let Some(date) = day_named(id)? else {
        let mut today = snapshot.lived(now.date(), now);
        today.retain(|span| span.occurrence.series_id == series);
        let at = today.iter().position(|span| span.holds(now.timestamp())).unwrap_or(0);
        return if today.is_empty() { Err(not_there()) } else { Ok(today.swap_remove(at)) };
    };
    let occurrence = snapshot.day(date).into_iter().find(|o| o.series_id == series).ok_or_else(not_there)?;
    if occurrence.days.is_some() {
        return Err(LumennaError::new("that block has no time of day to end or run longer than"));
    }
    let (starts, ends) = snapshot.span(&occurrence, now.time_zone());
    Ok(Span { block: snapshot.occurrence_ref(&occurrence), occurrence, starts, ends })
}

/// The day a block's identifier names, `<series>@<date>`: none for a series alone.
fn day_named(id: &str) -> Result<Option<jiff::civil::Date>> {
    id.split_once('@').map(|(_, day)| day.trim().parse().map_err(|_| LumennaError::new(format!("'{day}' is not a day")))).transpose()
}

/// How long a block under way has run, a minute at least.
fn ran(span: &Span, now: &ZonedDateTime) -> u32 {
    u32::try_from(now.timestamp().duration_since(span.starts).as_mins().max(1)).unwrap_or(1)
}

fn merged(description: String, edits: Vec<Edit>) -> Edit {
    Edit { description, changes: edits.into_iter().flat_map(|e| e.changes).collect() }
}

impl Lumenna {
    /// Ends the block under way now (`<series>@<date>`): that day of it is as long as it has
    /// run, a minute at least.
    ///
    /// # Errors
    ///
    /// If the block is not under way: not begun, or on a day gone.
    pub fn end_block_now(&self, id: &str) -> Result<Change> {
        let now = ZonedDateTime::now();
        let not_under_way = || LumennaError::new("that block is not under way");
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let series = resolve::series_id(&snapshot, id)?;
            let span = occurrence_named(&snapshot, series, id, &now)?;
            let ended = span.ends <= now.timestamp();
            if span.starts > now.timestamp() || (ended && span.day(now.time_zone()) != now.date()) {
                return Err(not_under_way());
            }
            let ran = ran(&span, &now);
            if ended || ran >= span.occurrence.duration_mins {
                return Ok(Change::unchanged("it has already ended"));
            }
            let change = length_edit(&snapshot, series, span.occurrence.date, ran)?;
            let title = snapshot.series.get(&series).map(|s| s.title.clone()).unwrap_or_default();
            let change = Edit { description: format!("Ended {title}"), ..change };
            store.apply_recorded(&change)?;
            Ok(Change::of(&change))
        })
    }

    /// Gives a block (`<series>@<date>`, today's where no day is named) `minutes` more on that
    /// day alone.
    ///
    /// # Errors
    ///
    /// If the block does not happen that day, or would last longer than a block may.
    pub fn extend_block(&self, id: &str, minutes: u32) -> Result<Change> {
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let series = resolve::series_id(&snapshot, id)?;
            let occurrence = occurrence_named(&snapshot, series, id, &ZonedDateTime::now())?.occurrence;
            let length = crate::planning::set_length(occurrence.duration_mins.saturating_add(minutes))?;
            let change = length_edit(&snapshot, series, occurrence.date, length)?;
            let title = snapshot.series.get(&series).map(|s| s.title.clone()).unwrap_or_default();
            let change = Edit { description: format!("Gave {title} {} more", crate::words::duration(minutes)), ..change };
            store.apply_recorded(&change)?;
            Ok(Change::of(&change))
        })
    }

    /// Clears what is left of today: each block still to come is cancelled for today if it
    /// repeats, or goes to the trash if it happens once. With `end_current`, the block under
    /// way ends now too, or, where only its source can end it, the notices say so. One change,
    /// which one undo takes back.
    ///
    /// # Errors
    ///
    /// If the store cannot be read, or all that is left is a block only its source can end.
    pub fn end_day(&self, end_current: bool) -> Result<Change> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let mut edits = Vec::new();
            let mut ended = None;
            let mut kept = None;
            let mut cleared = 0;
            for span in snapshot.lived(now.date(), &now) {
                let Some(series) = snapshot.series.get(&span.occurrence.series_id) else { continue };
                let day = span.occurrence.date;
                if span.starts > now.timestamp() {
                    edits.push(if series.is_recurring() {
                        edit::except_occurrence(&snapshot, series.id, day, ExceptionAction::Cancelled)?
                    } else {
                        edit::trash_series(&snapshot, series.id)?
                    });
                    cleared += 1;
                } else if span.holds(now.timestamp()) && end_current {
                    let end = length_edit(&snapshot, series.id, day, ran(&span, &now))?;
                    // One whose length its source sets takes nothing else of the day with it.
                    match lumenna_core::external::refused(&end, |id| snapshot.series.get(&id).cloned()) {
                        Some(refused) => kept = Some(refused),
                        None => {
                            edits.push(end);
                            ended = Some(series.title.clone());
                        }
                    }
                }
            }
            let rest = match cleared {
                0 => String::new(),
                n => format!("cleared {}", count_line(n, "block")),
            };
            let description = match (ended, rest.is_empty()) {
                (None, true) => return kept.map_or_else(|| Ok(Change::unchanged("nothing is left of the day")), |refused| Err(refused.into())),
                (Some(title), true) => format!("Ended {title}"),
                (Some(title), false) => format!("Ended {title} and {rest}"),
                (None, false) => crate::words::capitalised(&rest),
            };
            let change = merged(description, edits);
            store.apply_recorded(&change)?;
            let said = Change::of(&change);
            Ok(match kept {
                Some(refused) => said.note(refused.to_string()),
                None => said,
            })
        })
    }

    /// Puts the rest of a sitting's planned time in `block` (`<series>@<date>`), the old
    /// sitting marked as moved on. One change.
    ///
    /// # Errors
    ///
    /// If either cannot be found, or nothing is left to carry.
    pub fn carry_forward(&self, assignment: &str, block: &str) -> Result<Change> {
        let now = ZonedDateTime::now();
        self.told(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let id = resolve::assignment_id(&snapshot, assignment)?;
            let sitting = snapshot.assignments.get(&id).ok_or_else(|| LumennaError::new("that sitting is not here"))?.clone();
            let had = edit::time_had(&snapshot, &sitting, now.timestamp());
            let left = sitting.planned_mins.unwrap_or(0).saturating_sub(had.mins);
            if left == 0 {
                return Err(LumennaError::new("nothing is left of it to carry"));
            }
            let year = lumenna_store::doc::assignment_year(&sitting, snapshot.series.get(&sitting.block_ref.series_id()))
                .ok_or_else(|| LumennaError::new("that sitting's block is not in this store"))?;
            let series_id = resolve::series_id(&snapshot, block)?;
            let series = snapshot.series.get(&series_id).ok_or_else(|| LumennaError::new("that block is not here"))?;
            let day: jiff::civil::Date = block
                .split_once('@')
                .and_then(|(_, d)| d.parse().ok())
                .unwrap_or(series.start_date);
            let (target, target_year) = series.place(day);
            let assign = edit::assign_task_with(&snapshot, sitting.task_id, target, target_year, |new| new.planned_mins = Some(left))?;
            let title = snapshot.tasks.get(&sitting.task_id).map(|t| t.title.clone()).unwrap_or_default();
            // Terse leaves out how long is left, which the carry offer said already.
            let said = if snapshot.settings.verbosity == lumenna_core::model::Verbosity::Terse {
                format!("Carried {title} to {}", series.title)
            } else {
                format!("Carried the remaining {} of {title} to {}", crate::words::duration(left), series.title)
            };
            let change = merged(
                said,
                vec![assign, edit::defer_sitting(&snapshot, id, year, &now)?],
            );
            store.apply_recorded(&change)?;
            let carried = Change::of(&change);
            Ok(if had.capped { carried.note(crate::planning::capped_words(had.mins)) } else { carried })
        })
    }
}
