//! A quick-add line being typed: what it will add, and what fits where the cursor is.

use crux_core::Command;
use crux_core::render::render;
use jiff::ZonedDateTime;
use lumenna_core::filter::Named;
use lumenna_core::snapshot::Snapshot;
use lumenna_records::proposals::TimeStyle;
use lumenna_records::types::{Completions, Preview, Syntax};
use serde::{Deserialize, Serialize};

use crate::model::Screen;
use crate::{Effect, Event, Lumenna};

/// What the person does in quick add.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Typing {
    /// Quick add opens, the line starting with what the place adds.
    Open,
    /// The line as it now is, and the cursor in it as a UTF-8 byte offset.
    Text {
        /// The line.
        text: String,
        /// Where the cursor is, in UTF-8 bytes.
        cursor: u32,
    },
    /// Put in the completion offered at this position in the list.
    Choose(u32),
    /// Quick add closes.
    Close,
}

/// A line being typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    /// The line.
    pub text: String,
    /// The cursor, in UTF-8 bytes.
    pub cursor: u32,
    /// What a name two records share names in it: the record of the place it was opened over,
    /// whichever is shown since.
    pub named: Named,
}

/// The line as shown, with what it will add and what fits at the cursor.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineView {
    /// The line.
    pub text: String,
    /// The cursor, in UTF-8 bytes.
    pub cursor: u32,
    /// What it will add, read back, each diagnostic after: empty for an empty line.
    pub readback: String,
    /// Whether it adds nothing as it stands.
    pub has_errors: bool,
    /// What fits at the cursor, and the span (UTF-8 bytes) it replaces.
    pub offer: Completions,
}

impl LineView {
    /// `line` as it reads against `snapshot`, its times said in `style`.
    #[must_use]
    pub fn of(line: &Line, snapshot: &Snapshot, now: &ZonedDateTime, style: TimeStyle) -> Self {
        let blank = line.text.trim().is_empty();
        let preview = lumenna_records::text::preview_named(snapshot, &line.text, now, style, line.named);
        Self {
            text: line.text.clone(),
            cursor: line.cursor,
            readback: if blank { String::new() } else { readback(&preview) },
            has_errors: blank || preview.has_errors,
            offer: lumenna_records::text::completions(snapshot, &line.text, line.cursor, Syntax::QuickAdd),
        }
    }
}

/// The readback of `preview`: its sentence, then each thing wrong with the line.
#[must_use]
pub fn readback(preview: &Preview) -> String {
    std::iter::once(preview.announcement.clone())
        .chain(preview.diagnostics.iter().map(|d| d.message.clone()))
        .collect::<Vec<_>>()
        .join(". ")
}

/// `line` with the completion `text` put in over `start..end`, the cursor after it.
#[must_use]
pub fn splice(line: &Line, start: u32, end: u32, text: &str) -> Line {
    let (start, end) = (start as usize, end as usize);
    let (start, end) = (start.min(line.text.len()), end.min(line.text.len()));
    let mut out = String::with_capacity(line.text.len() + text.len());
    out.push_str(&line.text[..start]);
    out.push_str(text);
    out.push_str(&line.text[end..]);
    let cursor = u32::try_from(start + text.len()).unwrap_or(u32::MAX);
    Line { text: out, cursor, named: line.named }
}

/// Whether `text`, entered whole, ends in a name begun and not finished (`#wo`, when the project
/// is Work or Workshop), so a device whose line cannot complete as it is typed offers what would
/// finish it once the line is entered: `found` (the completion at the line's end) has something to
/// put in, over text that is not empty and is none of its candidates already.
#[must_use]
pub fn ends_unfinished(text: &str, found: &Completions) -> bool {
    let partial = text.get(found.start as usize..found.end as usize).unwrap_or_default().to_lowercase();
    !partial.is_empty() && !found.candidates.is_empty() && !found.candidates.iter().any(|candidate| candidate.text.to_lowercase() == partial)
}

