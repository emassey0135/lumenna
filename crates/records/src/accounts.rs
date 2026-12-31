//! What this device signs in with, as Settings, `lum` and RPC list it: each account, what can be done
//! with it, and which other device has it too. Nothing secret of one is ever here.

use jiff::tz::TimeZone;
use jiff::{Timestamp, civil::Date};
use lumenna_core::Snapshot;
use lumenna_core::id::NodeId;
use lumenna_core::model::Device;
use lumenna_core::time::long_date;
use serde::{Deserialize, Serialize};

use crate::calendar_accounts::{keeps_calendars, signs_in_by_browser};
use crate::actions::{Action, ActionKind, Choice, Choices, Offered, Question, Subject};
use crate::error::{LumennaError, Result};
use crate::words::{count_line, listed};

/// What the page says with none.
const NONE: &str = "This device signs in with nothing.";

/// What the page says under its buttons.
pub const CAPTION: &str = "A sign-in is kept sealed on this device: it is in no backup or export, and reaches another device only where you hand it over, never by syncing.";

/// A service tasks are brought in from by signing in to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Importer {
    /// What an action's target names it by.
    pub id: &'static str,
    /// What it is called.
    pub title: &'static str,
    /// What is typed: its label.
    label: &'static str,
    /// Where the person finds that.
    hint: &'static str,
}

/// What an account is with that is the address of a calendar followed.
pub const CALENDAR: &str = "Calendar";

/// Every one there is.
pub const IMPORTERS: [Importer; 1] = [Importer {
    id: "todoist",
    title: "Todoist",
    label: "API token",
    hint: "In Todoist, open Settings, Integrations, Developer, and copy your API token. It is as good as your password there: it is kept sealed on this device alone.",
}];

/// The one `named` by its identifier or what it is called.
#[must_use]
pub fn importer(named: &str) -> Option<&'static Importer> {
    IMPORTERS.iter().find(|one| one.id.eq_ignore_ascii_case(named.trim()) || one.title.eq_ignore_ascii_case(named.trim()))
}

/// [`importer`], or why there is none.
///
/// # Errors
///
/// If nothing is brought in from it.
pub fn importing(named: &str) -> Result<&'static Importer> {
    importer(named).ok_or_else(|| {
        let known: Vec<String> = IMPORTERS.iter().map(|one| one.title.to_owned()).collect();
        LumennaError::new(format!("Lumenna signs in to no '{}' to import from; it does to {}", named.trim(), listed(&known)))
    })
}

/// The action that brings tasks in from the service `named` with a new sign-in.
///
/// # Errors
///
/// As [`importing`].
pub fn import_with(named: &str) -> Result<Action> {
    importing(named).map(import_from)
}

/// An account as the device keeps it, less what is secret of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// Its identifier, on this device alone.
    pub id: String,
    /// What it is with: "Todoist".
    pub service: String,
    /// Which of that service's it is: the address signed in with.
    pub name: String,
    /// When it was given.
    pub since: Timestamp,
    /// The devices it is still to be handed to.
    pub handing: Vec<NodeId>,
    /// How it is doing, where it says: when a calendar was last read, and why not since.
    pub about: Option<String>,
}

/// An account as a sentence names it: "Todoist (kim@example.com)".
#[must_use]
pub fn called(service: &str, name: &str) -> String {
    if name.is_empty() { service.to_owned() } else { format!("{service} ({name})") }
}

/// An account this device signs in with.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountView {
    /// Its identifier, on this device alone.
    pub id: String,
    /// What it is with: "Todoist".
    pub service: String,
    /// Which of that service's it is: the address signed in with.
    pub name: String,
    /// When it was given, RFC 3339.
    pub since: String,
    /// The other devices that have it, by name.
    pub also_on: Vec<String>,
    /// Those it is handed to as soon as they and this one are both awake.
    pub waiting: Vec<String>,
    /// It as one line to read: "Todoist (kim@example.com), added 29 December 2026, also on laptop".
    pub line: String,
    /// What can be done with it.
    pub actions: Vec<Action>,
}

/// What this device signs in with.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountList {
    /// How many there are.
    pub announcement: String,
    /// Anything else worth saying.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// Each account, by service and then by when it was given.
    pub accounts: Vec<AccountView>,
    /// What only other devices of the person's have, a line each: "laptop signs in to Todoist (kim@example.com)".
    pub elsewhere: Vec<String>,
    /// What brings in a new one.
    pub actions: Vec<Action>,
    /// What to say with none.
    pub empty: String,
}

crate::announced!(AccountList);

