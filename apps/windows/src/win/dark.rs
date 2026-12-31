//! Dark mode, when Windows' app mode is dark (Settings, Personalisation, Colours) — and never
//! under a high-contrast theme, which takes precedence and already works, since every control
//! is stock and draws in system colours.
//!
//! Win32 has no dark mode of its own. What is used:
//!
//! - **Title bars**: `DWMWA_USE_IMMERSIVE_DARK_MODE`, documented.
//! - **Menus**: uxtheme's `SetPreferredAppMode` and `FlushMenuThemes` (ordinals 135 and 136),
//!   undocumented but what Explorer and Notepad use. The menu bar is drawn by the window, when
//!   Windows asks it to (`menu_bar`), in the messages Notepad takes; it is still Windows' menu.
//! - **Trees, lists, fields, combo boxes and push buttons**: the `DarkMode_Explorer` and
//!   `DarkMode_CFD` visual styles, and the colours given through `WM_CTLCOLOR*`.
//! - **Controls with no dark style** (check boxes and group boxes, whose text stays black whatever
//!   colour they are given, a sheet's tabs, a date or time picker, its arrows and its calendar, the
//!   hotkey control) draw themselves light, off the screen, and are shown with their lightness
//!   turned round (`turned_round`): light text on dark, their hues kept.
//! - **A field's example** is drawn again over the theme's, which is 1.9:1.
//!
//! Left light, being Windows' own windows: task dialogs and message boxes.
//!
//! Every pair of colours meets WCAG AA: white on the background is 16:1, on a field 14:1, and
//! disabled text 6.2:1 and 5.4:1.
//!
//! `LUMENNA_DARK` set to 1 or 0 overrides the system's choice, for the tests, which check the
//! app in dark mode without changing the person's own setting. A high-contrast theme still wins.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{COLORREF, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection,
    CreateSolidBrush, DIB_RGB_COLORS, DT_CENTER, DT_HIDEPREFIX, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject,
    DrawTextW, EndPaint, ExcludeClipRect, FillRect, FrameRect, GdiFlush, GetDC, GetStockObject, GetTextExtentPoint32W, GetWindowDC, HBRUSH, HDC, HGDIOBJ, PAINTSTRUCT,
    RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RedrawWindow, ReleaseDC, SRCCOPY, SelectObject, SetBkColor, SetBkMode,
    SetTextColor, TRANSPARENT, WHITE_BRUSH,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, DTM_GETMONTHCAL, EM_GETCUEBANNER, EM_GETRECT, ODS_DISABLED, ODS_GRAYED, ODS_HOTLIGHT, ODS_INACTIVE, ODS_NOACCEL,
    ODS_SELECTED, SetWindowTheme, TVM_SETBKCOLOR, TVM_SETLINECOLOR, TVM_SETTEXTCOLOR,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_SETCHECK, BM_SETSTATE, BS_GROUPBOX, BS_TYPEMASK, ES_MULTILINE, EnumChildWindows, GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetMenuBarInfo, GetMenuStringW,
    GetWindowLongW, GetWindowRect, GetWindowTextLengthW, HMENU, MENUBARINFO, MF_BYPOSITION, OBJID_MENU, PRF_CLIENT, PRF_ERASEBKGND,
    SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW, WM_CTLCOLORBTN, WM_CTLCOLORDLG,
    WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_ERASEBKGND, WM_GETFONT, WM_KILLFOCUS, WM_NCPAINT, WM_PAINT,
    WM_PRINTCLIENT, WM_ENABLE, WM_SETFOCUS, WM_SETTEXT, WM_UPDATEUISTATE, WS_EX_CLIENTEDGE, WS_VSCROLL,
};
use windows::core::{PCSTR, PCWSTR, w};

use super::controls;

/// The window and dialog background.
const BACKGROUND: COLORREF = rgb(0x20, 0x20, 0x20);
/// A field's background, a step lighter.
const FIELD: COLORREF = rgb(0x2B, 0x2B, 0x2B);
const TEXT: COLORREF = rgb(0xFF, 0xFF, 0xFF);
/// Disabled text.
const QUIET: COLORREF = rgb(0xA0, 0xA0, 0xA0);
/// A tree's lines, which are not text.
const LINES: COLORREF = rgb(0x80, 0x80, 0x80);
/// A field's border: 4.8:1 on the background and 4.2:1 on the field, where the theme's own
/// is 1.4:1 and a field could not be told from the window around it.
const BORDER: COLORREF = rgb(0x8B, 0x8B, 0x8B);

