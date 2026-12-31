//! What this device signs in with: a sign-in made in a browser, a token a person copied, an address
//! that is itself a secret. One place for all of them, so that no import and no calendar keeps its
//! own.
//!
//! They are **this device's alone**: never synced, never in a backup or an export, since a backup is
//! something a person puts in a shared folder and a paired device can be lost. Each is kept in the
//! profile's file sealed (AES-256-GCM), under one key that is kept apart from it ([`keychain`]): in the
//! platform's keychain where there is one, so that a copy of the file is not a copy of what is in it.
//! Where there is none (a braille reader, a server), the key is in the file too, as the key this device
//! syncs with is, and is as safe as it.
//!
//! What a service says is never put in an error a person or a log is given, and [`Secret`] never
//! prints what it holds.

mod dav;
mod device;
pub use device::{DeviceData, people_in};
mod feeds;
mod google;
mod graph;
mod keychain;
mod online;
#[cfg(test)]
mod online_tests;
pub mod signin;
pub(crate) mod uses;

/// Where an event is sent, as a hook has it: over https, or http on the person's own network alone.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub(crate) fn event_address(address: &str) -> Result<url::Url> {
    let read = lumenna_records::hooks::read_address(address)?;
    let url = url::Url::parse(&read).map_err(|_| LumennaError::new("that is not a web address"))?;
    if !dav::is_private_or_sealed(&url) {
        return Err(LumennaError::new("what happens is sent over https alone, but on your own network"));
    }
    Ok(url)
}

/// Posts `event`, JSON, to `address`, and says which host took it. What it answers is not read, nor is a
/// redirect followed.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub(crate) async fn post_event(address: &str, event: String) -> Result<String> {
    let url = event_address(address)?;
    let host = url.host_str().unwrap_or_default().to_owned();
    let request = signin::client(signin::Redirects::Refused)?.post(url).header("Content-Type", "application/json").body(event);
    let answer = request.send().await.map_err(|_| LumennaError::new(format!("{host} could not be reached")))?;
    if !answer.status().is_success() {
        return Err(LumennaError::new(format!("{host} answered {}", answer.status().as_u16())));
    }
    Ok(host)
}

/// A sign-in waiting for its page to come back to the app: how that is known, and what tells it where.
pub(crate) type ComingBack = (signin::Answers, tokio::sync::oneshot::Sender<Option<String>>);

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use jiff::Timestamp;
use lumenna_store::Store;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use serde::{Deserialize, Serialize};

use crate::Lumenna;
use crate::error::{LumennaError, Result};
use lumenna_records::accounts::called;
use keychain::Keychain;

/// Where the store keeps which key seals them, and what each account's entry begins with.
const KEY: &str = "accounts-key";
const ACCOUNT: &str = "account:";

/// A key that seals what is kept.
type Key = [u8; 32];

/// One account, address or token kept here, less what is secret about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Its identifier, on this device alone.
    pub id: String,
    /// What it is with, as a person calls it: "Todoist".
    pub service: String,
    /// Which of that service's it is, to tell two apart: an address signed in with, a course. Not
    /// a secret one's address: this is shown.
    pub name: String,
    /// When it was given.
    pub since: Timestamp,
}

/// What is secret about one.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Secret {
    /// A token a person made and copied, good until they take it back.
    Token(String),
    /// An address nobody else is to have: a calendar's private one.
    Address(String),
    /// A name and password a server takes, and that server's address.
    Password {
        /// Where it is.
        server: String,
        /// Who signs in.
        user: String,
        /// With what: an app password, where the service makes them.
        password: String,
    },
    /// Nothing: what this device's own apps hold is read of the device itself.
    Here,
    /// What signing in through a browser gave.
    SignIn(signin::Grant),
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Token(_) => "Token(..)",
            Self::Address(_) => "Address(..)",
            Self::Password { .. } => "Password(..)",
            Self::Here => "Here",
            Self::SignIn(_) => "SignIn(..)",
        })
    }
}

/// An account as the store has it.
#[derive(Serialize, Deserialize)]
struct Entry {
    #[serde(flatten)]
    account: Account,
    /// The nonce, then its [`Secret`] sealed, in base64; empty for [`Secret::Here`], for which no keychain
    /// is asked.
    sealed: String,
}

