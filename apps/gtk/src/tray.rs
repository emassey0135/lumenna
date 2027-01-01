//! The icon in the tray, through StatusNotifierItem — GTK 4 has no status icon of its
//! own — by way of `ksni`.
//!
//! Never the only way back to the window, since Orca reaches a tray item poorly: the
//! shortcut from anywhere and starting the app again do the same. GNOME shows such items only
//! with an extension; without one there is nothing to show it, and the item waits quietly
//! for a host to appear rather than failing.
//!
//! Its menu is the core's (`keys::tray`), and the timer's control (`Device::timer_control`)
//! beside it, as the phones' Quick Settings tile and Control Center have it: Start Timer on what
//! to work on now, or Stop Timer on the one running, Pause Timer before it.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use ksni::TrayMethods;
use ksni::menu::{MenuItem, StandardItem};
use lumenna_records::LumennaError;
use lumenna_records::controls::TimerControl;
use lumenna_records::words::spoken;

use crate::core::{Event, post};

/// How often the timer's control is read again: a timer started elsewhere, a minute gone by.
const READ_EVERY: u32 = 2;

struct Tray {
    /// The core's items, a separator's id empty.
    items: Vec<lumenna_app::keys::MenuItem>,
    /// The timer's control, once read.
    timer: Option<TimerControl>,
}

thread_local! {
    static HANDLE: RefCell<Option<ksni::Handle<Tray>>> = const { RefCell::new(None) };
    /// The control as last given to the tray, so an unchanged one is not sent again.
    static SHOWN: RefCell<Option<(TimerControl, String)>> = const { RefCell::new(None) };
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        crate::ID.to_owned()
    }

    fn title(&self) -> String {
        crate::words().metadata.name.clone()
    }

    fn icon_name(&self) -> String {
        crate::ID.to_owned()
    }

    /// The checkout's icons, for a build run without `install.sh`.
    fn icon_theme_path(&self) -> String {
        crate::icons_here().unwrap_or_default().to_owned()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    /// A click on the icon shows the window.
    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        post(Event::Command("show".to_owned()));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut menu = Vec::new();
        let mut timer = self.timer.iter().flat_map(timer_items);
        for item in &self.items {
            if item.id.is_empty() {
                // The timer's goes with the commands, before the first separator.
                menu.extend(timer.by_ref());
                menu.push(MenuItem::Separator);
                continue;
            }
            let id = item.id.clone();
            menu.push(
                StandardItem {
                    label: crate::menus::label(&item.id, &item.title, item.asks),
                    activate: Box::new(move |_: &mut Self, _| post(Event::Command(id.clone()))),
                    ..Default::default()
                }
                .into(),
            );
        }
        menu.extend(timer);
        menu
    }
}

/// The timer's items: Pause Timer while one runs, then its control, what a press does and what it
/// is about ("Stop Timer, Write the report"), as the core's lines join a title and its detail;
/// greyed where a press would do nothing.
fn timer_items(control: &TimerControl) -> Vec<MenuItem<Tray>> {
    let item = |label: &str, enabled: bool, press: fn() -> Event| {
        StandardItem {
            label: crate::menus::label("timer", label, false),
            enabled,
            activate: Box::new(move |_: &mut Tray, _| post(press())),
            ..Default::default()
        }
        .into()
    };
    let text = lumenna_app::glance::control_line(control, jiff::Timestamp::now(), false);
    let pause = control.timer.is_some().then(|| item(&crate::words().pause_timer, true, || Event::PauseTimer));
    pause.into_iter().chain([item(&text, control.enabled, || Event::ToggleTimer)]).collect()
}

/// Puts the icon in the tray, for as long as the app runs, and keeps its timer control current.
pub fn start() {
    gtk::glib::spawn_future_local(async {
        let tray = Tray { items: lumenna_app::keys::tray(false), timer: None };
        // A tray host that is not there yet is waited for, not an error. A sandbox owns no
        // well-known name it was not given, so there the item is served by its connection alone.
        if let Ok(handle) = tray.assume_sni_available(true).disable_dbus_name(crate::sandboxed()).spawn().await {
            HANDLE.set(Some(handle));
            refresh();
        }
    });
    let reading = std::rc::Rc::new(Cell::new(false));
    gtk::glib::timeout_add_seconds_local(READ_EVERY, move || {
        if !reading.replace(true) {
            let reading = std::rc::Rc::clone(&reading);
            gtk::glib::spawn_future_local(async move {
                read().await;
                reading.set(false);
            });
        }
        gtk::glib::ControlFlow::Continue
    });
}

/// Reads the timer's control again now, as after it was pressed.
fn refresh() {
    gtk::glib::spawn_future_local(read());
}

/// Reads the timer's control off the main thread, and gives it to the tray if it changed.
async fn read() {
    let Some(device) = crate::window::app().map(|app| Arc::clone(&app.model.device)) else { return };
    if HANDLE.with_borrow(Option::is_none) {
        return;
    }
    let Ok(control) = crate::off_main(move || device.timer_control()).await else { return };
    // Its line too, which counts the minutes while the control itself stays the same.
    let line = lumenna_app::glance::control_line(&control, jiff::Timestamp::now(), false);
    let shown = (control.clone(), line);
    if SHOWN.with_borrow(|before| before.as_ref() == Some(&shown)) {
        return;
    }
    SHOWN.set(Some(shown));
    let Some(handle) = HANDLE.with_borrow(Clone::clone) else { return };
    handle.update(move |tray| tray.timer = Some(control)).await;
}

/// The timer's control pressed: stops the timer running, else starts on what to work on now,
/// and says what it did, or why not.
pub fn toggle_timer(app: &crate::window::App) {
    let device = Arc::clone(&app.model.device);
    press(move || device.toggle_timer().map(|change| spoken(&change.announcement, &change.notices)));
}

/// Pause Timer pressed: pauses the timer running as it is now, the menu being up to two seconds
/// old, and says what it did, or why not.
pub fn pause_timer(app: &crate::window::App) {
    let device = Arc::clone(&app.model.device);
    press(move || {
        let sitting = device.timer_control()?.timer.map(|timer| timer.sitting).unwrap_or_default();
        device.pause_timer(sitting).map(|timer| spoken(&timer.announcement, &timer.notices))
    });
}

/// Does what an item of the timer's does off the main thread, and says what came of it.
fn press(does: impl FnOnce() -> Result<String, LumennaError> + Send + 'static) {
    gtk::glib::spawn_future_local(async move {
        let done = crate::off_main(does).await;
        let Some(app) = crate::window::app() else { return };
        match done {
            Ok(said) => {
                app.model.tick();
                app.say(&said);
            }
            Err(error) => app.fail(error.message()),
        }
        refresh();
    });
}