/// Behind the menu bar's item open or pointed at: white on it is 10:1.
const CHOSEN: COLORREF = rgb(0x40, 0x40, 0x40);

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

static ON: AtomicBool = AtomicBool::new(false);

/// Whether the app is drawn dark now.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Whether a high-contrast theme is on, whose system colours rule.
pub fn high_contrast() -> bool {
    let mut contrast = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&raw mut contrast).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// Whether Windows wants dark apps: `AppsUseLightTheme` is 0.
fn system_dark() -> bool {
    let mut value = 1u32;
    let mut size = size_of::<u32>() as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && value == 0
}

fn wanted() -> bool {
    if high_contrast() {
        return false;
    }
    match std::env::var("LUMENNA_DARK").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => system_dark(),
    }
}

/// Reads the system's choice again, and sets menus to it: whether it is dark now.
pub fn refresh() -> bool {
    let dark = wanted();
    ON.store(dark, Ordering::Relaxed);
    app_mode(dark);
    dark
}

/// Menus, through uxtheme's undocumented `SetPreferredAppMode`: force dark, or force light.
fn app_mode(dark: bool) {
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemes = unsafe extern "system" fn();
    unsafe {
        // Loaded once: this is asked again whenever a setting of Windows' changes, by each window.
        static UXTHEME: std::sync::OnceLock<Option<isize>> = std::sync::OnceLock::new();
        let Some(uxtheme) = *UXTHEME.get_or_init(|| LoadLibraryW(w!("uxtheme.dll")).ok().map(|library| library.0 as isize)) else { return };
        let uxtheme = HMODULE(uxtheme as _);
        let set = GetProcAddress(uxtheme, PCSTR(135 as *const u8));
        let flush = GetProcAddress(uxtheme, PCSTR(136 as *const u8));
        if let (Some(set), Some(flush)) = (set, flush) {
            let set: SetPreferredAppMode = std::mem::transmute(set);
            let flush: FlushMenuThemes = std::mem::transmute(flush);
            // ForceDark is 2, ForceLight 3.
            set(if dark { 2 } else { 3 });
            flush();
        }
    }
}

/// A top-level window or dialog: its title bar, and every control in it.
pub fn window(hwnd: HWND) {
    let dark = i32::from(on());
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), size_of::<i32>() as u32);
    }
    controls_in(hwnd);
}

/// Every control under `parent`, themed for the mode, then everything redrawn.
pub fn controls_in(parent: HWND) {
    unsafe extern "system" fn visit(hwnd: HWND, _: LPARAM) -> windows::core::BOOL {
        control(hwnd);
        true.into()
    }
    unsafe {
        if GetWindowLongW(parent, GWL_STYLE) as u32 & WS_VSCROLL.0 != 0 {
            scroll_bar(parent);
        }
        let _ = EnumChildWindows(Some(parent), Some(visit), LPARAM(0));
        let _ = RedrawWindow(Some(parent), None, None, RDW_ERASE | RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN);
    }
}

/// A dialog's own scroll bar, in the mode's colours.
pub fn scroll_bar(hwnd: HWND) {
    unsafe {
        let _ = SetWindowTheme(hwnd, if on() { w!("DarkMode_Explorer") } else { PCWSTR::null() }, PCWSTR::null());
    }
}