/// Which key seals them.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kept {
    /// One in the platform's keychain, under this name.
    Keychain(String),
    /// One the app itself is given by its platform each time it starts
    /// ([`Lumenna::keep_accounts_with`]).
    Given,
    /// This one, where there is no keychain.
    Here(String),
}

/// What asks the app for its key.
pub(crate) type Given = std::sync::Arc<dyn Fn() -> Option<Vec<u8>> + Send + Sync>;

/// Why there is no key.
enum NoKey {
    /// It is gone, and what it sealed with it: the keychain has none of that name, as on a computer
    /// the profile was copied to.
    Gone,
    /// It cannot be reached now, and may be again: the keychain is locked, or this process may not ask.
    Shut(String),
}

impl Lumenna {
    /// Every account kept on this device, by service and then by when it was given.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn accounts(&self) -> Result<Vec<Account>> {
        let mut accounts: Vec<Account> = entries(&self.store())?.into_iter().map(|entry| entry.account).collect();
        accounts.sort_by(|a, b| (&a.service, a.since, &a.id).cmp(&(&b.service, b.since, &b.id)));
        Ok(accounts)
    }

    /// Keeps `secret` for `service`, as `name`, and says which account it is.
    ///
    /// # Errors
    ///
    /// If the platform's keychain refuses, or the store cannot be written.
    pub fn add_account(&self, service: &str, name: &str, secret: &Secret) -> Result<Account> {
        let account = Account {
            id: random_name()?,
            service: service.trim().to_owned(),
            name: name.trim().to_owned(),
            since: lumenna_core::time::now(),
        };
        self.keep(&account, secret, keychain::platform())?;
        Ok(account)
    }

    /// What is secret about the account `id`.
    ///
    /// # Errors
    ///
    /// If there is none of that identifier, or it cannot be opened: the sentence says whether to
    /// sign in again or that the keychain is shut.
    pub fn account_secret(&self, id: &str) -> Result<Secret> {
        self.secret_of(id, keychain::platform())
    }

    /// Replaces what is secret about the account `id`: a token made again, a sign-in made again or
    /// renewed. It keeps its name and its identifier, so what uses it goes on.
    ///
    /// # Errors
    ///
    /// As [`add_account`](Self::add_account), or if there is none of that identifier.
    pub fn replace_account_secret(&self, id: &str, secret: &Secret) -> Result<()> {
        let account = entry(&self.store(), id)?.account;
        self.keep(&account, secret, keychain::platform())
    }

    /// What is secret about the account `id`, with the account as the store had it then, for
    /// [`renew_account`](Self::renew_account): one read, so that neither is another's. None for one
    /// kept for another service than `service`, which would be told what this one signs in with.
    fn account_as_kept(&self, id: &str, service: &str) -> Result<(Vec<u8>, Secret)> {
        let (text, kept) = {
            let store = self.store();
            (store.local_value(&format!("{ACCOUNT}{id}"))?.ok_or_else(none_such)?, kept(&store)?)
        };
        let entry = read(id, &text).ok_or_else(none_such)?;
        if entry.account.service != service {
            return Err(none_such());
        }
        let secret = self.opened(&entry, kept, keychain::platform())?;
        Ok((text, secret))
    }

    /// Replaces what is secret about the account `id` where it still is as `was` has it, and says
    /// whether it was.
    fn renew_account(&self, id: &str, was: &[u8], secret: &Secret) -> Result<bool> {
        let account = entry(&self.store(), id)?.account;
        let text = self.entry_text(&account, secret, keychain::platform())?;
        Ok(self.store().replace_local_value(&format!("{ACCOUNT}{id}"), Some(was), &text)?)
    }

    /// Forgets the account `id` on this device. The service is not told: a sign-in is taken back
    /// there, by the person.
    ///
    /// # Errors
    ///
    /// If there is none of that identifier, or the store cannot be written.
    pub fn remove_account(&self, id: &str) -> Result<()> {
        let mut store = self.store();
        entry(&store, id)?;
        Ok(store.remove_local_value(&format!("{ACCOUNT}{id}"))?)
    }

    /// Says where the key accounts are sealed with comes from, where only the app's own language can
    /// reach the platform's keychain: Android's Keystore, a browser's. `key` is asked the first time an
    /// account is added or opened; it makes one of 32 bytes the first time, keeps it there, and gives
    /// the same one from then on, or none where it cannot now.
    pub fn keep_accounts_with(&self, key: impl Fn() -> Option<Vec<u8>> + Send + Sync + 'static) {
        *self.accounts_key.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(std::sync::Arc::new(key));
    }

    /// The key the app gives, if it says it has one.
    fn given_key(&self) -> Option<std::result::Result<Key, NoKey>> {
        let given = self.accounts_key.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        given.map(|key| key().and_then(|key| key.try_into().ok()).ok_or_else(|| NoKey::Shut(keychain::SHUT.to_owned())))
    }

    fn secret_of(&self, id: &str, keychain: Option<&dyn Keychain>) -> Result<Secret> {
        let (entry, kept) = {
            let store = self.store();
            (entry(&store, id)?, kept(&store)?)
        };
        self.opened(&entry, kept, keychain)
    }

    /// What is secret in `entry`, sealed with the key `kept` says.
    fn opened(&self, entry: &Entry, kept: Option<Kept>, keychain: Option<&dyn Keychain>) -> Result<Secret> {
        if entry.sealed.is_empty() {
            return Ok(Secret::Here);
        }
        let again = || LumennaError::new(format!("{} is no longer signed in on this device: sign in again", called(&entry.account.service, &entry.account.name)));
        // Asked with the store let go: a keychain may ask the person first.
        let key = match kept.map(|kept| self.key_of(&kept, keychain)) {
            Some(Ok(key)) => key,
            Some(Err(NoKey::Shut(why))) => return Err(LumennaError::new(why)),
            Some(Err(NoKey::Gone)) | None => return Err(again()),
        };
        open(entry, &key).ok_or_else(again)
    }

    /// The key `kept` says.
    fn key_of(&self, kept: &Kept, keychain: Option<&dyn Keychain>) -> std::result::Result<Key, NoKey> {
        match kept {
            Kept::Here(text) => STANDARD.decode(text).ok().and_then(|key| key.try_into().ok()).ok_or(NoKey::Gone),
            Kept::Given => self.given_key().unwrap_or_else(|| Err(NoKey::Shut(keychain::SHUT.to_owned()))),
            Kept::Keychain(name) => {
                let keychain = keychain.ok_or_else(|| NoKey::Shut(keychain::SHUT.to_owned()))?;
                keychain.key(name).map_err(NoKey::Shut)?.ok_or(NoKey::Gone)
            }
        }
    }

    /// The key to seal a new secret with: the one there is, or a new one where there is none or it is
    /// gone, which nothing sealed with it can be opened without.
    fn key_to_add(&self, keychain: Option<&dyn Keychain>) -> Result<Key> {
        let was = kept(&self.store())?;
        if let Some(was) = &was {
            match self.key_of(was, keychain) {
                Ok(key) => return Ok(key),
                Err(NoKey::Shut(why)) => return Err(LumennaError::new(why)),
                Err(NoKey::Gone) => {}
            }
        }
        let failed = |why| match why {
            NoKey::Shut(why) => LumennaError::new(why),
            NoKey::Gone => LumennaError::new("the accounts' key went as it was made"),
        };
        let (key, new) = if let Some(given) = self.given_key() {
            (given.map_err(failed)?, Kept::Given)
        } else {
            let mut key = Key::default();
            fill(&mut key)?;
            match keychain {
                Some(keychain) => {
                    let name = random_name()?;
                    if keychain.keep(&name, &key).map_err(LumennaError::new)? {
                        (key, Kept::Keychain(name))
                    } else {
                        (key, Kept::Here(STANDARD.encode(key)))
                    }
                }
                None => (key, Kept::Here(STANDARD.encode(key))),
            }
        };
        let text = |kept: &Kept| serde_json::to_vec(kept).map_err(|error| LumennaError::new(error.to_string()));
        let written = {
            let mut store = self.store();
            let was = was.as_ref().map(text).transpose()?;
            store.replace_local_value(KEY, was.as_deref(), &text(&new)?)?
        };
        if written {
            return Ok(key);
        }
        // Another process made one meanwhile, which what it kept is sealed with.
        if let (Kept::Keychain(name), Some(keychain)) = (&new, keychain) {
            keychain.forget(name);
        }
        let theirs = kept(&self.store())?.ok_or_else(|| failed(NoKey::Gone))?;
        self.key_of(&theirs, keychain).map_err(failed)
    }

    fn keep(&self, account: &Account, secret: &Secret, keychain: Option<&dyn Keychain>) -> Result<()> {
        let text = self.entry_text(account, secret, keychain)?;
        Ok(self.store().set_local_value(&format!("{ACCOUNT}{}", account.id), &text)?)
    }

    /// `account` as the store has it, with `secret`.
    fn entry_text(&self, account: &Account, secret: &Secret, keychain: Option<&dyn Keychain>) -> Result<Vec<u8>> {
        let sealed = match secret {
            Secret::Here => String::new(),
            secret => seal(account, secret, &self.key_to_add(keychain)?)?,
        };
        serde_json::to_vec(&Entry { account: account.clone(), sealed }).map_err(|error| LumennaError::new(error.to_string()))
    }
}