impl AccountList {
    /// Its lines, for the settings page: each account's, or that there is none, and what others have.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let none = self.accounts.is_empty().then(|| self.empty.clone());
        none.into_iter().chain(self.accounts.iter().map(|account| account.line.clone())).chain(self.elsewhere.iter().cloned()).collect()
    }

    /// Every action there is, each account's and then what brings in a new one.
    pub fn all_actions(&self) -> impl Iterator<Item = &Action> {
        self.accounts.iter().flat_map(|account| &account.actions).chain(&self.actions)
    }

    /// The same in short, as a page's buttons.
    #[must_use]
    pub fn offered(&self) -> Vec<Offered> {
        self.all_actions().map(Offered::of).collect()
    }
}

/// `title`, the same in sentence case: a service's and an account's name keep their capitals.
fn action(kind: ActionKind, title: String, sentence: String, target: &str, question: Question) -> Action {
    Action { sentence, question, ..Action::new(kind, Subject::Account, &title, target.to_owned()) }
}

/// What brings tasks in from `one` with a new sign-in.
fn import_from(one: &Importer) -> Action {
    let title = format!("Import from {}", one.title);
    let asks = Question::Text {
        title: title.clone(),
        label: one.label.to_owned(),
        initial: String::new(),
        hint: one.hint.to_owned(),
        optional: false,
        yes: "Import".to_owned(),
        sentence: title.clone(),
    };
    action(ActionKind::ImportFrom, title.clone(), title, one.id, asks)
}

fn actions(account: &Held, shown: &str, also_on: &[String], others: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    if importer(&account.service).is_some() {
        actions.push(action(ActionKind::ImportFrom, format!("Import Again from {shown}"), format!("Import again from {shown}"), &account.id, Question::Immediate));
    }
    let is_here = crate::device::is_here(&account.service);
    if others && !is_here {
        let asks = Question::Pick { title: format!("Use {shown} on which device?"), length: None, yes: "Hand It Over".to_owned() };
        actions.push(action(ActionKind::HandOver, format!("Use {shown} on Another Device"), format!("Use {shown} on another device"), &account.id, asks));
    }
    let still = match also_on {
        [] => String::new(),
        [one] => format!(" {one} has it too, and keeps it."),
        more => format!(" {} have it too, and keep it.", listed(more)),
    };
    let message = if is_here {
        "This device no longer reads them. What was read stays as it is now. To follow a calendar no more, remove it under Calendars.".to_owned()
    } else if keeps_calendars(&account.service) {
        let end = if signs_in_by_browser(&account.service) { format!("take it back in your {} account's own settings", account.service) } else { "take the password back where you made it".to_owned() };
        format!("This device no longer reads its calendars, which stay as they are now, and up to date for as long as another of your devices reads them.{still} To follow one no more, remove it under Calendars. To end Lumenna's access everywhere, {end}.")
    } else if account.service == CALENDAR {
        format!("This device no longer reads the calendar, which stays as it is now, and up to date for as long as another of your devices reads it.{still} To follow it no more, remove it under Calendars.")
    } else {
        format!("This device can no longer sign in with it. What it brought in stays.{still} To end Lumenna's access everywhere, take it back in {}'s own settings.", account.service)
    };
    let asks = Question::Confirm {
        title: format!("Remove {shown} from this device?"),
        message,
        yes: "Remove".to_owned(),
    };
    actions.push(action(ActionKind::Delete, format!("Remove {shown}"), format!("Remove {shown}"), &account.id, asks));
    // What a pick reads which devices have it by.
    actions.iter_mut().for_each(|action| action.other = Some(called(&account.service, &account.name)));
    actions
}

fn day_of(moment: Timestamp) -> Date {
    moment.to_zoned_datetime(TimeZone::system()).date()
}