fn control(hwnd: HWND) {
    let class = controls::class(hwnd);
    let dark = on();
    // `None` restores the class's own theme.
    let theme = |theme: Option<PCWSTR>, list: Option<PCWSTR>| unsafe {
        let _ = SetWindowTheme(hwnd, theme.unwrap_or(PCWSTR::null()), list.unwrap_or(PCWSTR::null()));
    };
    match class.as_str() {
        "SysTreeView32" => {
            // Light, the tree keeps the Explorer style it was made with (`tree.rs`).
            theme(Some(if dark { w!("DarkMode_Explorer") } else { w!("Explorer") }), None);
            let colour = |message, value: COLORREF| {
                controls::send(hwnd, message, 0, if dark { value.0 as isize } else { -1 });
            };
            colour(TVM_SETBKCOLOR, BACKGROUND);
            colour(TVM_SETTEXTCOLOR, TEXT);
            colour(TVM_SETLINECOLOR, LINES);
        }
        "Edit" => {
            // A multi-line field's scroll bar is dark only in the Explorer style.
            let multiline = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & ES_MULTILINE as u32 != 0;
            theme(dark.then(|| if multiline { w!("DarkMode_Explorer") } else { w!("DarkMode_CFD") }), None);
            unsafe {
                if dark {
                    let _ = SetWindowSubclass(hwnd, Some(field_border), 2, 0);
                } else {
                    let _ = RemoveWindowSubclass(hwnd, Some(field_border), 2);
                }
                let _ = RedrawWindow(Some(hwnd), None, None, RDW_FRAME | RDW_INVALIDATE);
            }
        }
        "ComboBox" => theme(dark.then(|| w!("DarkMode_CFD")), None),
        "ListBox" => theme(dark.then(|| w!("DarkMode_Explorer")), None),
        "Button" => {
            let kind = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & BS_TYPEMASK as u32;
            // Check boxes, radio buttons, three-state boxes and group boxes: styles 2 to 7,
            // and 9 for an automatic radio button. 0 and 1 are push buttons.
            if matches!(kind, 2..=7 | 9) {
                turn(hwnd, dark, BACKGROUND);
            } else {
                theme(dark.then(|| w!("DarkMode_Explorer")), None);
            }
        }
        "SysTabControl32" => turn(hwnd, dark, BACKGROUND),
        // The details pane, where it scrolls.
        "LumennaPane" if unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & WS_VSCROLL.0 != 0 => scroll_bar(hwnd),
        "SysDateTimePick32" | "msctls_updown32" | "SysMonthCal32" | "msctls_hotkey32" => turn(hwnd, dark, FIELD),
        _ => {}
    }
}

/// Has a control shown with its lightness turned round while `dark`, white becoming `lowest`.
fn turn(hwnd: HWND, dark: bool, lowest: COLORREF) {
    unsafe {
        if dark {
            let _ = SetWindowSubclass(hwnd, Some(turned_round), 3, (lowest.0 & 0xFF) as usize);
        } else {
            let _ = RemoveWindowSubclass(hwnd, Some(turned_round), 3);
        }
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_FRAME | RDW_INVALIDATE);
    }
}

thread_local! {
    /// A control is drawing itself light, to be turned round: whatever it asks is behind it is
    /// white, which turns into exactly the dark background.
    static DRAWING_LIGHT: Cell<bool> = const { Cell::new(false) };
}

/// A pixel with its lightness turned round and its hue kept, black becoming white and white
/// `lowest`, the grey of a dark background.
fn turn_round([blue, green, red]: [u8; 3], lowest: u8) -> [u8; 3] {
    let (least, most) = (blue.min(green).min(red), blue.max(green).max(red));
    [blue, green, red].map(|part| {
        let turned = u32::from(part) + 255 - u32::from(least) - u32::from(most);
        (u32::from(lowest) + turned * (255 - u32::from(lowest)) / 255) as u8
    })
}

