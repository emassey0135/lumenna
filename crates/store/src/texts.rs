//! Texts edited in two places at once.

use automerge::transaction::Transactable;
use automerge::{ActorId, AutoCommit, ObjType, ROOT, ReadDoc};

use crate::error::Result;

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
