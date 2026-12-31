//! What is kept, and how: against a keychain of the test's own, and a service that checks what it is
//! asked with as a real one does.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::signin::{Grant, Loopback, Service, SigningIn};
use super::*;

/// A keychain in memory, that can be shut.
#[derive(Default)]
struct Pretend {
    kept: Mutex<BTreeMap<String, Key>>,
    shut: std::sync::atomic::AtomicBool,
    /// Whether the device turns out to have none.
    none: bool,
}

impl Pretend {
    fn opened(&self) -> std::result::Result<(), String> {
        if self.shut.load(std::sync::atomic::Ordering::Relaxed) { Err("it is locked".to_owned()) } else { Ok(()) }
    }
}

impl Keychain for Pretend {
    fn key(&self, name: &str) -> std::result::Result<Option<Key>, String> {
        self.opened()?;
        Ok(self.kept.lock().unwrap().get(name).copied())
    }
    fn keep(&self, name: &str, key: &Key) -> std::result::Result<bool, String> {
        self.opened()?;
        if !self.none {
            self.kept.lock().unwrap().insert(name.to_owned(), *key);
        }
        Ok(!self.none)
    }
    fn forget(&self, name: &str) {
        self.kept.lock().unwrap().remove(name);
    }
}

fn open_store() -> (tempfile::TempDir, Arc<Lumenna>) {
    let dir = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(dir.path().to_str().unwrap()).unwrap();
    (dir, lumenna)
}

fn add(lumenna: &Lumenna, keychain: &dyn Keychain, name: &str, secret: &Secret) -> Result<Account> {
    let account = Account { id: random_name()?, service: "Todoist".to_owned(), name: name.to_owned(), since: lumenna_core::time::now() };
    lumenna.keep(&account, secret, Some(keychain))?;
    Ok(account)
}

fn token(text: &str) -> Secret {
    Secret::Token(text.to_owned())
}

fn holds(dir: &std::path::Path, text: &str) -> bool {
    std::fs::read_dir(dir).unwrap().filter_map(|entry| std::fs::read(entry.unwrap().path()).ok()).any(|bytes| {
        bytes.windows(text.len()).any(|part| part == text.as_bytes())
    })
}

#[test]
fn a_token_is_sealed_in_the_file_and_in_nothing_that_leaves_the_device() {
    let (dir, lumenna) = open_store();
    let keychain = Pretend::default();
    let account = add(&lumenna, &keychain, "kim", &token("very-secret-token")).unwrap();
    assert_eq!(lumenna.secret_of(&account.id, Some(&keychain)).unwrap(), token("very-secret-token"));
    assert_eq!(lumenna.accounts().unwrap(), std::slice::from_ref(&account));
    assert!(!holds(dir.path(), "very-secret-token"));
    let key = *keychain.kept.lock().unwrap().values().next().unwrap();
    assert!(!holds(dir.path(), &STANDARD.encode(key)), "nor is what it is sealed with");
    let out = tempfile::tempdir().unwrap();
    std::fs::write(out.path().join("backup"), lumenna.store().backup().unwrap()).unwrap();
    assert!(!holds(out.path(), &account.id) && !holds(out.path(), "Todoist"), "a backup has none of it");
    assert_eq!(format!("{:?}", token("very-secret-token")), "Token(..)");

    lumenna.remove_account(&account.id).unwrap();
    assert!(lumenna.accounts().unwrap().is_empty());
    assert_eq!(lumenna.secret_of(&account.id, Some(&keychain)).unwrap_err().to_string(), "no such account on this device");
}

#[test]
fn what_is_no_secret_is_kept_though_the_keychain_is_shut() {
    let (_dir, lumenna) = open_store();
    let keychain = Pretend::default();
    keychain.shut.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(add(&lumenna, &keychain, "kim", &token("t")).is_err());
    let account = add(&lumenna, &keychain, "", &Secret::Here).unwrap();
    assert_eq!(lumenna.secret_of(&account.id, Some(&keychain)).unwrap(), Secret::Here);
}