/// Shows a control Windows has no dark style for as it draws itself, its lightness turned round.
/// The control is the stock one still, to the keyboard and to a screen reader.
unsafe extern "system" fn turned_round(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, lowest: usize) -> LRESULT {
    unsafe {
        match message {
            // All of it is drawn at once, below.
            WM_ERASEBKGND if on() => LRESULT(1),
            WM_PAINT if on() => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut paint);
                let mut area = RECT::default();
                let _ = GetClientRect(hwnd, &mut area);
                let (width, height) = (area.right, area.bottom);
                let header = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        biHeight: -height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let memory = CreateCompatibleDC(Some(dc));
                if let Ok(bitmap) = CreateDIBSection(Some(dc), &header, DIB_RGB_COLORS, &mut bits, None, 0) {
                    let old = SelectObject(memory, bitmap.into());
                    FillRect(memory, &area, white());
                    DRAWING_LIGHT.set(true);
                    DefSubclassProc(hwnd, WM_PRINTCLIENT, WPARAM(memory.0 as usize), LPARAM((PRF_CLIENT | PRF_ERASEBKGND) as isize));
                    DRAWING_LIGHT.set(false);
                    let _ = GdiFlush();
                    let pixels = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), (width * height).max(0) as usize);
                    for pixel in pixels {
                        let [blue, green, red] = turn_round([pixel[0], pixel[1], pixel[2]], lowest as u8);
                        *pixel = [blue, green, red, pixel[3]];
                    }
                    if group_box(hwnd) {
                        // Its frame and its name alone: what it frames is drawn by itself.
                        let mut size = SIZE::default();
                        let font = SelectObject(memory, HGDIOBJ(controls::send(hwnd, WM_GETFONT, 0, 0) as _));
                        let _ = GetTextExtentPoint32W(memory, &[u16::from(b'X')], &mut size);
                        SelectObject(memory, font);
                        ExcludeClipRect(dc, FRAME, size.cy, width - FRAME, height - FRAME);
                    }
                    let _ = BitBlt(dc, 0, 0, width, height, Some(memory), 0, 0, SRCCOPY);
                    SelectObject(memory, old);
                    let _ = DeleteObject(bitmap.into());
                }
                let _ = DeleteDC(memory);
                let _ = EndPaint(hwnd, &paint);
                LRESULT(0)
            }
            // A button draws these at once, and light, without waiting to be asked to paint.
            BM_SETCHECK | BM_SETSTATE | WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE | WM_SETTEXT | WM_UPDATEUISTATE if on() => {
                let result = DefSubclassProc(hwnd, message, wparam, lparam);
                let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE);
                result
            }
            _ => DefSubclassProc(hwnd, message, wparam, lparam),
        }
    }
}

/// The most a group box's frame is thick, in pixels.
const FRAME: i32 = 3;

fn group_box(hwnd: HWND) -> bool {
    controls::class(hwnd) == "Button" && unsafe { GetWindowLongW(hwnd, GWL_STYLE) } & BS_TYPEMASK == BS_GROUPBOX
}

fn white() -> HBRUSH {
    HBRUSH(unsafe { GetStockObject(WHITE_BRUSH) }.0)
}

/// Draws the menu bar while dark, when Windows asks the window to: the whole bar, then each item.
/// Undocumented messages, which every Windows with a dark Notepad sends; one that did not would
/// leave the bar light.
pub fn menu_bar(hwnd: HWND, message: u32, lparam: LPARAM) -> Option<LRESULT> {
    /// Which menu bar, and where to draw it.
    #[repr(C)]
    struct Bar {
        menu: HMENU,
        dc: HDC,
        flags: u32,
    }
    /// One item: what an owner-drawn item is given, then the bar and its place in it.
    #[repr(C)]
    struct BarItem {
        item: DRAWITEMSTRUCT,
        bar: Bar,
        position: i32,
    }
    const DRAW_BAR: u32 = 0x0091;
    const DRAW_ITEM: u32 = 0x0092;

    if !on() {
        return None;
    }
    unsafe {
        match message {
            DRAW_BAR => {
                let bar = &*(lparam.0 as *const Bar);
                let mut info = MENUBARINFO { cbSize: size_of::<MENUBARINFO>() as u32, ..Default::default() };
                GetMenuBarInfo(hwnd, OBJID_MENU, 0, &mut info).ok()?;
                let mut window = RECT::default();
                let _ = GetWindowRect(hwnd, &mut window);
                let place = info.rcBar;
                let place = RECT {
                    left: place.left - window.left,
                    top: place.top - window.top,
                    right: place.right - window.left,
                    bottom: place.bottom - window.top,
                };
                FillRect(bar.dc, &place, HBRUSH(brushes().0 as _));
            }
            DRAW_ITEM => {
                let drawn = &*(lparam.0 as *const BarItem);
                let state = drawn.item.itemState.0;
                let mut text = [0u16; 128];
                let length = GetMenuStringW(drawn.bar.menu, drawn.position as u32, Some(&mut text), MF_BYPOSITION).max(0) as usize;
                let mut place = drawn.item.rcItem;
                let dc = drawn.bar.dc;
                let chosen = state & (ODS_HOTLIGHT.0 | ODS_SELECTED.0) != 0;
                let back = CreateSolidBrush(if chosen { CHOSEN } else { BACKGROUND });
                FillRect(dc, &place, back);
                let _ = DeleteObject(back.into());
                if chosen {
                    // The lighter grey alone is 1.6:1 on the bar.
                    let edge = CreateSolidBrush(BORDER);
                    FrameRect(dc, &place, edge);
                    let _ = DeleteObject(edge.into());
                }
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, if state & (ODS_INACTIVE.0 | ODS_GRAYED.0 | ODS_DISABLED.0) != 0 { QUIET } else { TEXT });
                let hidden = if state & ODS_NOACCEL.0 != 0 { DT_HIDEPREFIX } else { Default::default() };
                DrawTextW(dc, &mut text[..length], &mut place, DT_CENTER | DT_VCENTER | DT_SINGLELINE | hidden);
            }
            _ => return None,
        }
    }
    Some(LRESULT(1))
}

