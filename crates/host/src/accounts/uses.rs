//! What a person sees and does of this device's accounts: listing them, bringing tasks in with one,
//! handing one to another of their devices, and removing one. The words are `lumenna_records::accounts`'.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use lumenna_core::edit;
use lumenna_core::id::NodeId;
use lumenna_import::{TODOIST_RESOURCES, TodoistAccount, read_todoist};
use lumenna_records::accounts::{AccountList, Held, called, importer};
use lumenna_sync::node::{Handed, Node};
use n0_future::time::Instant;
use serde::{Deserialize, Serialize};

use super::{Account, Secret, signin};
use crate::error::{LumennaError, Result};
use lumenna_records::device::{BIRTHDAYS, CALENDARS, is_here};
use crate::types::{Announced, Change};
use crate::{Action, ActionKind, Answer, Lumenna, Subject, repaired};

/// What begins the local value that says an account is still to be handed to a device: its identifier
/// and the device's after.
const HANDING: &str = "handing:";

/// Where Todoist answers with everything an account holds.
const TODOIST: &str = "https://api.todoist.com/api/v1/sync";

/// How often accounts still to be handed over are looked for.
const LOOK: Duration = Duration::from_secs(2);

/// How long a device is left alone that did not take one: its keychain may be shut, or its build too
/// old, and asking again at once would have its person asked again at once.
const LEFT_ALONE: Duration = Duration::from_secs(10 * 60);

fn handing(account: &str, to: &str) -> String {
    format!("{HANDING}{account}/{to}")
}

/// A sign-in on its way from one device to another.
#[derive(Serialize, Deserialize)]
struct Parcel {
    service: String,
    name: String,
    secret: Secret,
}

