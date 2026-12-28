//! Which changes a history had: what a rebuild says it was begun from.

use std::collections::BTreeMap;

use automerge::Change;

use crate::doc::Doc;

/// How much of an actor's identifier tells it from another: they are random, and among a million
/// of them two alike in this much are not to be met with. Every process that ever wrote is named
/// here for good, so each byte is one more of them all.
const NAMED_BY: usize = 6;

/// Changes, as each actor's highest sequence number: a change is held only with every one its
/// actor made before it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Seen(BTreeMap<[u8; NAMED_BY], u64>);

impl Seen {
    /// Every change `doc` holds.
    pub(crate) fn of(doc: &mut Doc) -> Self {
        let mut seen = Self::default();
        for change in doc.changes() {
            seen.note(named(&change), change.seq());
        }
        seen
    }

    fn note(&mut self, actor: [u8; NAMED_BY], seq: u64) {
        let highest = self.0.entry(actor).or_default();
        *highest = seq.max(*highest);
    }

    /// Adds everything `other` names.
    pub(crate) fn join(&mut self, other: &Self) {
        other.0.iter().for_each(|(actor, seq)| self.note(*actor, *seq));
    }

    /// Whether `change` is among them.
    pub(crate) fn holds(&self, change: &Change) -> bool {
        self.0.get(&named(change)).is_some_and(|highest| *highest >= change.seq())
    }

    /// As text: in hexadecimal, for each sequence number, every actor whose highest it is. Most
    /// made one change and no more (each run of `lum` is an actor), so its number is said once
    /// for all of them; the document's own compression takes back what hexadecimal adds.
    pub(crate) fn encode(&self) -> String {
        let mut by_seq: BTreeMap<u64, Vec<&[u8; NAMED_BY]>> = BTreeMap::new();
        for (actor, seq) in &self.0 {
            by_seq.entry(*seq).or_default().push(actor);
        }
        let mut text = String::new();
        for (seq, actors) in by_seq {
            text.push_str(&format!("{seq:x}:"));
            actors.into_iter().flatten().for_each(|byte| text.push_str(&format!("{byte:02x}")));
            text.push(' ');
        }
        text
    }

    /// What [`encode`](Self::encode) wrote; `None` for what does not read.
    pub(crate) fn decode(text: &str) -> Option<Self> {
        let mut seen = Self::default();
        for said in text.split_ascii_whitespace() {
            let (seq, actors) = said.split_once(':')?;
            let seq = u64::from_str_radix(seq, 16).ok()?;
            let (actors, left) = actors.as_bytes().as_chunks::<{ NAMED_BY * 2 }>();
            if !left.is_empty() {
                return None;
            }
            for actor in actors {
                let number = u64::from_str_radix(std::str::from_utf8(actor).ok()?, 16).ok()?;
                let bytes = number.to_be_bytes();
                seen.note(*bytes.last_chunk()?, seq);
            }
        }
        Some(seen)
    }
}

/// What names `change`'s actor.
fn named(change: &Change) -> [u8; NAMED_BY] {
    let mut name = [0; NAMED_BY];
    name.iter_mut().zip(change.actor_id().to_bytes()).for_each(|(to, from)| *to = *from);
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_seen_reads_back_as_it_was_said() {
        let mut seen = Seen::default();
        for (actor, seq) in [([0; NAMED_BY], 1), ([0xff; NAMED_BY], 1), ([1, 2, 3, 4, 5, 6], 40_000)] {
            seen.note(actor, seq);
        }
        assert_eq!(Seen::decode(&seen.encode()), Some(seen));
        assert_eq!(Seen::decode(""), Some(Seen::default()));
        for unread in ["1", "1:0102", "x:010203040506", "1:01020304050g"] {
            assert_eq!(Seen::decode(unread), None, "{unread}");
        }
    }
}
