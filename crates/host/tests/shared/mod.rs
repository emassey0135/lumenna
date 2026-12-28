//! What several of these tests do with two profiles.

use lumenna_host::Lumenna;

/// Syncs two profiles as a session does: every document of the newest generation either holds,
/// then each takes in a newer one it was sent.
pub fn sync(a: &Lumenna, b: &Lumenna) {
    use lumenna_store::{Adoption, SyncState};
    let (mut a, mut b) = (a.store(), b.store());
    let mut documents: Vec<_> = a.sync_documents().unwrap().into_iter().chain(b.sync_documents().unwrap()).collect();
    let newest = documents.iter().map(|name| name.generation.clone()).max().unwrap();
    documents.retain(|name| name.generation == newest);
    documents.sort();
    documents.dedup();
    let (mut a_adopting, mut b_adopting) = (Adoption::default(), Adoption::default());
    for name in &documents {
        let (mut to_b, mut to_a) = (SyncState::new(), SyncState::new());
        loop {
            let from_a = a.sync_message(name, &mut to_b, &mut a_adopting).unwrap();
            let from_b = b.sync_message(name, &mut to_a, &mut b_adopting).unwrap();
            if let Some(message) = &from_a {
                b.receive_sync_message(name, &mut to_a, &mut b_adopting, message).unwrap();
            }
            if let Some(message) = &from_b {
                a.receive_sync_message(name, &mut to_b, &mut a_adopting, message).unwrap();
            }
            if from_a.is_none() && from_b.is_none() {
                break;
            }
        }
    }
    a.finish_adoption(a_adopting, &documents).unwrap();
    b.finish_adoption(b_adopting, &documents).unwrap();
}
