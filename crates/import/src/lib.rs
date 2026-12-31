//! Reading the files other task managers export.
//!
//! [`read`] tells what a file is from what it holds, never from a menu of formats, and gives what is
//! in it in one shape ([`Found`]), whichever app wrote it; [`place`] says what records that makes in a
//! store as it stands. Neither writes anything.
//!
//! What is read is the person's own from then on, unlike a calendar's or a feed's
//! (`lumenna_core::external`): a file imported again adds only what is not here yet, and changes
//! nothing that is. So everything is given an identifier worked out from the file's
//! (`external::file_id`), the same at every import and on every device.
//!
//! **Nothing is dropped without a word**: what cannot be read is kept in a task's notes or a field of
//! its own, and counted ([`Odd`]), and what a format leaves out is said.

mod columns;
mod feed;
mod found;
mod google;
mod ics;
mod omnifocus;
mod place;
mod table;
mod taskwarrior;
mod ticktick;
mod todoist;
mod todoist_api;
mod todotxt;
mod values;
mod vantagepm;
mod vcard;
mod windows_zones;
mod zip;

pub use windows_zones::zone_of as zone_called;
pub use columns::{Asks, DAY_FIRST, Field, MONTH_FIRST, THE_REST};
pub use found::{Found, FoundProject, FoundSection, FoundTask, Known, Odd, System};
pub use todoist_api::{Account as TodoistAccount, RESOURCES as TODOIST_RESOURCES, read_todoist};
pub use feed::{Feed, read_feed};
pub use ics::{EventOdd, Events, LoneDay, apart_of};
pub use place::{Placed, place};
pub use values::Clock;
pub use vcard::{Contact, Yearly, read_contacts};

use table::Table;

/// The most of a file that is read, unpacked, in megabytes: read, it is several times that. A list of
/// ten thousand tasks is some two.
const MEGABYTES: usize = if cfg!(target_arch = "arm") { 4 } else { 16 };

/// The same in bytes.
pub const LARGEST: usize = MEGABYTES * 1024 * 1024;

/// The most tasks brought in at once. Making them is what takes memory, some 60 KB a task at its most
/// (measured with `lum` on a Mac), and a 32-bit ARM device, a braille reader or a watch, may have 256 MB
/// in all.
pub const MOST_TASKS: usize = if cfg!(target_arch = "arm") { 2_000 } else { 20_000 };

/// Why a file is not read, in a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(String);

impl Refusal {
    pub(crate) fn new(why: impl Into<String>) -> Self {
        Self(why.into())
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

/// Of a file too big to read.
#[must_use]
pub fn too_big() -> Refusal {
    Refusal::new(format!("it holds more than the {MEGABYTES} megabytes Lumenna reads from another app's file"))
}

/// The most of a file that begins `start` there is any use in reading, one byte past which it is too
/// big ([`read`]): a zip archive may hold a great deal beside what is looked for in it.
#[must_use]
pub fn most_of(start: &[u8]) -> usize {
    if zip::is_zip(start) { 8 * LARGEST } else { LARGEST }
}

/// Refuses more than [`MOST_TASKS`], asked before anything is made of them.
pub(crate) fn few_enough(tasks: usize) -> Result<(), Refusal> {
    if tasks <= MOST_TASKS {
        return Ok(());
    }
    let elsewhere = if cfg!(target_arch = "arm") { " here; import it on a computer or a phone paired with this device" } else { "" };
    Err(Refusal::new(format!("it holds {tasks} tasks, more than the {MOST_TASKS} Lumenna takes in at once{elsewhere}")))
}

/// What a file turned out to be.
#[derive(Debug, Clone)]
pub enum Read {
    /// A file of another app's, and what is in it.
    Found(Box<Found>),
    /// A calendar, or one event out of one.
    Events(Box<Events>),
    /// One that cannot be read until the person says something of it.
    Asks(Asks),
    /// Nothing known here.
    Unknown,
}

/// Reads the file `name`, holding `bytes`. `answers` are what the person has said of it so far, in
/// answer to each [`Asks`]: "<column>=<field>" ([`Field::word`]), "*=<field>" for the columns not
/// named otherwise, [`DAY_FIRST`] or [`MONTH_FIRST`].
///
/// # Errors
///
/// If it is of a kind known here and cannot be read, is far too big, or an answer names no column or
/// field.
pub fn read(name: &str, bytes: &[u8], clock: &Clock, answers: &[String]) -> Result<Read, Refusal> {
    let read = if zip::is_zip(bytes) { packed(bytes, clock, answers)? } else { one(name, bytes, clock, answers)? };
    match read {
        Read::Found(found) => few_enough(found.tasks.len()).map(|()| Read::Found(found)),
        read => Ok(read),
    }
}

/// The name of the file at `path`, less its extension and the number a browser puts after a second of
/// one name ("tasks (1).csv").
fn stem(path: &str) -> &str {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name = file.rsplit_once('.').map_or(file, |(name, _)| name).trim();
    match name.strip_suffix(')').and_then(|rest| rest.rsplit_once(" (")) {
        Some((before, number)) if !before.is_empty() && !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) => before.trim(),
        _ => name,
    }
}

/// Reads a file that is not packed.
fn one(name: &str, bytes: &[u8], clock: &Clock, answers: &[String]) -> Result<Read, Refusal> {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_lowercase()).unwrap_or_default();
    let is_table = matches!(extension.as_str(), "csv" | "tsv" | "tab");
    // Any plain list, a line a task, is a todo.txt; one is often called no more than "todo".
    let is_calendar = matches!(extension.as_str(), "ics" | "ical" | "ifb" | "icalendar");
    let is_list = extension == "txt" || matches!(stem(name).to_lowercase().as_str(), "todo" | "done");
    if bytes.len() > LARGEST {
        // An export of Lumenna's own is no other app's, and is as big as it is.
        return if is_table || is_list || is_calendar { Err(too_big()) } else { Ok(Read::Unknown) };
    }
    let Some((text, guessed)) = table::text_of(bytes) else { return Ok(Read::Unknown) };
    if ics::is_calendar(&text) {
        return ics::read(&text, clock).map(|events| Read::Events(Box::new(events)));
    }
    if text.trim_start().starts_with(['{', '[']) {
        return Ok(match json(&text, clock)? {
            // "[Work] Call Alex" is a task.
            Read::Unknown if is_list => listed(&text, guessed, clock)?,
            read => read,
        });
    }
    // Only an app that writes something above its header has one looked for below the first row.
    let known = |at: usize, row: &[String]| todoist::is_header(row) || omnifocus::is_header(row) || ticktick::is_header(row) || (at == 0 && columns::is_header(row));
    let table = match Table::read(&text, known) {
        Ok(table) => table,
        // Text that is no table has quotation marks where it likes.
        Err(_) if !is_table => return if is_list { listed(&text, guessed, clock) } else { Ok(Read::Unknown) },
        Err(refused) => return Err(refused),
    };
    if !is_table && !known(0, &table.header) {
        return if is_list { listed(&text, guessed, clock) } else { Ok(Read::Unknown) };
    }
    let mut found = if todoist::is_header(&table.header) {
        Found::of_todoist(&[(name.to_owned(), table)], clock)
    } else if omnifocus::is_header(&table.header) {
        omnifocus::read(&table, clock)
    } else if ticktick::is_header(&table.header) {
        ticktick::read(&table, clock)
    } else {
        let (system, table, answers) = if vantagepm::is_header(&table.header) {
            let (table, told) = vantagepm::told(table);
            (System::VantagePm, table, told)
        } else {
            (System::Csv, table, answers.to_vec())
        };
        match columns::read(system, name, &table, clock, &answers)? {
            Ok(found) => found,
            Err(asks) => return Ok(Read::Asks(asks)),
        }
    };
    if guessed {
        found.odd(Odd::Letters);
    }
    Ok(Read::Found(Box::new(found)))
}