/// Whether what a person types next goes straight after `candidate`, once it is put in, and no space
/// between: it is only a name begun, a field's (`Client=`, whose own text may end in `=`) or the
/// sign one begins with.
#[must_use]
pub fn is_begun(candidate: &str) -> bool {
    matches!(candidate, "#" | "@" | "/") || candidate.split_once('=').is_some_and(|(_, text)| text.is_empty())
}

/// Whether what could finish a line of `syntax` is shown beneath it before anyone asks: once
/// something is typed, or where a field of one's own is begun, whose names in use are few.
#[must_use]
pub fn offers_unasked(text: &str, syntax: Syntax) -> bool {
    !text.trim().is_empty() || syntax == Syntax::Field
}

impl Screen {
    /// What a name two records share names in a line typed now: the place shown's own record, but
    /// none from Home, which is no place.
    pub(crate) fn named_here(&self) -> Named {
        if self.home { Named::default() } else { self.place().named() }
    }
}

impl Lumenna {
    pub(crate) fn typing(&self, event: Typing, model: &mut Screen) -> Command<Effect, Event> {
        match event {
            // One open already stays as it is: typed in, or begun by a link or by another app.
            Typing::Open if model.line.is_some() => {}
            Typing::Open => {
                // From Home, the Inbox: Home is no place, whatever it was opened over.
                let text = if model.home { String::new() } else { model.place().quick_add_prefix() };
                let cursor = u32::try_from(text.len()).unwrap_or(u32::MAX);
                model.line = Some(Line { text, cursor, named: model.named_here() });
                model.add_refused = None;
                model.adding = None;
            }
            Typing::Text { text, cursor } => {
                // Typed on since it was sent: a line of its own, which that write's answer leaves.
                if model.line.as_ref().is_some_and(|line| line.text != text) {
                    model.adding = None;
                }
                let named = model.line.as_ref().map_or_else(|| model.named_here(), |line| line.named);
                model.line = Some(Line { text, cursor, named });
            }
            Typing::Choose(index) => {
                let (Some(line), Some(store)) = (&model.line, &model.store) else { return Command::done() };
                let offer = lumenna_records::text::completions(
                    &store.snapshot,
                    &line.text,
                    line.cursor,
                    lumenna_records::types::Syntax::QuickAdd,
                );
                let Some(candidate) = offer.candidates.get(index as usize) else { return Command::done() };
                model.line = Some(splice(line, offer.start, offer.end, &candidate.text));
                model.adding = None;
            }
            Typing::Close => {
                model.line = None;
                model.adding = None;
            }
        }
        render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_records::types::Candidate;

    fn found(start: u32, end: u32, candidates: &[&str]) -> Completions {
        let candidates = candidates.iter().map(|text| Candidate { text: (*text).to_owned(), kind: "project".to_owned(), label: String::new() }).collect();
        Completions { announcement: String::new(), notices: Vec::new(), start, end, candidates }
    }

    #[test]
    fn only_a_name_begun_has_what_comes_next_straight_after_it() {
        for begun in ["#", "@", "/", "Client=", "\"Client name\"="] {
            assert!(is_begun(begun), "{begun}");
        }
        for whole in ["#Work", "@home", "Client=Acme", "Code=ABC=", "Client=\"a = b\"", "today"] {
            assert!(!is_begun(whole), "{whole}");
        }
    }

    #[test]
    fn nothing_is_offered_unasked_for_an_empty_line_but_a_field_of_ones_own() {
        assert!(!offers_unasked(" ", Syntax::Filter) && !offers_unasked("", Syntax::QuickAdd));
        assert!(offers_unasked("", Syntax::Field) && offers_unasked("#", Syntax::Filter));
    }

    #[test]
    fn a_line_ends_unfinished_only_in_a_name_begun_that_something_would_finish() {
        assert!(ends_unfinished("call #wo", &found(5, 8, &["#Work", "#Workshop"])));
        assert!(!ends_unfinished("call #work", &found(5, 10, &["#Work", "#Workshop"])), "a name already whole");
        assert!(!ends_unfinished("call ", &found(5, 5, &["#Work"])), "nothing begun");
        assert!(!ends_unfinished("call #zz", &found(5, 8, &[])), "nothing would finish it");
    }
}
