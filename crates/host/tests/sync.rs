//! Pairing and the sync service, end to end through the surface, offline.
//!
//! `Reach::LocalOnly` uses no relay and no lookup service: the devices find each other by
//! mDNS on this machine, as two devices on one network would.
#![cfg(feature = "sync")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use lumenna_host::types::PairedWith;
use lumenna_host::{Lumenna, PairBy, PairingAnswers, PairingNote, PairingStep, Reach, SyncListener};
use lumenna_sync::invite::Invitation;
use lumenna_sync::node::Network;
use lumenna_sync::pairing::{Code, Identity, Typed};

/// One device's side of a pairing, its person answering each set of words as `reply` says, in turn:
/// `None` leaves them unanswered. Its code goes to `code`.
fn pair_as(
    lumenna: &Lumenna,
    by: PairBy,
    (name, platform): (&str, &str),
    code: Option<&mpsc::Sender<String>>,
    mut reply: impl FnMut(Vec<String>) -> Option<bool>,
    mut note: impl FnMut(PairingNote),
) -> lumenna_host::Result<PairedWith> {
    let answers = PairingAnswers::default();
    lumenna.pair(by, Reach::LocalOnly, name.into(), platform.into(), &answers, |step| match step {
        PairingStep::Code(shown) => code.expect("only one that waits shows a code").send(shown).unwrap(),
        PairingStep::Words { number, words } => {
            if let Some(matched) = reply(words) {
                assert!(answers.answer(number, matched), "it is asked about");
                assert!(!answers.answer(number, !matched), "and only once");
            }
        }
        PairingStep::Note(told) => note(told),
    })
}

/// Joins with `code` as a phone whose person says the words match.
fn join(lumenna: &Lumenna, code: &str) -> lumenna_host::Result<PairedWith> {
    pair_as(lumenna, PairBy::Join(code.to_owned()), ("phone", "ios"), None, |_| Some(true), |_| {})
}

#[derive(Default)]
struct Count(AtomicUsize);

