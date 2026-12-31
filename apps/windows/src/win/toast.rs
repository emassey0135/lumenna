//! Reminders as Windows' own notifications (toasts), so Narrator, NVDA and JAWS announce
//! them as they announce any other, and Do Not Disturb holds them back as it holds any other.
//!
//! A toast needs an app identity (an AUMID). An app without a package gets one by naming it
//! under `HKCU\Software\Classes\AppUserModelId` and claiming it for the process. A toast's
//! buttons and its own activation come back here only while the app runs, which is whenever
//! it gives reminders: one left in the notification centre after it exits does nothing.

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

use lumenna_app::Due;
use lumenna_records::reminders::{DueReminder, ReminderFiring};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{NotificationSetting, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager, ToastNotifier};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::core::{HSTRING, IInspectable, Interface};

use super::core::Poster;
use super::system;

/// The app's identity; `LUMENNA_APP_ID` gives the UI tests one of their own, so what they
/// show and clear is never the person's.
pub fn app_id() -> String {
    std::env::var("LUMENNA_APP_ID").ok().filter(|id| !id.is_empty()).unwrap_or_else(|| "dev.emassey0135.Lumenna".to_owned())
}

/// The icon a toast shows, as an image of its own on disk: an identity names a file, not a
/// resource. The largest of the app's icon (`lumenna.ico`, a PNG), written where it is missing or
/// older than this build's, under `%LOCALAPPDATA%\Lumenna`.
fn icon_file() -> Option<std::path::PathBuf> {
    const ICO: &[u8] = include_bytes!("../../lumenna.ico");
    let word = |at: usize| u16::from_le_bytes([ICO[at], ICO[at + 1]]);
    let dword = |at: usize| u32::from_le_bytes([ICO[at], ICO[at + 1], ICO[at + 2], ICO[at + 3]]) as usize;
    // 256 a side is written as 0: one less, wrapping, orders it after 64.
    let at = (0..usize::from(word(4))).map(|index| 6 + 16 * index).max_by_key(|at| ICO[*at].wrapping_sub(1))?;
    let image = ICO.get(dword(at + 12)..dword(at + 12) + dword(at + 8))?;
    let path = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Lumenna").join("Lumenna.png");
    if std::fs::read(&path).ok().as_deref() != Some(image) {
        std::fs::create_dir_all(path.parent()?).ok()?;
        std::fs::write(&path, image).ok()?;
    }
    Some(path)
}

/// What a toast was answered with, posted to the main window.
pub const WM_REMINDER: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 6;

/// What was done with a toast.
pub enum Answered {
    /// Its body: open what it is about.
    Open(Box<DueReminder>),
    /// One of its buttons, by the core's id (`carry`, `replan`, `dismiss`, `snooze`), for the
    /// firings it is about.
    Button { id: String, firings: Vec<ReminderFiring> },
    /// The summary of what was missed, or what a hook said: open the window.
    Summary,
}

/// Shows toasts under the app's identity.
pub struct Toasts {
    notifier: ToastNotifier,
    /// Kept while they may still be answered: an event handler lives as long as its toast.
    shown: RefCell<Vec<Shown>>,
}

/// A toast shown: what Windows knows it by, and the firings it stands for.
struct Shown {
    toast: ToastNotification,
    tag: String,
    firings: Vec<ReminderFiring>,
}

/// What every reminder's toast is grouped under, its tag naming it within.
const GROUP: &str = "reminders";

/// How many toasts are kept answerable, of reminders and of hooks apart. Older ones have long since been dealt with or left.
const KEPT: usize = 50;