impl Lumenna {
    /// What this device signs in with, what can be done with each, and which other device has what.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn account_list(&self) -> Result<AccountList> {
        let mut accounts = Vec::new();
        for account in self.accounts()? {
            let about = if super::feeds::is_read(&account) { Some(self.feed_line(&account)?) } else { None };
            accounts.push((account, about));
        }
        let me = crate::sync::this_node(&self.shared())?;
        self.with(|store| {
            let mut to: BTreeMap<String, Vec<NodeId>> = BTreeMap::new();
            for (key, _) in store.local_values(HANDING)? {
                if let Some((account, device)) = key.strip_prefix(HANDING).and_then(|rest| rest.split_once('/'))
                    && let Ok(device) = device.parse()
                {
                    to.entry(account.to_owned()).or_default().push(device);
                }
            }
            let held: Vec<Held> = accounts
                .into_iter()
                .map(|(Account { id, service, name, since }, about)| Held { handing: to.remove(&id).unwrap_or_default(), id, service, name, since, about })
                .collect();
            Ok(lumenna_records::accounts::accounts(&held, &repaired(store), Some(me)))
        })
    }

    /// The account of this device `named` by its identifier, what it is with, or both as it is called.
    ///
    /// # Errors
    ///
    /// If none is, or more than one.
    pub fn find_account(&self, named: &str) -> Result<Account> {
        let wanted = named.trim().to_lowercase();
        let accounts = self.accounts()?;
        let is = |account: &&Account| {
            [&account.id, &account.service, &account.name, &called(&account.service, &account.name)].iter().any(|text| !text.is_empty() && text.to_lowercase() == wanted)
        };
        match accounts.iter().filter(is).collect::<Vec<_>>().as_slice() {
            [one] => Ok((*one).clone()),
            [] => Err(LumennaError::new(format!("this device signs in with no '{}'", named.trim()))),
            _ => Err(LumennaError::new(format!("'{}' is more than one account; say which by its whole name, such as {}", named.trim(), called("Todoist", "kim@example.com")))),
        }
    }

    /// The action that brings tasks in from `service` with a new sign-in.
    ///
    /// # Errors
    ///
    /// If nothing is brought in from it.
    pub fn importing_from(&self, service: &str) -> Result<Action> {
        lumenna_records::accounts::import_with(service)
    }

    /// The action that brings in what is new with the account `named` as [`find_account`](Self::find_account) takes it.
    ///
    /// # Errors
    ///
    /// If there is no such account, or nothing is brought in from it.
    pub fn importing_again(&self, named: &str) -> Result<Action> {
        let account = self.find_account(named)?;
        let list = self.account_list()?;
        let actions = list.accounts.into_iter().filter(|view| view.id == account.id).flat_map(|view| view.actions);
        actions.into_iter().find(|action| action.kind == ActionKind::ImportFrom).ok_or_else(|| LumennaError::new(format!("nothing is brought in from {}", account.service)))
    }

    /// Runs an account's or a calendar's `action` that asks its service something (`accounts::needs_network`).
    ///
    /// # Errors
    ///
    /// If the service cannot be reached or refuses, or the store cannot be written.
    pub async fn act_online(&self, action: Action, answer: Answer) -> Result<Change> {
        if !lumenna_records::accounts::needs_network(&action) {
            return self.act(action, answer);
        }
        #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
        if action.subject == Subject::Hook {
            let (hooks, target) = (self.beside(), action.target.clone());
            // It waits on a program, or on a runtime of its own.
            return tokio::task::spawn_blocking(move || hooks.try_hook(&target)).await.map_err(|error| LumennaError::new(error.to_string()))?;
        }
        if action.kind == ActionKind::ImportReminders {
            return self.import_reminders().await;
        }
        if action.subject == Subject::Calendar {
            return match answer {
                Answer::Yes if action.kind == ActionKind::FollowDevice => self.follow_device(CALENDARS).await,
                Answer::Yes if action.kind == ActionKind::FollowBirthdays => self.follow_device(BIRTHDAYS).await,
                Answer::Text { text } if action.kind == ActionKind::New => self.add_calendar(&text).await,
                Answer::Yes if action.kind == ActionKind::Update => self.update_calendar(&action.target).await,
                _ => Err(LumennaError::new("this needs the calendar's address")),
            };
        }
        match answer {
            Answer::Text { text } => self.import_with(&action.target, &text).await,
            Answer::Yes => self.import_again(&action.target).await,
            Answer::Picked { .. } => Err(LumennaError::new("this needs a line of text")),
        }
    }

    /// [`act_online`](Self::act_online), waited for, off whatever thread draws.
    ///
    /// # Errors
    ///
    /// As it.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    pub fn act_online_now(&self, action: Action, answer: Answer) -> Result<Change> {
        crate::sync::runtime()?.block_on(self.act_online(action, answer))
    }

    /// Brings tasks in from `service` with `token`, a new sign-in, and keeps that for the next time.
    ///
    /// # Errors
    ///
    /// If nothing is brought in from it, or it cannot be reached or takes no such token.
    pub async fn import_with(&self, service: &str, token: &str) -> Result<Change> {
        let service = lumenna_records::accounts::importing(service)?;
        let token = token.trim();
        if token.is_empty() {
            return Err(LumennaError::new(format!("paste the API token from {}'s settings", service.title)));
        }
        self.import_from_todoist(TODOIST, token, true).await
    }

    /// Brings in what is new with the account `id` of this device.
    ///
    /// # Errors
    ///
    /// As [`import_with`](Self::import_with), or if there is no such account or it cannot be opened.
    pub async fn import_again(&self, id: &str) -> Result<Change> {
        let account = super::entry(&self.store(), id)?.account;
        let service = importer(&account.service).ok_or_else(|| LumennaError::new(format!("nothing is brought in from {}", account.service)))?;
        match self.account_secret(id)? {
            Secret::Token(token) => self.import_from_todoist(TODOIST, &token, false).await,
            _ => Err(LumennaError::new(format!("{} is no longer signed in on this device: sign in again", service.title))),
        }
    }

    /// Everything the Todoist account of `token` holds that is not here yet, asked of `address`; `keep`
    /// is whether the token is new here.
    pub(super) async fn import_from_todoist(&self, address: &str, token: &str, keep: bool) -> Result<Change> {
        let answer = ask_todoist(address, token).await?;
        let now = jiff::ZonedDateTime::now();
        let clock = self.import_clock(&now)?;
        let TodoistAccount { name, found } = read_todoist(&answer, &clock).map_err(|why| LumennaError::new(format!("cannot import from Todoist: {why}")))?;
        let done = self.take_found("Todoist", &found, &now)?;
        let mut change = Change { changed: done.created > 0, notices: done.notices, ..Change::unchanged(done.announcement) };
        if keep && let Err(error) = self.keep_account("Todoist", &name, &Secret::Token(token.to_owned())) {
            change = change.note(format!("The token could not be kept for the next time: {}", error.message()));
        }
        Ok(change)
    }

    /// Keeps `secret` for `service` as `name`: in place of the one this device has of that name, if any.
    pub(super) fn keep_account(&self, service: &str, name: &str, secret: &Secret) -> Result<Account> {
        let account = match self.accounts()?.into_iter().find(|account| account.service == service && account.name == name) {
            Some(account) => {
                self.replace_account_secret(&account.id, secret)?;
                account
            }
            None => self.add_account(service, name, secret)?,
        };
        self.note_own_accounts()?;
        Ok(account)
    }

    /// Says in this device's own entry of the device list what it signs in with, where it is listed.
    pub(crate) fn note_own_accounts(&self) -> Result<()> {
        // A name is one line there.
        let one_line = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut names: Vec<String> = self.accounts()?.iter().filter(|account| !is_here(&account.service)).map(|account| one_line(called(&account.service, &account.name))).collect();
        names.sort();
        names.dedup();
        let snapshot = repaired(&mut self.store());
        if snapshot.devices.is_empty() {
            return Ok(());
        }
        let edit = edit::note_own_accounts(&snapshot, crate::sync::this_node(&self.shared())?, names);
        if !edit.is_empty() {
            self.store().apply(&edit)?;
        }
        Ok(())
    }

    /// Forgets the account `id` on this device, and says so.
    ///
    /// # Errors
    ///
    /// As [`remove_account`](Self::remove_account).
    pub fn take_away_account(&self, id: &str) -> Result<Change> {
        let account = super::entry(&self.store(), id)?.account;
        self.remove_account(id)?;
        self.forget_feed(id)?;
        self.forget_handing(|account, _| account == id)?;
        self.note_own_accounts()?;
        Ok(Change::local(format!("Removed {} from this device", called(&account.service, &account.name))))
    }

    /// Hands the account `id` to the paired device `device`, by name or identifier, as soon as both
    /// are awake.
    ///
    /// # Errors
    ///
    /// If there is no such account or device, or it is this one.
    pub fn hand_over_account(&self, id: &str, device: &str) -> Result<Change> {
        let account = super::entry(&self.store(), id)?.account;
        let id = account.id.clone();
        let device = self.find_device(device)?;
        let name = called(&account.service, &account.name);
        if device.node_id == crate::sync::this_node(&self.shared())? {
            return Err(LumennaError::new(format!("this device has {name} already")));
        }
        if device.accounts.contains(&name) {
            return Ok(Change::unchanged(format!("{} has {name} already", device.name)));
        }
        if self.handing()?.contains(&(id.clone(), device.node_id)) {
            return Ok(Change::unchanged(format!("{name} is already to be handed to {}, as soon as both devices are awake with Lumenna open", device.name)));
        }
        self.store().set_local_value(&handing(&id, &device.node_id.to_string()), b"")?;
        Ok(Change::local(format!("{name} is handed to {} as soon as both devices are awake with Lumenna open", device.name)))
    }

    /// What is still to be handed over, and to whom.
    pub(crate) fn handing(&self) -> Result<BTreeSet<(String, NodeId)>> {
        let waiting = self.store().local_values(HANDING)?;
        Ok(waiting.into_iter().filter_map(|(key, _)| {
            let (account, device) = key.strip_prefix(HANDING)?.split_once('/')?;
            Some((account.to_owned(), device.parse().ok()?))
        }).collect())
    }

    /// Hands over none of what was to be that `which` says so of, by the account and the device.
    pub(crate) fn forget_handing(&self, which: impl Fn(&str, NodeId) -> bool) -> Result<()> {
        for (account, device) in self.handing()?.into_iter().filter(|(account, device)| which(account, *device)) {
            self.store().remove_local_value(&handing(&account, &device.to_string()))?;
        }
        Ok(())
    }

    /// Takes in a sign-in that a paired device handed over.
    fn take_handed(&self, bytes: &[u8]) -> Result<()> {
        let parcel: Parcel = serde_json::from_slice(bytes).map_err(|_| LumennaError::new("it is not a sign-in this version of Lumenna reads"))?;
        // Two calendars may be called alike, and one device's name for one be another's for the other.
        if let Secret::Address(address) = &parcel.secret {
            self.keep_address(&parcel.name, address)?;
            return self.note_own_accounts();
        }
        self.keep_account(&parcel.service, &parcel.name, &parcel.secret).map(|_| ())
    }

    /// The account `id` as it is handed over.
    fn parcel(&self, id: &str) -> Result<Vec<u8>> {
        let Account { service, name, .. } = super::entry(&self.store(), id)?.account;
        let secret = self.account_secret(id)?;
        serde_json::to_vec(&Parcel { service, name, secret }).map_err(|error| LumennaError::new(error.to_string()))
    }
}

