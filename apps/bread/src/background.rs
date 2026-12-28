//! Syncing behind other apps: this app starts with the reader and always runs, giving reminders
//! whatever is in front, so all there is to turn off is that it syncs there. On until the person
//! turns it off; the setting is the app's to list and word (`BackgroundKind::ReaderSync`), and is
//! kept with this reader's own settings.

use bread_ui::Ctx;
use lumenna_app::BackgroundEvent;
use lumenna_ffi::ShellEvent;
use lumenna_records::background::BackgroundKind;

use crate::state::Lumenna;

/// Offers the setting as it was kept, and lets syncing start as the reader does if it is on.
pub fn start(lumenna: &mut Lumenna, ui: &Ctx<Lumenna>) {
    offer(lumenna);
    follow(lumenna, ui.foreground());
}

/// The app came to the front (`foreground`), or left it: syncing goes on behind the others unless
/// it was turned off.
pub fn follow(lumenna: &Lumenna, foreground: bool) {
    lumenna.app.in_front(foreground || lumenna.device.syncs_behind());
}

/// The person turned it on or off: kept, then said by the app, as it is or with why it is not.
pub fn chosen(lumenna: &Lumenna, ui: &Ctx<Lumenna>, on: bool) {
    match lumenna.device.set_syncs_behind(on) {
        Ok(()) => {
            follow(lumenna, ui.foreground());
            offer(lumenna);
        }
        Err(error) => lumenna.send(ShellEvent::Background(BackgroundEvent::Failed { reason: error.to_string() })),
    }
}

fn offer(lumenna: &Lumenna) {
    lumenna.send(ShellEvent::Background(BackgroundEvent::Offered { kind: BackgroundKind::ReaderSync, on: lumenna.device.syncs_behind() }));
}
