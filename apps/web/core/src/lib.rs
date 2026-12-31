//! Lumenna's core for the web client: the store and the app beside it, exported to TypeScript
//! through BoltFFI, as Android's is to Kotlin.
//!
//! The browser runs the same core every other client does — the same store, SQLite and
//! Automerge, the same parsers, the same rules, the same app (`lumenna-app`) — compiled to
//! WebAssembly. Nothing here decides anything: [`app`] runs the app over the store and words its
//! view in the browser's clock; the rest is what a shell asks outside a turn. Records are typed
//! from the crates' own, so reshaping one breaks the web build as it breaks every other.
//!
//! The store lives in OPFS through SQLite's sync access handles, which only a dedicated worker
//! may use: this module is loaded by the app's worker, never by the page itself.


// Every BoltFFI crate calls this once at its root; the other macros expand against it.
boltffi::scaffolding!();

use std::path::Path;

use boltffi::export;
use lumenna_host::Lumenna;
use lumenna_records::LumennaError;
use lumenna_app::words::ShellWords;
use lumenna_records::drawing::{DrawnBox, Grip};
// Imported, not named by their paths, for BoltFFI as above.

mod app;
mod clock;

pub use app::{App, Listener, Turn, open};

/// The store called `name`: SQLite in OPFS, durable across reloads, in the browser's persistent
/// storage when it has been granted.
async fn open_store(name: &str) -> Result<Lumenna, LumennaError> {
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    {
        console_error_panic_hook::set_once();
        let pool = sqlite_wasm_vfs::sahpool::OpfsSAHPoolCfgBuilder::new().directory("lumenna").build();
        sqlite_wasm_vfs::sahpool::install::<sqlite_wasm_rs::WasmOsCallback>(&pool, true)
            .await
            .map_err(|e| LumennaError::new(format!("This browser's storage could not be opened: {e}")))?;
    }
    Lumenna::open_at(Path::new(&format!("/{name}")))
}


/// `drawn` with `grip` dragged down by the share `by` of the drawing's height: what to draw as it is
/// dragged, and what `ShellEvent::MoveBlock` sends once it is let go of. `twelve_hour` is the
/// drawing's.
#[export]
pub fn dragged(drawn: DrawnBox, grip: Grip, by: f32, twelve_hour: bool) -> DrawnBox {
    lumenna_records::drawing::dragged(&drawn, grip, by, twelve_hour)
}

/// The link that opens quick add on what another app shared, its `title`, `text` and web `address`
/// (`lumenna_records::links`), empty for what the platform gave none of.
#[export]
pub fn capture_link(title: String, text: String, address: String) -> String {
    lumenna_records::links::capture_link(&title, &text, &address)
}

/// What automatic backups to a folder do, in a sentence (`lumenna_host::folder_backup_words`).
#[export]
pub fn folder_backup_words() -> String {
    lumenna_host::folder_backup_words()
}

/// What is said once a backup is taken into a folder of the person's: "Backed up to Documents
/// as lumenna-2026-10-26.lumbak".
#[export]
pub fn backed_up_to(folder: String, name: String) -> String {
    lumenna_records::fields::backed_up_to(&folder, &name)
}

/// What is said when a backup failed, its reason after where there is one.
#[export]
pub fn backup_failed(reason: String) -> String {
    lumenna_records::words::backup_failed(&reason)
}

/// What a browser calls itself when it pairs, from the names its user agent gives: "Firefox on
/// Windows".
#[export]
pub fn browser_device_name(browser: String, system: String) -> String {
    lumenna_records::words::browser_device_name(&browser, &system)
}

/// How many a pick offers: "1 choice", "3 choices".
#[export]
pub fn choice_count(count: u32) -> String {
    lumenna_records::words::choice_count(count as usize)
}

/// Where backups go while a folder is chosen and allowed.
#[export]
pub fn backing_up_to_folder(folder: String) -> String {
    lumenna_records::fields::backing_up_to_folder(&folder)
}

/// A folder that must be allowed again before this browser backs up to it.
#[export]
pub fn needs_asking_again(folder: String) -> String {
    lumenna_records::fields::needs_asking_again(lumenna_app::words::ThisDevice::Browser.itself(), &folder)
}

/// A folder whose backups of what was erased this browser could not remove.
#[export]
pub fn erased_may_be_in(folder: String) -> String {
    lumenna_records::fields::erased_may_be_in(lumenna_app::words::ThisDevice::Browser.itself(), &folder)
}

/// The button that stops saying so of `folder`, in sentence case.
#[export]
pub fn forget_folder(folder: String) -> String {
    lumenna_records::fields::forget_folder(&folder, true)
}

/// Said once `folder` is forgotten.
#[export]
pub fn forgot_folder(folder: String) -> String {
    lumenna_records::fields::forgot_folder(&folder)
}

/// The button that allows backups into `folder` again, in sentence case.
#[export]
pub fn allow_backups_to(folder: String) -> String {
    lumenna_records::fields::allow_backups_to(&folder, true)
}

/// Said once backups go into `folder`.
#[export]
pub fn backing_up_to(folder: String) -> String {
    lumenna_records::fields::backing_up_to(&folder)
}

/// Whether reminders are given in this browser, said once changed.
#[export]
pub fn reminders_on_here(on: bool) -> String {
    lumenna_records::words::reminders_on_here(on, lumenna_app::words::ThisDevice::Browser.itself())
}

/// The same where this browser would not keep the choice.
#[export]
pub fn reminders_on_until_closed(on: bool) -> String {
    lumenna_records::words::reminders_on_until_closed(on, lumenna_app::words::ThisDevice::Browser.itself())
}

/// The field naming this browser for pairing.
#[export]
pub fn device_name_label() -> String {
    lumenna_records::words::device_name_label(lumenna_app::words::ThisDevice::Browser.itself())
}

/// `text` with its `level` after it, for an option of a list box, which says no level of its own:
/// "Website, project, level 2".
#[export]
pub fn line_with_level(text: String, level: String) -> String {
    lumenna_app::lines::with_level(&lumenna_app::speech::Line { text, level: Some(level), ..Default::default() })
}

/// Every fixed word the web draws, in its sentence case, as a browser calls itself: asked for
/// once, as it starts.
#[export]
pub fn shell_words() -> ShellWords {
    lumenna_app::words::shell_words(lumenna_app::Capitals::Sentence, lumenna_app::words::ThisDevice::Browser)
}