fn none_such() -> LumennaError {
    LumennaError::new("no such account on this device")
}

fn entries(store: &Store) -> Result<Vec<Entry>> {
    // One a later build wrote otherwise is left where it is.
    Ok(store.local_values(ACCOUNT)?.into_iter().filter_map(|(key, value)| read(key.strip_prefix(ACCOUNT)?, &value)).collect())
}

fn entry(store: &Store, id: &str) -> Result<Entry> {
    let found = store.local_value(&format!("{ACCOUNT}{id}"))?;
    found.and_then(|value| read(id, &value)).ok_or_else(none_such)
}

/// The entry `text` is, if it is the account `id`'s own: it is sealed as whose it says it is.
fn read(id: &str, text: &[u8]) -> Option<Entry> {
    serde_json::from_slice(text).ok().filter(|entry: &Entry| entry.account.id == id)
}

fn kept(store: &Store) -> Result<Option<Kept>> {
    let Some(value) = store.local_value(KEY)? else { return Ok(None) };
    let read = serde_json::from_slice(&value);
    read.map(Some).map_err(|_| LumennaError::new("a later version of Lumenna keeps this device's accounts: update this one"))
}

/// What a secret is sealed with besides the key, so that one cannot be put in another's place.
fn bound(account: &Account) -> Aad<Vec<u8>> {
    Aad::from(format!("lumenna account\0{}\0{}", account.id, account.service).into_bytes())
}

