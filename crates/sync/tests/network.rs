//! Pairing and sync over real Iroh endpoints, on this machine and nothing else.
//!
//! `Network::LocalOnly` binds with no relay and no lookup service, and each test hands the
//! other side an address directly, so these run offline and touch no outside server.

use std::sync::{Arc, Mutex};

use lumenna_core::ProjectId;
use lumenna_core::model::Task;
use lumenna_core::order::OrderKey;
use lumenna_store::Store;
use lumenna_sync::invite::{Invitation, identity};
use lumenna_sync::node::{Handed, Network, Node};
use lumenna_sync::pairing::{Code, Typed};
use lumenna_sync::{SharedStore, SyncError};

fn store() -> SharedStore {
    Arc::new(Mutex::new(Store::open_in_memory().unwrap()))
}

fn add(store: &SharedStore, title: &str) -> Task {
    let task = Task::new(ProjectId::INBOX, title, OrderKey::middle());
    store.lock().unwrap().write(|docs| docs.put_task(&task, None)).unwrap();
    task
}

fn has(store: &SharedStore, task: &Task) -> bool {
    store.lock().unwrap().snapshot().0.tasks.contains_key(&task.id)
}

/// How a pairing went on one device: who it is paired with, else why not.
type Went = lumenna_sync::Result<lumenna_sync::invite::Paired>;

/// One device's side of a pairing, its person answering `yes`, and the words it showed.
async fn side(session: Invitation, store: SharedStore, name: &'static str, platform: &'static str, yes: bool) -> (Went, Vec<String>) {
    let me = identity(&store, name, platform).unwrap();
    let mut met = session.meet(|_| {}).await.unwrap();
    let words = met.words.clone();
    let went = async {
        if !yes {
            // A person takes a moment; one who took none would be gone before the other device had
            // words to show, which waits on for another.
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            session.refuse(met);
            return Err(SyncError::NotPaired("refused here".to_owned()));
        }
        let peer = session.agree(&mut met, &me).await?;
        session.complete(met, &store, &me, peer).await
    };
    let went = went.await;
    session.close().await;
    (went, words)
}

/// Pairs two stores, each person answering `yes_a` and `yes_b` to the words.
async fn pair(a: &SharedStore, b: &SharedStore, yes_a: bool, yes_b: bool) -> (Went, Went, Vec<String>, Vec<String>) {
    let waiting = Invitation::wait(Network::LocalOnly).await.unwrap();
    let Some(Typed::Code(code)) = Code::read(&waiting.code().unwrap()) else { panic!("its code reads back") };
    let joining = Invitation::join(Network::LocalOnly, code).await.unwrap().at(waiting.addr());
    let left = tokio::spawn(side(waiting, a.clone(), "laptop", "linux", yes_a));
    let right = tokio::spawn(side(joining, b.clone(), "phone", "android", yes_b));
    let ((left, a_words), (right, b_words)) = (left.await.unwrap(), right.await.unwrap());
    (left, right, a_words, b_words)
}

#[tokio::test]
async fn pairing_shows_the_same_words_enrolls_both_and_syncs_at_once() {
    let (a, b) = (store(), store());
    let from_a = add(&a, "written on the laptop");
    let from_b = add(&b, "written on the phone");

    let (left, right, words_a, words_b) = pair(&a, &b, true, true).await;
    let (left, right) = (left.unwrap(), right.unwrap());
    assert_eq!(words_a, words_b, "the person compares these");
    assert_eq!(words_a.len(), 3);
    assert_eq!(left.peer.name, "phone");
    assert_eq!(right.peer.name, "laptop");

    for side in [&a, &b] {
        let devices = side.lock().unwrap().snapshot().0.devices;
        let mut names: Vec<_> = devices.values().map(|d| d.name.clone()).collect();
        names.sort();
        assert_eq!(names, ["laptop", "phone"]);
        assert!(has(side, &from_a) && has(side, &from_b), "the first sync ran");
    }
}

#[tokio::test]
async fn a_no_on_either_device_pairs_nothing() {
    let (a, b) = (store(), store());
    for (yes_a, yes_b) in [(true, false), (false, true), (false, false)] {
        let (left, right, _, _) = pair(&a, &b, yes_a, yes_b).await;
        assert!(matches!(left, Err(SyncError::NotPaired(_))), "{left:?}");
        assert!(matches!(right, Err(SyncError::NotPaired(_))), "{right:?}");
        for side in [&a, &b] {
            assert!(side.lock().unwrap().snapshot().0.devices.is_empty());
        }
    }
}

