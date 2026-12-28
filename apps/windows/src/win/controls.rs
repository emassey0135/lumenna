//! Small helpers over Win32 windows and controls.

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, CreateWindowExW, GetClassNameW, GetWindowTextLengthW, GetWindowTextW, HMENU, IsChild, IsWindowVisible,
    MoveWindow, SW_HIDE, SW_SHOW, SendMessageW, SetWindowTextW, ShowWindow, WINDOW_EX_STYLE,
    WINDOW_STYLE, WS_CHILD, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR};

/// The module's own instance.
pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None).map(Into::into).unwrap_or_default() }
}

/// Creates a visible child control.
pub fn create(parent: HWND, class: PCWSTR, text: &str, style: u32, ex: u32, id: u16) -> HWND {
    create_hidden(parent, class, text, WS_VISIBLE.0 | style, ex, id)
}

/// Creates a child control, not shown.
pub fn create_hidden(parent: HWND, class: PCWSTR, text: &str, style: u32, ex: u32, id: u16) -> HWND {
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(ex),
            class,
            &HSTRING::from(text),
            WINDOW_STYLE(WS_CHILD.0 | style),
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(usize::from(id) as _)),
            Some(instance()),
            None,
        )
        .unwrap_or_default()
    }
}

/// Sends a message and returns its result.
pub fn send(hwnd: HWND, message: u32, wparam: usize, lparam: isize) -> isize {
    unsafe { SendMessageW(hwnd, message, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0 }
}

/// A window's text.
pub fn text(hwnd: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(hwnd);
        if length <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let copied = GetWindowTextW(hwnd, &mut buffer);
        String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
    }
}

/// The class a window is of: `Edit`, `Button`, `SysTreeView32`.
pub fn class(hwnd: HWND) -> String {
    let mut name = [0u16; 64];
    let length = unsafe { GetClassNameW(hwnd, &mut name) };
    String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or(0)])
}

/// Sets a window's text, if it differs — setting the same text still raises a name change,
/// which a screen reader may read again.
pub fn set_text(hwnd: HWND, value: &str) {
    if text(hwnd) != value {
        unsafe {
            let _ = SetWindowTextW(hwnd, &HSTRING::from(value));
        }
    }
}

/// Shows an example of what a single-line field takes, greyed, while it is empty: Windows'
/// own placeholder, which UI Automation reports as the field's help text.
pub fn cue(edit: HWND, example: &str) {
    if !example.is_empty() {
        let text = HSTRING::from(example);
        send(edit, windows::Win32::UI::Controls::EM_SETCUEBANNER, 0, text.as_ptr() as isize);
    }
}

pub fn show(hwnd: HWND, visible: bool) {
    unsafe {
        let _ = ShowWindow(hwnd, if visible { SW_SHOW } else { SW_HIDE });
    }
}

pub fn is_visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() }
}

pub fn enable(hwnd: HWND, enabled: bool) {
    unsafe {
        let _ = EnableWindow(hwnd, enabled);
    }
}

pub fn place(hwnd: HWND, rect: RECT) {
    unsafe {
        let _ = MoveWindow(hwnd, rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top, true);
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

pub fn focus(hwnd: HWND) {
    unsafe {
        let _ = SetFocus(Some(hwnd));
    }
}

pub fn focused() -> HWND {
    unsafe { GetFocus() }
}

/// Writes the app's value into a field the person types in, where it differs. The field with
/// focus is written only once the app is `still`: before then a turn can come from typing a
/// moment old, and writing it back would undo what was typed since. Returns whether it held
/// the field back, to be written once the app is still.
pub fn write_typed(control: HWND, text: &str, still: bool) -> bool {
    if self::text(control) == text {
        return false;
    }
    let typing = control == focused();
    if typing && !still {
        return true;
    }
    set_text(control, text);
    if typing {
        // The caret where typing would go on, not at the start.
        let end = text.encode_utf16().count();
        send(control, windows::Win32::UI::Controls::EM_SETSEL, end, end as isize);
    }
    false
}

/// Whether focus is lost in `main` while it is in front: on nothing, on the window or a pane
/// itself, where a screen reader finds nothing, or on a control no longer shown.
pub fn lost(main: HWND) -> bool {
    let focus = focused();
    if focus.is_invalid() {
        return unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } == main;
    }
    if !within(main, focus) {
        return false;
    }
    focus == main || class(focus) == "LumennaPane" || !is_visible(focus)
}

/// Whether `hwnd` is `ancestor` or inside it.
pub fn within(ancestor: HWND, hwnd: HWND) -> bool {
    !hwnd.is_invalid() && (hwnd == ancestor || unsafe { IsChild(ancestor, hwnd).as_bool() })
}

pub const fn low_word(value: usize) -> u16 {
    (value & 0xFFFF) as u16
}

pub const fn high_word(value: usize) -> u16 {
    ((value >> 16) & 0xFFFF) as u16
}

/// A rectangle from its origin and size.
pub const fn rect(x: i32, y: i32, width: i32, height: i32) -> RECT {
    RECT { left: x, top: y, right: x + width, bottom: y + height }
}

/// A UTF-16 offset — what an edit control counts — as the UTF-8 byte offset the core counts
/// in, never splitting a character.
pub fn bytes_at(text: &str, units: usize) -> usize {
    let mut counted = 0;
    for (byte, character) in text.char_indices() {
        if counted >= units {
            return byte;
        }
        counted += character.len_utf16();
    }
    text.len()
}

/// A UTF-8 byte offset from the core as the UTF-16 offset an edit control takes.
pub fn units_at(text: &str, bytes: usize) -> usize {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].encode_utf16().count()
}

/// Whether a check box is checked.
pub fn checked(button: HWND) -> bool {
    send(button, BM_GETCHECK, 0, 0) == 1
}

/// Checks or clears a check box.
pub fn check(button: HWND, on: bool) {
    send(button, BM_SETCHECK, usize::from(on), 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_convert_both_ways_across_characters_of_every_width() {
        let text = "é📅 #Work";
        // é is one unit and two bytes; 📅 is two units and four bytes.
        assert_eq!(bytes_at(text, 1), 2);
        assert_eq!(bytes_at(text, 3), 6);
        assert_eq!(units_at(text, 6), 3);
        assert_eq!(units_at(text, text.len()), text.encode_utf16().count());
        assert_eq!(units_at(text, 4), 1, "an offset inside a character goes back to its start");
    }
}

