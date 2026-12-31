//! Reading and driving the app through native UI Automation — the `IUIAutomation` NVDA and
//! Narrator call, so what this reads is what they are given. Shared by the UI tests
//! (`tests/ui.rs`) and the inspector (`examples/inspect.rs`).
//!
//! Keys are *posted* into the app's own queue rather than pressed: they pass through its
//! accelerators and dialog manager exactly as pressed keys do, but need no window in front
//! and are not taken by a screen reader's keyboard hook. No modifier can be held that way, so
//! a Ctrl shortcut is given as the menu command it stands for.

#![allow(dead_code)]

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetWindowRgnBox, RGN_ERROR};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, ES_MULTILINE, EnumChildWindows, EnumWindows, FindWindowW, GA_ROOT, GA_ROOTOWNER, GUITHREADINFO, GetAncestor, GetClassNameW,
    GetForegroundWindow, GetGUIThreadInfo, GetParent, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    PostMessageW, SW_RESTORE, ShowWindow,
    SetForegroundWindow, SwitchToThisWindow, WM_CHAR, WM_COMMAND, WM_CONTEXTMENU, WM_KEYDOWN, WM_KEYUP,
    WM_NEXTDLGCTL, GA_PARENT, GWL_STYLE, GetClientRect, GetScrollInfo, GetWindowLongW, GetWindowRect, SB_VERT, SCROLLINFO,
    SIF_ALL, WM_MOUSEWHEEL, WS_VSCROLL, GWL_EXSTYLE, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WS_EX_TOPMOST, WindowFromPoint,
};
use windows::core::{BOOL, w};

/// How long a posted key is given to take effect before what it did is read.
pub const SETTLE: Duration = Duration::from_millis(500);

pub struct Automation {
    uia: IUIAutomation,
}