#[tokio::test]
async fn pairing_again_puts_right_a_device_listed_on_one_side_alone() {
    let (a, b) = (store(), store());
    let added = add(&b, "written on the phone");
    // The phone goes once both have said yes, before it has listed the laptop.
    let waiting = Invitation::wait(Network::LocalOnly).await.unwrap();
    let Some(Typed::Code(code)) = Code::read(&waiting.code().unwrap()) else { panic!("its code reads back") };
    let joining = Invitation::join(Network::LocalOnly, code).await.unwrap().at(waiting.addr());
    let laptop = tokio::spawn(side(waiting, a.clone(), "laptop", "linux", true));
    let me = identity(&b, "phone", "android").unwrap();
    let mut met = joining.meet(|_| {}).await.unwrap();
    joining.agree(&mut met, &me).await.unwrap();
    // What it said arrives, and then nothing more does.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    joining.close().await;
    let left = laptop.await.unwrap().0.unwrap();
    assert_eq!(left.peer.name, "phone");
    assert!(left.synced.is_err(), "paired here, and not synced");
    let listed = |store: &SharedStore| store.lock().unwrap().snapshot().0.devices.len();
    assert_eq!((listed(&a), listed(&b)), (2, 0));

    let (left, right, _, _) = pair(&a, &b, true, true).await;
    assert!(left.unwrap().synced.is_ok() && right.unwrap().synced.is_ok());
    assert_eq!((listed(&a), listed(&b)), (2, 2), "each once, on both");
    assert!(has(&a, &added));
}

#[tokio::test]
async fn paired_devices_sync_later_through_their_device_keys() {
    let (a, b) = (store(), store());
    let (left, _, _, _) = pair(&a, &b, true, true).await;
    left.unwrap();

    let node_a = Node::bind(a.clone(), Network::LocalOnly).await.unwrap();
    let node_b = Node::bind(b.clone(), Network::LocalOnly).await.unwrap();
    let serving = node_a.clone();
    tokio::spawn(async move { serving.serve().await });

    let later = add(&b, "written after pairing");
    let summary = node_b.sync_with(node_a.addr()).await.unwrap();
    // Only what the two do not already hold alike: the core, not the device list.
    assert!(summary.documents >= 1);
    assert!(has(&a, &later), "it reached the laptop");

    node_a.close().await;
    node_b.close().await;
}

#[tokio::test]
async fn a_connection_is_kept_carrying_sessions_either_way_until_the_device_is_unpaired() {
    let (a, b) = (store(), store());
    let (left, _, _, _) = pair(&a, &b, true, true).await;
    left.unwrap();
    let node_a = Node::bind(a.clone(), Network::LocalOnly).await.unwrap();
    let node_b = Node::bind(b.clone(), Network::LocalOnly).await.unwrap();
    for node in [&node_a, &node_b] {
        let serving = node.clone();
        tokio::spawn(async move { serving.serve().await });
    }

    node_b.sync_with(node_a.addr()).await.unwrap();
    assert!(node_b.connected().contains(&node_a.id()), "the phone kept the connection it dialled");
    let answered = async {
        while !node_a.connected().contains(&node_b.id()) {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), answered).await.expect("the laptop kept it too");

    // The laptop's own session goes on the connection the phone opened.
    let from_a = add(&a, "written on the laptop");
    node_a.sync_with(node_b.addr()).await.unwrap();
    assert!(has(&b, &from_a), "it reached the phone");

    // Unpaired on the laptop: the next session on the kept connection is refused, and a fresh
    // dial is too, so nothing more crosses.
    let unpair = lumenna_core::edit::unpair_device(&a.lock().unwrap().snapshot().0, node_b.id()).unwrap();
    a.lock().unwrap().apply_recorded(&unpair).unwrap();
    let after = add(&b, "written after unpairing");
    assert!(node_b.sync_with(node_a.addr()).await.is_err());
    assert!(!has(&a, &after), "nothing from an unpaired device was taken in");
    assert!(!node_a.connected().contains(&node_b.id()), "the laptop let go of it");

    node_a.close().await;
    node_b.close().await;
}

