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
use automerge::{ActorId, AutoCommit, ChangeHash, ObjId, ObjType, ROOT, ReadDoc, TextEncoding, Value};

use crate::doc::write_as;
use crate::error::Result;

/// Where each of a text's words begins: a word is with the space or the line break before it, so
/// that adding one changes none already there, and punctuation is one of its own, so that adding to
/// a sentence does not change its last word. So is each letter of a script written without spaces,
/// where a word would be a whole paragraph.
///
/// **Frozen**: devices adopting one erasure each make the same changes to a text byte for byte
/// (`Maker::text`, in `doc.rs`), so which words an edit keeps ([`steps`]) is too. A new rule needs a new tag in `Raw::to_json`, which names the actor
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
    doc.values(obj).any(|(value, _)| is_word(&value))
}

fn is_word(value: &Value<'_>) -> bool {
    value.as_str().is_some_and(|text| text.chars().nth(1).is_some())
}

/// [`has_words`], as the text at `obj` stood at `heads`.
pub(crate) fn had_words<D: ReadDoc>(doc: &D, obj: &ObjId, heads: &[ChangeHash]) -> bool {
    doc.values_at(obj, heads).any(|(value, _)| is_word(&value))
}

/// Whether `text`, put in by words, has any put in whole: one that has none is the same either way.
pub(crate) fn of_words(text: &str) -> bool {
    words(text).iter().any(|word| word.chars().nth(1).is_some())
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
    take(tx, obj, &was, &steps(&was, &now))
}

/// Makes the text at `obj` hold what it held at `heads`, one way it stood among those it has been merged
/// from, and nothing else: each piece of that kept where it is still there and put in again where it is
/// not. By the pieces themselves and never by what they say: of two that say the same, devices that
/// each kept another would between them take both out.
pub(crate) fn leave<T: Transactable + ReadDoc>(tx: &mut T, obj: &ObjId, heads: &[ChangeHash]) -> Result<()> {
    let pieces = |values: Vec<(Value<'_>, ObjId)>| -> Vec<(String, ObjId)> {
        values.into_iter().map(|(value, id)| (value.as_str().unwrap_or("\u{fffc}").to_owned(), id)).collect()
    };
    let (was, now) = (pieces(tx.values(obj).collect()), pieces(tx.values_at(obj, heads).collect()));
    let at: std::collections::BTreeMap<&ObjId, usize> = now.iter().enumerate().map(|(at, (_, id))| (id, at)).collect();
    let kept = was.iter().enumerate().filter_map(|(i, (_, id))| Some((i, *at.get(id)?))).collect();
    let (was, now): (Vec<&str>, Vec<&str>) = (was.iter().map(|(says, _)| says.as_str()).collect(), now.iter().map(|(says, _)| says.as_str()).collect());
    let steps = between(&was, &now, kept);
    take(tx, obj, &was, &steps)
}