impl Automation {
    pub fn new() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            // Windows' places as UI Automation's are: in the screen's own pixels.
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            Self { uia: CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).expect("UI Automation") }
        }
    }

    /// A visible top-level window with `title` in its title.
    pub fn window_titled(&self, title: &str) -> Option<HWND> {
        find_window(|hwnd, text, _| unsafe { IsWindowVisible(hwnd) }.as_bool() && text.contains(title))
    }

    /// Every visible top-level window's title.
    pub fn titles(&self) -> Vec<String> {
        let titles = std::cell::RefCell::new(Vec::new());
        find_window(|hwnd, text, _| {
            if unsafe { IsWindowVisible(hwnd) }.as_bool() && !text.is_empty() {
                titles.borrow_mut().push(text.to_owned());
            }
            false
        });
        titles.into_inner()
    }

    /// A process's visible window with "Lumenna" in its title, waiting up to `timeout` for it.
    pub fn window_of(&self, process: u32, timeout: Duration) -> Option<HWND> {
        wait(timeout, || {
            find_window(|hwnd, text, owner| {
                owner == process && unsafe { IsWindowVisible(hwnd) }.as_bool() && text.contains("Lumenna")
            })
        })
    }

    /// The window that holds focus in `app`'s thread: a dialog or sheet when one is open,
    /// else the main window.
    pub fn front(&self, app: HWND) -> HWND {
        let focus = thread_focus(app);
        if focus.is_invalid() { app } else { unsafe { GetAncestor(focus, GA_ROOT) } }
    }

    /// A window's tree, one line per element, `depth` levels deep.
    pub fn dump(&self, window: HWND, depth: usize) -> Vec<String> {
        let mut lines = Vec::new();
        if let (Ok(root), Ok(walker)) = unsafe { (self.uia.ElementFromHandle(window), self.uia.ControlViewWalker()) } {
            walk(&walker, &root, 0, depth, &mut lines);
        }
        lines
    }

    /// A window's own rectangle, and each element directly in it — described, with where it
    /// is seen on the screen, which is nowhere for one scrolled out of view — for checking that a
    /// layout fits and nothing overlaps.
    pub fn boxes(&self, window: HWND) -> (RECT, Vec<(String, RECT)>) {
        let mut found = Vec::new();
        let mut own = RECT::default();
        if let (Ok(root), Ok(walker)) = unsafe { (self.uia.ElementFromHandle(window), self.uia.ControlViewWalker()) } {
            own = unsafe { root.CurrentBoundingRectangle() }.unwrap_or_default();
            let mut child = unsafe { walker.GetFirstChildElement(&root) }.ok();
            while let Some(current) = child {
                let place = unsafe { current.CurrentBoundingRectangle() }.unwrap_or_default();
                let control = HWND(unsafe { current.CurrentNativeWindowHandle() }.unwrap_or_default().0);
                let place = if control.is_invalid() { place } else { common(place, seen(control)) };
                found.push((describe(&current), place));
                child = unsafe { walker.GetNextSiblingElement(&current) }.ok();
            }
        }
        (own, found)
    }

    /// The control that has focus in `app`'s thread.
    pub fn focused(&self, app: HWND) -> HWND {
        thread_focus(app)
    }

    /// Where focus is in `app`, as a screen reader would say it: the focused control, and in
    /// a tree or list the selected item, which is what is read there.
    pub fn focus(&self, app: HWND) -> String {
        let focus = thread_focus(app);
        let Ok(element) = (unsafe { self.uia.ElementFromHandle(focus) }) else { return "nothing".to_owned() };
        let mut text = describe(&element);
        unsafe {
            if let Ok(selection) = element.GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId)
                && let Ok(selected) = selection.GetCurrentSelection()
                && selected.Length().unwrap_or(0) > 0
                && let Ok(item) = selected.GetElement(0)
            {
                text += &format!(" -> {}", describe(&item));
            }
        }
        text
    }

    /// What `window`'s live region — the app's status line, or a settings page's — says now.
    pub fn status(&self, window: HWND) -> Option<String> {
        self.dump_elements(window).into_iter().find_map(|element| {
            integer(&element, UIA_LiveSettingPropertyId)
                .filter(|l| *l != 0)
                .and_then(|_| unsafe { element.CurrentName() }.ok().map(|n| n.display().to_string()))
        })
    }

    /// Every element shown in a window, described, with where it is seen on the screen: not a
    /// scroll bar's parts, which are pictures however they are named, nor what is off the screen.
    pub fn everything(&self, window: HWND) -> Vec<(String, RECT)> {
        let place = |element: &IUIAutomationElement| {
            let place = unsafe { element.CurrentBoundingRectangle() }.unwrap_or_default();
            let control = HWND(unsafe { element.CurrentNativeWindowHandle() }.unwrap_or_default().0);
            if control.is_invalid() || control == window { place } else { common(place, seen(control)) }
        };
        let (Ok(root), Ok(walker)) = (unsafe { self.uia.ElementFromHandle(window) }, unsafe { self.uia.ControlViewWalker() }) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut stack = vec![root];
        while let Some(element) = stack.pop() {
            let kind = unsafe { element.CurrentControlType() }.unwrap_or_default();
            if kind == UIA_ScrollBarControlTypeId || unsafe { element.CurrentIsOffscreen() }.is_ok_and(|off| off.as_bool()) {
                continue;
            }
            let mut child = unsafe { walker.GetFirstChildElement(&element) }.ok();
            while let Some(current) = child {
                child = unsafe { walker.GetNextSiblingElement(&current) }.ok();
                stack.push(current);
            }
            found.push((describe(&element), place(&element)));
        }
        found
    }

    fn dump_elements(&self, window: HWND) -> Vec<IUIAutomationElement> {
        let mut found = Vec::new();
        let (Ok(root), Ok(walker)) = (unsafe { self.uia.ElementFromHandle(window) }, unsafe { self.uia.ControlViewWalker() }) else {
            return found;
        };
        let mut stack = vec![root];
        while let Some(element) = stack.pop() {
            let mut child = unsafe { walker.GetFirstChildElement(&element) }.ok();
            found.push(element);
            while let Some(current) = child {
                child = unsafe { walker.GetNextSiblingElement(&current) }.ok();
                stack.push(current);
            }
        }
        found
    }

    /// The first element in `window` with this name.
    pub fn named(&self, window: HWND, name: &str) -> Option<IUIAutomationElement> {
        self.dump_elements(window).into_iter().find(|e| unsafe { e.CurrentName() }.is_ok_and(|n| n == name))
    }

    /// Where on the screen the first element in `window` is whose description ([`describe`])
    /// starts with `line`, whatever its capitals: "TreeItem 'Garden".
    pub fn place_of(&self, window: HWND, line: &str) -> Option<RECT> {
        let line = line.to_lowercase();
        let found = self.dump_elements(window).into_iter().find(|e| describe(e).to_lowercase().starts_with(&line))?;
        unsafe { found.CurrentBoundingRectangle() }.ok()
    }

    /// Where on the screen the first element is that comes after the first described as `after`, as
    /// [`Self::place_of`]: a toolbar's button, where the view under it has one of the same name.
    pub fn place_after(&self, window: HWND, after: &str, line: &str) -> Option<RECT> {
        let mut elements = self.dump_elements(window).into_iter();
        elements.find(|e| describe(e).starts_with(after))?;
        let found = elements.find(|e| describe(e).starts_with(line))?;
        unsafe { found.CurrentBoundingRectangle() }.ok()
    }

    /// The first element in `window` with this name that can take the keyboard focus: a
    /// field, not the label before it, which a dialog names the same.
    pub fn focusable(&self, window: HWND, name: &str) -> Option<IUIAutomationElement> {
        self.dump_elements(window).into_iter().find(|e| unsafe {
            e.CurrentName().is_ok_and(|n| n == name) && e.CurrentIsKeyboardFocusable().is_ok_and(|f| f.as_bool())
        })
    }

    /// Posts one step into `app` (see [`key`] for what a step can be), and waits for it to
    /// take effect.
    pub fn post(&self, app: HWND, step: &str) -> Result<(), String> {
        // An inactive window's thread has no focus for a key to go to.
        if thread_focus(app).is_invalid() {
            self.activate(app);
        }
        let focus = thread_focus(app);
        if step == "context" {
            // What Shift+F10 or the Applications key sends: no point, so -1, -1.
            post(focus, WM_CONTEXTMENU, focus.0 as usize, -1);
        } else if step == "doubleclick" {
            // On the first line of the list with focus.
            for message in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP] {
                post(focus, message, 0, 8 | (8 << 16));
            }
        } else if let Some(text) = step.strip_prefix("text:") {
            for unit in text.encode_utf16() {
                post(focus, WM_CHAR, usize::from(unit), 1);
            }
        } else if let Some(text) = step.strip_prefix("typed:") {
            // A key at a time, as fast as an app that types for the person: each while the app is
            // still taking those before. Not slept between, which would be 15 milliseconds.
            for unit in text.encode_utf16() {
                post(focus, WM_CHAR, usize::from(unit), 1);
                let sent = Instant::now();
                while sent.elapsed() < Duration::from_millis(2) {
                    std::hint::spin_loop();
                }
            }
        } else if let Some(id) = step.strip_prefix("cmd:").and_then(|id| id.parse::<usize>().ok()) {
            post(app, WM_COMMAND, id, 0);
        } else if let Some(name) = step.strip_prefix("focus:") {
            // A field by name, as Alt and its letter would reach it.
            let front = self.front(app);
            let found = self.focusable(front, name).ok_or_else(|| format!("nothing focusable called {name} in the window in front"))?;
            // Through the dialog manager, as Alt and a letter or Tab move focus: UI Automation's
            // own SetFocus did not move it in a dialog. The dialog selects an edit's text as it
            // goes, as tabbing in does, so typing replaces it.
            let field = HWND(unsafe { found.CurrentNativeWindowHandle() }.map_err(|e| e.to_string())?.0);
            let parent = unsafe { GetParent(field) }.map_err(|e| e.to_string())?;
            let mut class = [0_u16; 16];
            let read = usize::try_from(unsafe { GetClassNameW(parent, &mut class) }).unwrap_or(0);
            if String::from_utf16_lossy(&class[..read]) == "#32770" {
                post(parent, WM_NEXTDLGCTL, field.0 as usize, 1);
            } else {
                // The details are a pane, which no dialog manager moves focus in.
                unsafe { found.SetFocus() }.map_err(|e| e.to_string())?;
                post(field, EM_SETSEL, 0, -1);
            }
        } else if let Some((verb, name)) = step.split_once(':').filter(|(v, _)| *v == "select" || *v == "invoke") {
            // A tab, list item or tree item to select, or a button to press, by name, in the
            // window that has focus: what Ctrl+Tab or Alt and a letter would reach.
            let front = self.front(app);
            let found = self.named(front, name).ok_or_else(|| format!("nothing called {name} in the window in front"))?;
            unsafe {
                if verb == "select" {
                    let item: IUIAutomationSelectionItemPattern =
                        found.GetCurrentPatternAs(UIA_SelectionItemPatternId).map_err(|e| e.to_string())?;
                    item.Select().map_err(|e| e.to_string())?;
                } else {
                    let button: IUIAutomationInvokePattern =
                        found.GetCurrentPatternAs(UIA_InvokePatternId).map_err(|e| e.to_string())?;
                    button.Invoke().map_err(|e| e.to_string())?;
                }
            }
        } else {
            let vk = key(step).ok_or_else(|| format!("no key called {step}"))?;
            let scan = unsafe { MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_VSC) } as isize;
            post(focus, WM_KEYDOWN, usize::from(vk.0), 1 | (scan << 16));
            post(focus, WM_KEYUP, usize::from(vk.0), 1 | (scan << 16) | (1 << 30) | (1 << 31));
        }
        std::thread::sleep(SETTLE);
        Ok(())
    }

    /// Posts keys one straight after another, so the last is waiting before the first is taken.
    pub fn post_together(&self, app: HWND, keys: &[&str]) {
        let focus = thread_focus(app);
        for name in keys {
            let vk = key(name).unwrap_or_else(|| panic!("no key called {name}"));
            let scan = unsafe { MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_VSC) } as isize;
            post(focus, WM_KEYDOWN, usize::from(vk.0), 1 | (scan << 16));
            post(focus, WM_KEYUP, usize::from(vk.0), 1 | (scan << 16) | (1 << 30) | (1 << 31));
        }
        std::thread::sleep(SETTLE);
    }

    /// Brings `window` to the front. Joining the foreground thread's input lets a background
    /// process do that without pressing anything; Alt+Tab's own call when that fails.
    pub fn activate(&self, window: HWND) {
        unsafe {
            // A minimized window is in front without anything in it having focus.
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let foreground = GetForegroundWindow();
            let theirs = GetWindowThreadProcessId(foreground, None);
            let ours = GetCurrentThreadId();
            let _ = AttachThreadInput(ours, theirs, true);
            let _ = BringWindowToTop(window);
            let _ = SetForegroundWindow(window);
            let _ = AttachThreadInput(ours, theirs, false);
            if GetForegroundWindow() != window {
                SwitchToThisWindow(window, true);
            }
        }
        std::thread::sleep(SETTLE);
    }

    /// Presses keys for real in `window`, refusing unless the window — or a dialog or menu
    /// of its own — is in front, since a key sent anywhere else is typed into whatever is.
    pub fn press(&self, window: HWND, keys: &[String]) -> Result<Vec<String>, String> {
        self.activate(window);
        let mut said = Vec::new();
        for spec in keys {
            if unsafe { GetAncestor(GetForegroundWindow(), GA_ROOTOWNER) } != window {
                return Err(format!("stopped before {spec}: the window is not in front"));
            }
            press(spec)?;
            std::thread::sleep(SETTLE);
            said.push(format!("{spec:>12}  focus: {}", self.focus(window)));
        }
        Ok(said)
    }

    /// A visible top-level window titled exactly `title`.
    pub fn window_named(&self, title: &str) -> Option<HWND> {
        find_window(|hwnd, text, _| unsafe { IsWindowVisible(hwnd) }.as_bool() && text == title)
    }

    /// How many visible top-level windows are titled exactly `title`.
    pub fn count_titled(&self, title: &str) -> usize {
        let count = std::cell::Cell::new(0);
        find_window(|hwnd, text, _| {
            if unsafe { IsWindowVisible(hwnd) }.as_bool() && text == title {
                count.set(count.get() + 1);
            }
            false
        });
        count.get()
    }

    /// Sets the slider or other range called `name` in `window` to `value`.
    pub fn set_range(&self, window: HWND, name: &str, value: f64) -> Result<(), String> {
        let found = self.named(window, name).ok_or_else(|| format!("nothing called {name}"))?;
        unsafe {
            let range: IUIAutomationRangeValuePattern = found.GetCurrentPatternAs(UIA_RangeValuePatternId).map_err(|e| e.to_string())?;
            range.SetValue(value).map_err(|e| e.to_string())
        }
    }

    /// Presses the button called `name` in `window`.
    pub fn invoke(&self, window: HWND, name: &str) -> Result<(), String> {
        let found = self.named(window, name).ok_or_else(|| format!("nothing called {name}"))?;
        unsafe {
            let button: IUIAutomationInvokePattern = found.GetCurrentPatternAs(UIA_InvokePatternId).map_err(|e| e.to_string())?;
            button.Invoke().map_err(|e| e.to_string())
        }
    }

    /// The items of the popup menu open now, as described.
    pub fn menu_items(&self) -> Vec<String> {
        let Ok(menu) = (unsafe { FindWindowW(w!("#32768"), None) }) else { return Vec::new() };
        let lines = self.dump(menu, 2).into_iter().map(|line| line.trim_start().to_owned()).filter(|line| line.starts_with("MenuItem"));
        // Its place among the others is Windows' to say, and before Windows 11 it does not.
        lines
            .map(|line| match (line.find(" ["), line.find(']')) {
                (Some(from), Some(to)) if from < to => format!("{}{}", &line[..from], &line[to + 1..]),
                _ => line,
            })
            .collect()
    }

    /// Whether a popup menu is open anywhere.
    pub fn menu_open(&self) -> bool {
        unsafe { FindWindowW(w!("#32768"), None) }.is_ok_and(|menu| unsafe { IsWindowVisible(menu) }.as_bool())
    }
}

