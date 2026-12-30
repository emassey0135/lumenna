//! Modal dialogs and property sheets from templates built in memory.
//!
//! The dialog manager is Windows' own: Tab and Shift-Tab, Enter for the default button,
//! Escape to cancel, Alt and a mnemonic to reach a field, and a static label naming the field
//! after it — all of which screen readers have handled for thirty years. Building the
//! template here rather than in a `.rc` file keeps the app free of a resource compiler, and
//! keeps each dialog's layout beside the code that runs it.

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Controls::{
    PROPSHEETHEADERW_V2, PROPSHEETHEADERW_V2_1, PROPSHEETHEADERW_V2_2, PROPSHEETPAGEW, PROPSHEETPAGEW_0, PSCB_INITIALIZED,
    PSH_NOAPPLYNOW, PSH_NOCONTEXTHELP, PSH_PROPSHEETPAGE, PSH_USECALLBACK, PSP_DLGINDIRECT, PropertySheetW,
    DTN_DROPDOWN, NMHDR, TCIF_TEXT, TCITEMW, TCM_ADJUSTRECT, TCM_INSERTITEMW, TCS_MULTILINE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DLGTEMPLATE, DS_CENTER, DS_MODALFRAME, DS_SETFONT, DWLP_MSGRESULT, DialogBoxIndirectParamW, EndDialog,
    GWLP_USERDATA, GetDlgItem, GetWindowLongPtrW, IDCANCEL, IDOK, SetWindowLongPtrW,
    WINDOW_LONG_PTR_INDEX, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX,
    WM_CTLCOLORSTATIC, WM_ERASEBKGND, WM_INITDIALOG, WM_VKEYTOITEM, WS_CAPTION, WS_CHILD, WS_DISABLED, WS_POPUP, WS_SYSMENU,
    WS_VISIBLE, DestroyWindow, MapDialogRect, SM_CXVSCROLL, WM_NOTIFY, WM_SETFONT, WS_VSCROLL,
};

use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use super::{controls, dark, font, scroll};

/// The stock classes a dialog item can be.
#[derive(Clone, Copy)]
pub enum Class {
    Button = 0x80,
    Edit = 0x81,
    Static = 0x82,
    ListBox = 0x83,
    ComboBox = 0x85,
}

/// A dialog template: the dialog, then its items in tab order. Sizes are dialog units, which
/// scale with the dialog's font.
pub struct Template {
    words: Vec<u16>,
    count: u16,
    /// Where the font's size sits, set when the template is fitted to the screen.
    font_at: usize,
    face: String,
    points: u16,
    title: String,
    /// Each item, in order.
    items: Vec<Item>,
    /// Where the bottom row starts, which stays put when what is above it scrolls: the first of
    /// OK and Cancel, unless told (`footer`).
    footer: Option<i16>,
}

/// An item of a template, as fitting it to the screen needs it.
#[derive(Clone, Copy)]
struct Item {
    /// Where its place sits in the template: left, top, width, height.
    at: usize,
    id: u16,
    top: i16,
    height: i16,
    /// It scrolls what it holds, so it can be made shorter.
    scrolls: bool,
}

impl Item {
    fn bottom(&self) -> i16 {
        self.top + self.height
    }
}

/// The least a list or a text that scrolls is shortened to, and the least of a dialog that is
/// shown of what scrolls, in dialog units: some four lines, and six.
const LEAST_LIST: i16 = 40;
const LEAST_VIEW: i16 = 60;
/// What is left under the last control above the bottom row.
const MARGIN: i16 = 4;
/// A drop-down's own height: its template's is its list's too.
const DROP_DOWN: i16 = 14;

/// Where the item count sits in the header, to be filled in last.
const COUNT_AT: usize = 4;
/// Where the width and height sit, after the count and the position.
const SIZE_AT: usize = 7;
/// What a property sheet adds around a page besides its tabs, in dialog units: its margins, and
/// the row of buttons.
const SHEET_AROUND: (i16, i16) = (14, 42);

impl Template {
    fn empty() -> Self {
        Self { words: Vec::new(), count: 0, font_at: 0, face: String::new(), points: 0, title: String::new(), items: Vec::new(), footer: None }
    }

    pub fn new(title: &str, width: i16, height: i16) -> Self {
        let mut template = Self::empty();
        let style = WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0 | (DS_MODALFRAME | DS_SETFONT | DS_CENTER) as u32;
        template.dword(style);
        template.dword(0);
        template.words.push(0); // the item count
        for value in [0, 0, width, height] {
            template.words.push(value as u16);
        }
        template.words.push(0); // no menu
        template.words.push(0); // the standard dialog class
        template.string(title);
        title.clone_into(&mut template.title);
        template.font();
        template
    }

