//! The words the documents and the JSON export write a kind, a status, a provider or how much is
//! said as: one table, so neither writes what the other does not read.

use lumenna_core::model::{AssignmentStatus, BlockKind, ExternalProvider, Verbosity};

/// A choice written as a word.
pub(crate) trait Word: Sized {
    /// What it is written as.
    fn word(&self) -> &'static str;

    /// The choice written as `word`, or the usual one for a word this build does not know, which
    /// a newer one may have written, or none.
    fn read(word: Option<&str>) -> Self;
}

macro_rules! words {
    ($($ty:ident, else $usual:ident { $($choice:ident = $word:literal),* $(,)? })*) => {
        $(impl Word for $ty {
            fn word(&self) -> &'static str {
                match self {
                    $(Self::$choice => $word),*
                }
            }

            fn read(word: Option<&str>) -> Self {
                match word {
                    $(Some($word) => Self::$choice,)*
                    _ => Self::$usual,
                }
            }
        })*
    };
}

words! {
    BlockKind, else Work { Work = "work", Break = "break", Event = "event" }
    AssignmentStatus, else Planned {
        Planned = "planned",
        InProgress = "in_progress",
        Worked = "worked",
        Skipped = "skipped",
        Deferred = "deferred",
    }
    ExternalProvider, else Device { Device = "device", CalDav = "caldav", Google = "google", Microsoft = "microsoft", IcsUrl = "ics_url" }
    Verbosity, else Full { Terse = "terse", Full = "full" }
}