/// What two places have in common, which may be nothing.
fn common(a: RECT, b: RECT) -> RECT {
    let (left, top) = (a.left.max(b.left), a.top.max(b.top));
    RECT { left, top, right: a.right.min(b.right).max(left), bottom: a.bottom.min(b.bottom).max(top) }
}

/// Where a window is on the screen.
pub fn place(hwnd: HWND) -> RECT {
    let mut place = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut place);
    }
    place
}

/// Whether an edit control holds several lines: one is made shorter where the screen is.
pub fn of_several_lines(edit: HWND) -> bool {
    unsafe { GetWindowLongW(edit, GWL_STYLE) as u32 & ES_MULTILINE as u32 != 0 }
}

/// What is seen of a control: what its own region and the windows it is in leave of it.
pub fn seen(control: HWND) -> RECT {
    let mut left = place(control);
    let mut region = RECT::default();
    if unsafe { GetWindowRgnBox(control, &mut region) } != RGN_ERROR {
        let (x, y) = (left.left, left.top);
        left = common(left, RECT { left: x + region.left, top: y + region.top, right: x + region.right, bottom: y + region.bottom });
    }
    let root = unsafe { GetAncestor(control, GA_ROOT) };
    let mut within = control;
    while within != root {
        within = unsafe { GetAncestor(within, GA_PARENT) };
        let mut client = RECT::default();
        let mut corner = POINT::default();
        unsafe {
            let _ = GetClientRect(within, &mut client);
            let _ = ClientToScreen(within, &mut corner);
        }
        left = common(left, RECT { left: corner.x, top: corner.y, right: corner.x + client.right, bottom: corner.y + client.bottom });
    }
    left
}