#[test]
fn a_profile_copied_to_another_computer_asks_to_sign_in_again_and_a_shut_keychain_says_so() {
    let (_dir, lumenna) = open_store();
    let keychain = Pretend::default();
    let account = add(&lumenna, &keychain, "kim", &token("t")).unwrap();
    keychain.shut.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(lumenna.secret_of(&account.id, Some(&keychain)).unwrap_err().to_string(), "it is locked");
    assert_eq!(add(&lumenna, &keychain, "lee", &token("u")).unwrap_err().to_string(), "it is locked", "never made anew over it");

    let elsewhere = Pretend::default();
    let again = "Todoist (kim) is no longer signed in on this device: sign in again";
    assert_eq!(lumenna.secret_of(&account.id, Some(&elsewhere)).unwrap_err().to_string(), again);
    // Signing in again there is enough, under a key of its own.
    lumenna.keep(&account, &token("v"), Some(&elsewhere)).unwrap();
    assert_eq!(lumenna.secret_of(&account.id, Some(&elsewhere)).unwrap(), token("v"));
}

#[test]
fn a_device_without_a_keychain_keeps_the_key_itself_and_an_app_can_give_one() {
    for keychain in [None, Some(Pretend { none: true, ..Pretend::default() })] {
        let (_dir, lumenna) = open_store();
        let keychain = keychain.as_ref().map(|keychain| keychain as &dyn Keychain);
        let account = Account { id: "a".to_owned(), service: "Canvas".to_owned(), name: String::new(), since: lumenna_core::time::now() };
        lumenna.keep(&account, &Secret::Address("https://canvas.example/feed".to_owned()), keychain).unwrap();
        assert!(matches!(lumenna.secret_of(&account.id, keychain), Ok(Secret::Address(_))));
    }
    let (dir, lumenna) = open_store();
    lumenna.keep_accounts_with(|| None);
    assert_eq!(add(&lumenna, &Pretend::default(), "kim", &token("t")).unwrap_err().to_string(), keychain::SHUT);
    lumenna.keep_accounts_with(|| Some(vec![1; 32]));
    let unasked = Pretend::default();
    let account = add(&lumenna, &unasked, "kim", &token("t")).unwrap();
    assert!(unasked.kept.lock().unwrap().is_empty());
    let started_again = Lumenna::open(dir.path().to_str().unwrap()).unwrap();
    assert!(started_again.account_secret(&account.id).unwrap_err().to_string().contains("cannot be opened from here"));
    started_again.keep_accounts_with(|| Some(vec![1; 32]));
    assert_eq!(started_again.account_secret(&account.id).unwrap(), token("t"));
}

#[test]
fn two_processes_adding_the_first_at_once_seal_both_with_one_key() {
    /// Has another process add one just as this one has made its key.
    struct Raced<'a>(&'a Pretend, &'a Lumenna, Mutex<Option<Account>>);
    impl Keychain for Raced<'_> {
        fn key(&self, name: &str) -> std::result::Result<Option<Key>, String> {
            self.0.key(name)
        }
        fn keep(&self, name: &str, key: &Key) -> std::result::Result<bool, String> {
            *self.2.lock().unwrap() = Some(add(self.1, self.0, "first", &token("one")).unwrap());
            self.0.keep(name, key)
        }
        fn forget(&self, name: &str) {
            self.0.forget(name);
        }
    }
    let (dir, here) = open_store();
    let there = Lumenna::open(dir.path().to_str().unwrap()).unwrap();
    let keychain = Pretend::default();
    let raced = Raced(&keychain, &there, Mutex::new(None));
    let second = add(&here, &raced, "second", &token("two")).unwrap();
    let first = raced.2.lock().unwrap().clone().unwrap();
    assert_eq!(here.secret_of(&first.id, Some(&keychain)).unwrap(), token("one"));
    assert_eq!(there.secret_of(&second.id, Some(&keychain)).unwrap(), token("two"));
    assert_eq!(keychain.kept.lock().unwrap().len(), 1, "the key nothing is sealed with is not left behind");
}