impl SyncListener for Count {
    fn changed(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn titles(lumenna: &Lumenna) -> Vec<String> {
    lumenna.list_tasks("").unwrap().rows.into_iter().map(|row| row.title).collect()
}

fn eventually(within: Duration, check: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < within {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    check()
}

/// Pairs two fresh stores by code, as a phone and a laptop would. Others may be pairing on this
/// network at the same moment, tests among them: a code meets only the device given it.
fn paired() -> (tempfile::TempDir, Arc<Lumenna>, Arc<Lumenna>) {
    let dir = tempfile::tempdir().unwrap();
    let a = Arc::new(Lumenna::open_at(&dir.path().join("a")).unwrap());
    let b = Arc::new(Lumenna::open_at(&dir.path().join("b")).unwrap());
    a.add_task("written on a before pairing").unwrap();

    let (code, heard) = mpsc::channel();
    let waiting = {
        let a = Arc::clone(&a);
        std::thread::spawn(move || {
            let mut shown = Vec::new();
            let paired = pair_as(&a, PairBy::Wait, ("laptop", "macos"), Some(&code), |words| {
                shown = words;
                Some(true)
            }, |_| {});
            (paired, shown)
        })
    };
    let code = heard.recv_timeout(Duration::from_secs(30)).unwrap();
    let mut shown = Vec::new();
    let joined = pair_as(&b, PairBy::Join(code), ("phone", "ios"), None, |words| {
        shown = words;
        Some(true)
    }, |_| {});
    let (waited, shown_there) = waiting.join().unwrap();

    assert_eq!(joined.unwrap().name, "laptop");
    assert_eq!(waited.unwrap().name, "phone");
    assert_eq!(shown, shown_there, "both devices showed the same words");
    (dir, a, b)
}

#[test]
fn pairing_by_code_enrolls_both_devices_and_brings_everything_across() {
    let (_dir, a, b) = paired();
    assert_eq!(a.devices().unwrap().devices.len(), 2);
    assert_eq!(b.devices().unwrap().devices.len(), 2);
    // Each said its version while pairing, so neither shows the other as behind.
    for device in a.devices().unwrap().devices {
        assert_eq!(device.schema_version, lumenna_core::model::SCHEMA_VERSION, "{}", device.name);
    }
    assert!(titles(&b).contains(&"written on a before pairing".to_owned()));
}

/// A laptop that waits, its person replying in turn as `replies` has it, and a phone's store to join
/// with; the code, and what the laptop's pairing came to with the notes it heard.
#[expect(clippy::type_complexity, reason = "what a test takes apart")]
fn waiting(
    replies: Vec<Option<bool>>,
) -> (tempfile::TempDir, Arc<Lumenna>, Lumenna, String, std::thread::JoinHandle<(lumenna_host::Result<PairedWith>, Vec<PairingNote>)>) {
    let dir = tempfile::tempdir().unwrap();
    let a = Arc::new(Lumenna::open_at(&dir.path().join("a")).unwrap());
    let b = Lumenna::open_at(&dir.path().join("b")).unwrap();
    let (code, heard) = mpsc::channel();
    let went = {
        let a = Arc::clone(&a);
        std::thread::spawn(move || {
            let (mut replies, mut notes) = (replies.into_iter(), Vec::new());
            let reply = |_| replies.next().expect("words shown more often than the test means");
            (pair_as(&a, PairBy::Wait, ("laptop", "macos"), Some(&code), reply, |note| notes.push(note)), notes)
        })
    };
    let code = heard.recv_timeout(Duration::from_secs(30)).unwrap();
    (dir, a, b, code, went)
}

#[test]
fn a_no_to_the_words_goes_back_to_waiting_and_the_same_code_then_pairs() {
    let (_dir, a, b, code, waiting) = waiting(vec![Some(false), Some(true)]);
    // Its person has not answered yet, and is not left with words nobody else shows.
    let refused = pair_as(&b, PairBy::Join(code.clone()), ("phone", "ios"), None, |_| None, |_| {}).unwrap_err();
    assert!(refused.message().contains("the other device said the words did not match"), "{}", refused.message());
    for store in [&*a, &b] {
        assert_eq!(store.devices().unwrap().devices.len(), 0, "nothing was written");
    }
    assert_eq!(join(&b, &code).unwrap().name, "laptop");
    let (paired, notes) = waiting.join().unwrap();
    assert_eq!(paired.unwrap().name, "phone");
    assert_eq!(notes, [PairingNote::Refused], "said once, as it went back to waiting");
}

#[test]
fn words_the_other_person_refuses_first_are_taken_back_and_it_goes_on_waiting() {
    let (_dir, _a, b, code, waiting) = waiting(vec![None, Some(true)]);
    let says_no = |_| {
        // Sooner than anyone reads them, but not before the laptop shows them too.
        std::thread::sleep(Duration::from_secs(1));
        Some(false)
    };
    let refused = pair_as(&b, PairBy::Join(code.clone()), ("phone", "ios"), None, says_no, |_| {}).unwrap_err();
    assert!(refused.message().contains("you said the words did not match"), "{}", refused.message());
    assert_eq!(join(&b, &code).unwrap().name, "laptop");
    let (paired, notes) = waiting.join().unwrap();
    assert_eq!(paired.unwrap().name, "phone");
    assert!(matches!(&notes[..], [PairingNote::Again(why)] if why.contains("said the words did not match")), "{notes:?}");
}

#[test]
fn a_device_nobody_is_at_is_paired_by_its_token_without_words_and_only_once() {
    let dir = tempfile::tempdir().unwrap();
    let server = Arc::new(Lumenna::open_at(&dir.path().join("server")).unwrap());
    let phone = Lumenna::open_at(&dir.path().join("phone")).unwrap();
    let by_token = |server: &Lumenna, token: &str| {
        server.pair_by_token(token, Reach::LocalOnly, ("server".into(), "linux".into()), &PairingAnswers::default(), |why| panic!("{why}"))
    };
    let given_to = |phone: &Lumenna, token: &str| {
        pair_as(phone, PairBy::Join(token.to_owned()), ("phone", "ios"), None, |_| panic!("no words are shown"), |_| {})
    };
    let token = lumenna_host::pairing_token().unwrap();
    // A code's worth of it is no token, since a code is only ever good with the words.
    assert!(by_token(&server, &token[..29]).unwrap_err().message().contains("not a pairing token"));

    let waiting = {
        let (server, token) = (Arc::clone(&server), token.clone());
        std::thread::spawn(move || by_token(&server, &token))
    };
    assert!(given_to(&phone, &lumenna_host::pairing_token().unwrap()).is_err(), "another token finds nobody");
    assert_eq!(given_to(&phone, &token).unwrap().name, "server");
    assert_eq!(waiting.join().unwrap().unwrap().expect("it was paired").name, "phone");
    for store in [&*server, &phone] {
        assert_eq!(store.devices().unwrap().devices.len(), 2);
    }

    let later = lumenna_host::pairing_token().unwrap();
    assert!(by_token(&server, &later).unwrap().is_none(), "it has a device by now");
    server.unpair_device("phone").unwrap();
    for spent in [&token, &later] {
        assert!(by_token(&server, spent).unwrap().is_none(), "one unpaired since is not let in again by an old file");
    }
}

#[test]
fn a_token_lets_nobody_in_once_the_device_was_paired_another_way() {
    let dir = tempfile::tempdir().unwrap();
    let store = |name: &str| Lumenna::open_at(&dir.path().join(name)).unwrap();
    let (server, late) = (Arc::new(store("server")), store("late"));
    let token = lumenna_host::pairing_token().unwrap();
    let waiting = {
        let (server, token) = (Arc::clone(&server), token.clone());
        std::thread::spawn(move || {
            server.pair_by_token(&token, Reach::LocalOnly, ("server".into(), "linux".into()), &PairingAnswers::default(), |_| {})
        })
    };
    // As pairing it from a terminal meanwhile would.
    server.store().write(|docs| docs.put_device(&other_device(), None)).unwrap();
    std::thread::sleep(Duration::from_secs(3));
    assert!(pair_as(&late, PairBy::Join(token), ("phone", "ios"), None, |_| None, |_| {}).is_err());
    assert!(waiting.join().unwrap().unwrap().is_none());
    assert_eq!(server.devices().unwrap().devices.len(), 1);
    assert_eq!(late.devices().unwrap().devices.len(), 0, "nor is it listed there");
}

#[test]
fn giving_up_while_the_words_are_asked_about_ends_the_pairing_on_both() {
    let (_dir, a, b, code, waiting) = waiting(vec![None]);
    drop(waiting);
    let answers = PairingAnswers::default();
    let started = Instant::now();
    let ended = b.pair(PairBy::Join(code), Reach::LocalOnly, "phone".into(), "ios".into(), &answers, |step| {
        if matches!(step, PairingStep::Words { .. }) {
            answers.give_up();
        }
    });
    assert!(ended.unwrap_err().message().contains("cancelled"));
    assert!(started.elapsed() < Duration::from_secs(20), "nothing is waited for");
    assert_eq!(a.devices().unwrap().devices.len(), 0);

    // And one given up before it began.
    let answers = PairingAnswers::default();
    answers.give_up();
    let ended = b.pair(PairBy::Wait, Reach::LocalOnly, "phone".into(), "ios".into(), &answers, |_| {});
    assert!(ended.unwrap_err().message().contains("cancelled"));
}

#[test]
fn a_device_that_goes_once_both_have_said_yes_is_paired_and_its_first_sync_said_to_have_failed() {
    let (_dir, a, _b, code, waiting) = waiting(vec![Some(true)]);
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let Some(Typed::Code(code)) = Code::read(&code) else { panic!("its code reads back") };
        let phone = Invitation::join(Network::LocalOnly, code).await.unwrap();
        let mut met = phone.meet(|_| {}).await.unwrap();
        let me = Identity { node_id: iroh_key(), name: "phone".into(), platform: "ios".into(), schema: 1 };
        phone.agree(&mut met, &me).await.unwrap();
        // What it said arrives, and then nothing more does.
        tokio::time::sleep(Duration::from_secs(1)).await;
        phone.close().await;
    });
    let paired = waiting.join().unwrap().0.unwrap();
    assert_eq!((paired.name.as_str(), paired.announcement.as_str()), ("phone", "Paired with phone."));
    assert!(paired.notices[0].starts_with("The first sync did not finish: "), "{:?}", paired.notices);
    assert_eq!(a.devices().unwrap().devices.len(), 2);
}

/// A device key nobody else has.
fn iroh_key() -> String {
    iroh::SecretKey::generate().public().to_string()
}

#[test]
fn what_is_not_a_code_is_refused_and_an_older_builds_says_to_update() {
    let dir = tempfile::tempdir().unwrap();
    let a = Lumenna::open_at(&dir.path().join("a")).unwrap();
    let join = |code: &str| join(&a, code).unwrap_err().message().to_owned();
    assert!(join("not-a-code").contains("'not-a-code' is not a pairing code"));
    // As a build from before shows it: a key, whole.
    let older = join("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
    assert!(older.contains("Update Lumenna on the other device"), "{older}");
}

#[test]
fn running_services_send_each_others_edits_on_without_being_asked() {
    let (_dir, a, b) = paired();
    let heard_on_a = Arc::new(Count::default());
    let heard_on_b = Arc::new(Count::default());
    let service_a = a.start_sync(Reach::LocalOnly, heard_on_a.clone()).unwrap();
    let service_b = b.start_sync(Reach::LocalOnly, heard_on_b.clone()).unwrap();
    assert!(a.sync_status().unwrap().running);

    // Written through the same connection the service uses, which `refresh` cannot see:
    // the service has to notice it from the documents themselves.
    b.add_task("written on b while both run").unwrap();
    assert!(
        eventually(Duration::from_secs(60), || titles(&a)
            .contains(&"written on b while both run".to_owned())),
        "a never received b's edit"
    );
    assert!(
        eventually(Duration::from_secs(5), || heard_on_a.0.load(Ordering::SeqCst) > 0),
        "a's listener was never told"
    );

    service_a.stop();
    service_b.stop();
    assert!(!a.endpoint_held().unwrap(), "stopping lets go of the endpoint");
}

#[test]
fn each_devices_row_says_whether_it_is_connected_now_in_every_process_while_something_syncs_here() {
    let (dir, a, b) = paired();
    let phone = |on: &Lumenna| on.devices().unwrap().devices.into_iter().find(|device| device.name == "phone").unwrap();
    assert_eq!(phone(&a).connected, None, "nothing syncs here to know it by");
    let heard = Arc::new(Count::default());
    let service_a = a.start_sync(Reach::LocalOnly, heard.clone()).unwrap();
    let service_b = b.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    // As `lum` lists them beside the app that holds the endpoint.
    let elsewhere = Lumenna::open_at(&dir.path().join("a")).unwrap();
    assert!(eventually(Duration::from_secs(40), || phone(&elsewhere).connected == Some(true)), "{:?}", phone(&elsewhere));
    assert!(phone(&elsewhere).status.contains(&"connected now".to_owned()));
    assert!(a.devices().unwrap().devices.iter().any(|device| device.this_device && device.connected.is_none()));

    let before = heard.0.load(Ordering::SeqCst);
    service_b.stop();
    assert!(eventually(Duration::from_secs(40), || phone(&elsewhere).connected == Some(false)), "it went, saying so");
    assert!(heard.0.load(Ordering::SeqCst) > before, "whoever shows the devices is told");
    service_a.stop();
    assert_eq!(phone(&elsewhere).connected, None);
    // What a process that died here left behind says nothing.
    let id = phone(&a).node_id;
    a.store().set_local_value("connected", id.as_bytes()).unwrap();
    assert_eq!(phone(&a).connected, None);
}

#[test]
fn a_second_service_on_one_store_is_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let a = Lumenna::open_at(&dir.path().join("a")).unwrap();
    let first = a.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    let second = a.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    first.stop();
}

#[test]
fn another_store_on_the_same_profile_asks_the_holder_for_its_round() {
    let dir = tempfile::tempdir().unwrap();
    let a = Lumenna::open_at(&dir.path().join("a")).unwrap();
    let elsewhere = Lumenna::open_at(&dir.path().join("a")).unwrap();
    let service = a.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    // The holder answers the command surface, as the daemon and the desktop apps do.
    #[cfg(feature = "rpc")]
    let served = a.serve_commands(Arc::clone(&service), "test".to_owned(), "laptop".to_owned(), "linux".to_owned(), None);
    let asked = || elsewhere.sync_now(Reach::LocalOnly);
    if cfg!(all(any(unix, windows), feature = "rpc")) {
        assert!(eventually(Duration::from_secs(10), || asked().is_ok()), "the holder ran the round: {:?}", asked());
    } else {
        assert!(matches!(asked(), Err(lumenna_host::LumennaError::SyncElsewhere { .. })));
    }
    #[cfg(feature = "rpc")]
    served.stop();
    service.stop();
}

#[test]
fn a_service_started_while_another_holds_the_endpoint_takes_over_when_it_stops() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = Lumenna::open_at(&dir.path().join("a")).unwrap();
    let app = Lumenna::open_at(&dir.path().join("a")).unwrap();
    let first = daemon.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    let waiting = app.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    assert!(first.is_running());
    assert!(!waiting.is_running(), "it waits its turn rather than failing");
    first.stop();
    assert!(
        eventually(Duration::from_secs(20), || waiting.is_running()),
        "the waiting service took over once the endpoint was free"
    );
    waiting.stop();
}