    /// A page of a property sheet: a child the sheet places, titled on its tab.
    pub fn page(title: &str, width: i16, height: i16) -> Self {
        let mut template = Self::empty();
        template.dword(WS_CHILD.0 | WS_DISABLED.0 | WS_CAPTION.0 | DS_SETFONT as u32);
        template.dword(0);
        template.words.push(0);
        for value in [0, 0, width, height] {
            template.words.push(value as u16);
        }
        template.words.push(0);
        template.words.push(0);
        template.string(title);
        title.clone_into(&mut template.title);
        template.font();
        template
    }

    /// The system's message font, so a dialog grows with Text size as well as DPI, and its
    /// layout, in dialog units, grows with it.
    fn font(&mut self) {
        let font = font::dialog_font();
        self.font_at = self.words.len();
        self.words.push(font.points);
        self.string(&font.face);
        self.face = font.face;
        self.points = font.points;
    }

    /// Has the bottom row start at `top`, for one with a status line above its buttons.
    pub fn footer(mut self, top: i16) -> Self {
        self.footer = Some(top);
        self
    }

    /// Has what is above the bottom row end at `y`: the item `id`, with which that row starts, goes
    /// down with the page's end where it would lie over it.
    pub fn ending(mut self, id: u16, y: i16) -> Self {
        let row = self.bottom_row();
        let by = (y + MARGIN - row).max(0);
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item.top += by;
            self.words[item.at + 1] = item.top as u16;
        }
        self.footer = Some(row + by);
        self.words[SIZE_AT + 1] += by as u16;
        self
    }

    /// Made `height` tall, where it is not yet: its bottom row stays at the bottom.
    fn stretched(mut self, height: i16) -> Self {
        let by = height - self.size().1;
        if by <= 0 {
            return self;
        }
        let row = self.bottom_row();
        for item in self.items.iter_mut().filter(|item| item.top >= row) {
            item.top += by;
            self.words[item.at + 1] = item.top as u16;
        }
        self.footer = Some(row + by);
        self.words[SIZE_AT + 1] = height as u16;
        self
    }

    fn size(&self) -> (i16, i16) {
        (self.words[SIZE_AT] as i16, self.words[SIZE_AT + 1] as i16)
    }

    /// Where the bottom row starts: the dialog's end, for one without.
    fn bottom_row(&self) -> i16 {
        let buttons = || self.items.iter().filter(|item| [IDOK.0, IDCANCEL.0].contains(&i32::from(item.id))).map(|item| item.top).min();
        self.footer.or_else(buttons).unwrap_or(self.size().1)
    }

    /// The least height this can be given, in dialog units: its blank space gone, its lists short,
    /// and a little of the rest in view.
    fn least(&self) -> i16 {
        let (_, height) = self.size();
        let (shortest, _) = self.shortened(i16::MIN);
        let row = height - self.bottom_row();
        let content = shortest.iter().filter(|item| item.top < self.bottom_row()).map(Item::bottom).max().unwrap_or(0) + MARGIN;
        (row + content.min(LEAST_VIEW)).min(height)
    }

    /// The items as they are placed in `height` dialog units, and whether what is above the bottom
    /// row has to scroll. In order: blank space above the bottom row goes; then lists and texts
    /// that scroll what they hold are made shorter; and what is over is scrolled.
    fn shortened(&self, height: i16) -> (Vec<Item>, bool) {
        let mut items = self.items.clone();
        let row = self.bottom_row();
        let full = self.size().1;
        let mut over = i32::from(full) - i32::from(height);
        if over <= 0 {
            return (items, false);
        }
        let above: Vec<usize> = (0..items.len()).filter(|&index| self.items[index].top < row).collect();
        let content = above.iter().map(|&index| items[index].bottom()).max().unwrap_or(0) + MARGIN;
        over -= i32::from((row - content).max(0));
        let mut lists: Vec<usize> = above.iter().copied().filter(|&index| self.gives_way(index)).collect();
        lists.sort_by_key(|&index| std::cmp::Reverse(items[index].height));
        for list in lists {
            let by = over.clamp(0, i32::from((items[list].height - LEAST_LIST).max(0))) as i16;
            let bottom = items[list].bottom();
            items[list].height -= by;
            for &index in &above {
                if items[index].top >= bottom {
                    items[index].top -= by;
                }
            }
            over -= i32::from(by);
        }
        // The bottom row, at the bottom of what there is.
        let up = (i32::from(full) - i32::from(height)).min(i32::from(row)) as i16;
        for (item, was) in items.iter_mut().zip(&self.items) {
            if was.top >= row {
                item.top = was.top - up;
            }
        }
        (items, over > 0)
    }

    /// Whether an item can be made shorter: it scrolls what it holds, and has its rows to itself,
    /// so that what is below it can all move up. What lies over its top, shown in its place, may
    /// stay.
    fn gives_way(&self, index: usize) -> bool {
        let list = self.items[index];
        let apart = |item: &Item| item.bottom() <= list.top || item.top >= list.bottom();
        let over_its_top = |item: &Item| item.top >= list.top && item.bottom() <= list.top + LEAST_LIST;
        list.scrolls && self.items.iter().enumerate().all(|(other, item)| other == index || apart(item) || over_its_top(item))
    }

    /// The template for `Fit`, and which of its items are its bottom row.
    fn fitted(&self, fit: &Fit) -> (Vec<u32>, Bottom) {
        let (width, full) = self.size();
        let height = full.min(fit.height);
        let (items, _) = self.shortened(height);
        let mut words = self.words.clone();
        words[SIZE_AT] = (width + fit.bar) as u16;
        words[SIZE_AT + 1] = height as u16;
        for item in &items {
            words[item.at + 1] = item.top as u16;
            // A drop-down keeps its list's height.
            if item.scrolls {
                words[item.at + 3] = item.height as u16;
            }
        }
        let row = self.bottom_row();
        let bottom = self.items.iter().enumerate().filter(|(_, item)| item.top >= row).map(|(index, _)| index).collect();
        (self.build(words, fit.points), Bottom(bottom))
    }

    /// Adds an item. `style` gets `WS_CHILD | WS_VISIBLE` added.
    #[allow(clippy::too_many_arguments)]
    pub fn item(mut self, class: Class, text: &str, id: u16, style: u32, x: i16, y: i16, width: i16, height: i16) -> Self {
        let scrolls = matches!(class, Class::ListBox | Class::Edit) && style & WS_VSCROLL.0 != 0;
        let own = if matches!(class, Class::ComboBox) { height.min(DROP_DOWN) } else { height };
        self.start_item(style, [x, y, width, height], id);
        self.items.push(Item { at: self.words.len() - 5, id, top: y, height: own, scrolls });
        self.words.push(0xFFFF);
        self.words.push(class as u16);
        self.end_item(text);
        self
    }

    /// Adds an item of a class named rather than one of the stock six, such as the hotkey
    /// control.
    #[allow(clippy::too_many_arguments)]
    pub fn named(mut self, class: &str, text: &str, id: u16, style: u32, x: i16, y: i16, width: i16, height: i16) -> Self {
        self.start_item(style, [x, y, width, height], id);
        self.items.push(Item { at: self.words.len() - 5, id, top: y, height, scrolls: class == "SysTreeView32" });
        self.string(class);
        self.end_item(text);
        self
    }

    fn start_item(&mut self, style: u32, place: [i16; 4], id: u16) {
        if self.words.len() % 2 == 1 {
            self.words.push(0); // each item starts on a four-byte boundary
        }
        self.dword(WS_CHILD.0 | WS_VISIBLE.0 | style);
        self.dword(0);
        for value in place {
            self.words.push(value as u16);
        }
        self.words.push(id);
    }

    fn end_item(&mut self, text: &str) {
        self.string(text);
        self.words.push(0); // no creation data
        self.count += 1;
    }

    /// Sets the dialog's size, for one whose height depends on which items it has.
    pub fn resize(mut self, width: i16, height: i16) -> Self {
        self.words[SIZE_AT] = width as u16;
        self.words[SIZE_AT + 1] = height as u16;
        self
    }

    fn dword(&mut self, value: u32) {
        self.words.push((value & 0xFFFF) as u16);
        self.words.push((value >> 16) as u16);
    }

    fn string(&mut self, text: &str) {
        self.words.extend(text.encode_utf16());
        self.words.push(0);
    }

    /// `words`, this template's, written in a font of `points`, four-byte aligned as
    /// `DialogBoxIndirectParamW` requires.
    fn build(&self, mut words: Vec<u16>, points: u16) -> Vec<u32> {
        words[COUNT_AT] = self.count;
        words[self.font_at] = points;
        if words.len() % 2 == 1 {
            words.push(0);
        }
        words.chunks(2).map(|pair| u32::from(pair[0]) | (u32::from(pair[1]) << 16)).collect()
    }
}