fn cipher(key: &Key) -> Option<LessSafeKey> {
    UnboundKey::new(&AES_256_GCM, key).ok().map(LessSafeKey::new)
}

fn seal(account: &Account, secret: &Secret, key: &Key) -> Result<String> {
    let failed = || LumennaError::new("the account could not be sealed");
    // Fresh each time, and few enough are ever made that two never meet.
    let mut nonce = [0; 12];
    fill(&mut nonce)?;
    let mut text = serde_json::to_vec(secret).map_err(|_| failed())?;
    let cipher = cipher(key).ok_or_else(failed)?;
    cipher.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), bound(account), &mut text).map_err(|_| failed())?;
    Ok(STANDARD.encode([&nonce[..], &text].concat()))
}

fn open(entry: &Entry, key: &Key) -> Option<Secret> {
    let sealed = STANDARD.decode(&entry.sealed).ok()?;
    let (nonce, text) = sealed.split_first_chunk::<12>()?;
    let mut text = text.to_vec();
    let opened = cipher(key)?.open_in_place(Nonce::assume_unique_for_key(*nonce), bound(&entry.account), &mut text).ok()?;
    serde_json::from_slice(opened).ok()
}

/// Fills `bytes` from the system's randomness.
fn fill(bytes: &mut [u8]) -> Result<()> {
    getrandom::fill(bytes).map_err(|error| LumennaError::new(format!("no randomness to be had: {error}")))
}

/// A name nothing else has.
fn random_name() -> Result<String> {
    let mut bytes = [0; 16];
    fill(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests;