/// Waits while another program's window is on top of `place`, a notification of Windows' own above
/// all, which would be read as if it were the app's.
pub fn uncovered(place: RECT) {
    let program = |hwnd: HWND| {
        let mut id = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut id)) };
        id
    };
    let covered = |x, y| unsafe {
        let over = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
        program(over) != program(GetForegroundWindow()) && GetWindowLongW(over, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0
    };
    let (right, bottom) = (place.right - 1, place.bottom - 1);
    let points = [
        (place.left, place.top),
        (right, place.top),
        (place.left, bottom),
        (right, bottom),
        (i32::midpoint(place.left, right), i32::midpoint(place.top, bottom)),
    ];
    let _ = wait(Duration::from_secs(20), || (!points.iter().any(|(x, y)| covered(*x, *y))).then_some(()));
}

/// The dialog, or page of a sheet, that `control` is directly in.
pub fn dialog_of(control: HWND) -> HWND {
    unsafe { GetAncestor(control, GA_PARENT) }
}

/// How far down a dialog is scrolled, and how far it can be: `None` for one that does not scroll.
pub fn scrolled(dialog: HWND) -> Option<(i32, i32)> {
    if unsafe { GetWindowLongW(dialog, GWL_STYLE) } as u32 & WS_VSCROLL.0 == 0 {
        return None;
    }
    let mut info = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_ALL, ..Default::default() };
    unsafe { GetScrollInfo(dialog, SB_VERT, &mut info) }.ok()?;
    Some((info.nPos, info.nMax + 1 - info.nPage as i32))
}