/// How a dialog, or every page of a sheet, is fitted to the screen.
struct Fit {
    points: u16,
    /// The most height there is for it, in dialog units.
    height: i16,
    /// The room its scroll bar takes, where it needs one.
    bar: i16,
}

/// Which items, in order, are a dialog's bottom row.
struct Bottom(Vec<usize>);

impl Fit {
    /// The largest text, up to the system's, at which each of `templates` fits the screen of
    /// `owner`, at its shortest: width alone decides, but on the shortest of screens. `around` is
    /// what is around them besides a frame, in pixels, for a size and its base units.
    fn of(templates: &[Template], owner: Option<HWND>, around: impl Fn(u16, (i32, i32)) -> (i32, i32)) -> Self {
        let (dpi, area) = font::screen(owner);
        let face = templates.first().map(|template| template.face.clone()).unwrap_or_default();
        let wanted = templates.first().map_or(9, |template| template.points);
        let bar = unsafe { GetSystemMetricsForDpi(SM_CXVSCROLL, dpi) };
        // The frame and caption, generously, at this DPI, and what is around a page.
        let room = |points: u16, units: (i32, i32)| {
            let around = around(points, units);
            (
                area.right - area.left - dpi as i32 * 40 / 96 - around.0,
                (area.bottom - area.top - dpi as i32 * 70 / 96 - around.1) * 8 / units.1.max(1),
            )
        };
        let wide = |units: (i32, i32)| bar * 4 / units.0.max(1) + 1;
        let tall = |height: i32| templates.iter().any(|template| i32::from(template.size().1) > height);
        let points = font::largest(&face, wanted, dpi, |points, units| {
            let (width, height) = room(points, units);
            let bar = if tall(height) { wide(units) } else { 0 };
            templates.iter().all(|template| {
                (i32::from(template.size().0) + bar) * units.0 / 4 <= width && i32::from(template.least()) <= height
            })
        });
        let units = font::base_units(&face, points, dpi);
        let (_, height) = room(points, units);
        let height = height.clamp(1, i32::from(i16::MAX)) as i16;
        let scrolls = templates.iter().any(|template| template.shortened(template.size().1.min(height)).1);
        Self { points, height, bar: if scrolls { wide(units) as i16 } else { 0 } }
    }
}

