//! Texts, notes above all: how one is kept, and edited in two places at once.
//!
//! A text is an Automerge text, which merges what several devices do to it. It holds an operation
//! for each piece put into it, and every operation costs memory and time each time the store is
//! opened, so a text is put in **word by word** ([`words`]) rather than character by character: ten
//! thousand notes of thirty words open in a quarter of the time and a third of the memory. What two
//! devices do to one note merges as it would by characters, but that a word both changed is there
//! twice, each whole, rather than cut into one that neither wrote.
//!
//! A word is taken out whole, so every write goes by words once a text has any. A build from before
//! takes characters out one at a time and cannot, so texts go in by characters until every device
//! follows words ([`lumenna_core::model::TEXTS_BY_WORD`]).

use automerge::transaction::Transactable;
use automerge::{ActorId, AutoCommit, ObjId, ObjType, ROOT, ReadDoc, ScalarValue, TextEncoding, Value};

use crate::error::Result;

/// Where each of a text's words begins: a word is with the space or the line break before it, so
/// that adding one changes none already there, and punctuation is one of its own, so that adding to
/// a sentence does not change its last word. So is each letter of a script written without spaces,
/// where a word would be a whole paragraph.
///
/// **Frozen**: devices adopting one erasure each make the same changes to a text byte for byte
/// (`Maker::text`, in `doc.rs`). A new rule needs a new tag in `Raw::to_json`, which names the actor
/// those are made under.
fn begins(text: &str) -> impl Iterator<Item = usize> {
    #[derive(Clone, Copy, PartialEq)]
    enum Of {
        Space,
        Word,
        /// Never with what is before it, but a space.
        Alone,
    }
    let mut last = None;
    text.char_indices().filter_map(move |(at, c)| {
        let of = if c.is_whitespace() {
            Of::Space
        } else if c.is_ascii_punctuation() || unspaced(c) {
            Of::Alone
        } else {
            Of::Word
        };
        let begins = last.is_none_or(|last| last != Of::Space && (last != of || of == Of::Alone));
        last = Some(of);
        begins.then_some(at)
    })
}

/// Whether a letter is of a script written without spaces between its words: Thai, Lao, Burmese,
/// Khmer, Chinese and Japanese, with Korean's among them.
fn unspaced(c: char) -> bool {
    matches!(c, '\u{0e00}'..='\u{0eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}'
        | '\u{2e80}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}')
}

/// `text` cut at each of `begins`, the first of them its start.
fn cut(text: &str, begins: impl Iterator<Item = usize>) -> Vec<&str> {
    let mut begins = begins.peekable();
    let mut words = Vec::new();
    while let Some(from) = begins.next() {
        words.push(&text[from..begins.peek().copied().unwrap_or(text.len())]);
    }
    words
}

/// A text's words, which joined are the text.
fn words(text: &str) -> Vec<&str> {
    cut(text, begins(text))
}

/// The text at `obj`, and where each of its words begins that was put in as one or by characters:
/// what was put in whole cannot be cut, whatever a build that put it there took for a word.
fn stands<D: ReadDoc>(doc: &D, obj: &ObjId) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut put = std::collections::BTreeSet::new();
    for (value, _) in doc.values(obj) {
        put.insert(text.len());
        match value.as_str() {
            Some(piece) => text.push_str(piece),
            // What a text says of anything else in it.
            None => text.push('\u{fffc}'),
        }
    }
    let begins = begins(&text).filter(|at| put.contains(at)).collect();
    (text, begins)
}

/// Whether the text at `obj` has any word put in whole.
pub(crate) fn has_words<D: ReadDoc>(doc: &D, obj: &ObjId) -> bool {
    doc.values(obj).any(|(value, _)| matches!(value, Value::Scalar(value) if matches!(&*value, ScalarValue::Str(text) if text.chars().nth(1).is_some())))
}

/// Makes the text at `obj` say `now`, changing only what differs: by words where `by_word`, or
/// where it has any already.
pub(crate) fn write<T: Transactable>(tx: &mut T, obj: &ObjId, now: &str, by_word: bool) -> Result<()> {
    if !by_word && !has_words(tx, obj) {
        tx.update_text(obj, now)?;
        return Ok(());
    }
    let (was, at) = stands(tx, obj);
    let (was, now) = (cut(&was, at.into_iter()), words(now));
    let encoding = tx.text_encoding();
    let mut at: usize = was.iter().map(|word| width(encoding, word)).sum();
    // From the end, so what is still to be changed stays where it was.
    for step in steps(&was, &now).into_iter().rev() {
        match step {
            Step::Keep(word) => at -= width(encoding, word),
            Step::Take(word) => {
                let width = width(encoding, word);
                at -= width;
                tx.splice_text(obj, at, isize::try_from(width).unwrap_or(isize::MAX), "")?;
            }
            Step::Put(put) => {
                let mut to = at;
                for word in put {
                    tx.insert(obj, to, *word)?;
                    to += width(encoding, word);
                }
            }
        }
    }
    Ok(())
}

