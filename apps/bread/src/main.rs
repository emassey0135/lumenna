//! Lumenna for HumanWare braille readers unlocked with Leaven (the NLS eReader, the
//! Mantis Q40, the Chameleon 20, the BrailleOne and the Brailliant BI 20X and 40X), drawn from
//! the Crux app (`lumenna-ffi`, linked as Rust) in the reader's own widgets through bread-ui, over
//! the Bread SDK's runtime.
//!
//! The screens are bread-ui's stack over [`state::Lumenna`]: what is shown is the app's view,
//! this decides only how it is laid out on the reader's lists, dialogs and menus.

mod background;
mod clock;
mod complete;
mod devices;
mod dialogs;
mod due;
mod files;
mod help;
mod menus;
mod opened;
mod settings;
mod home;
mod log;
mod place;
mod rows;
mod state;
#[cfg(test)]
mod tests;

use bread_app::{App, Options};
use std::path::PathBuf;

/// Where the store lives on a reader: Entware's own tree, on the user partition, which a firmware
/// update leaves alone (the root filesystem is the firmware's). In a folder the package does not
/// own, so removing it leaves the store.
const READER_PROFILE: &str = "/opt/var/lib/lumenna/profile";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--sdk-abi") => {
            println!("{}", App::sdk_abi());
            return;
        }
        Some("--probe") => std::process::exit(if App::probe() { 0 } else { 3 }),
        _ => {}
    }
    if let Err(error) = run() {
        eprintln!("lumenna: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    // `LUMENNA_PROFILE` names another (a test's), else the reader's own: never the usual data
    // directory under /root, which is on the firmware's partition.
    let directory = std::env::var_os("LUMENNA_PROFILE").filter(|v| !v.is_empty()).map_or_else(|| PathBuf::from(READER_PROFILE), PathBuf::from);
    std::fs::create_dir_all(&directory).map_err(|e| format!("{}: {e}", directory.display()))?;
    let options = Options::from_env().ok_or("started outside its launcher: BREAD_SERVICE is unset")?;
    // The app opens on activity 0, which the runtime takes from `BREAD_ACTIVITY`; a reminder's
    // answer brings this activity to the front by its own number, bread-menu's allocation.
    let app_activity = std::env::var("BREAD_ACTIVITY").ok().and_then(|a| a.parse().ok()).unwrap_or(0);
    let app = App::open(&Options { width: App::cells().or(Some(20)), widgets: true, ..options }).map_err(|e| e.to_string())?;
    let lumenna = state::Lumenna::open(&directory, app_activity)?;
    let device = std::sync::Arc::clone(&lumenna.device);
    let ran = bread_ui::run(app, lumenna, home::HomeScreen::default()).map_err(|e| e.to_string());
    // What a hook is doing is let finish.
    device.stop_hooks();
    ran
}