/// How tall a sheet's tabs are, titled `titles`, over pages `width` pixels wide: as many rows as
/// they need, asked of a tab control never shown.
fn tabs_height(owner: HWND, titles: &[String], face: &str, points: u16, width: i32) -> i32 {
    let dpi = font::screen(Some(owner)).0;
    let tabs = controls::create_hidden(owner, w!("SysTabControl32"), "", TCS_MULTILINE, 0, 0);
    if tabs.is_invalid() {
        return 0;
    }
    unsafe {
        let written = font::create(face, points, dpi);
        controls::send(tabs, WM_SETFONT, written.0 as usize, 0);
        controls::place(tabs, RECT { left: 0, top: 0, right: width, bottom: width });
        for (index, title) in titles.iter().enumerate() {
            let mut text = title.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
            let item = TCITEMW { mask: TCIF_TEXT, pszText: PWSTR(text.as_mut_ptr()), ..Default::default() };
            controls::send(tabs, TCM_INSERTITEMW, index, &raw const item as isize);
        }
        let mut shown = RECT { left: 0, top: 0, right: width, bottom: width };
        controls::send(tabs, TCM_ADJUSTRECT, 0, &raw mut shown as isize);
        let _ = DestroyWindow(tabs);
        let _ = DeleteObject(HGDIOBJ(written.0));
        width - (shown.bottom - shown.top)
    }
}

/// A dialog open: what it does, and its bottom row.
struct Open<'a> {
    dialog: &'a dyn Dialog,
    bottom: Bottom,
    /// Whether it was made wide enough for a scroll bar.
    widened: bool,
}

/// What a dialog, or a page of a property sheet, does.
pub trait Dialog {
    fn template(&self) -> Template;

    /// Fills the dialog in once its controls exist. Returns whether it placed the focus
    /// itself; otherwise the first field gets it.
    fn init(&self, _hwnd: HWND) -> bool {
        false
    }

    /// A control's command. `Some` closes the dialog with that result; a page cannot close
    /// its sheet, so there it is ignored.
    fn command(&self, _hwnd: HWND, id: u16, _code: u16) -> Option<isize> {
        match i32::from(id) {
            id if id == IDOK.0 => Some(1),
            id if id == IDCANCEL.0 => Some(0),
            _ => None,
        }
    }

