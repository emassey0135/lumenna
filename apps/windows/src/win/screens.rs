//! The app's windows, each drawing a screen of its own of the one app (`lumenna_ffi::App::send_on`): the
//! first, there for as long as the app runs, and those opened beside it (New Window, a place's Open in New
//! Window).
//!
//! **Each window has a thread of its own**, as Explorer's have. A dialog here runs a message loop of its own
//! until it closes, and one loop for every window would take Tab and the shortcuts from the others while a
//! dialog is open in one, and keep a dialog answered open until one opened after it elsewhere has closed. So
//! what a thread holds is its window's (`app::app`), and what is the app's alone (the tray, the notifications,
//! the shortcuts from anywhere, the minute) is the first's, whose thread does it ([`on_first`]).

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use lumenna_app::ViewModel;
use lumenna_app::lines::Lines;
use lumenna_ffi::ShellEvent;
use lumenna_records::LumennaError;
use lumenna_records::places::Place;
use lumenna_records::{Completions, Syntax};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

use super::app::{App, Then, WM_THEN};
use super::core::Poster;

/// Each open window by the screen it draws, the first's 0.
static OPEN: Mutex<Vec<(u32, Poster)>> = Mutex::new(Vec::new());

fn open<T>(with: impl FnOnce(&mut Vec<(u32, Poster)>) -> T) -> T {
    with(&mut OPEN.lock().unwrap_or_else(PoisonError::into_inner))
}

/// A window draws `screen` from now: the app's turns there go to it.
pub fn add(screen: u32, window: HWND) {
    open(|all| all.push((screen, Poster::new(window))));
}

/// The window drawing `screen` has gone.
pub fn remove(screen: u32) {
    open(|all| all.retain(|(of, _)| *of != screen));
}

/// The window drawing `screen`, while it is open.
pub fn of(screen: u32) -> Option<Poster> {
    open(|all| all.iter().find(|(of, _)| *of == screen).map(|(_, window)| *window))
}

/// Every window but the first.
pub fn beside() -> Vec<Poster> {
    open(|all| all.iter().filter(|(screen, _)| *screen != 0).map(|(_, window)| *window).collect())
}

/// Has the first window's thread run `run`, and waits for what it gives: `None` once it has gone. Sent and
/// not posted, so whatever the first sends this window meanwhile is still answered.
pub fn on_first<T: Send + 'static>(run: impl FnOnce(&App) -> T + Send + 'static) -> Option<T> {
    let first = of(0)?.window();
    let (answer, answered) = std::sync::mpsc::channel();
    let then: Then = Box::new(move |app| {
        let _ = answer.send(run(app));
    });
    let boxed = Box::into_raw(Box::new(then));
    unsafe {
        SendMessageW(first, WM_THEN, Some(WPARAM(0)), Some(LPARAM(boxed as isize)));
    }
    let given = answered.try_recv();
    if matches!(given, Err(std::sync::mpsc::TryRecvError::Empty)) {
        // Going as it was sent, it took nothing.
        drop(unsafe { Box::from_raw(boxed) });
    }
    given.ok()
}

/// One screen of the app, as the window drawing it reaches it.
pub struct Screen {
    app: Arc<lumenna_ffi::App>,
    /// Which: 0, the first window's, or one opened beside it.
    pub number: u32,
    /// Whether its window has gone: an event sent after that would open its screen again.
    closed: Cell<bool>,
}

impl Screen {
    pub fn first(app: lumenna_ffi::App) -> Self {
        Self { app: Arc::new(app), number: 0, closed: Cell::new(false) }
    }

    /// Another screen of the same app, for a window beside this one's. Its number is never used again, so
    /// a turn still on its way for a window that has gone is drawn by none.
    pub fn another(&self) -> Self {
        static MADE: AtomicU32 = AtomicU32::new(0);
        Self { app: Arc::clone(&self.app), number: MADE.fetch_add(1, Ordering::Relaxed) + 1, closed: Cell::new(false) }
    }

    /// Its window is gone, and the screen with whatever was open there.
    pub fn close(&self) {
        self.closed.set(true);
        self.app.close_screen(self.number);
    }

    /// Sends what the person did.
    pub fn send(&self, event: ShellEvent) {
        if !self.closed.get() {
            self.app.send_on(self.number, event);
        }
    }

    pub fn view(&self) -> ViewModel {
        self.app.view_on(self.number)
    }

    pub fn lines(&self) -> Lines {
        self.app.lines_on(self.number)
    }

    pub fn is_still(&self) -> bool {
        self.app.is_still()
    }

    pub fn tick(&self) {
        self.app.tick();
    }

    pub fn complete(&self, text: String, cursor: u32, syntax: Syntax) -> Result<Completions, LumennaError> {
        self.app.complete(text, cursor, syntax)
    }

    pub fn serve_commands(&self, app: String, device_name: String) {
        self.app.serve_commands(app, device_name);
    }
}

/// Opens a window beside the others, on `place`.
pub fn open_beside(app: &App, place: Place) {
    let screen = app.crux.another();
    let parts = app.shared();
    std::thread::spawn(move || super::app::run_beside(screen, parts, place));
}
