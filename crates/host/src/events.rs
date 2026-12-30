//! Taking in a calendar's file (`lumenna_import::Events`): one event another person sent, or as many
//! as it holds. Each is the person's to change, and to undo; one sent again after a change updates what
//! the first made, by its `UID` ([`lumenna_core::external`]).

use std::collections::{BTreeMap, BTreeSet};

use jiff::ZonedDateTime;
use jiff::civil::Date;
use lumenna_core::edit::{Change, Edit, except_occurrence};
use lumenna_core::external::{Fetched, Source, Told, called_off, series_id, take_in_days};
use lumenna_core::id::SeriesId;
use lumenna_core::model::{BlockSeries, ExceptionAction, ExternalProvider};
use lumenna_core::remind::{instant, zone_of};
use lumenna_core::snapshot::Snapshot;
use lumenna_import::{EventOdd, Events, apart_of};
use lumenna_records::proposals::TimeStyle;
use lumenna_store::Store;

use crate::error::Result;
use crate::types::{Announced, ImportDone};
use crate::words::{count_line, to_u32};
use crate::{Question, repaired};

/// What every file is known by as a source: an event is one event whichever file it came in.
fn source() -> Source {
    Source { provider: ExternalProvider::IcsUrl, id: "file".to_owned(), read_only: false }
}

/// What taking a file in does, nothing written yet.
pub(crate) struct Taking {
    pub edit: Edit,
    made: Vec<BlockSeries>,
    changed: Vec<BlockSeries>,
    off: Vec<BlockSeries>,
    /// Each day of a repeating event that changes by itself: as it will be, or as it was where it is
    /// called off.
    /// The first [`FEW`] of them alone, since a block's notes may be long and its days thousands.
    days: Vec<(BlockSeries, bool)>,
    day_count: usize,
    unchanged: usize,
    skipped: usize,
    notices: Vec<String>,
}