impl Toasts {
    /// Names the app for Windows and claims the name for this process. `None` where Windows
    /// has no notifications to give.
    pub fn new() -> Option<Self> {
        // A package is named for Windows already, by its manifest, and its toasts are its own.
        if super::package::packaged() {
            let notifier = ToastNotificationManager::CreateToastNotifier().ok()?;
            return Some(Self { notifier, shown: RefCell::new(Vec::new()) });
        }
        let id = app_id();
        let key = format!("Software\\Classes\\AppUserModelId\\{id}");
        if system::read_string(&key, "DisplayName").as_deref() != Some(super::words().metadata.name.as_str()) {
            let _ = system::write_string(&key, "DisplayName", &super::words().metadata.name);
        }
        if let Some(icon) = icon_file() {
            let icon = icon.to_string_lossy();
            if system::read_string(&key, "IconUri").as_deref() != Some(&*icon) {
                let _ = system::write_string(&key, "IconUri", &icon);
            }
        }
        unsafe {
            let _ = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(&id));
        }
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(&id)).ok()?;
        Some(Self { notifier, shown: RefCell::new(Vec::new()) })
    }

    /// One reminder, or the summary of what was missed (`summary`), as the app lists it
    /// (`lumenna_app::due::arrived`): its title, the whole message, and its buttons in the core's
    /// order and words — Carry Forward or Replan where it has them, whose question the message
    /// ends in, then Dismiss and Snooze. A reminder stays until answered, as a reminder does.
    pub fn remind(&self, due: &Due, summary: bool, window: Poster) {
        let actions: String = due
            .buttons
            .iter()
            .map(|button| format!(r#"<action content="{}" arguments="{}" activationType="foreground"/>"#, escape(&button.title), escape(&button.id)))
            .collect();
        let scenario = if summary { "" } else { r#" scenario="reminder""# };
        let title = if summary { String::new() } else { format!("<text>{}</text>", escape(&due.title)) };
        let xml = format!(
            r#"<toast{scenario} launch="open"><visual><binding template="ToastGeneric">{title}<text>{}</text></binding></visual><actions>{actions}</actions></toast>"#,
            escape(&due.text),
        );
        let firings: Vec<ReminderFiring> = due.firings.iter().map(Into::into).collect();
        // A tag is short: the summary's its own, a reminder's from which one it is.
        let mut hasher = DefaultHasher::new();
        firings.first().filter(|_| !summary).map(|first| (&first.key, &first.occurrence)).hash(&mut hasher);
        let tag = format!("{:016x}", hasher.finish());
        let (due, answers) = (due.clone(), firings.clone());
        // One Windows will not show is in the app's own list all the same.
        let _ = self.show(&xml, tag, firings, move |arguments| {
            let answered = match due.buttons.iter().find(|button| button.id == arguments) {
                Some(button) => Answered::Button { id: button.id.clone(), firings: answers.clone() },
                None if summary => Answered::Summary,
                None => match due.firings.first() {
                    Some(reminder) => Answered::Open(Box::new(reminder.clone())),
                    None => Answered::Summary,
                },
            };
            window.send(WM_REMINDER, answered);
        });
    }

    /// What one of this device's hooks says. Its body opens the window.
    ///
    /// # Errors
    ///
    /// Why Windows showed none.
    pub fn hook(&self, text: &str, window: Poster) -> windows::core::Result<()> {
        static SHOWN: AtomicU64 = AtomicU64::new(0);
        let xml = format!(r#"<toast launch="open"><visual><binding template="ToastGeneric"><text>{}</text></binding></visual></toast>"#, escape(text));
        // One of its own each time: two that say the same are two things that happened.
        let mut hasher = DefaultHasher::new();
        (std::time::SystemTime::now(), SHOWN.fetch_add(1, Ordering::Relaxed), text).hash(&mut hasher);
        self.show(&xml, format!("{:016x}", hasher.finish()), Vec::new(), move |_| {
            window.send(WM_REMINDER, Answered::Summary);
        })
    }

    /// Whether Windows shows them: showing one while they are turned off succeeds all the same. Windows may
    /// not know an app that has shown none yet, which is not to say it may not.
    pub fn allowed(&self) -> bool {
        self.notifier.Setting().map_or(true, |setting| setting == NotificationSetting::Enabled)
    }

    /// The firings of the toasts shown, for the core to say which are dealt with
    /// (`Device::reminders_dealt_with`).
    pub fn firings(&self) -> Vec<ReminderFiring> {
        self.shown.borrow().iter().flat_map(|shown| shown.firings.clone()).collect()
    }

    /// Takes away the toasts whose every firing is `gone`: dealt with on another device, in the
    /// app, or its task done.
    pub fn withdraw(&self, gone: &[ReminderFiring]) {
        self.shown.borrow_mut().retain(|shown| {
            // One a hook showed stands for no reminder, and stays until it is dealt with.
            let keep = shown.firings.is_empty() || !shown.firings.iter().all(|firing| gone.contains(firing));
            if !keep {
                hide(&self.notifier, shown);
            }
            keep
        });
    }

    fn show(&self, xml: &str, tag: String, firings: Vec<ReminderFiring>, answered: impl Fn(&str) + Send + Sync + 'static) -> windows::core::Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        toast.SetTag(&HSTRING::from(&tag))?;
        toast.SetGroup(&HSTRING::from(GROUP))?;
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, args| {
            let arguments = args
                .as_ref()
                .and_then(|args| args.cast::<ToastActivatedEventArgs>().ok())
                .and_then(|args| args.Arguments().ok())
                .map(|a| a.to_string_lossy())
                .unwrap_or_default();
            answered(&arguments);
            Ok(())
        }))?;
        self.notifier.Show(&toast)?;
        let mut kept = self.shown.borrow_mut();
        // The same reminder shown again, as after a snooze, takes its toast's place.
        kept.retain(|shown| shown.tag != tag);
        let hooks = firings.is_empty();
        kept.push(Shown { toast, tag, firings });
        // However many a hook shows, a reminder's stays answerable.
        let alike = |shown: &Shown| shown.firings.is_empty() == hooks;
        if kept.iter().filter(|shown| alike(shown)).count() > KEPT
            && let Some(oldest) = kept.iter().position(alike)
        {
            kept.remove(oldest);
        }
        Ok(())
    }
}

/// Takes a toast off the screen and out of the notification centre.
fn hide(notifier: &ToastNotifier, shown: &Shown) {
    let _ = notifier.Hide(&shown.toast);
    let (tag, group) = (HSTRING::from(&shown.tag), HSTRING::from(GROUP));
    let _ = ToastNotificationManager::History().and_then(|history| {
        // A package's toasts are its own; any other app names itself.
        if super::package::packaged() {
            history.RemoveGroupedTag(&tag, &group)
        } else {
            history.RemoveGroupedTagWithId(&tag, &group, &HSTRING::from(app_id()))
        }
    });
}

/// Text as XML holds it.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
