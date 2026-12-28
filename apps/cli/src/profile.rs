//! Finding the store, and remembering the last listing.
//!
//! The store and every operation on it are [`Lumenna`]'s; a profile adds what only a terminal
//! has — a default location, and row numbers that address the last listing.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lumenna_host::Lumenna;
use lumenna_host::words::count_line;

use crate::error::{CliError, Result};

/// The command that lists a given kind, for pointing at in an error.
fn listing_command(kind: &str) -> &'static str {
    match kind {
        "task" => "lum task list",
        "assignment" => "lum plan",
        "block" => "lum block list",
        "project" => "lum project list",
        "label" => "lum label list",
        "section" => "lum section list <project>",
        _ => "lum task list",
    }
}

/// The open store, and what the last listing showed.
pub struct Profile {
    lumenna: Arc<Lumenna>,
}

impl Deref for Profile {
    type Target = Lumenna;

    fn deref(&self) -> &Lumenna {
        &self.lumenna
    }
}

pub use lumenna_host::profile::default_directory;

impl Profile {
    /// Opens the profile, creating it if this is the first run.
    ///
    /// Order of precedence: an explicit `--profile`, then `LUMENNA_PROFILE`, then the
    /// platform's data directory. The environment variable is what makes a scripted test or
    /// a second profile possible without a flag on every invocation.
    pub fn open(explicit: Option<&Path>) -> Result<Self> {
        let directory = match explicit {
            Some(path) => path.to_path_buf(),
            None => match std::env::var_os("LUMENNA_PROFILE") {
                Some(value) => PathBuf::from(value),
                None => default_directory().ok_or_else(|| {
                    CliError::Message("cannot find a data directory; set LUMENNA_PROFILE".to_owned())
                })?,
            },
        };
        Ok(Self { lumenna: Arc::new(Lumenna::open_at(&directory)?) })
    }

    /// The store, for work that outlives one request — a pairing, which waits minutes for
    /// a person while the server goes on answering everything else.
    #[must_use]
    pub fn shared(&self) -> Arc<Lumenna> {
        Arc::clone(&self.lumenna)
    }

    /// The profile directory.
    #[must_use]
    pub fn directory(&self) -> &Path {
        self.path()
    }

    fn listing_path(&self) -> PathBuf {
        self.path().join("last-listing")
    }

    /// Records what a listing showed, so `lum task done 3` can mean the third row.
    ///
    /// A UUID is thirty-six characters, miserable to type and worse to dictate. Small
    /// integers against the last listing are what Taskwarrior does and what makes a terminal
    /// usable at all.
    ///
    /// The **kind** is stored alongside each identifier, and row numbers are counted within
    /// a kind. Otherwise `lum block list` followed by `lum assign 2 --block 1` would resolve
    /// `2` against blocks and be right, and `--block 1` against whatever came first and be
    /// silently wrong. Counting per kind makes both halves mean what they look like.
    ///
    /// A listing replaces only the `kinds` it lists, so the last of each kind is kept: `lum
    /// task list`, then `lum block list`, then `lum assign 2 --block 1` names the second task
    /// listed and the first block. A kind listed with no rows is kept as a line with no
    /// identifier, so its number is refused as that listing's. The newest listing comes
    /// first, which is how a number of another kind is told which was listed last.
    ///
    /// Failing to write this is not worth failing a command over, the listing being the answer,
    /// but its numbers must not then mean an older listing's rows: that is removed.
    ///
    /// # Errors
    ///
    /// Why it was not kept, for the listing to say.
    pub fn remember(&self, kinds: &[String], rows: &[(String, String)]) -> std::io::Result<()> {
        let mut lines: Vec<String> = rows.iter().map(|(kind, id)| format!("{kind}\t{id}")).collect();
        lines.extend(
            kinds.iter().filter(|kind| rows.iter().all(|(listed, _)| listed != *kind)).map(|kind| format!("{kind}\t")),
        );
        lines.extend(
            self.recall_all()
                .into_iter()
                .filter(|(kind, _)| !kinds.contains(kind))
                .map(|(kind, id)| format!("{kind}\t{id}")),
        );
        lumenna_host::write_whole(&self.listing_path(), lines.join("\n").as_bytes()).inspect_err(|_| {
            let _ = std::fs::remove_file(self.listing_path());
        })
    }

    /// What the last listing of each kind showed, as `(kind, identifier)` pairs, newest
    /// first; a kind listed with nothing, as an empty identifier.
    fn recall_all(&self) -> Vec<(String, String)> {
        std::fs::read_to_string(self.listing_path())
            .map(|text| {
                text.lines()
                    .filter_map(|line| line.split_once('\t'))
                    .map(|(kind, id)| (kind.to_owned(), id.to_owned()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// [`row`](Self::row), for what may be of any of `kinds`: a number is a row of whichever of
    /// them was listed last.
    ///
    /// # Errors
    ///
    /// As [`row`](Self::row).
    pub fn row_of_any(&self, input: &str, kinds: &[&str]) -> Result<String> {
        let listing = self.recall_all();
        let last = listing.iter().find_map(|(listed, _)| kinds.iter().find(|kind| *kind == listed));
        self.row(input, last.or(kinds.first()).copied().unwrap_or_default())
    }

    /// Turns a row number into the identifier it showed, and passes anything else through
    /// for the surface to resolve as an identifier or a prefix of one.
    ///
    /// Row numbers are counted within `kind`, so `--block 1` means the first block
    /// even when the listing also showed tasks.
    ///
    /// # Errors
    ///
    /// If the number is not a row of that kind in the last listing.
    pub fn row(&self, input: &str, kind: &str) -> Result<String> {
        let Ok(row) = input.trim().parse::<usize>() else {
            return Ok(input.to_owned());
        };
        let listing = self.recall_all();
        let of_kind: Vec<&String> = listing
            .iter()
            .filter(|(row_kind, id)| row_kind == kind && !id.is_empty())
            .map(|(_, id)| id)
            .collect();

        if of_kind.is_empty() {
            let command = listing_command(kind);
            if listing.iter().any(|(row_kind, _)| row_kind == kind) {
                return Err(CliError::Message(format!(
                    "the last listing of {kind}s showed none, so there is no row {row}; run \
                     `{command}` to list them again"
                )));
            }
            let showed = listing.first().map(|(row_kind, _)| row_kind.clone());
            return Err(CliError::Message(match showed {
                Some(showed) => format!(
                    "the last listing showed {showed}s, not {kind}s; run `{command}` first, \
                     or give the identifier"
                ),
                None if self.listing_path().exists() => format!(
                    "the last listing showed nothing, so there is no row {row}; run `{command}` \
                     to list {kind}s"
                ),
                None => format!("nothing has been listed yet; run `{command}` first"),
            }));
        }
        of_kind
            .get(row.wrapping_sub(1))
            .filter(|_| row >= 1)
            .map(|id| (*id).clone())
            .ok_or_else(|| {
                CliError::Message(format!(
                    "there is no row {row}; the last listing showed {}",
                    count_line(of_kind.len(), kind)
                ))
            })
    }
}