/// What the devices list says of the other device each time a listener is told of news.
struct Shown(Arc<Lumenna>, Mutex<Vec<String>>);

impl SyncListener for Shown {
    fn changed(&self) {
        let other = self.0.devices().unwrap().devices.into_iter().find(|device| !device.this_device).unwrap();
        self.1.lock().unwrap().extend(other.status);
    }
}

#[test]
fn a_round_that_brings_nothing_still_tells_the_app_a_new_device_was_synced() {
    // Just paired, nothing to send either way: the devices list must still change from
    // "not synced yet" without anyone pressing Sync Now.
    let (_dir, a, b) = paired();
    let shown = Arc::new(Shown(Arc::clone(&a), Mutex::default()));
    let service_a = a.start_sync(Reach::LocalOnly, shown.clone()).unwrap();
    let service_b = b.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    assert!(
        eventually(Duration::from_secs(60), || shown.1.lock().unwrap().iter().any(|part| part.starts_with("last synced"))),
        "a's listener was never told the round went through: {:?}",
        shown.1.lock().unwrap()
    );
    service_a.stop();
    service_b.stop();
}

#[test]
#[cfg(all(feature = "rpc", any(unix, windows)))]
fn a_local_only_sync_request_never_uses_an_internet_enabled_holder_unrestricted() {
    let dir = tempfile::tempdir().unwrap();
    let asking = Lumenna::open_at(&dir.path().join("a")).unwrap();
    // Another process holding the endpoint, with the relay open: only its answer to the request
    // is under test, so none is opened here.
    let lock = std::fs::File::create(dir.path().join("a").join("sync.lock")).unwrap();
    lock.lock().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let hook = {
        let asked = Arc::clone(&asked);
        move |reach: Reach| {
            asked.lock().unwrap().push(reach);
            Err(lumenna_host::LumennaError::new("asked"))
        }
    };
    let host = lumenna_host::rpc::Host {
        process: "test".to_owned(),
        device_name: "laptop".to_owned(),
        platform: "linux".to_owned(),
        sync: Some(Arc::new(hook)),
        stands_alone: false,
        hands: None,
        apps: None,
    };
    let served = lumenna_host::rpc::Endpoint::serve(dir.path().join("a"), host, || true);
    for reach in [Reach::LocalOnly, Reach::Internet] {
        assert!(
            eventually(Duration::from_secs(10), || {
                asked.lock().unwrap().clear();
                matches!(asking.sync_now(reach), Err(error) if error.message().contains("asked"))
            }),
            "the holder was never asked"
        );
        assert_eq!(*asked.lock().unwrap(), [reach]);
    }
    served.stop();
}