/// Takes in what is handed to this device while `node` is open, and hands over what the person chose to,
/// each as soon as the device it is for is connected.
pub(crate) async fn follow_handing(node: &Node, lumenna: &std::sync::Arc<Lumenna>, changed: &impl Fn()) {
    let taker = std::sync::Arc::clone(lumenna);
    // What is written here is a change of the store's, which the rounds send on and a shell draws.
    node.take_with(std::sync::Arc::new(move |_, bytes| taker.take_handed(&bytes).map_err(|error| error.message().to_owned())));
    let mut left_alone: BTreeMap<(String, NodeId), Instant> = BTreeMap::new();
    let mut tick = n0_future::time::interval(LOOK);
    loop {
        tick.tick().await;
        let Ok(mut waiting) = lumenna.handing() else { continue };
        if !waiting.is_empty() {
            // Unpaired since from another device: paired again, it is asked about again.
            let paired: BTreeSet<NodeId> = crate::repaired(&mut lumenna.store()).devices.into_keys().collect();
            waiting.retain(|(_, device)| paired.contains(device));
            let _ = lumenna.forget_handing(|_, device| !paired.contains(&device));
        }
        left_alone.retain(|to, until| waiting.contains(to) && Instant::now() < *until);
        if waiting.is_empty() {
            continue;
        }
        let connected = node.connected();
        for to in waiting {
            if !connected.contains(&to.1) || left_alone.contains_key(&to) {
                continue;
            }
            if hand(node, lumenna, &to).await {
                let _ = lumenna.store().remove_local_value(&handing(&to.0, &to.1.to_string()));
                changed();
            } else {
                left_alone.insert(to, Instant::now() + LEFT_ALONE);
            }
        }
    }
}

