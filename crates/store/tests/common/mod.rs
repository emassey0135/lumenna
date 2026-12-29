//! What the store's tests share: two stores syncing as two devices do.

#![allow(dead_code, reason = "each test file uses what it needs")]

use lumenna_store::{Adoption, Store, SyncName, SyncState};

/// Syncs two stores as a session does: every document of the newest generation either holds,
/// then each takes in a newer one it was sent.
pub fn sync(a: &mut Store, b: &mut Store) {
    sync_only(a, b, |_| true);
}

/// [`sync`], but only the documents `only` picks are carried, as when a session is cut short:
/// each side still names every document it holds.
pub fn sync_only(a: &mut Store, b: &mut Store, only: impl Fn(&SyncName) -> bool) {
    let names: Vec<SyncName> = a.sync_documents().unwrap().into_iter().chain(b.sync_documents().unwrap()).collect();
    let newest = names.iter().map(|n| n.generation.clone()).max().unwrap();
    let mut documents: Vec<SyncName> = names.into_iter().filter(|n| n.generation == newest).collect();
    documents.sort();
    documents.dedup();
    let (mut a_adopting, mut b_adopting) = (Adoption::default(), Adoption::default());
    for name in documents.iter().filter(|name| only(name)) {
        let (mut to_b, mut to_a) = (SyncState::new(), SyncState::new());
        for _ in 0..100 {
            let from_a = a.sync_message(name, &mut to_b, &mut a_adopting).unwrap();
            let from_b = b.sync_message(name, &mut to_a, &mut b_adopting).unwrap();
            if from_a.is_none() && from_b.is_none() {
                break;
            }
            if let Some(message) = from_a {
                b.receive_sync_message(name, &mut to_a, &mut b_adopting, &message).unwrap();
            }
            if let Some(message) = from_b {
                a.receive_sync_message(name, &mut to_b, &mut a_adopting, &message).unwrap();
            }
        }
    }
    a.finish_adoption(a_adopting, &documents).unwrap();
    b.finish_adoption(b_adopting, &documents).unwrap();
}

/// Syncs `a` and `b` until neither has anything for the other.
pub fn sync_through(a: &mut Store, b: &mut Store) {
    for _ in 0..6 {
        sync(a, b);
        if a.generation() == b.generation() && a.sync_heads().unwrap() == b.sync_heads().unwrap() {
            return;
        }
    }
    panic!("the two never have the same");
}