#[test]
fn one_accounts_secret_cannot_be_put_in_anothers_place() {
    let (_dir, lumenna) = open_store();
    let keychain = Pretend::default();
    let kim = add(&lumenna, &keychain, "kim", &token("k")).unwrap();
    let lee = add(&lumenna, &keychain, "lee", &token("l")).unwrap();
    let mut swapped = entry(&lumenna.store(), &kim.id).unwrap();
    swapped.sealed = entry(&lumenna.store(), &lee.id).unwrap().sealed;
    lumenna.store().set_local_value(&format!("{ACCOUNT}{}", kim.id), &serde_json::to_vec(&swapped).unwrap()).unwrap();
    assert!(lumenna.secret_of(&kim.id, Some(&keychain)).unwrap_err().to_string().contains("sign in again"));
    // Nor the whole of it, which says whose it is itself.
    let whole = lumenna.store().local_value(&format!("{ACCOUNT}{}", lee.id)).unwrap().unwrap();
    lumenna.store().set_local_value(&format!("{ACCOUNT}{}", kim.id), &whole).unwrap();
    assert_eq!(lumenna.secret_of(&kim.id, Some(&keychain)).unwrap_err().to_string(), "no such account on this device");
    assert_eq!(lumenna.accounts().unwrap(), [lee]);
}

/// What a service remembers.
#[derive(Default)]
struct Remembers {
    /// The proof the person's browser came with.
    challenge: String,
    /// Refresh tokens that are good, each once.
    good: BTreeSet<String>,
    renewed: usize,
    /// How often a device's code was asked about before it was typed.
    pending: usize,
    /// Answers with this instead.
    instead: Option<(u16, String)>,
    /// What happens on the device while it answers.
    meanwhile: Option<Box<dyn FnOnce() + Send>>,
}

/// A service on this device: gives a code's sign-in only with its proof, and takes back each refresh
/// token as it is used.
async fn a_service() -> (Service, Arc<Mutex<Remembers>>) {
    let remembers = Arc::new(Mutex::new(Remembers::default()));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let at = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let service = Service {
        title: "Example".to_owned(),
        authorize: "https://example.com/authorize".to_owned(),
        token: format!("{at}/token"),
        device: Some(format!("{at}/device")),
        client: "lumenna".to_owned(),
        client_secret: None,
        scope: "read write".to_owned(),
        extra: vec![("access_type".to_owned(), "offline".to_owned())],
    };
    let shared = Arc::clone(&remembers);
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut read = Vec::new();
            let form = loop {
                let mut part = [0; 4096];
                let count = stream.read(&mut part).await.unwrap();
                read.extend_from_slice(&part[..count]);
                let text = String::from_utf8_lossy(&read).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                let length = head.lines().find_map(|line| line.to_lowercase().strip_prefix("content-length: ")?.trim().parse::<usize>().ok());
                if body.len() >= length.unwrap_or(0) {
                    break url::form_urlencoded::parse(body.as_bytes()).into_owned().collect::<BTreeMap<String, String>>();
                }
            };
            let (status, answer) = answered(&mut shared.lock().unwrap(), &form);
            let head = format!("HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len());
            stream.write_all([head.as_bytes(), answer.as_bytes()].concat().as_slice()).await.unwrap();
        }
    });
    (service, remembers)
}

