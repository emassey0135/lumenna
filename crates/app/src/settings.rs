//! Settings: each applied as it is made (a line when it is left), saying so; a line refused stays
//! as typed, beside what was wrong with it. Backups, exports and imports are here too: the host
//! makes the file, and the shell saves or picks it.

use std::collections::BTreeMap;
use std::sync::Arc;

use crux_core::Command;
use crux_core::render::render;
use lumenna_records::calendar_accounts::ComesBack;
use lumenna_records::accounts::AccountList;
use lumenna_records::hooks::HookList;
use lumenna_records::LumennaError;
use lumenna_records::background::{BackgroundKind, KEY as BACKGROUND, background_words};
use lumenna_records::types::{ExportFormat, Setting};
use lumenna_records::maps::Maps;
use lumenna_records::fields::{SettingWords, SettingsPage};
use serde::{Deserialize, Serialize};

use crate::asking::{Open, Purpose};
use crate::host::{Arrival, For, HostRequest, Importing, Took};
use crate::model::Screen;
use crate::{Effect, Event, Lumenna, host, say, write};

/// What the person does in Settings.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingsEvent {
    /// Settings open.
    Open,
    /// Settings close.
    Close,
    /// A line typed into a setting, not yet applied.
    Type {
        /// The setting.
        key: String,
        /// What is typed.
        value: String,
    },
    /// Apply a setting: a toggle or a choice as it is made, a line when it is left.
    Set {
        /// The setting.
        key: String,
        /// Its new value.
        value: String,
    },
    /// Take a backup now, for the shell to save.
    Backup,
    /// Export what is there now, in this format, for the shell to save.
    Export(ExportFormat),
    /// Read a JSON export or a backup the person chose.
    Import {
        /// The file's name, which says which it is.
        name: String,
        /// Its contents.
        #[serde(with = "serde_bytes")]
        bytes: Vec<u8>,
    },
}

/// What the shell says of keeping Lumenna running in the background, the one device setting
/// whose value is the platform's (`lumenna_records::background`).
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackgroundEvent {
    /// What this platform keeps running and whether it is on: sent once at start, and again
    /// whenever it changes, the app's asking included.
    Offered {
        /// What it keeps running, which the setting's words follow.
        kind: BackgroundKind,
        /// Whether it is on.
        on: bool,
    },
    /// Turning it on or off, as the app asked, failed: why, in the platform's words.
    Failed {
        /// Why.
        reason: String,
    },
}

/// What the person chose for keeping Lumenna running in the background, for the shell to do:
/// it answers with `BackgroundEvent::Offered` once done, or `Failed`.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Background {
    /// On or off.
    pub on: bool,
    /// The screen that asked, where the shell answers.
    pub screen: u32,
}

impl crux_core::capability::Operation for Background {
    type Output = ();
}

/// Something outside Lumenna for the shell to open: a meeting's link, a place in the maps
/// (`ActionKind::Join`, `OpenPlace`).
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opening {
    /// The addresses that do it, best first: the shell opens the first its platform has something
    /// for, and no other. Each is a web address, a `tel:` number or a maps address of the kind the
    /// shell said it has (`Abilities::maps`), never a file or a program.
    pub addresses: Vec<String>,
    /// What the shell says where it could open none of them.
    pub unopened: String,
    /// For a page a service is signed in to on that comes back to the app: the scheme of the address it comes
    /// back to. The shell shows the page in its platform's sheet for that, which gives it the address, and
    /// sends it on (`Event::CameBack`), or none where the person closed it. None for all else.
    pub back: Option<String>,
    /// The screen it was asked on.
    pub screen: u32,
}

/// Opens the address another app asked to have opened once its link was followed.
pub(crate) fn open_back(address: Option<String>) -> Command<Effect, Event> {
    match address {
        Some(address) => Command::notify_shell(Opening { addresses: vec![address], unopened: lumenna_records::links::NOT_ANSWERED.to_owned(), back: None, screen: 0 }).into(),
        None => Command::done(),
    }
}

impl crux_core::capability::Operation for Opening {
    type Output = ();
}

