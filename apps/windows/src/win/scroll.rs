//! A dialog, or a page of a property sheet, too tall for the screen: what is above its bottom row
//! scrolls, and the bottom row (its status line and buttons) stays where it is.
//!
//! The controls stay the dialog's own children, in their order, so Tab, access keys, a label
//! naming the field after it and what a screen reader finds are as they are in a dialog that
//! fits. Scrolling moves them, and one that would lie over the bottom row is clipped to what is
//! above it by a window region: it can still take focus, which brings it into view.
//!
//! The main window's details pane scrolls the same way, with no bottom row (`lay_out`).

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, GetWindowRgnBox, MapWindowPoints, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RGN_ERROR, RedrawWindow,
    SetWindowRgn,
};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Controls::{SetScrollInfo, ShowScrollBar};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_LBUTTON, VK_NEXT, VK_PRIOR};
use windows::Win32::UI::Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    ES_MULTILINE, PostMessageW, WM_APP, WM_DPICHANGED, WM_DPICHANGED_AFTERPARENT, SM_CXVSCROLL, SWP_NOMOVE, SetWindowPos, WM_KEYDOWN, WS_CHILD,
    BeginDeferWindowPos, CS_PARENTDC, DeferWindowPos, GCL_STYLE, GetClassLongPtrW, SetClassLongPtrW, EVENT_OBJECT_FOCUS, EndDeferWindowPos, GW_CHILD, GW_HWNDNEXT, GWL_STYLE, GetClientRect,
    GetParent, GetScrollInfo, GetWindow, GetWindowLongW, GetWindowRect, SB_BOTTOM, SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN, SB_PAGEUP,
    SB_THUMBPOSITION, SB_THUMBTRACK, SB_TOP, SB_VERT, SCROLLBAR_COMMAND, SCROLLINFO, SIF_ALL, SIF_POS, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, WINEVENT_OUTOFCONTEXT, WM_MOUSEWHEEL, WM_NCDESTROY, WM_VSCROLL, WS_TABSTOP, WS_VISIBLE,
};

use super::{controls, dark, font};

/// These subclasses' numbers, on a dialog and on its controls, beside the dark mode's.
const SUBCLASS: usize = 7;
const PAGING: usize = 8;
/// Posted to a dialog moved to a screen of another DPI.
const WM_RESCALE: u32 = WM_APP + 0x700;

/// A dialog, which scrolls once its controls reach below its bottom row.
struct Scroller {
    hwnd: HWND,
    /// The bottom row's controls.
    pinned: Vec<HWND>,
    /// The others, in tab order.
    moving: RefCell<Vec<HWND>>,
    /// The height of what is shown of them at once: down to the bottom row.
    view: Cell<i32>,
    /// The height of all of them.
    content: Cell<i32>,
    /// How far down they are scrolled.
    at: Cell<i32>,
    /// What is left under the last of them, scrolled to.
    margin: Cell<i32>,
    /// A line, for the arrows of the scroll bar and the wheel.
    line: Cell<i32>,
    /// The DPI all of these are in the pixels of.
    dpi: Cell<u32>,
    /// Whether its width has the scroll bar's in it.
    widened: Cell<bool>,
    /// Told of focus, once it scrolls.
    hook: Cell<Option<HWINEVENTHOOK>>,
}

/// Makes `hwnd` scroll if its controls reach below its bottom row, whose controls are the ones at
/// `pinned` in the order of its template, or once they do (`grow`). `margin` is left under the
/// last one, `line` is a line's height, and `widened` whether the dialog was made wide enough for
/// a scroll bar. Called before anything else is made in the dialog.
pub fn attach(hwnd: HWND, pinned: &[usize], margin: i32, line: i32, widened: bool) {
    let pinned = children(hwnd).into_iter().enumerate().filter(|(index, _)| pinned.contains(index)).map(|(_, child)| child).collect();
    let scroller = Box::new(Scroller {
        hwnd,
        pinned,
        moving: RefCell::default(),
        view: Cell::new(0),
        content: Cell::new(0),
        at: Cell::new(0),
        margin: Cell::new(margin),
        line: Cell::new(line.max(1)),
        dpi: Cell::new(unsafe { GetDpiForWindow(hwnd) }.max(1)),
        widened: Cell::new(widened),
        hook: Cell::new(None),
    });
    scroller.fit();
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(procedure), SUBCLASS, Box::into_raw(scroller) as usize);
    }
}