/// The drawing of the day beside or over its list, as tall as `hours` are.
pub struct Drawn {
    hwnd: HWND,
}

impl Drawn {
    /// The one in a window, once it has been scrolled to where it opens.
    pub fn of(window: HWND) -> Option<Self> {
        unsafe extern "system" fn visit(hwnd: HWND, found: LPARAM) -> BOOL {
            let mut class = [0_u16; 32];
            let read = usize::try_from(unsafe { GetClassNameW(hwnd, &mut class) }).unwrap_or(0);
            if String::from_utf16_lossy(&class[..read]) == "LumennaTimeline" && unsafe { IsWindowVisible(hwnd) }.as_bool() {
                unsafe { *(found.0 as *mut HWND) = hwnd };
                return false.into();
            }
            true.into()
        }
        let mut found = HWND::default();
        unsafe {
            let _ = EnumChildWindows(Some(window), Some(visit), LPARAM(&raw mut found as isize));
        }
        (!found.is_invalid() && scrolled(found).is_some_and(|(at, _)| at > 0)).then_some(Self { hwnd: found })
    }

    /// Does one thing with the mouse at an hour of the day, in the middle of it.
    pub fn mouse(&self, message: u32, hour: f32) {
        let mut info = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_ALL, ..Default::default() };
        let _ = unsafe { GetScrollInfo(self.hwnd, SB_VERT, &mut info) };
        let y = (hour / 24.0 * (info.nMax + 1) as f32) as i32 - info.nPos;
        let place = place(self.hwnd);
        post(self.hwnd, message, 0, ((y as isize) << 16) | ((place.right - place.left) / 2) as isize);
        std::thread::sleep(Duration::from_millis(50));
    }

    /// Drags from one hour to another.
    pub fn drag(&self, from: f32, to: f32) {
        self.mouse(WM_LBUTTONDOWN, from);
        self.mouse(WM_MOUSEMOVE, f32::midpoint(from, to));
        self.mouse(WM_MOUSEMOVE, to);
    }
}

