//! The files the app makes: an export goes where the person said as they asked for it, and any other,
//! an event for somebody else or a braille file, where they say now, since a GNOME desktop has no share
//! sheet. A page to print opens in the browser, which prints: GTK's own printing is drawn a sheet at a
//! time by the app.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use gtk::prelude::*;
use gtk::{gio, glib};
use lumenna_app::{FilePurpose, SaveFile};

use crate::prompts;
use crate::window::{App, spawn};

/// Takes one file the app made to where it is for.
pub fn take(app: &App, file: &SaveFile) {
    if let Some(path) = crate::settings::destination_of(&file.name) {
        return save(app, &path, file);
    }
    let file = file.clone();
    spawn(async move {
        let Some(app) = crate::window::app() else { return };
        if file.purpose == FilePurpose::Print && in_browser(&app, &file).await {
            return app.say(&crate::words().files.in_browser);
        }
        let dialog = gtk::FileDialog::builder().title(crate::words().files.export.as_str()).initial_name(&file.name).modal(true).build();
        // The dialog already asked about replacing a file that was there.
        let Some(path) = dialog.save_future(Some(&app.window)).await.ok().and_then(|file| file.path()) else { return };
        save(&app, &path, &file);
    });
}

fn save(app: &App, path: &Path, file: &SaveFile) {
    if let Err(error) = lumenna_ffi::save_file(path.display().to_string(), file.bytes.clone()) {
        prompts::fail(&app.window, error.message());
    }
}

/// Opens `page` with what the desktop opens a web page with: whether it has something.
async fn in_browser(app: &App, page: &SaveFile) -> bool {
    let Some(path) = kept(page) else { return false };
    let file = gio::File::for_path(path);
    if crate::sandboxed() {
        return gtk::FileLauncher::new(Some(&file)).launch_future(Some(&app.window)).await.is_ok();
    }
    // Straight to the browser: GTK's launcher goes through the portal here too, which asks with what to
    // open a file the first times.
    let context = WidgetExt::display(&app.window).app_launch_context();
    gio::AppInfo::launch_default_for_uri_future(&file.uri(), Some(&context)).await.is_ok()
}

/// Keeps `page` in the app's own cache, which only its user can read, for the browser to read as it likes:
/// those of the days before go.
fn kept(page: &SaveFile) -> Option<PathBuf> {
    let folder = glib::user_cache_dir().join("lumenna").join("printing");
    glib::mkdir_with_parents(&folder, 0o700).eq(&0).then_some(())?;
    let yesterday = SystemTime::now().checked_sub(Duration::from_secs(24 * 60 * 60))?;
    for old in std::fs::read_dir(&folder).ok()?.flatten() {
        if old.metadata().and_then(|about| about.modified()).is_ok_and(|at| at < yesterday) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let path = folder.join(&page.name);
    lumenna_ffi::save_file(path.display().to_string(), page.bytes.clone()).ok()?;
    Some(path)
}