/// Draws over the light line Windows leaves under the menu bar, after it draws the frame.
pub fn under_menu_bar(hwnd: HWND) {
    if !on() {
        return;
    }
    unsafe {
        let mut window = RECT::default();
        let mut corner = POINT::default();
        let mut client = RECT::default();
        let _ = GetWindowRect(hwnd, &mut window);
        let _ = GetClientRect(hwnd, &mut client);
        let _ = ClientToScreen(hwnd, &mut corner);
        let (left, top) = (corner.x - window.left, corner.y - window.top);
        let dc = GetWindowDC(Some(hwnd));
        FillRect(dc, &RECT { left, top: top - 1, right: left + client.right, bottom: top }, HBRUSH(brushes().0 as _));
        ReleaseDC(Some(hwnd), dc);
    }
}

fn brushes() -> &'static (isize, isize) {
    static BRUSHES: OnceLock<(isize, isize)> = OnceLock::new();
    BRUSHES.get_or_init(|| unsafe { (CreateSolidBrush(BACKGROUND).0 as isize, CreateSolidBrush(FIELD).0 as isize) })
}

/// A field's background and text, while dark: for a list that draws its own items.
pub fn field() -> Option<(COLORREF, COLORREF)> {
    on().then_some((FIELD, TEXT))
}

/// Text and disabled text on the window's background, while dark.
pub fn text() -> Option<(COLORREF, COLORREF)> {
    on().then_some((TEXT, QUIET))
}

/// A picker's calendar, made as it opens: drawn as the picker is.
pub fn calendar(picker: HWND) {
    control(HWND(controls::send(picker, DTM_GETMONTHCAL, 0, 0) as _));
}

/// The window background brush, while dark.
pub fn background() -> Option<HBRUSH> {
    on().then(|| HBRUSH(brushes().0 as _))
}

/// Colours for a control asking through `WM_CTLCOLOR*`, while dark: the brush to answer with.
pub fn colour(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if !on() {
        return None;
    }
    let dc = HDC(wparam.0 as _);
    if DRAWING_LIGHT.get() {
        unsafe {
            SetBkColor(dc, rgb(0xFF, 0xFF, 0xFF));
        }
        return Some(LRESULT(white().0 as isize));
    }
    let control = HWND(lparam.0 as _);
    let enabled = unsafe { IsWindowEnabled(control) }.as_bool();
    let (back, brush) = match message {
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => (FIELD, brushes().1),
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORDLG => (BACKGROUND, brushes().0),
        _ => return None,
    };
    unsafe {
        SetTextColor(dc, if enabled { TEXT } else { QUIET });
        SetBkColor(dc, back);
    }
    Some(LRESULT(brush))
}