    /// Any other message — a notification, or a result posted from another thread. `Some`
    /// is the message's result.
    fn message(&self, _hwnd: HWND, _message: u32, _wparam: WPARAM, _lparam: LPARAM) -> Option<isize> {
        None
    }
}

/// Runs a dialog until it closes, and returns what it closed with.
pub fn run(owner: Option<HWND>, dialog: &dyn Dialog) -> isize {
    let template = dialog.template();
    let fit = Fit::of(std::slice::from_ref(&template), owner, |_, _| (0, 0));
    run_fitted(owner, dialog, &template, &fit)
}

fn run_fitted(owner: Option<HWND>, dialog: &dyn Dialog, template: &Template, fit: &Fit) -> isize {
    let (template, bottom) = template.fitted(fit);
    // The dialog procedure gets a pointer to this, which lives until this returns, and the dialog
    // cannot outlive the call.
    let open = Open { dialog, bottom, widened: fit.bar > 0 };
    let pointer = &raw const open;
    unsafe {
        DialogBoxIndirectParamW(
            Some(controls::instance()),
            template.as_ptr().cast::<DLGTEMPLATE>(),
            owner,
            Some(procedure),
            LPARAM(pointer as isize),
        )
    }
}

/// Runs a property sheet of `pages` until it is closed, starting on page `start`.
///
/// The sheet has one button, Close: like the Mac's Settings, every page applies a change as
/// it is made, so there is nothing for OK to apply or Cancel to take back. Escape closes it.
pub fn sheet(owner: HWND, title: &str, pages: &[&dyn Dialog], start: usize) {
    let templates: Vec<Template> = pages.iter().map(|page| page.template()).collect();
    // As tall as the one that holds most.
    let tallest = templates.iter().map(|template| template.size().1).max().unwrap_or(0);
    let templates: Vec<Template> = templates.into_iter().map(|template| template.stretched(tallest)).collect();
    // One size for every page, the largest at which each fits with the sheet's tabs, margins
    // and buttons around it.
    let titles: Vec<String> = templates.iter().map(|template| template.title.clone()).collect();
    let fit = Fit::of(&templates, Some(owner), |points, units| {
        let width = templates.iter().map(|template| i32::from(template.size().0)).max().unwrap_or(0) * units.0 / 4;
        let face = templates.first().map_or("", |template| template.face.as_str());
        let tabs = tabs_height(owner, &titles, face, points, width);
        (i32::from(SHEET_AROUND.0) * units.0 / 4, i32::from(SHEET_AROUND.1) * units.1 / 8 + tabs)
    });
    let (templates, references): (Vec<Vec<u32>>, Vec<Open>) = templates
        .iter()
        .zip(pages)
        .map(|(template, page)| {
            let (template, bottom) = template.fitted(&fit);
            // As for `run`: each page's procedure gets a pointer to its own here.
            (template, Open { dialog: *page, bottom, widened: fit.bar > 0 })
        })
        .unzip();
    let mut descriptions: Vec<PROPSHEETPAGEW> = templates
        .iter()
        .zip(&references)
        .map(|(template, reference)| PROPSHEETPAGEW {
            dwSize: size_of::<PROPSHEETPAGEW>() as u32,
            dwFlags: PSP_DLGINDIRECT,
            hInstance: controls::instance(),
            Anonymous1: PROPSHEETPAGEW_0 { pResource: template.as_ptr().cast_mut().cast::<DLGTEMPLATE>() },
            pfnDlgProc: Some(page_procedure),
            lParam: LPARAM(std::ptr::from_ref(reference) as isize),
            ..Default::default()
        })
        .collect();
    let caption = HSTRING::from(title);
    let mut header = PROPSHEETHEADERW_V2 {
        dwSize: size_of::<PROPSHEETHEADERW_V2>() as u32,
        dwFlags: PSH_PROPSHEETPAGE | PSH_NOAPPLYNOW | PSH_NOCONTEXTHELP | PSH_USECALLBACK,
        hwndParent: owner,
        hInstance: controls::instance(),
        pszCaption: PCWSTR(caption.as_ptr()),
        nPages: descriptions.len() as u32,
        Anonymous2: PROPSHEETHEADERW_V2_1 { nStartPage: start as u32 },
        Anonymous3: PROPSHEETHEADERW_V2_2 { ppsp: descriptions.as_mut_ptr() },
        pfnCallback: Some(sheet_callback),
        ..Default::default()
    };
    unsafe {
        PropertySheetW(&mut header);
    }
}