/// What a shell can do that the core cannot know, said once as it starts (`Event::Abilities`), so
/// the core lists only what applies there. One that never says keeps files and a folder of backups, has
/// an About of its own and opens maps in the browser, and can do none of the rest.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Abilities {
    /// Whether it saves a file the person keeps (an export, a backup taken now) and picks one to
    /// read (an import, a backup restored): a watch does neither.
    pub files: bool,
    /// Whether it keeps backups in a folder on a schedule (`backup-every`, `backup-keep`,
    /// `backup-dir`), and takes one there when asked: a browser does not.
    pub backup_folder: bool,
    /// Whether it shows About of its own: a menu bar's (the Mac's, Windows', GTK's), Home's (a
    /// braille device, Emacs). One that does not (a phone, a watch, the iPad, the web) is given
    /// About as a settings page.
    pub own_about: bool,
    /// Whether links into Lumenna reach it (`lumenna://`), so that other apps running commands by
    /// them is a setting of this device's. One that never says takes none: a watch, the braille
    /// devices, Emacs.
    pub links: bool,
    /// The maps it opens a place in.
    pub maps: Maps,
    /// Whether it adds Lumenna to Claude Desktop (Add to Claude Desktop), as one that comes with a
    /// `lum` for Claude Desktop to run does: the Mac's direct download and Windows.
    pub claude_desktop: bool,
    /// Whether it hands over the calendars this device has itself: Apple's, Android's, GNOME's.
    pub calendars: bool,
    /// Whether it hands over the birthdays of this device's contacts.
    pub contacts: bool,
    /// Whether it hands over what Apple's Reminders holds.
    pub reminders: bool,
    /// Whether it draws a day, a week or a month beside its list (`ViewModel::drawing`): not a braille
    /// device, nor a client of text.
    pub draws: bool,
    /// Whether it prints a page of HTML (`FilePurpose::Print`), by its platform's own printing or in the
    /// browser. One that does not (a braille device, Emacs) saves the page.
    pub prints: bool,
    /// How a service signed in to in the person's browser comes back to it (`NetworkRequest::SignIn`): to a
    /// port of its own on a computer, to the app on a phone or tablet (`Opening::back`). Any other device is
    /// handed an account by one that can.
    pub browser: ComesBack,
    /// Whether it can open another window beside the one shown (`Turn::windows`): the Mac, Windows and GTK, and an
    /// iPad or Android where there is room for two, which says so again as that changes.
    pub windows: bool,
}

impl Default for Abilities {
    fn default() -> Self {
        Self { files: true, backup_folder: true, own_about: true, links: false, maps: Maps::Web, claude_desktop: false, calendars: false, contacts: false, reminders: false, draws: false, prints: false, browser: ComesBack::Nowhere, windows: false }
    }
}

/// The settings a shell keeping no backup folder has no use for.
const BACKUP_FOLDER_SETTINGS: &[&str] = &["backup-every", "backup-keep", "backup-dir"];

/// Those one that saves no files has none for.
const BRAILLE_FILE_SETTINGS: &[&str] = &["braille-cells", "braille-lines", "braille-contracted"];

/// Those one that takes no links has none for.
const LINK_SETTINGS: &[&str] = &["links", "link-token"];

impl Abilities {
    /// Whether an action of `kind` can be carried out here: an event is shared as a file, and what the
    /// device itself holds is the platform's to hand over.
    pub(crate) fn offers(self, kind: lumenna_records::ActionKind) -> bool {
        use lumenna_records::ActionKind as K;
        match kind {
            K::Share => self.files,
            K::FollowDevice => self.calendars,
            K::FollowBirthdays => self.contacts,
            K::ImportReminders => self.reminders,
            _ => true,
        }
    }

    /// Whether a shell that can do this has a use for the setting `key`.
    fn uses(self, key: &str) -> bool {
        (self.backup_folder || !BACKUP_FOLDER_SETTINGS.contains(&key))
            && (self.links || !LINK_SETTINGS.contains(&key))
            && (self.files || !BRAILLE_FILE_SETTINGS.contains(&key))
    }
}

