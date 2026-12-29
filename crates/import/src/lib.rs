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

mod found;
mod place;
mod table;
mod todoist;
mod values;
mod zip;

pub use found::{Found, FoundProject, FoundSection, FoundTask, Known, Odd, System};
pub use place::{Placed, place};
pub use values::Clock;

use table::Table;

/// The most of a file that is read, unpacked: a braille reader has 256 MB of memory in all, and a list
/// of ten thousand tasks is some two.
pub const LARGEST: usize = 16 * 1024 * 1024;

/// The most tasks brought in at once.
pub const MOST_TASKS: usize = 20_000;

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
pub(crate) fn too_big() -> Refusal {
    Refusal::new(format!("it holds more than the {} megabytes Lumenna reads from another app's file", LARGEST / (1024 * 1024)))
}

/// What a file turned out to be.
#[derive(Debug, Clone)]
pub enum Read {
    /// A file of another app's, and what is in it.
    Found(Box<Found>),
    /// Nothing known here.
    Unknown,
}

/// Reads the file `name`, holding `bytes`.
///
/// # Errors
///
/// If it is of a kind known here and cannot be read, or is far too big.
pub fn read(name: &str, bytes: &[u8], clock: &Clock) -> Result<Read, Refusal> {
    let read = if zip::is_zip(bytes) { packed(bytes, clock)? } else { one(name, bytes, clock)? };
    match read {
        Read::Found(found) if found.tasks.len() > MOST_TASKS => {
            Err(Refusal::new(format!("it holds {} tasks, more than the {MOST_TASKS} Lumenna takes in at once", found.tasks.len())))
        }
        read => Ok(read),
    }
}

/// Reads a file that is not packed.
fn one(name: &str, bytes: &[u8], clock: &Clock) -> Result<Read, Refusal> {
    if bytes.len() > LARGEST {
        return Err(too_big());
    }
    let Some((text, _)) = table::text_of(bytes) else { return Ok(Read::Unknown) };
    let table = Table::read(&text, todoist::is_header)?;
    if todoist::is_header(&table.header) {
        return Ok(Read::Found(Box::new(Found::of_todoist(&[(name.to_owned(), table)], clock))));
    }
    Ok(Read::Unknown)
}

/// Reads a ZIP: Todoist's backup, a CSV for each project.
fn packed(bytes: &[u8], clock: &Clock) -> Result<Read, Refusal> {
    let mut zip = zip::Zip::open(bytes)?;
    let mut tables = Vec::new();
    for at in 0..zip.entries.len() {
        let path = zip.entries[at].path.clone();
        // What a Mac puts beside each file it packs.
        if !path.to_lowercase().ends_with(".csv") || path.starts_with("__MACOSX/") {
            continue;
        }
        let held = zip.read(at)?;
        let table = table::text_of(&held).map(|(text, _)| Table::read(&text, todoist::is_header)).transpose()?;
        if let Some(table) = table.filter(|table| todoist::is_header(&table.header)) {
            tables.push((path, table));
        }
    }
    if tables.is_empty() {
        return Ok(Read::Unknown);
    }
    Ok(Read::Found(Box::new(Found::of_todoist(&tables, clock))))
}

#[cfg(test)]
mod tests;