/// Once the sheet exists: OK hidden, and Cancel called what it does, Close.
unsafe extern "system" fn sheet_callback(hwnd: HWND, message: u32, _lparam: LPARAM) -> i32 {
    if message == PSCB_INITIALIZED {
        // The sheet's frame is drawn by its own procedure, which knows no dark mode.
        unsafe {
            let _ = windows::Win32::UI::Shell::SetWindowSubclass(hwnd, Some(dark::sheet_colours), 1, 0);
        }
        dark::window(hwnd);
        controls::show(item(hwnd, IDOK.0 as u16), false);
        controls::set_text(item(hwnd, IDCANCEL.0 as u16), &super::words().close);
    }
    0
}

/// Dialog units of `hwnd`, as a template's are, in pixels.
pub fn pixels(hwnd: HWND, x: i16, y: i16, width: i16, height: i16) -> RECT {
    let mut rect = RECT { left: x.into(), top: y.into(), right: (x + width).into(), bottom: (y + height).into() };
    unsafe {
        let _ = MapDialogRect(hwnd, &mut rect);
    }
    rect
}

/// A control in a dialog, by identifier.
pub fn item(hwnd: HWND, id: u16) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), i32::from(id)).unwrap_or_default() }
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    unsafe {
        if message == WM_INITDIALOG {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam.0);
        }
        dispatch(hwnd, message, wparam, lparam, false)
    }
}

/// A page: the same, but its reference arrives inside the page's description.
unsafe extern "system" fn page_procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    unsafe {
        if message == WM_INITDIALOG {
            let page = &*(lparam.0 as *const PROPSHEETPAGEW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, page.lParam.0);
        }
        dispatch(hwnd, message, wparam, lparam, true)
    }
}