/// Settings, open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// Every setting, once the host has said.
    pub list: Option<Vec<Setting>>,
    /// What this device signs in with, once the host has said, where it does at all.
    pub accounts: Option<AccountList>,
    /// This device's hooks, once the host has said, where any run on it.
    pub hooks: Option<HookList>,
    /// Lines typed and not yet applied, by key.
    pub typed: BTreeMap<String, String>,
    /// What was wrong with a line applied, by key.
    pub problems: BTreeMap<String, String>,
}

/// One setting as shown.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingView {
    /// The setting, describing itself.
    pub setting: Setting,
    /// What its field shows: as typed, or its value.
    pub typed: String,
    /// What was wrong with the line last applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Its row in a list of settings: its name, then its value as its options name it: "Clock,
    /// 24-hour".
    #[serde(default)]
    pub line: String,
}

/// An export Settings offers.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportChoice {
    /// What it writes.
    pub format: ExportFormat,
    /// Its button.
    pub label: String,
    /// The file's name, taken today.
    pub name: String,
}

/// Settings as shown.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsView {
    /// Every setting, once known.
    pub settings: Vec<SettingView>,
    /// The exports offered.
    pub exports: Vec<ExportChoice>,
    /// The pages settings are shown on, in order, each setting on one (`settings_pages`): a shell
    /// that follows its platform's clock (one that sent `Event::Clock`) is not offered the clock; one that
    /// follows the setting (`Event::ClockSetting`) is.
    /// Only the pages this device has something on: a page's `keys` are the settings it lists
    /// here, and a page with none and no button is left out (General, where the shell keeps
    /// nothing running and follows its own clock). A shell lists these, never filtering them.
    pub pages: Vec<SettingsPage>,
    /// What a setting's own control says.
    pub words: SettingWords,
}

/// What a file is for.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilePurpose {
    /// To keep: saved where the person says.
    Keep,
    /// For somebody else: handed to the platform's own share sheet, where it has one, and saved as any
    /// file where it has none.
    Share,
    /// To print: a page of HTML, given to the platform's own printing. Only a shell that prints
    /// (`Abilities::prints`) is given one for this; any other is given it to keep.
    Print,
}

/// A file for the shell to save, a backup or an export, to share, an event, or to print, a day.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveFile {
    /// What to call it.
    pub name: String,
    /// What it holds.
    #[serde(with = "serde_bytes")]
    pub bytes: Vec<u8>,
    /// Its media type.
    pub kind: String,
    /// What it is for.
    pub purpose: FilePurpose,
    /// The screen that asked for it.
    pub screen: u32,
}

impl crux_core::capability::Operation for SaveFile {
    type Output = ();
}

/// The settings pages this device lists, in order: each page's settings only those this device
/// has (keeping Lumenna running in the background only where the shell offers it, once the store
/// has listed them only those it lists), and a page left with no setting and no button not
/// listed at all, so no shell filters the pages itself.
fn pages(settings: &Settings, background: Option<BackgroundKind>, abilities: Abilities, now: jiff::Timestamp, own_clock: bool, sentence: bool) -> Vec<SettingsPage> {
    let listed: Option<std::collections::BTreeSet<&str>> = settings.list.as_ref().map(|list| {
        list.iter().map(|setting| setting.key.as_str()).chain(background.map(|_| BACKGROUND)).collect()
    });
    lumenna_records::fields::settings_pages(own_clock, sentence)
        .into_iter()
        .filter_map(|mut page| {
            page.keys.retain(|key| {
                (key != BACKGROUND || background.is_some())
                    && abilities.uses(key)
                    && listed.as_ref().is_none_or(|listed| listed.contains(key.as_str()))
            });
            // A button that saves or picks a file is offered where the shell can; Back Up Now where
            // it saves one or keeps a folder of them.
            page.buttons.retain(|button| match button.id.as_str() {
                "back-up" => abilities.files || abilities.backup_folder,
                "restore-backup" | "import" => abilities.files,
                lumenna_records::claude_desktop::BUTTON => abilities.claude_desktop,
                _ => true,
            });
            if page.id == "general" {
                page.describe(&lumenna_records::fields::general_holds(&page.keys, background == Some(BackgroundKind::ReaderSync)));
            }
            if let Some(accounts) = settings.accounts.as_ref().filter(|_| page.id == "accounts") {
                page.lines = accounts.lines();
                page.offered = accounts.offered().into_iter().filter(|offered| abilities.offers(offered.kind)).collect();
            }
            if let Some(hooks) = settings.hooks.as_ref().filter(|_| page.id == "hooks") {
                page.lines = hooks.lines(now);
                page.offered = hooks.offered();
            }
            if page.id == "export" && !abilities.files {
                page.only_erasing(sentence);
            }
            // About is a page only where the shell shows none of its own.
            if page.id == "about" && abilities.own_about {
                return None;
            }
            // The accounts and the hooks come with the settings: a sheet of tabs is made before those do.
            let coming = matches!(page.id.as_str(), "accounts" | "hooks") && settings.list.is_none();
            (coming || !page.keys.is_empty() || !page.buttons.is_empty() || !page.lines.is_empty() || !page.offered.is_empty()).then_some(page)
        })
        .collect()
}