#[tokio::test]
async fn unpairing_from_another_process_refuses_the_next_session_on_a_kept_connection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profile.sqlite");
    let (a, b): (SharedStore, _) = (Arc::new(Mutex::new(Store::open(&path).unwrap())), store());
    let (left, _, _, _) = pair(&a, &b, true, true).await;
    left.unwrap();
    let node_a = Node::bind(a.clone(), Network::LocalOnly).await.unwrap();
    let node_b = Node::bind(b.clone(), Network::LocalOnly).await.unwrap();
    let serving = node_a.clone();
    tokio::spawn(async move { serving.serve().await });
    node_b.sync_with(node_a.addr()).await.unwrap();

    // `lum device unpair`, beside the daemon, which has not looked at the file since.
    let mut other_process = Store::open(&path).unwrap();
    let unpair = lumenna_core::edit::unpair_device(&other_process.snapshot().0, node_b.id()).unwrap();
    other_process.apply_recorded(&unpair).unwrap();

    let after = add(&b, "written after unpairing");
    assert!(node_b.sync_with(node_a.addr()).await.is_err());
    assert!(!has(&a, &after), "nothing from an unpaired device was taken in");

    node_a.close().await;
    node_b.close().await;
}

#[tokio::test]
async fn a_device_that_was_never_paired_is_refused() {
    let (a, stranger) = (store(), store());
    let node_a = Node::bind(a.clone(), Network::LocalOnly).await.unwrap();
    let node_s = Node::bind(stranger.clone(), Network::LocalOnly).await.unwrap();
    let serving = node_a.clone();
    tokio::spawn(async move { serving.serve().await });

    // The stranger does not list the laptop either, so it will not even dial.
    let refused = node_s.sync_with(node_a.addr()).await;
    assert!(matches!(refused, Err(SyncError::Refused(_))), "{refused:?}");

    // Even with the laptop forced into its own roster, the laptop's roster is what decides.
    let laptop = lumenna_core::model::Device {
        node_id: node_a.id(),
        name: "laptop".to_owned(),
        platform: "linux".to_owned(),
        paired_at: lumenna_core::time::now(),
        last_seen: lumenna_core::time::now(),
        schema: 1,
        accounts: Vec::new(),
    };
    stranger.lock().unwrap().write(|docs| docs.put_device(&laptop, None)).unwrap();
    let secret = add(&stranger, "planted by a stranger");
    assert!(node_s.sync_with(node_a.addr()).await.is_err());
    assert!(!has(&a, &secret), "nothing from an unpaired device was taken in");

    node_a.close().await;
    node_s.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_is_handed_to_a_paired_device_alone_and_what_it_says_comes_back() {
    let (a, b, stranger) = (store(), store(), store());
    pair(&a, &b, true, true).await.0.unwrap();
    let node_a = Node::bind(a.clone(), Network::LocalOnly).await.unwrap();
    let node_b = Node::bind(b.clone(), Network::LocalOnly).await.unwrap();
    let node_s = Node::bind(stranger, Network::LocalOnly).await.unwrap();
    for node in [&node_a, &node_b] {
        let serving = node.clone();
        tokio::spawn(async move { serving.serve().await });
    }
    assert_eq!(node_a.hand(node_b.addr(), b"one").await.unwrap(), Handed::Refused("it takes no sign-ins".to_owned()));
    let taken = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&taken);
    let from = node_a.id();
    node_b.take_with(Arc::new(move |peer, bytes| {
        assert_eq!(peer, from);
        if bytes == b"shut" {
            return Err("its keychain is locked".to_owned());
        }
        kept.lock().unwrap().push(bytes);
        Ok(())
    }));
    assert_eq!(node_a.hand(node_b.addr(), b"two").await.unwrap(), Handed::Taken);
    assert_eq!(node_a.hand(node_b.addr(), b"shut").await.unwrap(), Handed::Refused("its keychain is locked".to_owned()));
    // A session goes on beside it, over the connection it always had.
    node_a.sync_with(node_b.addr()).await.unwrap();
    assert!(node_a.hand(node_s.addr(), b"three").await.is_err(), "to nobody that is not paired");
    assert!(node_s.hand(node_b.addr(), b"four").await.is_err());
    assert_eq!(*taken.lock().unwrap(), [b"two".to_vec()]);
    for node in [node_a, node_b, node_s] {
        node.close().await;
    }
}