impl Taking {
    /// Reads what `events`, out of the file `called`, does to `store` as it stands.
    pub(crate) fn of(store: &mut Store, called: &str, events: &Events, now: &ZonedDateTime) -> Result<Self> {
        let snapshot = repaired(store);
        let mut blocks = Vec::new();
        let (mut own, mut nowhere, mut elsewhere, mut noted) = (Vec::new(), 0, 0, 0);
        // Days made blocks of their own before, by the event each is of: one the event no longer has
        // so goes with it.
        let mut apart: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for held in snapshot.series.values().filter(|series| series.deleted_at.is_none()).filter_map(|series| series.external.as_ref()) {
            if let Some(uid) = apart_of(&held.external_id).filter(|_| held.source == source().id) {
                apart.entry(uid).or_default().insert(&held.external_id);
            }
        }
        let mut left: BTreeSet<&str> = BTreeSet::new();
        for uid in events.blocks.iter().map(|told| &told.external_id).chain(&events.cancelled) {
            left.extend(apart.get(uid.as_str()).into_iter().flatten().copied());
        }
        for told in &events.blocks {
            match own_block(&snapshot, &told.external_id) {
                Some(block) => own.push(block.title.clone()),
                None => blocks.push(told.clone()),
            }
        }
        let mut days: BTreeMap<SeriesId, BTreeMap<Date, ExceptionAction>> = BTreeMap::new();
        for day in &events.days {
            let series = snapshot.series.get(&series_id(ExternalProvider::IcsUrl, &day.uid)).filter(|s| s.deleted_at.is_none() && s.is_recurring());
            let was_apart = apart.get(day.uid.as_str()).and_then(|held| held.get(day.id(series).as_str())).copied();
            if series.is_some_and(|series| series.external.as_ref().is_none_or(|held| held.source != source().id)) {
                elsewhere += 1;
            } else if let Some(series) = series {
                let (date, action, moved) = day.of(series);
                // One its rule never reaches is no day of it.
                if except_occurrence(&snapshot, series.id, date, action.clone()).is_ok() {
                    days.entry(series.id).or_default().insert(date, action);
                } else {
                    nowhere += 1;
                }
                noted += usize::from(moved.is_none() && day.has_own_notes(series));
                left.extend(was_apart);
                blocks.extend(moved);
            } else if own_block(&snapshot, &day.uid).is_some() {
                own.extend(own_block(&snapshot, &day.uid).map(|block| block.title.clone()));
            } else {
                match day.alone() {
                    Some(alone) => blocks.push(alone),
                    None if was_apart.is_some() => left.extend(was_apart),
                    None => nowhere += 1,
                }
            }
        }

        let timestamp = lumenna_core::time::truncate(now.timestamp());
        let fetched = Fetched { source: source(), projects: Vec::new(), sections: Vec::new(), tasks: Vec::new(), blocks, whole: None };
        let mut edit = store.taking_in(&fetched, timestamp)?;
        let mut as_they_were = 0;
        for (series, days) in &days {
            let change = take_in_days(&snapshot, &snapshot.series[series], days, timestamp);
            as_they_were += usize::from(change.is_empty());
            edit.changes.extend(change.changes);
        }
        let mut off = Vec::new();
        for uid in &events.cancelled {
            let called_off = called_off(&snapshot, &source(), uid, timestamp);
            if called_off.is_empty() {
                nowhere += 1;
            }
            off.extend(called_off.changes.iter().filter_map(|change| match change {
                Change::Series(change) => change.before.clone(),
                _ => None,
            }));
            edit.changes.extend(called_off.changes);
        }
        for told in &fetched.blocks {
            left.remove(told.external_id.as_str());
        }
        let mut gone = Vec::new();
        for id in left {
            let called_off = called_off(&snapshot, &source(), id, timestamp);
            gone.extend(called_off.changes.iter().filter_map(|change| if let Change::Series(change) = change { change.before.clone() } else { None }));
            edit.changes.extend(called_off.changes);
        }

        let mut taking = Self { edit, made: Vec::new(), changed: Vec::new(), off, days: Vec::new(), day_count: 0, unchanged: as_they_were, skipped: 0, notices: Vec::new() };
        taking.tell(store, &snapshot, &fetched.blocks, elsewhere);
        if taking.made.is_empty() && taking.changed.is_empty() && taking.off.is_empty() {
            if gone.is_empty() && !taking.edit.is_empty() {
                // Only what the file last said would be noted, of what is here as it says already.
                taking.edit = Edit::nothing();
                taking.unchanged += 1;
            }
            taking.off = gone;
        } else if !gone.is_empty() {
            let days = count_line(gone.len(), "day");
            taking.notices.push(format!("{days} of it that had a block of {} on another day {} too", if gone.len() == 1 { "its own" } else { "their own" }, if gone.len() == 1 { "goes" } else { "go" }));
        }
        if noted > 0 {
            taking.notices.push(EventOdd::Notes.words(noted));
        }
        taking.notices.extend(own.into_iter().map(|title| format!("{title} is a block of your own, and is as it was")));
        if nowhere > 0 {
            taking.notices.push(format!("{} that {}", count_line(nowhere, "event"), if nowhere == 1 { "has been called off is not here" } else { "have been called off are not here" }));
        }
        taking.notices.extend(events.odd.iter().map(|(odd, count)| odd.words(*count)));
        taking.edit.description = taking.said(called);
        Ok(taking)
    }