/// How long `text` is as positions in a text are counted.
fn width(encoding: TextEncoding, text: &str) -> usize {
    match encoding {
        TextEncoding::UnicodeCodePoint | TextEncoding::GraphemeCluster => text.chars().count(),
        TextEncoding::Utf8CodeUnit => text.len(),
        TextEncoding::Utf16CodeUnit => text.encode_utf16().count(),
    }
}

/// One step from a text's words to another's.
enum Step<'a> {
    Keep(&'a str),
    Take(&'a str),
    /// These, all in one place, in order.
    Put(&'a [&'a str]),
}

/// The most words compared with each other in search of those kept: past it, what differs is
/// replaced whole.
const COMPARED: usize = 250_000;

/// From `was` to `now`, keeping the longest run of words both have in order.
fn steps<'a>(was: &'a [&'a str], now: &'a [&'a str]) -> Vec<Step<'a>> {
    let before = was.iter().zip(now).take_while(|(a, b)| a == b).count();
    let after = was[before..].iter().rev().zip(now[before..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (old, new) = (&was[before..was.len() - after], &now[before..now.len() - after]);
    let mut steps: Vec<Step<'a>> = was[..before].iter().map(|word| Step::Keep(word)).collect();
    if old.len().saturating_mul(new.len()) > COMPARED {
        steps.extend(old.iter().map(|word| Step::Take(word)));
        steps.push(Step::Put(new));
    } else {
        // The longest run kept from each pair of places on.
        let across = new.len() + 1;
        let mut longest = vec![0_u32; (old.len() + 1) * across];
        for i in (0..old.len()).rev() {
            for j in (0..new.len()).rev() {
                longest[i * across + j] = if old[i] == new[j] {
                    longest[(i + 1) * across + j + 1] + 1
                } else {
                    longest[(i + 1) * across + j].max(longest[i * across + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < old.len() || j < new.len() {
            let from = j;
            while i < old.len() && !(j < new.len() && old[i] == new[j]) && (j == new.len() || longest[(i + 1) * across + j] >= longest[i * across + j + 1]) {
                steps.push(Step::Take(old[i]));
                i += 1;
            }
            while j < new.len() && !(i < old.len() && old[i] == new[j]) && (i == old.len() || longest[i * across + j + 1] > longest[(i + 1) * across + j]) {
                j += 1;
            }
            if j > from {
                steps.push(Step::Put(&new[from..j]));
            }
            while i < old.len() && j < new.len() && old[i] == new[j] {
                steps.push(Step::Keep(old[i]));
                i += 1;
                j += 1;
            }
        }
    }
    steps.extend(was[was.len() - after..].iter().map(|word| Step::Keep(word)));
    steps
}

/// `after`, an edit of a text that was `before`, made to one that is `now`: the same everywhere
/// from the same texts.
pub(crate) fn edited(before: &str, after: String, now: &str) -> Result<String> {
    if before == now {
        return Ok(after);
    }
    let mut shared = AutoCommit::new().with_actor(ActorId::from([0].as_slice()));
    let id = shared.put_object(ROOT, "text", ObjType::Text)?;
    shared.update_text(&id, before)?;
    let mut elsewhere = shared.fork().with_actor(ActorId::from([1].as_slice()));
    elsewhere.update_text(&id, now)?;
    let mut here = shared.with_actor(ActorId::from([2].as_slice()));
    here.update_text(&id, &after)?;
    here.merge(&mut elsewhere)?;
    Ok(here.text(&id)?)
}

/// `typed`, an edit of a text begun from `from`, made to that text as it is `now`: whatever was
/// done to it meanwhile is kept beside the edit, as a merge of the two keeps it.
#[must_use]
pub fn edited_over(from: &str, typed: String, now: &str) -> String {
    edited(from, typed.clone(), now).unwrap_or(typed)
}

#[cfg(test)]
mod tests {
    use automerge::transaction::Transactable;
    use automerge::{AutoCommit, ObjId, ObjType, ROOT, ReadDoc};
    use proptest::prelude::*;

    use super::{has_words, words, write};

    fn text(says: &str, by_word: bool) -> (AutoCommit, ObjId) {
        let mut doc = AutoCommit::new();
        let id = doc.put_object(ROOT, "notes", ObjType::Text).unwrap();
        write(&mut doc, &id, says, by_word).unwrap();
        (doc, id)
    }

    /// What two devices make of a note that says `was`, one having it say `a` and the other `b`.
    fn merged(was: &str, a: &str, b: &str) -> String {
        let (mut one, id) = text(was, true);
        let mut other = one.fork();
        write(&mut one, &id, a, true).unwrap();
        write(&mut other, &id, b, true).unwrap();
        one.merge(&mut other).unwrap();
        one.text(&id).unwrap()
    }

    #[test]
    fn a_text_is_its_words_each_after_its_space() {
        assert_eq!(words("Call at 9.30.\n\n- 👍🏽  ok "), ["Call", " at", " 9", ".", "30", ".", "\n\n-", " 👍🏽", "  ok", " "]);
        assert_eq!(words(" a"), [" a"]);
        assert_eq!(words("牛乳を 買う。ok"), ["牛", "乳", "を", " 買", "う", "。", "ok"]);
        assert!(words("").is_empty());
    }

    #[test]
    fn a_note_costs_an_operation_a_word_and_an_edit_only_the_words_it_changes() {
        let (mut doc, id) = text("Ask about May.\nPark at the back.", true);
        assert_eq!(doc.values(&id).count(), 9);
        let before = doc.get_heads();
        write(&mut doc, &id, "Ask about June.\nPark at the back.\nRing", true).unwrap();
        let ops: usize = doc.get_changes(&before).iter().map(|change| change.len()).sum();
        assert_eq!(ops, 3, "a word taken out, another put in, a line added");
    }

    #[test]
    fn two_devices_editing_a_note_keep_both_edits_and_no_word_is_cut_apart() {
        assert_eq!(merged("Milk.\nEggs.", "Oat milk.\nEggs.", "Milk.\nEggs.\nBread."), "Oat milk.\nEggs.\nBread.");
        let one_word = merged("Meet at noon.", "Meet at one.", "Meet at two.");
        assert!(["Meet at one two.", "Meet at two one."].contains(&one_word.as_str()), "{one_word}");
        let both_add = merged("Call Bob", "Call Bob at five", "Call Bob about May");
        assert!(["Call Bob at five about May", "Call Bob about May at five"].contains(&both_add.as_str()), "{both_add}");
    }

    #[test]
    fn a_text_kept_by_characters_stays_so_until_every_device_follows_words() {
        let (mut doc, id) = text("Meet at noon.", false);
        assert!(!has_words(&doc, &id));
        write(&mut doc, &id, "Meet at one.", false).unwrap();
        assert!(!has_words(&doc, &id));
        write(&mut doc, &id, "Meet at one. Bring tea.", true).unwrap();
        assert!(has_words(&doc, &id));
        // Then always, whatever is asked: a word cannot be taken apart.
        write(&mut doc, &id, "Meet at one. Bring coffee.", false).unwrap();
        assert_eq!(doc.text(&id).unwrap(), "Meet at one. Bring coffee.");
    }

    proptest! {
        #[test]
        fn a_text_written_is_the_text_read_whatever_stood_there(texts in proptest::collection::vec(("[ab.!牛👍🏽é\n ]{0,24}", any::<bool>()), 1..6)) {
            let (mut doc, id) = text("", true);
            for (says, by_word) in texts {
                write(&mut doc, &id, &says, by_word).unwrap();
                prop_assert_eq!(doc.text(&id).unwrap(), says.clone());
                let mut loaded = AutoCommit::load(&doc.save()).unwrap();
                prop_assert_eq!(loaded.text(&id).unwrap(), says);
                loaded.get_heads();
            }
        }

        /// Merged texts hold words put in apart, which may have no space between them.
        #[test]
        fn a_merged_text_is_written_as_any_is(texts in proptest::array::uniform4("[ab.\n ]{0,16}")) {
            let [was, a, b, now] = texts;
            let (mut one, id) = text(&was, true);
            let mut other = one.fork();
            write(&mut one, &id, &a, true).unwrap();
            write(&mut other, &id, &b, true).unwrap();
            one.merge(&mut other).unwrap();
            write(&mut one, &id, &now, true).unwrap();
            prop_assert_eq!(one.text(&id).unwrap(), now);
        }
    }
}
