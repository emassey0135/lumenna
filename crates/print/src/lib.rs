//! What Lumenna puts on paper: a day, a week, a month, a quarter or a year, as one HTML page the
//! platform prints ([`html`]) or as braille laid out for an embosser ([`brf`]), or to scale ([`timeline`]).
//!
//! Both are made from one [`Page`], which says what is on the paper and in what order; each lays it
//! out as its reader wants it. Nothing here is asked of the person: which day or month, and which
//! way, is the app's question (`lumenna_app`'s Print).

mod braille;
mod html;
mod page;
mod scale;

pub use braille::{Embossed, brf, timeline};
pub use html::html;
pub use page::{Day, Entry, Month, Page, page};

use jiff::ZonedDateTime;
use jiff::civil::Date;
use lumenna_core::period::Period;
use lumenna_core::snapshot::Snapshot;
use lumenna_records::paper::{self, Kind};
use lumenna_records::proposals::TimeStyle;

/// A file made for paper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// What to call it: "Lumenna 2026-12-31.html".
    pub name: String,
    /// What is in it: HTML, or braille ASCII.
    pub text: String,
    /// What there is to say of it beside where it went: how many braille pages, and what no braille is
    /// known for.
    pub details: Vec<String>,
    /// What was left out of it, a sentence each, said in it too.
    pub notices: Vec<String>,
}

/// The `period` holding `day`, or with none the day itself, as the `kind` of file asked for, braille laid
/// out as the settings say.
#[must_use]
pub fn file(snapshot: &Snapshot, period: Option<Period>, day: Date, now: &ZonedDateTime, style: TimeStyle, kind: Kind) -> File {
    let page = page(snapshot, period, day, now, style);
    let name = paper::file_name(snapshot, period, day, kind);
    let made = match kind {
        Kind::Page => return File { name, text: html(&page), details: vec![paper::to_print().to_owned()], notices: page.left_out },
        Kind::Braille => brf(&page, snapshot.settings.braille),
        Kind::Timeline => timeline(&page, snapshot.settings.braille),
    };
    File { name, text: made.brf, details: paper::embossed(made.pages, made.unknown), notices: page.left_out }
}
