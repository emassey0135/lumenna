//! Taking in the files other task managers export: `lumenna-import` reads them and says what they
//! make here, and this writes it and says what was done.

use std::path::Path;

use jiff::ZonedDateTime;
use lumenna_import::{Clock, Found, Placed, Read, place, read};
use lumenna_store::export::Imported as Records;

use crate::error::{LumennaError, Result};
use crate::types::{Announced, ImportDone};
use crate::words::{count_line, to_u32};
use crate::{Lumenna, repaired};

impl Lumenna {
    /// Takes in the file `name`, holding `bytes`, where another task manager wrote it; none where it
    /// is of no kind known.
    pub(crate) fn import_theirs(&self, name: &str, bytes: &[u8]) -> Result<Option<ImportDone>> {
        let called = Path::new(name).file_name().map_or_else(|| name.to_owned(), |name| name.to_string_lossy().into_owned());
        let now = ZonedDateTime::now();
        let week_start = self.with(|store| Ok(repaired(store).settings.week_start))?;
        let clock = Clock { now: now.clone(), week_start, day_first: None };
        let found = match read(&called, bytes, &clock).map_err(|why| LumennaError::new(format!("cannot import {called}: {why}")))? {
            Read::Found(found) => found,
            Read::Unknown => return Ok(None),
        };
        self.told(|store| {
            let snapshot = repaired(store);
            let erased = store.erased();
            let placed = place(&found, &snapshot, &|name| erased.contains(name), lumenna_core::time::truncate(now.timestamp()));
            let mut records = Records::default();
            records.projects.clone_from(&placed.projects);
            records.sections.clone_from(&placed.sections);
            records.labels.clone_from(&placed.labels);
            records.tasks.clone_from(&placed.tasks);
            records.completions.clone_from(&placed.completions);
            if !records.is_empty() {
                self.merged();
                store.import(&records, &format!("Imported {called}"))?;
            }
            Ok(done(&called, &found, &placed, records.len()))
        })
        .map(Some)
    }
}

/// What is said of an import, `created` being how many records it made.
fn done(called: &str, found: &Found, placed: &Placed, created: usize) -> ImportDone {
    let from = found.system.name().map(|name| format!(" from {name}")).unwrap_or_default();
    let announcement = if created > 0 {
        let projects = Some(placed.projects.len()).filter(|count| *count > 0).map(|count| format!("{}, ", count_line(count, "project"))).unwrap_or_default();
        format!("Imported {called}{from}: {projects}{}", count_line(placed.tasks.len(), "task"))
    } else if placed.here + placed.trashed + placed.erased > 0 {
        format!("{called} holds nothing new")
    } else {
        format!("{called} holds nothing to import")
    };
    let mut done = ImportDone {
        announcement,
        notices: Vec::new(),
        created: to_u32(created),
        updated: 0,
        unchanged: to_u32(placed.here),
        skipped: to_u32(placed.trashed + placed.erased + placed.blank),
    };
    let tasks = |count: usize, one: &str, more: &str| format!("{} {}", count_line(count, "task"), if count == 1 { one } else { more });
    let mut notices = Vec::new();
    if placed.here > 0 {
        notices.push(tasks(placed.here, "was here already, and is as it was", "were here already, and are as they were"));
    }
    if placed.trashed > 0 {
        notices.push(tasks(placed.trashed, "is in the trash here, and stays there", "are in the trash here, and stay there"));
    }
    if placed.erased > 0 {
        notices.push(format!("left out {}", tasks(placed.erased, "erased for good here", "erased for good here")));
    }
    if placed.blank > 0 {
        notices.push(format!("left out {} with no title and nothing else to them", count_line(placed.blank, "task")));
    }
    notices.extend(found.odd.iter().map(|(odd, count)| odd.words(*count)));
    if created > 0 {
        notices.extend(found.system.leaves_out().map(str::to_owned));
    }
    for notice in notices {
        done = done.note(notice);
    }
    done
}