/// Whether the account and device `to` need no more doing: it was taken, or there is nothing to hand.
async fn hand(node: &Node, lumenna: &std::sync::Arc<Lumenna>, (account, device): &(String, NodeId)) -> bool {
    // Gone meanwhile, there is nothing to hand; not read, it is looked for again.
    match lumenna.accounts() {
        Ok(accounts) if accounts.iter().any(|held| held.id == *account) => {}
        Ok(_) => return true,
        Err(_) => return false,
    }
    let id = account.clone();
    let opening = std::sync::Arc::clone(lumenna);
    // The keychain may ask the person first, which nothing else here waits for.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    let parcel = tokio::task::spawn_blocking(move || opening.parcel(&id)).await;
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    let parcel = Ok::<_, std::convert::Infallible>(opening.parcel(&id));
    let Ok(Ok(parcel)) = parcel else { return false };
    matches!(node.hand_to(*device, &parcel).await, Ok(Handed::Taken))
}

/// Everything the Todoist account of `token` holds, as `address` answers it. An error never says what
/// was sent, nor what was answered.
async fn ask_todoist(address: &str, token: &str) -> Result<Vec<u8>> {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    form.append_pair("sync_token", "*").append_pair("resource_types", TODOIST_RESOURCES);
    // One that no header can hold is no token of Todoist's.
    let wrong = || LumennaError::new("Todoist did not take that token. In Todoist, open Settings, Integrations, Developer, and copy it again.");
    if !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(wrong());
    }
    let request = signin::client(signin::Redirects::Refused)?
        .post(signin::checked(address)?)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form.finish());
    let (status, answer) = signin::send(request, "Todoist", lumenna_import::LARGEST).await?;
    match status {
        200 => Ok(answer),
        401 | 403 => Err(wrong()),
        429 => Err(LumennaError::new("Todoist asks to be left alone for a while. Try again in a quarter of an hour.")),
        500.. => Err(signin::unreached("Todoist")),
        _ => Err(LumennaError::new("Todoist did not answer with your tasks. Try again.")),
    }
}