unsafe fn dispatch(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, page: bool) -> isize {
    unsafe {
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Open;
        if pointer.is_null() {
            return 0;
        }
        let dialog = (*pointer).dialog;
        if let WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORDLG | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX = message
            && let Some(brush) = dark::colour(message, wparam, lparam)
        {
            // A dialog procedure answers these with the brush itself.
            return brush.0;
        }
        // Asked here and not left to `WM_CTLCOLORDLG`: before Windows 11 a sheet's page is given the
        // tabs' own light texture instead, without asking.
        if message == WM_ERASEBKGND && dark::erase(hwnd, wparam).is_some() {
            SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32), 1);
            return 1;
        }
        if message == WM_NOTIFY {
            let header = &*(lparam.0 as *const NMHDR);
            if header.code == DTN_DROPDOWN {
                dark::calendar(header.hwndFrom);
            }
        }
        match message {
            WM_INITDIALOG => {
                // A page's title bar is its sheet's.
                if page {
                    dark::controls_in(hwnd);
                } else {
                    dark::window(hwnd);
                }
                // Before anything else is made in it, while its controls are its template's.
                let mut units = RECT { left: 0, top: 0, right: 0, bottom: 10 };
                let mut margin = RECT { left: 0, top: 0, right: 0, bottom: i32::from(MARGIN) };
                let _ = MapDialogRect(hwnd, &mut units);
                let _ = MapDialogRect(hwnd, &mut margin);
                scroll::attach(hwnd, &(*pointer).bottom.0, margin.bottom, units.bottom, (*pointer).widened);
                // Its size was reckoned before there was a window to measure: whatever that missed,
                // it opens no taller than the screen. A page's height is its sheet's.
                if !page {
                    scroll::grow(hwnd, 0);
                }
                isize::from(!dialog.init(hwnd))
            }
            WM_COMMAND => {
                let id = controls::low_word(wparam.0);
                let code = controls::high_word(wparam.0);
                if let Some(result) = dialog.command(hwnd, id, code)
                    && !page
                {
                    let _ = EndDialog(hwnd, result);
                }
                1
            }
            _ => match dialog.message(hwnd, message, wparam, lparam) {
                // A few messages take a dialog procedure's own return as their answer.
                Some(result) if message == WM_VKEYTOITEM => result,
                Some(result) => {
                    // The rest — notifications above all — take it from DWLP_MSGRESULT.
                    SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32), result);
                    1
                }
                None => 0,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, SB_PAGEDOWN, SWP_NOACTIVATE, SetWindowPos, WM_VSCROLL};

    use super::*;

    /// A label, a list of 100, a line under it, and OK, in a dialog 160 tall.
    fn with_a_list() -> Template {
        Template::new("A list", 200, 160)
            .item(Class::Static, "Label", u16::MAX, 0, 7, 7, 186, 9)
            .item(Class::ListBox, "", 10, WS_VSCROLL.0, 7, 17, 186, 100)
            .item(Class::Edit, "", 11, 0, 7, 121, 186, 14)
            .item(Class::Button, "OK", IDOK.0 as u16, 0, 143, 139, 50, 14)
    }

    /// Lines of 28 down to 224, and OK under them.
    fn with_lines() -> Template {
        let lines = Template::new("Lines", 200, 250);
        (0..8).fold(lines, |template, line| template.item(Class::Edit, "", 10 + line, 0, 7, 7 + 28 * line as i16, 186, 14))
            .item(Class::Button, "OK", IDOK.0 as u16, 0, 143, 230, 50, 14)
    }

    /// Its template, and as it opens the pixels Windows makes of 400 by 800 dialog units, the
    /// room the screen has left above and below it, and that under OK.
    struct Measured(Template, std::cell::Cell<Option<(RECT, i32, i32)>>);

    impl Dialog for Measured {
        fn template(&self) -> Template {
            unreachable!("run_fitted is given it")
        }

        fn init(&self, hwnd: HWND) -> bool {
            let mut units = RECT { left: 0, top: 0, right: 400, bottom: 800 };
            let mut window = RECT::default();
            let mut client = RECT::default();
            let work = font::screen(Some(hwnd)).1;
            unsafe {
                let _ = MapDialogRect(hwnd, &mut units);
                let _ = GetWindowRect(hwnd, &mut window);
                let _ = GetClientRect(hwnd, &mut client);
                let _ = EndDialog(hwnd, 0);
            }
            let under_ok = client.bottom - scroll::place(hwnd, item(hwnd, IDOK.0 as u16)).bottom;
            self.1.set(Some((units, (window.top - work.top).min(work.bottom - window.bottom), under_ok)));
            true
        }
    }

    fn measured(template: Template, fit: &Fit) -> (RECT, i32, i32) {
        let dialog = Measured(template, std::cell::Cell::new(None));
        run_fitted(None, &dialog, &dialog.0, fit);
        dialog.1.get().expect("it opened")
    }

    #[test]
    fn text_is_measured_at_every_size_as_windows_makes_a_dialog_of_it() {
        use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_UNAWARE, SetThreadDpiAwarenessContext};
        // At 100%, whatever this screen's scale: a point there is a pixel and a third, so a size
        // that falls between two pixels counts most.
        let was = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE) };
        for points in 8..=40 {
            let template = with_a_list();
            let (width, height) = font::base_units(&template.face, points, 96);
            let (units, _, _) = measured(template, &Fit { points, height: 160, bar: 0 });
            assert_eq!((units.right / 100, units.bottom / 100), (width, height), "at {points} points");
        }
        unsafe {
            SetThreadDpiAwarenessContext(was);
        }
    }

    #[test]
    fn a_dialog_whose_size_was_reckoned_too_large_still_opens_no_taller_than_the_screen_with_ok_in_view() {
        let lines = (0..200).fold(Template::new("Lines", 200, 5650), |template, line| {
            template.item(Class::Edit, "", 10 + line, 0, 7, 7 + 28 * line as i16, 186, 14)
        });
        let template = lines.item(Class::Button, "OK", IDOK.0 as u16, 0, 143, 5630, 50, 14);
        let points = template.points;
        let (_, spare, under_ok) = measured(template, &Fit { points, height: 5650, bar: 0 });
        assert!(spare >= 0, "{} pixels off the screen", -spare);
        assert!(under_ok >= 0, "OK is in view");
    }

    /// One line and OK, which adds 200 buttons above OK as it opens: more than any screen holds.
    struct Growing(std::cell::Cell<Option<(i32, i32, i32)>>);

    impl Dialog for Growing {
        fn template(&self) -> Template {
            Template::new("Growing", 200, 50)
                .item(Class::Edit, "", 10, 0, 7, 7, 186, 14)
                .item(Class::Button, "OK", IDOK.0 as u16, 0, 143, 29, 50, 14)
        }

        fn init(&self, hwnd: HWND) -> bool {
            let mut after = item(hwnd, 10);
            let was = scroll::place(hwnd, after);
            for index in 0..200 {
                let button = controls::create(hwnd, w!("Button"), "", 0, 0, 100 + index);
                let top = was.bottom + 40 * i32::from(index);
                unsafe {
                    let _ = SetWindowPos(button, Some(after), was.left, top, 100, 38, SWP_NOACTIVATE);
                }
                after = button;
            }
            scroll::grow(hwnd, 200 * 40);
            let mut window = RECT::default();
            let mut client = RECT::default();
            unsafe {
                let _ = GetWindowRect(hwnd, &mut window);
                let _ = GetClientRect(hwnd, &mut client);
                // Down by a page of the bar, which moves only what scrolls.
                let first = scroll::place(hwnd, item(hwnd, 100)).top;
                controls::send(hwnd, WM_VSCROLL, SB_PAGEDOWN.0 as usize, 0);
                let moved = first - scroll::place(hwnd, item(hwnd, 100)).top;
                let work = font::screen(Some(hwnd)).1;
                let spare = (work.bottom - work.top) - (window.bottom - window.top);
                self.0.set(Some((spare, client.bottom - scroll::place(hwnd, item(hwnd, IDOK.0 as u16)).bottom, moved)));
                let _ = EndDialog(hwnd, 0);
            }
            true
        }
    }

    #[test]
    fn a_dialog_given_more_than_the_screen_holds_once_open_grows_to_the_screen_and_scrolls_its_bottom_row_in_view() {
        let growing = Growing(std::cell::Cell::new(None));
        run(None, &growing);
        let (spare, under_ok, moved) = growing.0.get().expect("it opened");
        assert_eq!(spare, 0, "as tall as the screen's work area");
        assert!(under_ok >= 0, "OK is in view");
        assert!(moved > 0, "the rest scrolls");
    }

    fn tops(items: &[Item]) -> Vec<i16> {
        items.iter().map(|item| item.top).collect()
    }

    #[test]
    fn a_dialog_that_fits_is_left_as_it_is() {
        let (items, scrolls) = with_a_list().shortened(160);
        assert_eq!((tops(&items), scrolls), (vec![7, 17, 121, 139], false));
    }

    #[test]
    fn a_list_is_made_shorter_before_anything_scrolls_and_what_is_below_it_moves_up() {
        let (items, scrolls) = with_a_list().shortened(130);
        assert_eq!((tops(&items), items[1].height, scrolls), (vec![7, 17, 91, 109], 70, false));
    }

    #[test]
    fn what_has_no_list_scrolls_above_a_bottom_row_that_stays_in_view() {
        let (items, scrolls) = with_lines().shortened(120);
        assert!(scrolls);
        assert_eq!(items[7].top, 203, "what scrolls keeps its place");
        assert_eq!(items[8].top, 100, "OK is at the bottom of what there is");
    }

    #[test]
    fn blank_space_above_the_bottom_row_goes_before_a_list_is_shortened() {
        let template = Template::new("Blank", 200, 200)
            .item(Class::ListBox, "", 10, WS_VSCROLL.0, 7, 7, 186, 100)
            .item(Class::Button, "OK", IDOK.0 as u16, 0, 143, 180, 50, 14);
        let (items, scrolls) = template.shortened(140);
        assert_eq!((items[0].height, items[1].top, scrolls), (100, 120, false));
    }

    #[test]
    fn a_page_of_more_than_the_others_makes_them_all_as_tall_and_its_status_line_is_under_it_all() {
        let page = || Template::page("Page", 200, 100).item(Class::Static, "", 9, 0, 7, 70, 186, 24).footer(70);
        let more = page().item(Class::Static, "Long", 10, 0, 7, 60, 186, 50).ending(9, 110);
        assert_eq!((more.size().1, more.bottom_row(), tops(&more.items)), (144, 114, vec![114, 60]));
        let less = page().item(Class::Static, "Short", 10, 0, 7, 7, 186, 9).ending(9, 16);
        assert_eq!((less.size().1, less.bottom_row()), (100, 70), "blank space is left as it is");
        let less = less.stretched(more.size().1);
        assert_eq!((less.size().1, less.bottom_row(), tops(&less.items)), (144, 114, vec![114, 7]));
    }

    #[test]
    fn a_text_beside_other_fields_is_not_shortened_since_they_could_not_follow() {
        let template = Template::new("Columns", 400, 100)
            .item(Class::Edit, "", 10, WS_VSCROLL.0, 207, 7, 186, 60)
            .item(Class::Edit, "", 11, 0, 7, 50, 186, 14)
            .item(Class::Button, "OK", IDOK.0 as u16, 0, 343, 79, 50, 14);
        assert!(!template.gives_way(0));
    }
}