/// Turns the mouse wheel over a dialog, `notches` towards the person.
pub fn wheel(dialog: HWND, notches: i16) {
    post(dialog, WM_MOUSEWHEEL, usize::from((-120 * notches) as u16) << 16, 0);
    std::thread::sleep(SETTLE);
}

/// Whether `window` holds a web view, shown or not: a window of WebView2's.
pub fn holds_web_view(window: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowExW;
    unsafe { FindWindowExW(Some(window), None, w!("Chrome_WidgetWin_0"), None).is_ok_and(|found| !found.is_invalid()) }
}

/// Waits up to `timeout` for `found` to find something.
pub fn wait<T>(timeout: Duration, mut found: impl FnMut() -> Option<T>) -> Option<T> {
    let until = Instant::now() + timeout;
    loop {
        if let Some(value) = found() {
            return Some(value);
        }
        if Instant::now() > until {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn post(hwnd: HWND, message: u32, wparam: usize, lparam: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd), message, WPARAM(wparam), LPARAM(lparam));
    }
}

fn find_window(matches: impl Fn(HWND, &str, u32) -> bool) -> Option<HWND> {
    struct Search<'a> {
        matches: &'a dyn Fn(HWND, &str, u32) -> bool,
        found: Option<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let search = &mut *(lparam.0 as *mut Search);
            let mut text = [0u16; 512];
            let length = GetWindowTextW(hwnd, &mut text);
            let text = String::from_utf16_lossy(&text[..length.max(0) as usize]);
            let mut process = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            if (search.matches)(hwnd, &text, process) {
                search.found = Some(hwnd);
                return false.into();
            }
            true.into()
        }
    }
    let mut search = Search { matches: &matches, found: None };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM((&raw mut search) as isize));
    }
    search.found
}