    /// Counts what becomes of each of `blocks`, `elsewhere` days being another calendar's already.
    fn tell(&mut self, store: &Store, snapshot: &Snapshot, blocks: &[Told<BlockSeries>], mut elsewhere: usize) {
        let mut touched: BTreeSet<SeriesId> = BTreeSet::new();
        let mut will_be: BTreeMap<SeriesId, &BlockSeries> = BTreeMap::new();
        for change in &self.edit.changes {
            if let Change::Series(change) = change {
                will_be.extend(change.after.as_ref().map(|after| (after.id, after)));
            }
        }
        for change in &self.edit.changes {
            match change {
                Change::Series(change) => match (&change.before, &change.after) {
                    (None, Some(made)) => self.made.push(made.clone()),
                    (Some(before), Some(after)) if after.deleted_at.is_none() && !noted_alone(before, after) && touched.insert(after.id) => self.changed.push(after.clone()),
                    _ => {}
                },
                Change::Exception(change) => {
                    let Some(day) = change.after.as_ref().or(change.before.as_ref()) else { continue };
                    let Some(series) = snapshot.series.get(&day.series_id) else { continue };
                    if touched.insert(series.id) {
                        self.changed.push(series.clone());
                    }
                    self.day_count += 1;
                    if self.day_count > FEW {
                        continue;
                    }
                    let now = change.after.as_ref().map(|after| &after.action);
                    // As the file leaves its block, where it changes that too.
                    let series = will_be.get(&series.id).copied().unwrap_or(series);
                    self.days.push((on_day(series, day.original_date, now), matches!(now, Some(ExceptionAction::Cancelled))));
                }
                _ => {}
            }
        }
        let erased = store.erased();
        let (mut trashed, mut gone) = (0, 0);
        let ids: BTreeSet<SeriesId> = blocks.iter().map(|told| series_id(ExternalProvider::IcsUrl, &told.external_id)).collect();
        let done: BTreeSet<SeriesId> = self.made.iter().chain(&self.changed).map(|series| series.id).collect();
        for id in ids.difference(&done) {
            match snapshot.series.get(id) {
                Some(held) if held.deleted_at.is_some() => trashed += 1,
                Some(held) if held.external.as_ref().is_some_and(|external| external.source != source().id) => elsewhere += 1,
                Some(_) => self.unchanged += 1,
                None if erased.contains(&format!("series/{id}")) => gone += 1,
                None => {}
            }
        }
        self.skipped = trashed + gone + elsewhere;
        let events = |count: usize, one: &str, more: &str| format!("{} {}", count_line(count, "event"), if count == 1 { one } else { more });
        if trashed > 0 {
            self.notices.push(events(trashed, "is in the trash here, and stays there", "are in the trash here, and stay there"));
        }
        if gone > 0 {
            self.notices.push(format!("left out {}", events(gone, "erased for good here", "erased for good here")));
        }
        if elsewhere > 0 {
            self.notices.push(events(elsewhere, "comes from a calendar here already, which keeps it as it is", "come from a calendar here already, which keeps them as they are"));
        }
    }

    /// The one block it is about, where it is about one.
    fn one(&self) -> Option<(&'static str, &BlockSeries)> {
        let mut every = self.made.iter().map(|block| ("Added", block)).chain(self.changed.iter().map(|block| ("Updated", block))).chain(self.off.iter().map(|block| ("Deleted", block)));
        every.next().filter(|_| every.next().is_none())
    }

    fn said(&self, called: &str) -> String {
        match self.one() {
            Some((did, block)) => format!("{did} block {}", block.title),
            None if self.edit.is_empty() && self.unchanged + self.skipped > 0 => format!("{called} holds nothing new"),
            None if self.edit.is_empty() => format!("{called} holds nothing to import"),
            None => {
                let counts = [(self.made.len(), "new"), (self.changed.len(), "updated"), (self.off.len(), "deleted")];
                let counts: Vec<String> = counts.iter().filter(|(count, _)| *count > 0).map(|(count, what)| format!("{count} {what}")).collect();
                format!("Imported {called}: {}", counts.join(", "))
            }
        }
    }

    /// What is said once it is written.
    pub(crate) fn done(self) -> ImportDone {
        let block = self.one().filter(|(did, _)| *did != "Deleted").map(|(_, block)| {
            let day = self.days.iter().find(|(day, off)| !off && day.id == block.id).map_or(block.start_date, |(day, _)| day.start_date);
            format!("{}@{day}", block.id)
        });
        let mut done = ImportDone {
            announcement: self.edit.description.clone(),
            notices: Vec::new(),
            created: to_u32(self.made.len()),
            updated: to_u32(self.changed.len() + self.off.len()),
            unchanged: to_u32(self.unchanged),
            skipped: to_u32(self.skipped),
            block,
        };
        for notice in self.notices {
            done = done.note(notice);
        }
        done
    }

    /// What becomes of each day that changes by itself, where they are few enough to be heard.
    fn days_said(&self, now: &ZonedDateTime, style: TimeStyle) -> Vec<String> {
        if self.day_count > FEW {
            return vec![format!("{} of repeating events change", count_line(self.day_count, "day"))];
        }
        let said = |(day, off): &(BlockSeries, bool)| if *off { format!("Off that day: {}", when(day, now, style)) } else { format!("That day alone: {}", when(day, now, style)) };
        self.days.iter().map(said).collect()
    }

