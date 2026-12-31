//! Posting to the window from the threads that run beside it: a toast's answer, the app's
//! turns, a backup that failed.

use lumenna_records::LumennaError;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::speech;

/// A sentence to say, posted from another thread: a boxed `String` in `lparam`.
pub const WM_SAY: u32 = WM_APP + 2;

/// A shell event worked out off the window's thread, posted with [`Poster::send`] for the
/// window to send the app.
pub const WM_EVENT: u32 = WM_APP + 8;

/// The window to post to, as a number, since a window handle is not `Send`.
#[derive(Clone, Copy)]
pub struct Poster(isize);

impl Poster {
    pub fn new(hwnd: HWND) -> Self {
        Self(hwnd.0 as isize)
    }

    pub fn window(self) -> HWND {
        HWND(self.0 as _)
    }

    fn post(self, message: u32, lparam: isize) -> bool {
        unsafe { PostMessageW(Some(self.window()), message, WPARAM(0), LPARAM(lparam)).is_ok() }
    }

    /// Asks the window to say something.
    pub fn say(self, text: String) {
        self.send(WM_SAY, text);
    }

    /// Posts a value to the window, boxed in `lparam`, for it to take back with [`taken`].
    /// Returns whether it was posted; a window that has gone never receives it, and the
    /// value is dropped here instead.
    pub fn send<T>(self, message: u32, value: T) -> bool {
        let boxed = Box::into_raw(Box::new(value));
        let posted = self.post(message, boxed as isize);
        if !posted {
            drop(unsafe { Box::from_raw(boxed) });
        }
        posted
    }
}

/// Takes back a sentence posted with [`Poster::say`].
///
/// # Safety
///
/// `lparam` must be what a `WM_SAY` carried, and taken back once.
pub unsafe fn said(lparam: LPARAM) -> String {
    unsafe { taken(lparam) }
}

/// Takes back a value posted with [`Poster::send`].
///
/// # Safety
///
/// `lparam` must be what that message carried, of type `T`, and taken back once.
pub unsafe fn taken<T>(lparam: LPARAM) -> T {
    *unsafe { Box::from_raw(lparam.0 as *mut T) }
}

/// The sentence the core wrote for an error, which is already phrased to be read aloud.
pub fn sentence(error: &LumennaError) -> String {
    speech::sentence(error.message())
}