/// How many backups are in `directory`.
fn backups(directory: &std::path::Path) -> usize {
    lumenna_store::backup::list(directory).unwrap().len()
}

#[test]
fn a_daemon_receiving_an_erasure_removes_its_old_automatic_backups_without_another_command() {
    let (dir, a, b) = paired();
    // None taken by itself from now on, which must not stop the old ones from going.
    b.set_setting("backup-every", "off").unwrap();
    // Said outright, wherever the environment has them kept.
    let kept = dir.path().join("kept");
    b.set_setting("backup-dir", kept.to_str().unwrap()).unwrap();
    b.backup(None).unwrap();
    assert_eq!(backups(&kept), 1);
    let secret = a.add_task("the secret").unwrap().affected.tasks[0].clone();
    a.trash_task(&secret).unwrap();
    a.erase_task_permanently(&secret).unwrap();

    let service_a = a.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    let service_b = b.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    assert!(
        eventually(Duration::from_secs(40), || backups(&kept) == 0),
        "the backups from before the erasure stayed until something else was asked of the store"
    );
    service_a.stop();
    service_b.stop();
}

/// A device paired and never up.
fn other_device() -> lumenna_core::model::Device {
    lumenna_core::model::Device {
        node_id: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a".parse().unwrap(),
        name: "the old laptop".to_owned(),
        platform: "linux".to_owned(),
        paired_at: lumenna_core::time::now(),
        last_seen: lumenna_core::time::now(),
        schema: lumenna_core::model::SCHEMA_VERSION,
        accounts: Vec::new(),
    }
}

