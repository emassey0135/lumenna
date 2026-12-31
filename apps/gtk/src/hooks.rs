//! What this device's hooks are given to act with here (`lumenna_ffi::Hands`): the desktop's own
//! notifications, and programs, but from a Flatpak, whose sandbox starts none outside it. Hooks that run
//! programs are then the daemon's or another edition's.

use gtk::prelude::*;
use gtk::{gio, glib};
use lumenna_ffi::Hands;
use lumenna_records::hooks::{HookAbilities, HookPrograms};

pub struct Desktop;

impl Hands for Desktop {
    fn abilities(&self) -> HookAbilities {
        let programs = if crate::sandboxed() { HookPrograms::None } else { HookPrograms::Any };
        HookAbilities { runs: true, programs, shortcuts: false, apps: false }
    }

    fn notify(&self, text: &str) -> Option<String> {
        let text = text.to_owned();
        // Its own process shows it, on the thread GTK is; the desktop says nothing of whether it did.
        glib::MainContext::default().invoke(move || {
            let Some(app) = crate::window::app() else { return };
            let notification = gio::Notification::new(lumenna_records::words::NAME);
            notification.set_body(Some(&text));
            notification.set_default_action("app.show-window");
            app.application.send_notification(None, &notification);
        });
        None
    }
}