    /// The question before it, times in `style`'s clock; none where there is nothing to do.
    pub(crate) fn question(&self, called: &str, now: &ZonedDateTime, style: TimeStyle) -> Option<Question> {
        if self.edit.is_empty() {
            return None;
        }
        let (title, mut message, yes) = match self.one() {
            Some(("Added", block)) => (format!("Add {}?", block.title), vec![when(block, now, style)], "Add Block"),
            Some(("Updated", block)) => {
                let whole = self.edit.changes.iter().any(|change| matches!(change, Change::Series(change) if change.before.as_ref().zip(change.after.as_ref()).is_some_and(|(before, after)| after.id == block.id && !noted_alone(before, after))));
                let mut says = vec!["It is here already.".to_owned()];
                if whole {
                    says.push(format!("As the file has it now: {}", when(block, now, style)));
                }
                says.extend(self.days_said(now, style));
                (format!("Update {}?", block.title), says, "Update Block")
            }
            Some((_, block)) => (format!("Delete {}?", block.title), vec!["It has been called off.".to_owned()], "Delete Block"),
            None => {
                let counts = [(self.made.len(), "to add"), (self.changed.len(), "to update"), (self.off.len(), "called off")];
                let counts: Vec<String> = counts.iter().filter(|(count, _)| *count > 0).map(|(count, what)| format!("{} {what}", count_line(*count, "event"))).collect();
                let mut says = vec![counts.join(", ")];
                if self.made.len() <= FEW {
                    says.extend(self.made.iter().map(|block| format!("{}: {}", block.title, when(block, now, style))));
                }
                says.extend(self.days_said(now, style));
                (format!("Import {called}?"), says, "Import")
            }
        };
        message.extend(self.notices.iter().cloned());
        let message = lumenna_records::fields::sentences(&message.iter().map(String::as_str).collect::<Vec<_>>());
        Some(Question::Confirm { title, message, yes: yes.to_owned() })
    }
}

/// Whether all that differs is what the file said of the block, kept to tell it from what the person did.
fn noted_alone(before: &BlockSeries, after: &BlockSeries) -> bool {
    BlockSeries { external: after.external.clone(), ..before.clone() } == *after
}

/// The most events, or days of them, that a question reads out.
const FEW: usize = 3;

/// `series` as it is on `day`, with what `now` changes of it.
fn on_day(series: &BlockSeries, day: Date, now: Option<&ExceptionAction>) -> BlockSeries {
    let mut one = BlockSeries { start_date: day, end_date: Some(day), rrule: None, ..series.clone() };
    if let Some(ExceptionAction::Modified(change)) = now {
        one.start_time = change.start_time.unwrap_or(one.start_time);
        one.duration_mins = change.duration_mins.unwrap_or(one.duration_mins);
        one.location = change.location.clone().or(one.location).filter(|place| !place.is_empty());
        one.link = change.link.clone().or(one.link).filter(|link| !link.is_empty());
        one.title = change.title.clone().unwrap_or(one.title);
    }
    one
}

/// The person's own block that `uid` is, sent out and come back: Lumenna writes a block's identifier
/// there, after the day where only that was shared.
fn own_block<'a>(snapshot: &'a Snapshot, uid: &str) -> Option<&'a BlockSeries> {
    let id = uid.split('/').next()?.strip_suffix("@lumenna")?;
    let id = id.split_once('-').filter(|(day, _)| day.len() == 8 && day.starts_with("20") && id.len() > 36).map_or(id, |(_, id)| id);
    snapshot.series.get(&id.parse().ok()?)
}

/// When `block` is, on this device's clock: "Tomorrow at 3:00 PM, 1 hour, at Cafe".
fn when(block: &BlockSeries, now: &ZonedDateTime, style: TimeStyle) -> String {
    let mut block = block.clone();
    if block.days.is_none() {
        let zone = zone_of(block.timezone.as_ref(), now.time_zone());
        let here = now.time_zone().to_datetime(instant(block.start_date, block.start_time, &zone));
        (block.start_date, block.start_time) = (here.date(), here.time());
    }
    let (day, about) = lumenna_records::plan::happens(&block, now.date());
    let time = block.days.is_none().then(|| format!(" at {}", lumenna_core::time::clock_in(block.start_time, style == TimeStyle::TwelveHour)));
    let line = format!("{day}{}, {}", time.unwrap_or_default(), about.join(", "));
    lumenna_records::words::capitalised(&line)
}