/// What this device, `this`, signs in with: `held`, and what the device list says of the others.
#[must_use]
pub fn accounts(held: &[Held], snapshot: &Snapshot, this: Option<NodeId>) -> AccountList {
    let mut others: Vec<&Device> = snapshot.devices.values().filter(|device| Some(device.node_id) != this).collect();
    others.sort_by(|a, b| a.name.cmp(&b.name));
    let views: Vec<AccountView> = held
        .iter()
        .map(|account| {
            let name = called(&account.service, &account.name);
            let has = |device: &&&Device| device.accounts.contains(&name);
            let also_on: Vec<String> = others.iter().filter(has).map(|device| device.name.clone()).collect();
            let waiting: Vec<String> = others.iter().filter(|device| account.handing.contains(&device.node_id)).map(|device| device.name.clone()).collect();
            // By its service alone where nothing else is called so.
            let alone = held.iter().filter(|other| other.service == account.service).count() == 1;
            let shown = if alone { account.service.as_str() } else { name.as_str() };
            let mut line = format!("{name}, added {}", long_date(day_of(account.since)));
            if let Some(about) = &account.about {
                line += &format!(", {about}");
            }
            if !also_on.is_empty() {
                line += &format!(", also on {}", listed(&also_on));
            }
            if !waiting.is_empty() {
                line += &format!(", handed to {} once both are awake with Lumenna open", listed(&waiting));
            }
            let left = others.iter().any(|device| !device.accounts.contains(&name) && !account.handing.contains(&device.node_id));
            AccountView {
                id: account.id.clone(),
                service: account.service.clone(),
                name: account.name.clone(),
                since: account.since.to_string(),
                actions: actions(account, shown, &also_on, left),
                also_on,
                waiting,
                line,
            }
        })
        .collect();
    let ours: Vec<String> = held.iter().map(|account| called(&account.service, &account.name)).collect();
    let elsewhere = others
        .iter()
        .filter_map(|device| {
            let theirs: Vec<String> = device.accounts.iter().filter(|name| !ours.contains(name)).cloned().collect();
            (!theirs.is_empty()).then(|| format!("{} signs in to {}", device.name, listed(&theirs)))
        })
        .collect();
    AccountList {
        announcement: if views.is_empty() { NONE.to_owned() } else { count_line(views.len(), "account") },
        notices: Vec::new(),
        accounts: views,
        elsewhere,
        actions: IMPORTERS.iter().map(import_from).chain([crate::device::import_reminders(), crate::calendar_accounts::add()]).chain(crate::device::follow()).collect(),
        empty: NONE.to_owned(),
    }
}

/// The devices `action`, an account's Use on Another Device, can hand it to: every one the list does
/// not say has it already, this one among those that do.
pub(crate) fn takers(snapshot: &Snapshot, action: &Action) -> Choices {
    let name = action.other.clone().unwrap_or_default();
    let mut devices: Vec<&Device> = snapshot.devices.values().filter(|device| !device.accounts.contains(&name)).collect();
    // A browser last, being the least safe place to keep one.
    devices.sort_by_key(|device| (is_browser(device), device.name.clone()));
    let choices: Vec<Choice> = devices
        .into_iter()
        .map(|device| Choice {
            id: device.node_id.to_string(),
            title: device.name.clone(),
            detail: is_browser(device).then(|| "a browser, the least safe place to keep it".to_owned()),
            ..Choice::default()
        })
        .collect();
    let announcement = if choices.is_empty() { format!("Every device you have paired has {name} already.") } else { count_line(choices.len(), "device") };
    Choices { announcement, notices: Vec::new(), choices }
}

fn is_browser(device: &Device) -> bool {
    device.platform.eq_ignore_ascii_case("web")
}

/// Whether running `action` asks a service something, or waits on a program, which whoever runs it does off its own thread.
#[must_use]
pub fn needs_network(action: &Action) -> bool {
    use ActionKind as K;
    matches!((action.subject, action.kind), (Subject::Account, K::ImportFrom | K::ImportReminders) | (Subject::Calendar, K::New | K::Update | K::FollowDevice | K::FollowBirthdays) | (Subject::Hook, K::Try))
}

/// Whether the line `action` asks for is a secret, such as a service's token. A calendar's address may
/// be one too, and is shown: it is long, and pasted, and the person has to see that it is whole.
#[must_use]
pub fn asks_a_secret(action: &Action) -> bool {
    action.subject == Subject::Account && needs_network(action) && matches!(action.question, Question::Text { .. })
}

/// What is said as `action`, one that [`needs_network`], begins: a service can take a while to answer.
#[must_use]
pub fn asking(action: &Action) -> String {
    if let Some(said) = crate::device::asking(action.kind) {
        return said.to_owned();
    }
    if action.subject == Subject::Hook {
        return "Trying the hook".to_owned();
    }
    if action.subject == Subject::Calendar {
        return action.other.as_ref().map_or_else(|| "Reading the calendar".to_owned(), |name| format!("Updating {name}"));
    }
    let service = action.other.as_deref().or(importer(&action.target).map(|one| one.title)).unwrap_or(&action.target);
    format!("Asking {service} for your tasks")
}

/// What is said beside unpairing a device that has `accounts`, whose sign-ins it keeps; empty for none.
#[must_use]
pub fn kept_by_unpaired(accounts: &[String]) -> String {
    if accounts.is_empty() {
        return String::new();
    }
    format!("It can still sign in to {}: to end that, take Lumenna's access back there, then sign in again on the devices you keep.", listed(accounts))
}