/// Settings as shown, the exports named for the day `now` is on, with keeping Lumenna running in the
/// background where the shell offers it (`background`, as the shell last said).
#[must_use]
pub fn view(
    settings: &Settings,
    background: Option<(BackgroundKind, bool)>,
    abilities: Abilities,
    now: &jiff::ZonedDateTime,
    own_clock: bool,
    sentence: bool,
) -> SettingsView {
    let offered = background.map(|(kind, on)| lumenna_records::background::background_setting(kind, on));
    let rows = settings
        .list
        .iter()
        .flatten()
        .chain(settings.list.is_some().then_some(offered.as_ref()).flatten())
        // What the shell cannot use is not listed: a backup folder where it keeps none.
        .filter(|setting| abilities.uses(&setting.key))
        .map(|setting| {
            let typed = settings.typed.get(&setting.key).cloned().unwrap_or_else(|| setting.value.clone());
            let named = setting.options.iter().find(|option| option.id == typed).map_or(typed.as_str(), |option| option.title.as_str());
            SettingView {
                line: [setting.title.as_str(), named].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join(", "),
                problem: settings.problems.get(&setting.key).cloned(),
                setting: setting.clone(),
                typed,
            }
        })
        .collect();
    let exports = lumenna_records::exports::EXPORTS
        .iter()
        .filter(|_| abilities.files)
        .map(|export| ExportChoice {
            format: export.format,
            label: export.label.trim_end_matches("...").to_owned(),
            name: lumenna_records::exports::export_name(export.format, now.date()),
        })
        .collect();
    SettingsView {
        settings: rows,
        exports,
        pages: pages(settings, background.map(|(kind, _)| kind), abilities, now.timestamp(), own_clock, sentence),
        words: lumenna_records::fields::setting_words(),
    }
}

impl Lumenna {
    pub(crate) fn settings(&self, event: SettingsEvent, model: &mut Screen) -> Command<Effect, Event> {
        match event {
            SettingsEvent::Open => {
                model.settings = Some(Settings::default());
                render().and(host(HostRequest::Settings))
            }
            SettingsEvent::Close => {
                // A pairing is shown among the devices, which close with it.
                let given_up = crate::network::give_up(model);
                model.pairing = None;
                model.settings = None;
                model.devices = None;
                render().and(given_up)
            }
            SettingsEvent::Type { key, value } => {
                if let Some(settings) = &mut model.settings {
                    settings.typed.insert(key, value);
                }
                render()
            }
            SettingsEvent::Set { key, value } if key == BACKGROUND => {
                // The platform's to do: handed to the shell, which says how it went.
                let Some((kind, _)) = model.background else { return Command::done() };
                let on = value == "true";
                if let Some(settings) = &mut model.settings {
                    settings.typed.insert(key, value);
                }
                model.background_asked = Some((kind, on));
                let ask: Command<Effect, Event> = Command::notify_shell(Background { on, screen: 0 }).into();
                render().and(ask)
            }
            SettingsEvent::Set { key, value } => {
                let Some(settings) = &mut model.settings else { return Command::done() };
                settings.typed.insert(key.clone(), value.clone());
                write(model, HostRequest::SetSetting { key: key.clone(), value: value.clone() }, For::Setting { key, value }).1
            }
            SettingsEvent::Backup => host(HostRequest::Backup),
            SettingsEvent::Export(format) => host(HostRequest::Export(format)),
            SettingsEvent::Import { name, bytes } => host(HostRequest::Import(Importing { name, bytes: Arc::new(bytes), answers: Vec::new(), opened: false })),
        }
    }