fn thread_focus(app: HWND) -> HWND {
    let thread = unsafe { GetWindowThreadProcessId(app, None) };
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetGUIThreadInfo(thread, &mut info);
    }
    info.hwndFocus
}

fn walk(walker: &IUIAutomationTreeWalker, element: &IUIAutomationElement, level: usize, depth: usize, lines: &mut Vec<String>) {
    lines.push(format!("{}{}", "  ".repeat(level), describe(element)));
    if level >= depth {
        return;
    }
    let mut child = unsafe { walker.GetFirstChildElement(element) }.ok();
    while let Some(current) = child {
        walk(walker, &current, level + 1, depth, lines);
        child = unsafe { walker.GetNextSiblingElement(&current) }.ok();
    }
}

fn integer(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<i32> {
    let value: VARIANT = unsafe { element.GetCurrentPropertyValue(property).ok()? };
    let inner = unsafe { &value.Anonymous.Anonymous };
    (inner.vt.0 == 3).then(|| unsafe { inner.Anonymous.lVal })
}

/// One element as a screen reader is given it: control type, name, value, level and
/// position, heading level, states, description and access key.
pub fn describe(element: &IUIAutomationElement) -> String {
    unsafe {
        let kind = element.CurrentControlType().map(|t| control_type(t.0)).unwrap_or("?");
        let name = element.CurrentName().map(|n| n.display().to_string()).unwrap_or_default();
        let mut line = format!("{kind} '{name}'");
        if let Ok(value) = element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            && let Ok(value) = value.CurrentValue()
        {
            line += &format!(" value='{}'", value.display());
        }
        let position = integer(element, UIA_PositionInSetPropertyId).unwrap_or(0);
        if position > 0 {
            let size = integer(element, UIA_SizeOfSetPropertyId).unwrap_or(0);
            let level = integer(element, UIA_LevelPropertyId).unwrap_or(0);
            line += &format!(" [{position} of {size}, level {level}]");
        }
        if let Some(level) = integer(element, UIA_HeadingLevelPropertyId).filter(|level| *level > HeadingLevel_None.0) {
            line += &format!(" heading {}", level - HeadingLevel_None.0);
        }
        if let Ok(toggle) = element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)
            && let Ok(state) = toggle.CurrentToggleState()
        {
            line += match state.0 {
                0 => " unchecked",
                1 => " checked",
                _ => " mixed",
            };
        }
        if let Ok(expand) = element.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
            && let Ok(state) = expand.CurrentExpandCollapseState()
        {
            line += match state.0 {
                0 => " collapsed",
                1 => " expanded",
                _ => "",
            };
        }
        if let Ok(item) = element.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
            && item.CurrentIsSelected().is_ok_and(|s| s.as_bool())
        {
            line += " selected";
        }
        if let Some(live) = integer(element, UIA_LiveSettingPropertyId).filter(|l| *l != 0) {
            line += if live == 1 { " live=polite" } else { " live=assertive" };
        }
        if let Ok(help) = element.CurrentHelpText()
            && !help.is_empty()
        {
            line += &format!(" help='{}'", help.display());
        }
        if let Ok(legacy) = element.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId) {
            // What NVDA and JAWS read where UI Automation has no value of its own.
            if !line.contains(" value='")
                && let Ok(value) = legacy.CurrentValue()
                && !value.is_empty()
            {
                line += &format!(" msaa-value='{}'", value.display());
            }
            if let Ok(description) = legacy.CurrentDescription()
                && !description.is_empty()
            {
                line += &format!(" msaa-description='{}'", description.display());
            }
        }
        if let Ok(key) = element.CurrentAccessKey()
            && !key.is_empty()
        {
            line += &format!(" key={}", key.display());
        }
        if element.CurrentHasKeyboardFocus().is_ok_and(|f| f.as_bool()) {
            line += " FOCUSED";
        }
        if element.CurrentIsOffscreen().is_ok_and(|f| f.as_bool()) {
            line += " offscreen";
        }
        line
    }
}

