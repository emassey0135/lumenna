//! What would finish a line's last word, offered once the line is entered.
//!
//! The reader's text field hands the app the line only as it is confirmed, never as it is typed,
//! so nothing can complete inside it. What can be done is BTSpeak's last pass: a line that ends in
//! a name begun and not finished (`#wo`, when the project is Work or Workshop; the core's
//! `typing::ends_unfinished`) is offered what would finish it from a list, and the line goes on
//! with the one chosen, or as typed when none is.

use bread_ui::Ctx;
use lumenna_records::Syntax;

use crate::state::Lumenna;

/// `text`, entered in a line written in `syntax`, finished as the person chooses, handed to `then`;
/// handed on as it is where nothing would finish it.
pub fn finished(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, text: String, syntax: Option<Syntax>, then: impl FnOnce(&mut Lumenna, &mut Ctx<Lumenna>, String) + 'static) {
    let Some(syntax) = syntax else { return then(lumenna, ui, text) };
    let end = u32::try_from(text.len()).unwrap_or(u32::MAX);
    let found = match lumenna.app.complete(text.clone(), end, syntax) {
        Ok(found) if lumenna_app::typing::ends_unfinished(&text, &found) => found,
        _ => return then(lumenna, ui, text),
    };
    let lines = found.candidates.iter().map(lumenna_app::speech::candidate).collect();
    let said = if found.announcement.is_empty() { lumenna.words.quick_add.show_completions.clone() } else { found.announcement.clone() };
    ui.say(said);
    ui.choose(lines, 0, move |lumenna: &mut Lumenna, ui, chosen| {
        let text = match chosen.and_then(|at| found.candidates.get(at)) {
            Some(candidate) => lumenna_app::typing::splice(&lumenna_app::typing::Line { text, ..Default::default() }, found.start, found.end, &candidate.text).text,
            None => text,
        };
        then(lumenna, ui, text);
    });
}