    /// What the shell says of keeping Lumenna running in the background: what it offers, or
    /// that what the app asked failed, each said where it was asked.
    pub(crate) fn background(&self, event: BackgroundEvent, model: &mut Screen) -> Command<Effect, Event> {
        if let Some(settings) = &mut model.settings {
            settings.typed.remove(BACKGROUND);
        }
        match event {
            BackgroundEvent::Offered { kind, on } => {
                model.background = Some((kind, on));
                let asked = model.background_asked.take();
                match asked {
                    Some((_, wanted)) if wanted == on => {
                        let words = background_words(kind);
                        render().and(say(if on { words.on } else { words.off }))
                    }
                    _ => render(),
                }
            }
            BackgroundEvent::Failed { reason } => {
                let kind = model.background_asked.take().map(|(kind, _)| kind).or(model.background.map(|(kind, _)| kind));
                let failed = kind.map_or_else(lumenna_records::words::could_not_change, |kind| background_words(kind).failed);
                let reason = reason.trim();
                render().and(say(if reason.is_empty() { failed } else { format!("{failed}: {reason}") }))
            }
        }
    }

    pub(crate) fn listed(&self, result: Result<crate::host::Listing, LumennaError>, model: &mut Screen) -> Command<Effect, Event> {
        let Some(settings) = &mut model.settings else { return Command::done() };
        match result {
            Ok(listing) => {
                settings.list = Some(listing.settings.settings);
                settings.accounts = listing.accounts;
                settings.hooks = listing.hooks;
                render()
            }
            Err(error) => say(error.message()),
        }
    }

    pub(crate) fn saved(&self, result: Result<(SaveFile, String), LumennaError>, prints: bool) -> Command<Effect, Event> {
        match result {
            // A share sheet and a print dialog say themselves that they opened.
            Ok((file, _)) if file.purpose == FilePurpose::Share || (file.purpose == FilePurpose::Print && prints) => Command::notify_shell(file).into(),
            Ok((file, said)) if file.purpose == FilePurpose::Print => self.saved(Ok((SaveFile { purpose: FilePurpose::Keep, ..file }, said)), prints),
            Ok((file, said)) => {
                let save: Command<Effect, Event> = Command::notify_shell(file).into();
                save.and(say(said))
            }
            Err(error) => say(error.message()),
        }
    }

    /// Takes in the store as an import or a link left it, and says what that did or has to ask.
    pub(crate) fn imported(&self, result: Result<Took, LumennaError>, store: Option<Arrival>, model: &mut Screen) -> Command<Effect, Event> {
        if let Some(store) = store {
            model.take(store);
            model.settle();
        }
        match result {
            Ok(Took::Said(said)) => render().and(say(said)),
            Ok(Took::Shows(said, block)) => {
                let shown = block.split_once('@').map_or_else(render, |(series, date)| self.show_block(series, date, model));
                shown.and(say(said))
            }
            Ok(Took::Confirms(file, question)) => {
                model.open = Some(Open::new(Purpose::OpenFile(file, question)));
                render()
            }
            Ok(Took::Asks(file, question)) => {
                let said = question.choices.announcement.clone();
                let mut open = Open::new(Purpose::Import(file, question.title));
                open.choices = Some(question.choices);
                model.open = Some(open);
                render().and(say(said))
            }
            Err(error) => render().and(say(error.message())),
        }
    }
}