/// Paints a window's background dark, answering `WM_ERASEBKGND`, while dark.
pub fn erase(hwnd: HWND, wparam: WPARAM) -> Option<LRESULT> {
    let brush = background().map(|dark| if DRAWING_LIGHT.get() { white() } else { dark })?;
    let mut area = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut area);
        FillRect(HDC(wparam.0 as _), &area, brush);
    }
    Some(LRESULT(1))
}

/// Answers a control's colours or the background for a window whose own procedure would
/// not: a property sheet's frame, subclassed when the sheet starts.
pub unsafe extern "system" fn sheet_colours(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let answered = match message {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORDLG | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            colour(message, wparam, lparam)
        }
        WM_ERASEBKGND => erase(hwnd, wparam),
        _ => None,
    };
    answered.unwrap_or_else(|| unsafe { DefSubclassProc(hwnd, message, wparam, lparam) })
}

/// Draws a field's example again, over the theme's own, which is too faint to read: shown while
/// it is empty and has no focus.
unsafe fn example(edit: HWND) {
    let mut text = [0u16; 256];
    let given = controls::send(edit, EM_GETCUEBANNER, text.as_mut_ptr() as usize, text.len() as isize) != 0;
    let length = text.iter().position(|unit| *unit == 0).unwrap_or(text.len());
    if !given || length == 0 || controls::focused() == edit || unsafe { GetWindowTextLengthW(edit) } > 0 {
        return;
    }
    let mut place = RECT::default();
    controls::send(edit, EM_GETRECT, 0, &raw mut place as isize);
    unsafe {
        let dc = GetDC(Some(edit));
        let old = SelectObject(dc, HGDIOBJ(controls::send(edit, WM_GETFONT, 0, 0) as _));
        FillRect(dc, &place, HBRUSH(brushes().1 as _));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, QUIET);
        DrawTextW(dc, &mut text[..length], &mut place, DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, old);
        ReleaseDC(Some(edit), dc);
    }
}

/// Draws a field's border over the theme's, while dark: white when it has focus, so focus
/// shows, and otherwise light grey. Its example too.
unsafe extern "system" fn field_border(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    match message {
        WM_NCPAINT if on() => unsafe {
            let mut place = RECT::default();
            let _ = GetWindowRect(hwnd, &mut place);
            let edge = RECT { left: 0, top: 0, right: place.right - place.left, bottom: place.bottom - place.top };
            let dc = GetWindowDC(Some(hwnd));
            // A client edge is two pixels, whose inner one the theme draws as it likes: white
            // around a multi-line field, as if it had focus. Focus thickens the border to both.
            let focused = GetFocus() == hwnd;
            let outer = CreateSolidBrush(if focused { TEXT } else { BORDER });
            FrameRect(dc, &edge, outer);
            let extended = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if extended & WS_EX_CLIENTEDGE.0 != 0 {
                let inner = CreateSolidBrush(if focused { TEXT } else { FIELD });
                let inside = RECT { left: 1, top: 1, right: edge.right - 1, bottom: edge.bottom - 1 };
                FrameRect(dc, &inside, inner);
                let _ = DeleteObject(inner.into());
            }
            let _ = DeleteObject(outer.into());
            ReleaseDC(Some(hwnd), dc);
        },
        WM_PAINT if on() => unsafe { example(hwnd) },
        // Focus changes the border's colour.
        WM_SETFOCUS | WM_KILLFOCUS => unsafe {
            let _ = RedrawWindow(Some(hwnd), None, None, RDW_FRAME | RDW_INVALIDATE);
        },
        _ => {}
    }
    result
}

#[cfg(test)]
mod tests {
    use super::turn_round;

    #[test]
    fn a_colour_turned_round_swaps_light_and_dark_and_keeps_its_hue() {
        assert_eq!(turn_round([0, 0, 0], 0x2B), [255, 255, 255]);
        assert_eq!(turn_round([255, 255, 255], 0x2B), [0x2B, 0x2B, 0x2B]);
        // Windows' selection blue stays the bluest of a blue, and gets lighter under text now black.
        let [blue, green, red] = turn_round([215, 120, 0], 0);
        assert!(blue > green && green > red, "{blue} {green} {red}");
        assert_eq!([blue, green, red], [255, 160, 40]);
    }
}