fn control_type(id: i32) -> &'static str {
    const NAMES: [&str; 39] = [
        "Button", "Calendar", "CheckBox", "ComboBox", "Edit", "Hyperlink", "Image", "ListItem", "List", "Menu",
        "MenuBar", "MenuItem", "ProgressBar", "RadioButton", "ScrollBar", "Slider", "Spinner", "StatusBar", "Tab",
        "TabItem", "Text", "ToolBar", "ToolTip", "Tree", "TreeItem", "Custom", "Group", "Thumb", "DataGrid",
        "DataItem", "Document", "SplitButton", "Window", "Pane", "Header", "HeaderItem", "Table", "TitleBar",
        "Separator",
    ];
    usize::try_from(id - 50000).ok().and_then(|i| NAMES.get(i)).copied().unwrap_or("?")
}

/// A key by name: letters and digits, `f1`–`f12`, `enter`, `esc`, `tab`, `space`, `up`,
/// `down`, `left`, `right`, `home`, `end`, `delete`, `apps`, `pageup`, `pagedown`. A step
/// can also be `text:words`, `cmd:<menu command>`, `context` (a context menu from the
/// keyboard), `focus:Name`, or `select:Name` and `invoke:Name`.
pub fn key(name: &str) -> Option<VIRTUAL_KEY> {
    let lower = name.to_lowercase();
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=12).contains(&n).then(|| VIRTUAL_KEY(VK_F1.0 + n - 1));
    }
    Some(match lower.as_str() {
        "enter" => VK_RETURN,
        "esc" => VK_ESCAPE,
        "tab" => VK_TAB,
        "space" => VK_SPACE,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "home" => VK_HOME,
        "end" => VK_END,
        "delete" => VK_DELETE,
        "apps" => VK_APPS,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        single if single.len() == 1 => VIRTUAL_KEY(u16::from(single.to_ascii_uppercase().as_bytes()[0])),
        _ => return None,
    })
}

/// Presses a key for real: `ctrl+`, `alt+` and `shift+` before a key's name, or `text:`.
fn press(spec: &str) -> Result<(), String> {
    if let Some(text) = spec.strip_prefix("text:") {
        for unit in text.encode_utf16() {
            send(&[unicode(unit, false), unicode(unit, true)]);
        }
        return Ok(());
    }
    let mut parts: Vec<&str> = spec.split('+').collect();
    let name = parts.pop().unwrap_or_default();
    let modifiers: Vec<VIRTUAL_KEY> = parts
        .iter()
        .filter_map(|m| match m.to_lowercase().as_str() {
            "ctrl" => Some(VK_CONTROL),
            "alt" => Some(VK_MENU),
            "shift" => Some(VK_SHIFT),
            _ => None,
        })
        .collect();
    let target = key(name).ok_or_else(|| format!("no key called {name}"))?;
    let mut events: Vec<INPUT> = modifiers.iter().map(|m| keyboard(*m, false)).collect();
    events.push(keyboard(target, false));
    events.push(keyboard(target, true));
    events.extend(modifiers.iter().rev().map(|m| keyboard(*m, true)));
    send(&events);
    Ok(())
}

fn keyboard(key: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: key, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() },
        },
    }
}

fn unicode(unit: u16, up: bool) -> INPUT {
    let flags = if up { KEYEVENTF_UNICODE | KEYEVENTF_KEYUP } else { KEYEVENTF_UNICODE };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wScan: unit, dwFlags: flags, ..Default::default() } } }
}

fn send(events: &[INPUT]) {
    unsafe {
        SendInput(events, size_of::<INPUT>() as i32);
    }
}