/// Reads a list, a task a line.
fn listed(text: &str, guessed: bool, clock: &Clock) -> Result<Read, Refusal> {
    few_enough(text.lines().filter(|line| !line.trim().is_empty()).count())?;
    let mut found = todotxt::read(text, clock);
    if guessed {
        found.odd(Odd::Letters);
    }
    Ok(Read::Found(Box::new(found)))
}

/// Reads JSON: Google's tasks, or Taskwarrior's.
fn json(text: &str, clock: &Clock) -> Result<Read, Refusal> {
    if let Some(tasks) = taskwarrior::tasks(text) {
        few_enough(tasks.len())?;
        return Ok(Read::Found(Box::new(taskwarrior::read(&tasks, clock))));
    }
    let Ok(json) = serde_json::from_str(text) else { return Ok(Read::Unknown) };
    match google::lists(&json) {
        Some(lists) => {
            few_enough(google::count(&lists))?;
            Ok(Read::Found(Box::new(google::read(&lists, clock))))
        }
        None => Ok(Read::Unknown),
    }
}

/// Reads a ZIP: Todoist's backup, a CSV for each project; what Google Takeout packs, whatever else is
/// in it; or any other file, packed by itself.
fn packed(bytes: &[u8], clock: &Clock, answers: &[String]) -> Result<Read, Refusal> {
    let mut zip = zip::Zip::open(bytes)?;
    // What a Mac puts beside each file it packs.
    zip.entries.retain(|entry| !entry.path.starts_with("__MACOSX/") && !entry.path.ends_with(".DS_Store"));
    if let [only] = &zip.entries[..] {
        let path = only.path.clone();
        return one(&path, &zip.read(0)?, clock, answers);
    }
    for at in 0..zip.entries.len() {
        let path = zip.entries[at].path.clone();
        if path == "Tasks.json" || path.ends_with("/Tasks.json") {
            // A file of the person's own may have the name too.
            match one(&path, &zip.read(at)?, clock, answers)? {
                Read::Unknown => {}
                read => return Ok(read),
            }
        }
    }
    let (mut tables, mut others) = (Vec::new(), 0);
    for at in 0..zip.entries.len() {
        let path = zip.entries[at].path.clone();
        if !path.to_lowercase().ends_with(".csv") {
            continue;
        }
        let held = zip.read(at)?;
        let table = table::text_of(&held).map(|(text, _)| Table::read(&text, |_, row| todoist::is_header(row))).transpose()?;
        match table.filter(|table| todoist::is_header(&table.header)) {
            Some(table) => tables.push((path, table)),
            None => others += 1,
        }
    }
    if tables.is_empty() {
        return Ok(Read::Unknown);
    }
    let mut found = Found::of_todoist(&tables, clock);
    for _ in 0..others {
        found.odd(Odd::File);
    }
    Ok(Read::Found(Box::new(found)))
}

#[cfg(test)]
mod tests;
