//! Pairing and the sync service, end to end through the surface, offline.
//!
//! `Reach::LocalOnly` uses no relay and no lookup service: the devices find each other by
//! mDNS on this machine, as two devices on one network would.
#![cfg(feature = "sync")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use lumenna_host::{Lumenna, PairBy, PairingNote, PairingPrompt, Reach, SyncListener};

struct Yes {
    code: Mutex<Option<mpsc::Sender<String>>>,
    words: Mutex<Vec<String>>,
}

impl Yes {
    fn new(code: Option<mpsc::Sender<String>>) -> Arc<Self> {
        Arc::new(Self { code: Mutex::new(code), words: Mutex::default() })
    }
}

impl PairingPrompt for Yes {
    fn show_code(&self, code: String) {
        if let Some(sender) = self.code.lock().unwrap().take() {
            sender.send(code).unwrap();
        }
    }
    fn confirm(&self, words: Vec<String>) -> bool {
        *self.words.lock().unwrap() = words;
        true
    }
    fn note(&self, _: PairingNote) {}
    fn is_cancelled(&self) -> bool {
        false
    }
}

/// A person who says no to the first words they are asked about, and yes to any after.
struct NoThenYes {
    code: Mutex<Option<mpsc::Sender<String>>>,
    asked: AtomicUsize,
    notes: Mutex<Vec<PairingNote>>,
}

impl PairingPrompt for NoThenYes {
    fn show_code(&self, code: String) {
        self.code.lock().unwrap().take().expect("one code for the whole pairing").send(code).unwrap();
    }
    fn confirm(&self, _: Vec<String>) -> bool {
        self.asked.fetch_add(1, Ordering::SeqCst) > 0
    }
    fn note(&self, note: PairingNote) {
        self.notes.lock().unwrap().push(note);
    }
    fn is_cancelled(&self) -> bool {
        false
    }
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
    let waiting_prompt = Yes::new(Some(code));
    let waiting = {
        let (a, prompt) = (Arc::clone(&a), Arc::clone(&waiting_prompt));
        std::thread::spawn(move || {
            a.pair(PairBy::Wait, Reach::LocalOnly, "laptop".into(), "macos".into(), prompt)
        })
    };
    let code = heard.recv_timeout(Duration::from_secs(30)).unwrap();
    let joining_prompt = Yes::new(None);
    let joined = b
        .pair(PairBy::Join(code), Reach::LocalOnly, "phone".into(), "ios".into(), joining_prompt.clone())
        .unwrap();
    let waited = waiting.join().unwrap().unwrap();

    assert_eq!(joined.name, "laptop");
    assert_eq!(waited.name, "phone");
    assert_eq!(
        *waiting_prompt.words.lock().unwrap(),
        *joining_prompt.words.lock().unwrap(),
        "both devices showed the same words"
    );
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

#[test]
fn a_no_to_the_words_goes_back_to_waiting_and_the_same_code_then_pairs() {
    let dir = tempfile::tempdir().unwrap();
    let a = Arc::new(Lumenna::open_at(&dir.path().join("a")).unwrap());
    let b = Lumenna::open_at(&dir.path().join("b")).unwrap();
    let (code, heard) = mpsc::channel();
    let person = Arc::new(NoThenYes { code: Mutex::new(Some(code)), asked: AtomicUsize::new(0), notes: Mutex::default() });
    let waiting = {
        let (a, person) = (Arc::clone(&a), Arc::clone(&person));
        std::thread::spawn(move || a.pair(PairBy::Wait, Reach::LocalOnly, "laptop".into(), "macos".into(), person))
    };
    let code = heard.recv_timeout(Duration::from_secs(30)).unwrap();
    let join = || b.pair(PairBy::Join(code.clone()), Reach::LocalOnly, "phone".into(), "ios".into(), Yes::new(None));
    let refused = join().unwrap_err();
    assert!(refused.message().contains("the other device said the words did not match"), "{}", refused.message());
    assert_eq!(b.devices().unwrap().devices.len(), 0, "nothing was written");
    assert_eq!(join().unwrap().name, "laptop");
    assert_eq!(waiting.join().unwrap().unwrap().name, "phone");
    assert_eq!(*person.notes.lock().unwrap(), [PairingNote::Refused], "said once, as it went back to waiting");
}

#[test]
fn what_is_not_a_code_is_refused_before_anything_opens_and_an_older_builds_says_to_update() {
    let dir = tempfile::tempdir().unwrap();
    let a = Lumenna::open_at(&dir.path().join("a")).unwrap();
    let join = |code: &str| {
        let refused = a.pair(PairBy::Join(code.into()), Reach::LocalOnly, "phone".into(), "ios".into(), Yes::new(None));
        refused.unwrap_err().message().to_owned()
    };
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

#[test]
fn a_round_that_brings_nothing_still_tells_the_app_a_new_device_was_synced() {
    // Just paired, nothing to send either way: the devices list must still change from
    // "not synced yet" without anyone pressing Sync Now.
    let (_dir, a, b) = paired();
    let heard_on_a = Arc::new(Count::default());
    let service_a = a.start_sync(Reach::LocalOnly, heard_on_a.clone()).unwrap();
    let service_b = b.start_sync(Reach::LocalOnly, Arc::new(Count::default())).unwrap();
    assert!(
        eventually(Duration::from_secs(60), || heard_on_a.0.load(Ordering::SeqCst) > 0),
        "a's listener was never told the round went through"
    );
    let phone = a.devices().unwrap().devices.into_iter().find(|d| !d.this_device).unwrap();
    assert!(phone.status.iter().any(|s| s.starts_with("last synced")), "{:?}", phone.status);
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
        backups: false,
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

#[test]
fn an_edit_made_while_a_round_waits_for_a_device_that_is_off_goes_out_as_the_round_ends() {
    let (_dir, a, b) = paired();
    // A third device, paired and never up.
    let off = lumenna_core::model::Device {
        node_id: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a".parse().unwrap(),
        name: "the old laptop".to_owned(),
        platform: "linux".to_owned(),
        paired_at: lumenna_core::time::now(),
        last_seen: lumenna_core::time::now(),
        schema: lumenna_core::model::SCHEMA_VERSION,
    };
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