#[test]
fn an_edit_made_while_a_round_waits_for_a_device_that_is_off_goes_out_as_the_round_ends() {
    let (_dir, a, b) = paired();
    let off = other_device();
    b.store().write(|docs| docs.put_device(&off, None)).unwrap();
    let service_a = a.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    let service_b = b.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    let arrives = |title: &str| eventually(Duration::from_secs(40), || titles(&a).contains(&title.to_owned()));
    // Enough rounds that miss it for the wait before the next to have grown long.
    for n in 0..5 {
        let title = format!("round {n}");
        b.add_task(&title).unwrap();
        assert!(arrives(&title));
        std::thread::sleep(Duration::from_secs(5));
    }
    b.add_task("the first").unwrap();
    assert!(arrives("the first"));
    // Past the round the laptop makes of its own for what just arrived, which would carry it.
    std::thread::sleep(Duration::from_millis(1500));
    b.add_task("the second").unwrap();
    assert!(arrives("the second"), "it waited for the next round of its own");
    service_a.stop();
    service_b.stop();
}

#[test]
fn an_account_is_handed_to_a_paired_device_once_both_are_awake_and_each_says_which_has_it() {
    use lumenna_host::accounts::Secret;
    let (_dir, a, b) = paired();
    // Never this computer's own keychain.
    for device in [&a, &b] {
        device.keep_accounts_with(|| Some(vec![7; 32]));
    }
    let account = a.add_account("Todoist", "kim@example.com", &Secret::Token("very-secret-token".to_owned())).unwrap();
    let list = a.account_list().unwrap();
    let share = list.accounts[0].actions.iter().find(|action| action.kind == lumenna_host::ActionKind::HandOver).expect("it can be handed over");
    let offered = a.choices(share.clone()).unwrap();
    let phone = offered.choices.iter().find(|choice| choice.title == "phone").expect("to the phone");
    let said = a.act(share.clone(), lumenna_host::Answer::Picked { id: phone.id.clone(), length: None }).unwrap();
    assert_eq!(said.announcement, "Todoist (kim@example.com) is handed to phone as soon as both devices are awake with Lumenna open");
    let again = a.act(share.clone(), lumenna_host::Answer::Picked { id: phone.id.clone(), length: None }).unwrap();
    assert!(!again.changed, "one chosen again waits as it did");
    assert_eq!(again.announcement, "Todoist (kim@example.com) is already to be handed to phone, as soon as both devices are awake with Lumenna open");
    assert_eq!(a.account_list().unwrap().accounts[0].waiting, ["phone"]);
    assert!(b.accounts().unwrap().is_empty());

    let service_a = a.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    let service_b = b.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    assert!(eventually(Duration::from_secs(60), || !b.accounts().unwrap().is_empty()), "it was handed over");
    let there = b.accounts().unwrap().remove(0);
    assert_eq!((there.service.as_str(), there.name.as_str()), ("Todoist", "kim@example.com"));
    assert_eq!(b.account_secret(&there.id).unwrap(), Secret::Token("very-secret-token".to_owned()));
    assert!(eventually(Duration::from_secs(30), || a.account_list().unwrap().accounts[0].waiting.is_empty()), "no longer waiting");
    assert!(eventually(Duration::from_secs(60), || a.account_list().unwrap().accounts[0].also_on == ["phone"]), "and the phone says it has it");
    // Unpairing it says what it can still sign in to.
    let phone = a.devices().unwrap().devices.into_iter().find(|device| device.name == "phone").unwrap();
    let unpair = phone.actions.iter().find(|action| action.kind == lumenna_host::ActionKind::Unpair).unwrap();
    let lumenna_host::Question::Confirm { message, .. } = &unpair.question else { panic!("it asks") };
    assert!(message.contains("It can still sign in to Todoist (kim@example.com)"), "{message}");

    // The secret is in no document: not in what either syncs or backs up.
    for device in [&a, &b] {
        let backup = device.store().backup().unwrap();
        assert!(!backup.windows(17).any(|part| part == b"very-secret-token"));
    }
    a.take_away_account(&account.id).unwrap();
    assert!(a.account_list().unwrap().elsewhere.iter().any(|line| line == "phone signs in to Todoist (kim@example.com)"));
    service_a.stop();
    service_b.stop();
}

#[test]
fn an_account_still_to_be_handed_to_a_device_is_not_once_that_device_is_unpaired() {
    use lumenna_host::accounts::Secret;
    let (_dir, a, b) = paired();
    a.keep_accounts_with(|| Some(vec![7; 32]));
    let account = a.add_account("Todoist", "kim@example.com", &Secret::Token("very-secret-token".to_owned())).unwrap();
    let phone = a.devices().unwrap().devices.into_iter().find(|device| device.name == "phone").unwrap().node_id;
    a.hand_over_account(&account.id, &phone).unwrap();
    assert_eq!(a.account_list().unwrap().accounts[0].waiting, ["phone"]);
    a.unpair_device(&phone).unwrap();
    assert!(a.store().local_values("handing:").unwrap().is_empty(), "paired again, it would have it with nobody asked");
    drop(b);
}