/// Takes `steps` from what the text at `obj` holds, `was`.
fn take<T: Transactable>(tx: &mut T, obj: &ObjId, was: &[&str], steps: &[Step<'_>]) -> Result<()> {
    let encoding = tx.text_encoding();
    let mut at: usize = was.iter().map(|word| width(encoding, word)).sum();
    // From the end, so what is still to be changed stays where it was.
    for step in steps.iter().rev() {
        match step {
            Step::Keep(word) => at -= width(encoding, word),
            Step::Take(word) => {
                let width = width(encoding, word);
                at -= width;
                tx.splice_text(obj, at, isize::try_from(width).unwrap_or(isize::MAX), "")?;
            }
            Step::Put(put) => {
                let mut to = at;
                for word in *put {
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

/// The most words that may differ and still be told apart from those kept: past it, all between the
/// first and the last that differ is replaced.
const DIFFERING: usize = 1000;

/// From `was` to `now`, keeping the longest run of words both have in order.
fn steps<'a>(was: &'a [&'a str], now: &'a [&'a str]) -> Vec<Step<'a>> {
    let before = was.iter().zip(now).take_while(|(a, b)| a == b).count();
    let after = was[before..].iter().rev().zip(now[before..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (old, new) = (&was[before..was.len() - after], &now[before..now.len() - after]);
    let mut steps: Vec<Step<'a>> = was[..before].iter().map(|word| Step::Keep(word)).collect();
    steps.extend(between(old, new, kept(old, new)));
    steps.extend(was[was.len() - after..].iter().map(|word| Step::Keep(word)));
    steps
}

/// From `old` to `new`, keeping the words of `old` that `kept` has, each with where it is in `new`.
fn between<'a>(old: &'a [&'a str], new: &'a [&'a str], kept: Vec<(usize, usize)>) -> Vec<Step<'a>> {
    let mut steps = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (kept, there) in kept.into_iter().map(|(i, j)| (i, Some(j))).chain([(old.len(), None)]) {
        steps.extend(old[i..kept].iter().map(|word| Step::Take(word)));
        let put = &new[j..there.unwrap_or(new.len())];
        if !put.is_empty() {
            steps.push(Step::Put(put));
        }
        if let Some(there) = there {
            steps.push(Step::Keep(old[kept]));
            (i, j) = (kept + 1, there + 1);
        }
    }
    steps
}

/// The words of `old` that `new` keeps, in order, each with where it is in both: Myers' greedy
/// search, whose cost grows with how much differs and not with how long the texts are.
fn kept(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    // How far into `old` each number of changes reaches, by how many more words of `old` than of
    // `new` are behind it: from as many fewer as there are changes to as many more.
    let mut reached: Vec<Vec<usize>> = Vec::new();
    for changes in 0..=DIFFERING.min(old.len() + new.len()) {
        let mut row = vec![0; 2 * changes + 1];
        for lead in (0..=2 * changes).step_by(2) {
            let (mut x, _) = path(&reached, changes, lead);
            let y = |x: usize| (x + changes).wrapping_sub(lead);
            while x < old.len() && y(x) < new.len() && old[x] == new[y(x)] {
                x += 1;
            }
            row[lead] = x;
            if x == old.len() && y(x) == new.len() {
                reached.push(row);
                return back(&reached, lead);
            }
        }
        reached.push(row);
    }
    Vec::new()
}

/// Where in the old words the furthest path with `changes` and `lead` begins, before what it keeps,
/// and its lead in the row before, which counts from one fewer.
fn path(reached: &[Vec<usize>], changes: usize, lead: usize) -> (usize, usize) {
    let Some(last) = changes.checked_sub(1).map(|last| &reached[last]) else { return (0, 0) };
    if lead == 0 || (lead < 2 * changes && last[lead - 2] < last[lead]) { (last[lead], lead) } else { (last[lead - 2] + 1, lead - 2) }
}

/// The words kept along the path that ends at `lead` in the last row of `reached`.
fn back(reached: &[Vec<usize>], mut lead: usize) -> Vec<(usize, usize)> {
    let mut kept = Vec::new();
    for changes in (0..reached.len()).rev() {
        let (from, came) = path(reached, changes, lead);
        kept.extend((from..reached[changes][lead]).rev().map(|x| (x, x + changes - lead)));
        lead = came;
    }
    kept.reverse();
    kept
}

/// `after`, an edit of a text that was `before`, made to one that is `now`: the same everywhere
/// from the same texts.
pub(crate) fn edited(before: &str, after: String, now: &str) -> Result<String> {
    if before == now {
        return Ok(after);
    }
    let mut shared = AutoCommit::new();
    write_as(&mut shared, ActorId::from([0].as_slice()));
    let id = shared.put_object(ROOT, "text", ObjType::Text)?;
    shared.update_text(&id, before)?;
    let mut elsewhere = shared.fork();
    write_as(&mut elsewhere, ActorId::from([1].as_slice()));
    elsewhere.update_text(&id, now)?;
    let mut here = shared;
    write_as(&mut here, ActorId::from([2].as_slice()));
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
    fn a_long_note_edited_at_both_ends_keeps_what_another_device_did_between() {
        let word = |n: usize| format!("w{n}");
        let long: Vec<String> = (0..5000).map(word).collect();
        let with = |changes: &[(usize, &str)]| {
            let mut says = long.clone();
            changes.iter().for_each(|(at, new)| says[*at] = (*new).to_owned());
            says.join(" ")
        };
        let both = merged(&long.join(" "), &with(&[(0, "first"), (4999, "last")]), &with(&[(2500, "middle")]));
        assert!(both == with(&[(0, "first"), (2500, "middle"), (4999, "last")]), "each once, where it was");
        assert_eq!(merged("a b c", &long.join(" "), "a b c"), long.join(" "), "one put in the place of another whole");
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
