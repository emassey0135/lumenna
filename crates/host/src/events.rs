//! Taking in a calendar's file (`lumenna_import::Events`): one event another person sent, or as many
//! as it holds. Each is the person's to change, and to undo; one sent again after a change updates what
//! the first made, by its `UID` ([`lumenna_core::external`]).

use std::collections::BTreeSet;

use jiff::ZonedDateTime;
use lumenna_core::edit::{Change, Edit, except_occurrence};
use lumenna_core::external::{Fetched, Source, Told, called_off, series_id};
use lumenna_core::id::SeriesId;
use lumenna_core::model::{BlockSeries, ExceptionAction, ExternalProvider};
use lumenna_core::remind::{instant, zone_of};
use lumenna_core::snapshot::Snapshot;
use lumenna_import::Events;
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
    unchanged: usize,
    skipped: usize,
    notices: Vec<String>,
}

impl Taking {
    /// Reads what `events`, out of the file `called`, does to `store` as it stands.
    pub(crate) fn of(store: &mut Store, called: &str, events: &Events, now: &ZonedDateTime) -> Result<Self> {
        let snapshot = repaired(store);
        let mut blocks = Vec::new();
        let (mut own, mut nowhere) = (Vec::new(), 0);
        for told in &events.blocks {
            match own_block(&snapshot, &told.external_id) {
                Some(block) => own.push(block.title.clone()),
                None => blocks.push(told.clone()),
            }
        }
        let mut days: Vec<(SeriesId, jiff::civil::Date, ExceptionAction)> = Vec::new();
        for day in &events.days {
            let series = snapshot.series.get(&series_id(ExternalProvider::IcsUrl, &day.uid)).filter(|s| s.deleted_at.is_none() && s.is_recurring());
            if let Some(series) = series {
                let (date, action, apart) = day.of(series);
                days.push((series.id, date, action));
                blocks.extend(apart);
            } else if own_block(&snapshot, &day.uid).is_some() {
                own.extend(own_block(&snapshot, &day.uid).map(|block| block.title.clone()));
            } else {
                match day.alone() {
                    Some(alone) => blocks.push(alone),
                    None => nowhere += 1,
                }
            }
        }

        let timestamp = lumenna_core::time::truncate(now.timestamp());
        let fetched = Fetched { source: source(), projects: Vec::new(), sections: Vec::new(), tasks: Vec::new(), blocks, whole: None };
        let mut edit = store.taking_in(&fetched, timestamp)?;
        for (series, date, action) in days {
            // Kept beside what the person has of the day that no calendar says.
            let action = match (snapshot.exceptions.get(&(series, date)).and_then(|held| held.change()), action) {
                (Some(held), ExceptionAction::Modified(mut change)) => {
                    (change.travel_mins, change.kind, change.flags) = (held.travel_mins, held.kind, held.flags);
                    ExceptionAction::Modified(change)
                }
                (_, action) => action,
            };
            match except_occurrence(&snapshot, series, date, action) {
                Ok(change) => edit.changes.extend(change.changes),
                Err(_) => nowhere += 1,
            }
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

        let mut taking = Self { edit, made: Vec::new(), changed: Vec::new(), off, unchanged: 0, skipped: 0, notices: Vec::new() };
        taking.tell(store, &snapshot, &fetched.blocks);
        taking.notices.extend(own.into_iter().map(|title| format!("{title} is a block of your own, and is as it was")));
        if nowhere > 0 {
            taking.notices.push(format!("{} that {}", count_line(nowhere, "event"), if nowhere == 1 { "has been called off is not here" } else { "have been called off are not here" }));
        }
        taking.notices.extend(events.odd.iter().map(|(odd, count)| odd.words(*count)));
        taking.edit.description = taking.said(called);
        Ok(taking)
    }

    /// Counts what becomes of each of `blocks`.
    fn tell(&mut self, store: &Store, snapshot: &Snapshot, blocks: &[Told<BlockSeries>]) {
        let mut touched: BTreeSet<SeriesId> = BTreeSet::new();
        for change in &self.edit.changes {
            match change {
                Change::Series(change) => match (&change.before, &change.after) {
                    (None, Some(made)) => self.made.push(made.clone()),
                    (Some(_), Some(after)) if after.deleted_at.is_none() && touched.insert(after.id) => self.changed.push(after.clone()),
                    _ => {}
                },
                Change::Exception(change) => {
                    let id = change.after.as_ref().or(change.before.as_ref()).map(|exception| exception.series_id);
                    if let Some(series) = id.filter(|id| touched.insert(*id)).and_then(|id| snapshot.series.get(&id)) {
                        self.changed.push(series.clone());
                    }
                }
                _ => {}
            }
        }
        let erased = store.erased();
        let (mut trashed, mut gone, mut elsewhere) = (0, 0, 0);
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
        let block = self.one().filter(|(did, _)| *did != "Deleted").map(|(_, block)| format!("{}@{}", block.id, block.start_date));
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

    /// The question before it, times in `style`'s clock; none where there is nothing to do.
    pub(crate) fn question(&self, called: &str, now: &ZonedDateTime, style: TimeStyle) -> Option<Question> {
        if self.edit.is_empty() {
            return None;
        }
        let (title, mut message, yes) = match self.one() {
            Some(("Added", block)) => (format!("Add {}?", block.title), vec![when(block, now, style)], "Add Block"),
            Some(("Updated", block)) => (format!("Update {}?", block.title), vec![format!("It is here already. As the file has it now: {}", when(block, now, style))], "Update Block"),
            Some((_, block)) => (format!("Delete {}?", block.title), vec!["It has been called off.".to_owned()], "Delete Block"),
            None => {
                let counts = [(self.made.len(), "to add"), (self.changed.len(), "to update"), (self.off.len(), "called off")];
                let counts: Vec<String> = counts.iter().filter(|(count, _)| *count > 0).map(|(count, what)| format!("{} {what}", count_line(*count, "event"))).collect();
                (format!("Import {called}?"), vec![counts.join(", ")], "Import")
            }
        };
        message.extend(self.notices.iter().cloned());
        let message = lumenna_records::fields::sentences(&message.iter().map(String::as_str).collect::<Vec<_>>());
        Some(Question::Confirm { title, message, yes: yes.to_owned() })
    }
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