fn answered(remembers: &mut Remembers, form: &BTreeMap<String, String>) -> (u16, String) {
    if let Some(meanwhile) = remembers.meanwhile.take() {
        meanwhile();
    }
    if let Some(instead) = &remembers.instead {
        return instead.clone();
    }
    assert_eq!(form["client_id"], "lumenna");
    let known = form.get("refresh_token").is_some_and(|token| remembers.good.remove(token));
    let waiting = remembers.pending;
    remembers.pending = waiting.saturating_sub(usize::from(form.contains_key("device_code")));
    let challenge = remembers.challenge.clone();
    let mut granted = |lasts: &str| {
        remembers.renewed += 1;
        let refresh = format!("refresh-{}", remembers.renewed);
        remembers.good.insert(refresh.clone());
        (200, format!(r#"{{"access_token":"access-{}","refresh_token":"{refresh}","expires_in":{lasts},"token_type":"Bearer"}}"#, remembers.renewed))
    };
    let refused = |why: &str| (400, format!(r#"{{"error":"{why}","error_description":"very-secret-token is no good"}}"#));
    match form.get("grant_type").map(String::as_str) {
        None => (200, r#"{"device_code":"d","user_code":"WDJB-MJHT","verification_uri":"https://example.com/device","interval":0,"expires_in":"900"}"#.to_owned()),
        Some("authorization_code") => {
            let proof = URL_SAFE.encode(ring::digest::digest(&ring::digest::SHA256, form["code_verifier"].as_bytes()));
            if form["code"] == "the code" && proof == challenge { granted("60") } else { refused("invalid_grant") }
        }
        Some("refresh_token") if !known => refused("invalid_grant"),
        Some(_) if waiting > 0 => refused("authorization_pending"),
        Some(_) => granted("3600"),
    }
}

use base64::engine::general_purpose::URL_SAFE_NO_PAD as URL_SAFE;

/// What a browser gets of `address`.
async fn browse(address: &str) -> String {
    let url = url::Url::parse(address).unwrap();
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", url.port().unwrap())).await.unwrap();
    let asked = format!("GET {}?{} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", url.path(), url.query().unwrap_or_default());
    stream.write_all(asked.as_bytes()).await.unwrap();
    let mut said = String::new();
    stream.read_to_string(&mut said).await.unwrap();
    said
}

fn asked(address: &str) -> BTreeMap<String, String> {
    url::Url::parse(address).unwrap().query_pairs().into_owned().collect()
}

#[tokio::test]
async fn a_sign_in_comes_back_from_the_browser_and_only_its_own_answer_is_taken() {
    let (_dir, lumenna) = open_store();
    let (service, remembers) = a_service().await;
    let back = Loopback::open("127.0.0.1").await.unwrap();
    let signing = SigningIn::new(service, &back.redirect).unwrap();
    let sent = asked(&signing.address().unwrap());
    assert_eq!((sent["access_type"].as_str(), sent["code_challenge_method"].as_str()), ("offline", "S256"));
    remembers.lock().unwrap().challenge.clone_from(&sent["code_challenge"]);
    let (redirect, state) = (sent["redirect_uri"].clone(), sent["state"].clone());

    let person = async {
        // A browser's own asking, and a page guessing at the port, are neither of them it.
        assert!(browse(&format!("{redirect}/favicon.ico")).await.starts_with("HTTP/1.1 404"));
        assert!(browse(&format!("{redirect}/?code=theirs&state=guessed")).await.starts_with("HTTP/1.1 404"));
        // One it opened ahead and says nothing on holds nothing up.
        let _silent = tokio::net::TcpStream::connect(redirect.trim_start_matches("http://")).await.unwrap();
        let began = std::time::Instant::now();
        let page = browse(&format!("{redirect}/?state={state}&code=the+code")).await;
        assert!(began.elapsed() < std::time::Duration::from_secs(3));
        page
    };
    let (returned, page) = tokio::join!(back.returned(&signing), person);
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("<html lang=\"en\">") && page.contains("go back to Lumenna"), "{page}");
    let secret = lumenna.finish_sign_in(signing, &returned.unwrap()).await.unwrap();
    let Secret::SignIn(grant) = &secret else { panic!("{secret:?}") };
    assert_eq!((grant.access.as_str(), grant.refresh.as_deref()), ("access-1", Some("refresh-1")));
    assert!(!format!("{secret:?} {grant:?}").contains("access-1"));
}

#[tokio::test]
async fn a_sign_in_refused_or_answered_with_another_state_signs_nothing_in() {
    let (_dir, lumenna) = open_store();
    let (service, _) = a_service().await;
    let returned = |to: &str| {
        let signing = SigningIn::new(service.clone(), "https://app.example/").unwrap();
        let state = asked(&signing.address().unwrap())["state"].clone();
        (signing, to.replace("STATE", &state))
    };
    let said = |to: &str| {
        let (signing, returned) = returned(to);
        let lumenna = &lumenna;
        async move { lumenna.finish_sign_in(signing, &returned).await.unwrap_err().to_string() }
    };
    assert_eq!(said("https://app.example/?state=STATE&error=access_denied").await, "Example was not allowed: nothing was signed in.");
    assert_eq!(said("https://app.example/?state=other&code=the+code").await, "That is not the answer to this sign-in to Example. Try again.");
    assert_eq!(said("https://app.example/?state=STATE").await, "Example did not sign this device in. Try again.");
    // A code caught on its way is no use without the proof, and the service's own words are not said.
    assert_eq!(said("https://app.example/?state=STATE&code=the+code").await, "Example did not sign this device in. Try again.");
    let elsewhere = Service { authorize: "http://example.com/authorize".to_owned(), ..service.clone() };
    assert!(SigningIn::new(elsewhere, "https://app.example/").unwrap().address().is_err(), "never in the open");
}

fn sign_in(refresh: Option<&str>, minutes: i64) -> Secret {
    let until = lumenna_core::time::now() + jiff::SignedDuration::from_mins(minutes);
    Secret::SignIn(Grant { access: "old".to_owned(), refresh: refresh.map(str::to_owned), until: Some(until), client: None })
}

#[tokio::test]
async fn a_sign_in_about_to_run_out_is_renewed_once_however_many_ask() {
    let (dir, lumenna) = open_store();
    let (service, remembers) = a_service().await;
    lumenna.keep_accounts_with(|| Some(vec![1; 32]));
    let account = lumenna.add_account("Example", "kim", &sign_in(Some("refresh-0"), 60)).unwrap();
    assert_eq!(lumenna.account_access(&account.id, &service).await.unwrap(), "old", "good for an hour yet");

    remembers.lock().unwrap().good.insert("refresh-0".to_owned());
    lumenna.replace_account_secret(&account.id, &sign_in(Some("refresh-0"), 1)).unwrap();
    // `lum` and an app, each over a connection of its own.
    let other = Lumenna::open(dir.path().to_str().unwrap()).unwrap();
    other.keep_accounts_with(|| Some(vec![1; 32]));
    let (a, b) = tokio::join!(lumenna.account_access(&account.id, &service), other.account_access(&account.id, &service));
    assert_eq!((a.unwrap().as_str(), b.unwrap().as_str()), ("access-1", "access-1"));
    assert_eq!(remembers.lock().unwrap().renewed, 1);
}

#[tokio::test]
async fn a_sign_in_taken_back_asks_for_another_and_one_not_reached_is_kept() {
    let (_dir, lumenna) = open_store();
    let (service, remembers) = a_service().await;
    lumenna.keep_accounts_with(|| Some(vec![1; 32]));
    let account = lumenna.add_account("Example", "kim", &sign_in(Some("refresh-0"), 0)).unwrap();
    let mut said = Vec::new();
    for instead in [None, Some((503, "<html>busy</html>".to_owned())), Some((400, r#"{"error":"temporarily_unavailable"}"#.to_owned()))] {
        remembers.lock().unwrap().instead = instead;
        said.push(lumenna.account_access(&account.id, &service).await.unwrap_err().to_string());
    }
    let nobody = Service { token: "http://127.0.0.1:9/token".to_owned(), ..service.clone() };
    said.push(lumenna.account_access(&account.id, &nobody).await.unwrap_err().to_string());
    let offline = "Example could not be reached. Try again when this device is online.";
    assert_eq!(said, ["Example has signed this device out: sign in again.", offline, "Example cannot renew this sign-in now. Try again later.", offline]);
    assert_eq!(lumenna.account_secret(&account.id).unwrap(), sign_in_like(&lumenna, &account.id), "what was kept stands");
    let another = Service { title: "Another".to_owned(), ..service.clone() };
    assert_eq!(lumenna.account_access(&account.id, &another).await.unwrap_err().to_string(), "no such account on this device");
    // A token copied by hand has nothing to renew.
    let copied = lumenna.add_account("Example", "", &token("t")).unwrap();
    assert_eq!(lumenna.account_access(&copied.id, &service).await.unwrap(), "t");
}

#[tokio::test]
async fn a_sign_in_made_again_while_the_old_one_is_renewed_stands() {
    let (dir, lumenna) = open_store();
    let (service, remembers) = a_service().await;
    lumenna.keep_accounts_with(|| Some(vec![1; 32]));
    let account = lumenna.add_account("Example", "kim", &sign_in(Some("refresh-0"), 1)).unwrap();
    let other = Lumenna::open(dir.path().to_str().unwrap()).unwrap();
    other.keep_accounts_with(|| Some(vec![1; 32]));
    let id = account.id.clone();
    remembers.lock().unwrap().good.insert("refresh-0".to_owned());
    remembers.lock().unwrap().meanwhile = Some(Box::new(move || {
        let until = lumenna_core::time::now() + jiff::SignedDuration::from_hours(1);
        let made = Grant { access: "made again".to_owned(), refresh: Some("its own".to_owned()), until: Some(until), client: None };
        other.replace_account_secret(&id, &Secret::SignIn(made)).unwrap();
    }));
    assert_eq!(lumenna.account_access(&account.id, &service).await.unwrap(), "made again");
    let Secret::SignIn(kept) = lumenna.account_secret(&account.id).unwrap() else { panic!("not a sign-in") };
    assert_eq!(kept.refresh.as_deref(), Some("its own"));
}

#[tokio::test]
async fn a_sign_in_is_good_until_it_runs_out_where_it_cannot_be_renewed_before() {
    let (_dir, lumenna) = open_store();
    let (service, remembers) = a_service().await;
    lumenna.keep_accounts_with(|| Some(vec![1; 32]));
    let alone = lumenna.add_account("Example", "kim", &sign_in(None, 1)).unwrap();
    assert_eq!(lumenna.account_access(&alone.id, &service).await.unwrap(), "old", "it was given nothing to renew it with");
    lumenna.replace_account_secret(&alone.id, &sign_in(None, 0)).unwrap();
    assert!(lumenna.account_access(&alone.id, &service).await.unwrap_err().to_string().ends_with("sign in again."));
    lumenna.replace_account_secret(&alone.id, &sign_in(Some("refresh-0"), 1)).unwrap();
    for busy in ["busy", "{}", r#"{"message":"busy"}"#] {
        remembers.lock().unwrap().instead = Some((503, busy.to_owned()));
        assert_eq!(lumenna.account_access(&alone.id, &service).await.unwrap(), "old", "the service cannot be asked just now");
    }
    // What it is renewed with stands where the service names no other.
    remembers.lock().unwrap().instead = Some((200, r#"{"access_token":"new","refresh_token":""}"#.to_owned()));
    assert_eq!(lumenna.account_access(&alone.id, &service).await.unwrap(), "new");
    let Secret::SignIn(kept) = lumenna.account_secret(&alone.id).unwrap() else { panic!("not a sign-in") };
    assert_eq!(kept.refresh.as_deref(), Some("refresh-0"));
}

#[tokio::test]
async fn a_service_is_never_asked_about_a_code_sooner_than_it_says() {
    let (_dir, lumenna) = open_store();
    let (service, remembers) = a_service().await;
    let code = r#"{"device_code":"d","user_code":"W","verification_uri":"https://example.com","interval":90,"expires_in":1}"#;
    remembers.lock().unwrap().instead = Some((200, code.to_owned()));
    let waiting = lumenna.begin_with_code(service).await.unwrap();
    (remembers.lock().unwrap().instead, remembers.lock().unwrap().pending) = (None, 5);
    let ran_out = tokio::time::timeout(std::time::Duration::from_secs(10), lumenna.finish_with_code(waiting)).await.unwrap();
    assert_eq!(ran_out.unwrap_err().to_string(), "The code for Example ran out. Try again.");
    assert_eq!(remembers.lock().unwrap().pending, 5, "it was not asked");
}

/// What the account holds, if it still is the sign-in it was given.
fn sign_in_like(lumenna: &Lumenna, id: &str) -> Secret {
    let Secret::SignIn(grant) = lumenna.account_secret(id).unwrap() else { panic!("not a sign-in") };
    assert_eq!((grant.access.as_str(), grant.refresh.as_deref()), ("old", Some("refresh-0")));
    Secret::SignIn(grant)
}

#[tokio::test]
async fn a_device_with_no_browser_signs_in_with_a_code_typed_on_another() {
    let (_dir, lumenna) = open_store();
    let (service, remembers) = a_service().await;
    remembers.lock().unwrap().pending = 1;
    let waiting = lumenna.begin_with_code(service.clone()).await.unwrap();
    assert_eq!((waiting.code.as_str(), waiting.address.as_str()), ("WDJB-MJHT", "https://example.com/device"));
    assert!(matches!(lumenna.finish_with_code(waiting).await.unwrap(), Secret::SignIn(grant) if grant.access == "access-1"));
    for address in ["javascript:alert(1)", "http://example.com/device", "not one"] {
        let answer = format!(r#"{{"device_code":"d","user_code":"W","verification_uri":"{address}"}}"#);
        remembers.lock().unwrap().instead = Some((200, answer));
        assert!(lumenna.begin_with_code(service.clone()).await.is_err(), "{address}");
    }
    let without = Service { device: None, ..service };
    let refused = lumenna.begin_with_code(without).await.err().unwrap().to_string();
    assert_eq!(refused, "Example can only be signed in to on a device with a browser.");
}

/// Asks a server on the internet, so only where a test may: `LUMENNA_TEST_ONLINE=1`. Each platform
/// finds the certificates it trusts in a way of its own.
#[tokio::test]
async fn a_service_is_asked_over_tls_with_the_platforms_certificates() {
    if std::env::var_os("LUMENNA_TEST_ONLINE").is_none() {
        return;
    }
    let (_dir, lumenna) = open_store();
    let (service, _) = a_service().await;
    let said = |address: &str| {
        let service = Service { device: Some(address.to_owned()), ..service.clone() };
        let lumenna = &lumenna;
        async move { lumenna.begin_with_code(service).await.err().unwrap().to_string() }
    };
    assert_eq!(said("https://example.com/").await, "Example did not sign this device in. Try again.", "reached, and no such service");
    assert!(said("https://expired.badssl.com/").await.contains("could not be reached"), "its certificate has run out");
}

/// Todoist, stood in for on this device: one task, for the one token it takes.
async fn a_todoist() -> String {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let at = format!("http://127.0.0.1:{}/sync", listener.local_addr().unwrap().port());
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut read = Vec::new();
            while !String::from_utf8_lossy(&read).contains("sync_token=") {
                let mut part = [0; 4096];
                let count = stream.read(&mut part).await.unwrap();
                read.extend_from_slice(&part[..count]);
            }
            let asked = String::from_utf8_lossy(&read).to_lowercase();
            let (status, answer) = if asked.contains("authorization: bearer good\r\n") {
                (200, r#"{"user":{"id":"1","email":"kim@example.com","inbox_project_id":"p0"},"projects":[{"id":"p0","name":"Inbox","inbox_project":true}],"items":[{"id":"t1","project_id":"p0","content":"Call the bank","priority":1}]}"#)
            } else {
                (401, r#"{"error":"very-secret-token is no good"}"#)
            };
            let head = format!("HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", answer.len());
            stream.write_all([head.as_bytes(), answer.as_bytes()].concat().as_slice()).await.unwrap();
        }
    });
    at
}

#[tokio::test]
async fn todoists_tasks_come_in_with_its_token_which_is_kept_for_the_next_time() {
    let (_dir, lumenna) = open_store();
    lumenna.keep_accounts_with(|| Some(vec![7; 32]));
    let at = a_todoist().await;
    let refused = lumenna.import_from_todoist(&at, "very-secret-token", true).await.unwrap_err().to_string();
    assert!(refused.starts_with("Todoist did not take that token"), "{refused}");
    assert!(lumenna.import_from_todoist(&at, "a token", true).await.unwrap_err().to_string().starts_with("Todoist did not take that token"), "one no header holds");
    assert!(lumenna.accounts().unwrap().is_empty() && lumenna.list_tasks("").unwrap().rows.is_empty());

    let done = lumenna.import_from_todoist(&at, "good", true).await.unwrap();
    assert!(done.changed && done.announcement.contains("Todoist") && done.announcement.contains("1 task"), "{}", done.announcement);
    assert_eq!(lumenna.list_tasks("").unwrap().rows[0].title, "Call the bank");
    let list = lumenna.account_list().unwrap();
    assert_eq!(list.accounts.iter().map(|one| (one.service.as_str(), one.name.as_str())).collect::<Vec<_>>(), [("Todoist", "kim@example.com")]);
    assert_eq!(lumenna.account_secret(&list.accounts[0].id).unwrap(), token("good"));
    assert_eq!(list.accounts[0].actions.iter().map(|action| action.title.as_str()).collect::<Vec<_>>(), ["Import Again from Todoist", "Remove Todoist"], "nothing else is paired to hand it to");

    // Again brings nothing twice, and the same account signed in again is still one.
    let again = lumenna.import_from_todoist(&at, "good", true).await.unwrap();
    assert!(!again.changed, "{}", again.announcement);
    assert_eq!((lumenna.accounts().unwrap().len(), lumenna.list_tasks("").unwrap().rows.len()), (1, 1));
    let said = lumenna.take_away_account(&list.accounts[0].id).unwrap();
    assert_eq!(said.announcement, "Removed Todoist (kim@example.com) from this device");
    assert!(lumenna.account_list().unwrap().lines() == ["This device signs in with nothing."]);
}