/// Makes room in an open dialog for controls just added above its bottom row, `by` pixels in all:
/// it grows as far as the screen lets it, its bottom row moving down as much, and scrolls to what
/// does not fit. One taller than the screen already comes down to it, whatever `by` is.
pub fn grow(hwnd: HWND, by: i32) {
    let Some(scroller) = scroller(hwnd) else { return };
    let work = font::screen(Some(hwnd)).1;
    let mut window = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut window);
    }
    let height = window.bottom - window.top;
    let by = by.min(work.bottom - work.top - height);
    let top = window.top.min(work.bottom - height - by).max(work.top);
    for &control in &scroller.pinned {
        let place = place(hwnd, control);
        unsafe {
            let _ = SetWindowPos(control, None, place.left, place.top + by, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    unsafe {
        let _ = SetWindowPos(hwnd, None, window.left, top, window.right - window.left, height + by, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    scroller.fit();
}

/// Has `change` make, move or take away controls of a page, which keeps its size: scrolled to its
/// top as it does, and then to what has focus. The bar comes and goes with what does not fit.
pub fn change(hwnd: HWND, change: impl FnOnce()) {
    let Some(scroller) = scroller(hwnd) else { return change() };
    scroller.scroll_to(0);
    change();
    scroller.fit();
    if scroller.scrolls() {
        scroller.reveal(controls::focused());
    } else {
        unsafe {
            let _ = ShowScrollBar(hwnd, SB_VERT, false);
        }
        scroller.clip();
    }
}

/// Lays out a pane made to scroll (`attach`, with no bottom row), `width` by `height`: `place` puts
/// its controls where they go in the width it is given, that much higher than they would be at the
/// top, and answers how tall they all are. What does not fit is scrolled to, and the bar goes once
/// all does.
pub fn lay_out(hwnd: HWND, width: i32, height: i32, line: i32, place: impl Fn(i32, i32) -> i32) {
    let Some(scroller) = scroller(hwnd) else { return };
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(1);
    let mut content = place(width, scroller.at.get());
    if content > height {
        content = place(width - unsafe { GetSystemMetricsForDpi(SM_CXVSCROLL, dpi) }, scroller.at.get());
    }
    scroller.dpi.set(dpi);
    scroller.line.set(line.max(1));
    scroller.view.set(height);
    scroller.content.set(content);
    *scroller.moving.borrow_mut() = children(hwnd);
    if scroller.scrolls() {
        scroller.ready();
        scroller.show_bar();
        dark::scroll_bar(hwnd);
    } else {
        unsafe {
            let _ = ShowScrollBar(hwnd, SB_VERT, false);
        }
    }
    scroller.clip();
    // No further down than there is anything to see.
    scroller.scroll_to(scroller.at.get());
}

/// Scrolls a pane or a dialog to its top.
pub fn to_top(hwnd: HWND) {
    if let Some(scroller) = scroller(hwnd) {
        scroller.scroll_to(0);
    }
}

/// The controls directly in `hwnd`, in order.
fn children(hwnd: HWND) -> Vec<HWND> {
    let mut found = Vec::new();
    let mut next = unsafe { GetWindow(hwnd, GW_CHILD) }.ok();
    while let Some(child) = next.filter(|child| !child.is_invalid()) {
        found.push(child);
        next = unsafe { GetWindow(child, GW_HWNDNEXT) }.ok();
    }
    found
}

/// Where `child` is in `parent`'s client area.
pub fn place(parent: HWND, child: HWND) -> RECT {
    let mut corners = RECT::default();
    unsafe {
        let _ = GetWindowRect(child, &mut corners);
        let points = std::slice::from_raw_parts_mut((&raw mut corners).cast::<POINT>(), 2);
        MapWindowPoints(None, Some(parent), points);
    }
    corners
}

fn has(hwnd: HWND, style: u32) -> bool {
    unsafe { GetWindowLongW(hwnd, GWL_STYLE) as u32 & style == style }
}

impl Scroller {
    fn scrolls(&self) -> bool {
        self.content.get() > self.view.get()
    }

    /// Takes the dialog's controls as they now are, and scrolls if they reach below the bottom row.
    fn fit(&self) {
        let moving: Vec<HWND> = children(self.hwnd).into_iter().filter(|child| !self.pinned.contains(child)).collect();
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
        }
        let view = self.pinned.iter().map(|child| place(self.hwnd, *child).top).min().unwrap_or(client.bottom);
        let bottom = moving.iter().map(|child| place(self.hwnd, *child).bottom).max().unwrap_or(0) + self.at.get();
        self.view.set(view);
        self.content.set(if bottom > view { bottom + self.margin.get() } else { bottom });
        *self.moving.borrow_mut() = moving;
        if !self.scrolls() {
            return;
        }
        self.ready();
        unsafe {
            // A page's width is its sheet's to give.
            if !self.widened.replace(true) && !has(self.hwnd, WS_CHILD.0) {
                let mut window = RECT::default();
                let _ = GetWindowRect(self.hwnd, &mut window);
                let width = window.right - window.left + GetSystemMetricsForDpi(SM_CXVSCROLL, GetDpiForWindow(self.hwnd));
                let _ = SetWindowPos(self.hwnd, None, 0, 0, width, window.bottom - window.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        self.show_bar();
        dark::scroll_bar(self.hwnd);
        self.clip();
    }

    /// Readies the controls that move to be scrolled, and listens for focus.
    fn ready(&self) {
        unsafe {
            for &child in self.moving.borrow().iter() {
                // Fields, labels and buttons are of classes that may draw anywhere in their parent,
                // past their own region and over the bottom row: a saving of long ago, given up here
                // for the whole app, since it is the class's and never one control's.
                SetClassLongPtrW(child, GCL_STYLE, GetClassLongPtrW(child, GCL_STYLE) as isize & !(CS_PARENTDC.0 as isize));
            }
            for &child in self.moving.borrow().iter().chain(&self.pinned).filter(|child| leaves_paging(**child)) {
                let _ = SetWindowSubclass(child, Some(paging), PAGING, 0);
            }
            if self.hook.get().is_none() {
                let thread = GetCurrentThreadId();
                let process = GetCurrentProcessId();
                // Every kind of control's focus, which no one notification to a dialog covers.
                self.hook.set(Some(SetWinEventHook(EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS, None, Some(focused), process, thread, WINEVENT_OUTOFCONTEXT)));
            }
        }
    }

    /// Shows the scroll bar with how much there is and how far down this is.
    fn show_bar(&self) {
        unsafe {
            let _ = ShowScrollBar(self.hwnd, SB_VERT, true);
            let info = SCROLLINFO {
                cbSize: size_of::<SCROLLINFO>() as u32,
                fMask: SIF_ALL,
                nMin: 0,
                nMax: self.content.get() - 1,
                nPage: self.view.get() as u32,
                nPos: self.at.get(),
                ..Default::default()
            };
            SetScrollInfo(self.hwnd, SB_VERT, &info, true);
        }
    }

    /// Takes the sizes of a screen of another DPI, which the dialog manager has given the controls,
    /// scrolled as far as before.
    fn rescale(&self) {
        let (was, now) = (self.dpi.get() as i32, unsafe { GetDpiForWindow(self.hwnd) }.max(1) as i32);
        if was == now {
            return;
        }
        self.dpi.set(now as u32);
        for length in [&self.at, &self.margin, &self.line] {
            length.set(length.get() * now / was);
        }
        self.fit();
        self.scroll_to(self.at.get());
    }

    /// Leaves of each control only what is above the bottom row.
    fn clip(&self) {
        for &child in self.moving.borrow().iter() {
            let place = place(self.hwnd, child);
            unsafe {
                if place.bottom > self.view.get() {
                    let left = (self.view.get() - place.top).max(0);
                    // The system owns the region from here.
                    SetWindowRgn(child, Some(CreateRectRgn(0, 0, place.right - place.left, left)), true);
                } else if GetWindowRgnBox(child, &mut RECT::default()) != RGN_ERROR {
                    SetWindowRgn(child, None, true);
                }
            }
        }
    }

    fn scroll_to(&self, to: i32) {
        let to = to.clamp(0, (self.content.get() - self.view.get()).max(0));
        let by = self.at.replace(to) - to;
        if by == 0 {
            return;
        }
        let moving = self.moving.borrow().clone();
        unsafe {
            if let Ok(mut moves) = BeginDeferWindowPos(moving.len() as i32) {
                for child in moving {
                    let place = place(self.hwnd, child);
                    let Ok(next) =
                        DeferWindowPos(moves, child, None, place.left, place.top + by, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE)
                    else {
                        return;
                    };
                    moves = next;
                }
                let _ = EndDeferWindowPos(moves);
            }
            self.clip();
            let info = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_POS, nPos: to, ..Default::default() };
            SetScrollInfo(self.hwnd, SB_VERT, &info, true);
            let _ = RedrawWindow(Some(self.hwnd), None, None, RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN);
        }
    }

    /// Brings a control that took focus into view, with the label before it and the words after
    /// it: a caption takes no focus of its own, and would never be reached by keyboard.
    fn reveal(&self, control: HWND) {
        let moving = self.moving.borrow().clone();
        let Some(index) = moving.iter().position(|child| *child == control) else { return };
        let at = self.at.get();
        let (own_top, own_bottom) = {
            let place = place(self.hwnd, control);
            (place.top + at, place.bottom + at)
        };
        let (mut top, mut bottom) = (own_top, own_bottom);
        let quiet = |child: &&HWND| !has(**child, WS_TABSTOP.0);
        let shown = |child: &&HWND| has(**child, WS_VISIBLE.0);
        for child in moving[..index].iter().rev().take_while(quiet).filter(shown) {
            top = top.min(place(self.hwnd, *child).top + at);
        }
        for child in moving[index + 1..].iter().take_while(quiet).filter(shown) {
            bottom = bottom.max(place(self.hwnd, *child).bottom + at);
        }
        self.scroll_to(revealed(at, self.view.get(), (top, bottom), (own_top, own_bottom)));
    }

    fn bar(&self, request: i32) {
        let page = (self.view.get() - self.line.get()).max(self.line.get());
        let at = self.at.get();
        self.scroll_to(match SCROLLBAR_COMMAND(request) {
            SB_LINEUP => at - self.line.get(),
            SB_LINEDOWN => at + self.line.get(),
            SB_PAGEUP => at - page,
            SB_PAGEDOWN => at + page,
            SB_TOP => 0,
            SB_BOTTOM => self.content.get(),
            SB_THUMBTRACK | SB_THUMBPOSITION => {
                let mut info = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_ALL, ..Default::default() };
                unsafe {
                    let _ = GetScrollInfo(self.hwnd, SB_VERT, &mut info);
                }
                info.nTrackPos
            }
            _ => at,
        });
    }
}

/// Whether a control has no use of its own for Page Up and Page Down: a button, a check box or a
/// line of text. A list, a drop-down, a picker and a text of several lines have.
fn leaves_paging(control: HWND) -> bool {
    match controls::class(control).to_ascii_lowercase().as_str() {
        "button" => true,
        "edit" => !has(control, ES_MULTILINE as u32),
        _ => false,
    }
}

/// Page Up and Page Down on a control that has no use for them scroll its dialog, so what takes no
/// focus, and is too long to be shown with what does, can be read by keyboard.
unsafe extern "system" fn paging(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _: usize, _: usize) -> LRESULT {
    unsafe {
        let turn = match VIRTUAL_KEY(wparam.0 as u16) {
            VK_PRIOR => Some(SB_PAGEUP),
            VK_NEXT => Some(SB_PAGEDOWN),
            _ => None,
        };
        if message == WM_KEYDOWN
            && let Some(turn) = turn
            && let Some(scroller) = GetParent(hwnd).ok().and_then(scroller)
        {
            scroller.bar(turn.0);
            return LRESULT(0);
        }
        if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(paging), PAGING);
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

/// How far to scroll a view of `view` pixels, now at `at`, for `around` (top and bottom) to be in
/// it, moving no more than that takes; of one taller than the view, `own`, the control in it.
fn revealed(at: i32, view: i32, around: (i32, i32), own: (i32, i32)) -> i32 {
    let within = |at: i32, (top, bottom): (i32, i32)| {
        let at = if bottom > at + view { bottom - view } else { at };
        if top < at { top } else { at }
    };
    within(within(at, around), own)
}

/// The scroller of `hwnd`, if it is a dialog that scrolls.
fn scroller<'a>(hwnd: HWND) -> Option<&'a Scroller> {
    let mut data = 0usize;
    unsafe {
        GetWindowSubclass(hwnd, Some(procedure), SUBCLASS, Some(&mut data)).as_bool().then(|| &*(data as *const Scroller))
    }
}

unsafe extern "system" fn focused(_: HWINEVENTHOOK, _: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
    // What is clicked is in view already, and moving it from under the pointer loses the click.
    if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0 {
        return;
    }
    // Told a moment late: only what has focus still.
    let mut control = hwnd;
    if controls::focused() != hwnd {
        return;
    }
    while let Some(parent) = unsafe { GetParent(control) }.ok().filter(|parent| !parent.is_invalid()) {
        if let Some(scroller) = scroller(parent) {
            scroller.reveal(control);
            return;
        }
        control = parent;
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _: usize, data: usize) -> LRESULT {
    unsafe {
        let scroller = data as *mut Scroller;
        match message {
            // The bar's own: a control's scroll bar names itself.
            WM_VSCROLL if lparam.0 == 0 && (*scroller).scrolls() => {
                (*scroller).bar(i32::from(controls::low_word(wparam.0)));
                return LRESULT(0);
            }
            WM_MOUSEWHEEL if (*scroller).scrolls() => {
                let turned = i32::from(controls::high_word(wparam.0) as i16);
                (*scroller).scroll_to((*scroller).at.get() - turned * 3 * (*scroller).line.get() / 120);
                return LRESULT(0);
            }
            // Once whoever moves the controls has: the dialog manager, or a page's sheet.
            WM_DPICHANGED | WM_DPICHANGED_AFTERPARENT => {
                let _ = PostMessageW(Some(hwnd), WM_RESCALE, WPARAM(0), LPARAM(0));
            }
            WM_RESCALE => {
                (*scroller).rescale();
                return LRESULT(0);
            }
            WM_NCDESTROY => {
                if let Some(hook) = (*scroller).hook.get() {
                    let _ = UnhookWinEvent(hook);
                }
                let _ = RemoveWindowSubclass(hwnd, Some(procedure), SUBCLASS);
                drop(Box::from_raw(scroller));
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::revealed;

    #[test]
    fn what_is_in_view_already_moves_nothing() {
        assert_eq!(revealed(50, 100, (60, 140), (70, 90)), 50);
    }

    #[test]
    fn a_control_below_or_above_comes_just_into_view_with_what_is_around_it() {
        assert_eq!(revealed(0, 100, (150, 190), (160, 175)), 90);
        assert_eq!(revealed(90, 100, (20, 60), (30, 45)), 20);
    }

    #[test]
    fn of_surroundings_taller_than_the_view_the_control_itself_is_what_shows() {
        let at = revealed(0, 100, (100, 400), (360, 380));
        assert!(at <= 360 && 380 <= at + 100, "{at}");
    }
}
