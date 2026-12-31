//! The day to scale, and a week, a month, a quarter or a year as one, with the list of the same rows:
//! what the core drew (`ViewModel::drawing`), painted with Direct2D as `lumenna_app::paint` lays it out.
//! Beside the list where there is room, over it where there is not.
//!
//! It is a second way to see the list and never to reach it: no element of its own to a screen reader
//! (`Hidden`), no Tab stop, and it takes no focus, which stays the list's; a click here puts the row
//! pressed in hand there.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use lumenna_app::ActingOn;
use lumenna_app::paint::{Area, Ink, Page, Pen, Ruler};
use lumenna_ffi::ShellEvent;
use lumenna_records::drawing::{Drawing, DrawnBox, Grip, dragged};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_ROUNDED_RECT, ID2D1DCRenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, IDWriteFactory,
    IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, COLOR_HIGHLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, ClientToScreen, EndPaint, GetObjectW, GetSysColor, HFONT, InvalidateRect, LOGFONTW,
    PAINTSTRUCT, SYS_COLOR_INDEX, ScreenToClient,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, IRawElementProviderSimple_Impl, ProviderOptions, ProviderOptions_ServerSideProvider, UIA_IsContentElementPropertyId,
    UIA_IsControlElementPropertyId, UIA_PATTERN_ID, UIA_PROPERTY_ID, UiaHostProviderFromHwnd, UiaReturnRawElementProvider, UiaRootObjectId,
};
use windows::Win32::UI::Controls::SetScrollInfo;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows::Win32::UI::Input::Touch::{GESTURECONFIG, GESTURENOTIFYSTRUCT, SetGestureConfig};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, DefWindowProcW, GWLP_USERDATA, GetClientRect, GetCursorPos, GetScrollInfo, GetWindowLongPtrW,
    HTCLIENT, IDC_ARROW, IDC_SIZENS, KillTimer, LoadCursorW, RegisterClassExW, SB_BOTTOM, SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN, SB_PAGEUP, SB_THUMBPOSITION,
    SB_THUMBTRACK, SB_TOP, SB_VERT, SCROLLBAR_COMMAND, SCROLLINFO, SIF_ALL, SetCursor, SetTimer, SetWindowLongPtrW, WHEEL_DELTA, WM_CAPTURECHANGED,
    WM_ERASEBKGND, WM_GESTURENOTIFY, WM_GETOBJECT, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, 
    WM_NCDESTROY, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFONT, WM_SIZE, WM_TIMER, WM_VSCROLL, WNDCLASSEXW, WS_VSCROLL,
};
use windows::core::{HSTRING, IUnknown, implement, w};

use super::app::App;
use super::controls::{self, rect};
use super::view::Metrics;
use super::{dark, swatch};

/// The class of its window.
const CLASS: &str = "LumennaTimeline";
/// How near an edge of what shows a drag scrolls it on, in pixels at 96 DPI, and how often.
const EDGE: i32 = 24;
const SCROLL_ON: usize = 1;
/// `GC_ALLGESTURES`, which the bindings leave out.
const ALL_GESTURES: u32 = 1;

/// A block being dragged, from where the pointer took hold of it.
struct Drag {
    /// Which of the drawing's boxes it is, as it was.
    at: usize,
    drawn: DrawnBox,
    grip: Grip,
    /// How far down the drawing it was taken.
    from: i32,
    /// How far down the window the pointer is.
    y: i32,
    /// Whether it has gone far enough to be one, and not a press.
    going: bool,
}

/// A drawing, in a window of its own.
pub struct Timeline {
    pub hwnd: HWND,
    drawing: RefCell<Option<Drawing>>,
    /// The font it is written in, at the window's DPI, and how it lays out in it.
    font: RefCell<Option<Font>>,
    /// How far down it is scrolled, and what it was last scrolled for (`Drawing::shows`).
    scrolled: Cell<i32>,
    shown: RefCell<String>,
    /// Whether it has yet to be scrolled to where it opens, having had no size.
    opening: Cell<bool>,
    dragging: RefCell<Option<Drag>>,
    /// The box being dragged, by its place, where it is now.
    ghost: RefCell<Option<(usize, DrawnBox)>>,
}

impl Timeline {
    pub fn create(pane: HWND) -> Rc<Self> {
        let class = HSTRING::from(CLASS);
        unsafe {
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(procedure),
                hInstance: controls::instance(),
                lpszClassName: windows::core::PCWSTR(class.as_ptr()),
                ..Default::default()
            });
        }
        let hwnd = controls::create_hidden(pane, windows::core::PCWSTR(class.as_ptr()), "", WS_VSCROLL.0, 0, 0);
        let timeline = Rc::new(Self {
            hwnd,
            drawing: RefCell::default(),
            font: RefCell::default(),
            scrolled: Cell::new(0),
            shown: RefCell::default(),
            opening: Cell::new(false),
            dragging: RefCell::default(),
            ghost: RefCell::default(),
        });
        // The window's own, given back as it is destroyed.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::into_raw(Rc::clone(&timeline)) as isize);
        }
        timeline
    }

    /// Paints what the app last drew, or leaves the list alone where it drew nothing.
    pub fn draw(&self, app: &App, drawing: Option<&Drawing>) {
        if self.drawing.borrow().as_ref() == drawing {
            return;
        }
        let room = |drawing: Option<&Drawing>| drawing.map(|drawing| !drawing.columns.is_empty());
        let moved = room(self.drawing.borrow().as_ref()) != room(drawing);
        *self.drawing.borrow_mut() = drawing.cloned();
        // Another day opens where the core says; the same one stays as it was scrolled.
        if let Some(drawing) = drawing
            && self.shown.replace(drawing.shows.clone()) != drawing.shows
        {
            self.opening.set(true);
        }
        if moved {
            app.layout();
        }
        self.settle();
    }

    /// Puts itself and `list` in the space there is, side by side or one over the other.
    pub fn layout(&self, list: HWND, space: RECT, m: Metrics) {
        let (width, height) = (space.right - space.left, space.bottom - space.top);
        let columns = self.drawing.borrow().as_ref().map(|drawing| !drawing.columns.is_empty());
        // A week's columns need more room beside the list than a day.
        let beside = columns.is_some_and(|columns| width >= m.px(if columns { 820 } else { 560 }));
        let over = columns.is_some() && height >= m.px(300);
        controls::show(self.hwnd, beside || over);
        if beside {
            let half = (width - m.gap()) / 2;
            controls::place(list, rect(space.left, space.top, half, height));
            controls::place(self.hwnd, rect(space.right - half, space.top, half, height));
        } else if over {
            let half = (height - m.gap()) / 2;
            controls::place(self.hwnd, rect(space.left, space.top, width, half));
            controls::place(list, rect(space.left, space.bottom - half, width, half));
        } else {
            controls::place(list, space);
        }
        self.settle();
    }

    /// The size of its window's inside.
    fn client(&self) -> (i32, i32) {
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
        }
        (client.right, client.bottom)
    }

    /// How tall what stays put is, and what scrolls: the space there is, or more where it needs it.
    fn tall(&self) -> (i32, i32) {
        let (drawing, font) = (self.drawing.borrow(), self.font.borrow());
        let (Some(drawing), Some(font)) = (drawing.as_ref(), font.as_ref()) else { return (0, 0) };
        let page = Page::of(drawing, font);
        let head = page.head(drawing).ceil() as i32;
        (head, (page.body(drawing).ceil() as i32).max(self.client().1 - head))
    }

    /// Takes its size and what it holds as they now are: its scroll bar, and where it is scrolled to.
    fn settle(&self) {
        let (head, body) = self.tall();
        let page = self.client().1 - head;
        if page <= 0 || body <= 0 {
            return;
        }
        if self.opening.replace(false) {
            let open_at = self.drawing.borrow().as_ref().map_or(0.0, |drawing| drawing.open_at);
            self.scrolled.set((open_at * body as f32) as i32);
        }
        self.scrolled.set(self.scrolled.get().clamp(0, (body - page).max(0)));
        let info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_ALL,
            nMin: 0,
            nMax: body - 1,
            nPage: page as u32,
            nPos: self.scrolled.get(),
            ..Default::default()
        };
        unsafe {
            SetScrollInfo(self.hwnd, SB_VERT, &info, true);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn scroll_to(&self, to: i32) {
        self.scrolled.set(to);
        self.settle();
    }

    fn scroll_bar(&self, request: u16) {
        let (head, _) = self.tall();
        let page = self.client().1 - head;
        let line = self.font.borrow().as_ref().map_or(16, |font| font.measure("9", false).1 as i32);
        let at = self.scrolled.get();
        self.scroll_to(match SCROLLBAR_COMMAND(i32::from(request)) {
            SB_LINEUP => at - line,
            SB_LINEDOWN => at + line,
            SB_PAGEUP => at - page + line,
            SB_PAGEDOWN => at + page - line,
            SB_TOP => 0,
            SB_BOTTOM => i32::MAX,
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

    /// What is taken hold of at a point of the window: a box, by its place, where it stands for a row.
    fn box_at(&self, x: i32, y: i32) -> Option<(usize, DrawnBox, Grip)> {
        let (head, body) = self.tall();
        if y < head {
            return None;
        }
        let (drawing, font) = (self.drawing.borrow(), self.font.borrow());
        let (drawing, font) = (drawing.as_ref()?, font.as_ref()?);
        let at = (x as f32, (y - head + self.scrolled.get()) as f32);
        let (at, found, grip) = Page::of(drawing, font).box_at(drawing, at, (self.client().0 as f32, body as f32))?;
        Some((at, found.clone(), grip))
    }

    /// The box there that can be dragged so.
    fn taken_at(&self, x: i32, y: i32) -> Option<(usize, DrawnBox, Grip)> {
        self.box_at(x, y).filter(|(_, drawn, grip)| if *grip == Grip::End { drawn.stretches } else { drawn.moves })
    }

    /// The row what is at a point of the window stands for.
    fn key_at(&self, x: i32, y: i32) -> Option<String> {
        let (head, _) = self.tall();
        if y >= head {
            return self.box_at(x, y).map(|(_, found, _)| found.key);
        }
        let (drawing, font) = (self.drawing.borrow(), self.font.borrow());
        let (drawing, font) = (drawing.as_ref()?, font.as_ref()?);
        Page::of(drawing, font).head_key(drawing, (x as f32, y as f32), (self.client().0 as f32, head as f32))
    }

    /// The pointer went to `y` of the window with the button held.
    fn drag_to(&self, y: i32) {
        let (head, body) = self.tall();
        let started = {
            let mut dragging = self.dragging.borrow_mut();
            let Some(dragging) = dragging.as_mut() else { return };
            dragging.y = y;
            let down = y - head + self.scrolled.get() - dragging.from;
            let threshold = 4 * unsafe { GetDpiForWindow(self.hwnd) } as i32 / 96;
            let started = !dragging.going && down.abs() > threshold;
            dragging.going |= started;
            if !dragging.going {
                return;
            }
            let twelve_hour = self.drawing.borrow().as_ref().is_some_and(|drawing| drawing.twelve_hour);
            let moved = dragged(&dragging.drawn, dragging.grip, down as f32 / body.max(1) as f32, twelve_hour);
            *self.ghost.borrow_mut() = Some((dragging.at, moved));
            started
        };
        unsafe {
            if started {
                // Held near an edge it scrolls on, for as long as it is held there.
                SetTimer(Some(self.hwnd), SCROLL_ON, 40, None);
            }
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// Scrolls a little while something is dragged near the top or the bottom of what shows.
    fn scroll_on(&self) {
        let Some(y) = self.dragging.borrow().as_ref().map(|dragging| dragging.y) else { return };
        let edge = EDGE * unsafe { GetDpiForWindow(self.hwnd) } as i32 / 96;
        let (head, _) = self.tall();
        let was = self.scrolled.get();
        if y > self.client().1 - edge {
            self.scroll_to(was + edge / 3);
        } else if y < head + edge {
            self.scroll_to(was - edge / 3);
        }
        if self.scrolled.get() != was {
            self.drag_to(y);
        }
    }

    /// The button was let go of: what was dragged is moved, and a press puts its row in hand.
    fn let_go(&self, app: &App, x: i32, y: i32) {
        let dragged = self.dragging.borrow_mut().take();
        let ghost = self.ghost.borrow_mut().take();
        self.end_drag();
        match (dragged, ghost) {
            (Some(Drag { grip, going: true, .. }), Some((_, DrawnBox { block: Some(block), start, end, .. }))) => {
                app.crux.send(ShellEvent::MoveBlock { block, grip, start, end });
            }
            _ => {
                if let Some(key) = self.key_at(x, y) {
                    app.take_row(&key);
                }
            }
        }
    }

    fn end_drag(&self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), SCROLL_ON);
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn message(&self, app: &App, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        let point = || (i32::from(controls::low_word(lparam.0 as usize) as i16), i32::from(controls::high_word(lparam.0 as usize) as i16));
        match message {
            WM_SIZE => self.settle(),
            WM_VSCROLL => self.scroll_bar(controls::low_word(wparam.0)),
            WM_MOUSEWHEEL => {
                let notches = f32::from(controls::high_word(wparam.0) as i16) / WHEEL_DELTA as f32;
                let line = self.font.borrow().as_ref().map_or(16.0, |font| font.measure("9", false).1);
                self.scroll_to(self.scrolled.get() - (notches * 3.0 * line) as i32);
            }
            WM_LBUTTONDOWN => {
                let (x, y) = point();
                let (head, _) = self.tall();
                *self.dragging.borrow_mut() =
                    self.taken_at(x, y).map(|(at, drawn, grip)| Drag { at, drawn, grip, from: y - head + self.scrolled.get(), y, going: false });
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            WM_MOUSEMOVE => self.drag_to(point().1),
            WM_LBUTTONUP if unsafe { GetCapture() } == self.hwnd => {
                let (x, y) = point();
                self.let_go(app, x, y);
            }
            // Escape, a menu or another window took the pointer: what was dragged is as it was.
            WM_CAPTURECHANGED => {
                self.dragging.borrow_mut().take();
                self.ghost.borrow_mut().take();
                self.end_drag();
            }
            WM_LBUTTONDBLCLK => {
                let (x, y) = point();
                if let Some(key) = self.key_at(x, y) {
                    app.crux.send(ShellEvent::KeyOn(ActingOn::Row(key), "open".to_owned()));
                }
            }
            WM_RBUTTONUP => {
                let (x, y) = point();
                let mut at = POINT { x, y };
                if let Some(key) = self.key_at(x, y) {
                    unsafe {
                        let _ = ClientToScreen(self.hwnd, &mut at);
                    }
                    app.row_menu(&key, at);
                }
            }
            WM_TIMER if wparam.0 == SCROLL_ON => self.scroll_on(),
            // A finger drags only what is in hand, or it could not scroll over the rest.
            WM_GESTURENOTIFY => {
                let notice = unsafe { &*(lparam.0 as *const GESTURENOTIFYSTRUCT) };
                let mut at = POINT { x: i32::from(notice.ptsLocation.x), y: i32::from(notice.ptsLocation.y) };
                unsafe {
                    let _ = ScreenToClient(self.hwnd, &mut at);
                }
                let taken = self.taken_at(at.x, at.y).is_some_and(|(_, drawn, _)| drawn.taken);
                let all = ALL_GESTURES;
                let config = GESTURECONFIG { dwID: Default::default(), dwWant: if taken { 0 } else { all }, dwBlock: if taken { all } else { 0 } };
                unsafe {
                    let _ = SetGestureConfig(self.hwnd, 0, &[config], size_of::<GESTURECONFIG>() as u32);
                }
                return None;
            }
            WM_SETCURSOR if u32::from(controls::low_word(lparam.0 as usize)) == HTCLIENT => {
                let mut at = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut at);
                    let _ = ScreenToClient(self.hwnd, &mut at);
                }
                let end = self.taken_at(at.x, at.y).is_some_and(|(_, _, grip)| grip == Grip::End);
                unsafe {
                    SetCursor(LoadCursorW(None, if end { IDC_SIZENS } else { IDC_ARROW }).ok());
                }
                return Some(LRESULT(1));
            }
            WM_SETFONT => {
                let mut font = LOGFONTW::default();
                unsafe {
                    GetObjectW(HFONT(wparam.0 as _).into(), size_of::<LOGFONTW>() as i32, Some((&raw mut font).cast()));
                }
                // Without DirectWrite nothing is drawn, and the list says it all.
                *self.font.borrow_mut() = Font::of(&font, unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f32 / 96.0).ok();
                self.settle();
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                unsafe {
                    let dc = BeginPaint(self.hwnd, &mut paint);
                    let _ = self.paint(dc);
                    let _ = EndPaint(self.hwnd, &paint);
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn paint(&self, dc: windows::Win32::Graphics::Gdi::HDC) -> windows::core::Result<()> {
        let (drawing, font) = (self.drawing.borrow(), self.font.borrow());
        let (Some(drawing), Some(font)) = (drawing.as_ref(), font.as_ref()) else { return Ok(()) };
        let (width, height) = self.client();
        let (head, body) = self.tall();
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            // A pixel to a unit: the font and the window are in pixels already.
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let (factory, _) = swatch::factories()?;
        let paints = Paints::now();
        unsafe {
            let target = factory.CreateDCRenderTarget(&properties)?;
            target.BindDC(dc, &RECT { left: 0, top: 0, right: width, bottom: height })?;
            target.BeginDraw();
            target.Clear(Some(&paints.back));
            let brush = target.CreateSolidColorBrush(&paints.text, None)?;
            let mut pen = Brush { target, brush, font, paints, down: head as f32 - self.scrolled.get() as f32 };
            let page = Page::of(drawing, font);
            pen.target.PushAxisAlignedClip(&bounds(Area::new(0.0, head as f32, width as f32, (height - head) as f32)), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            page.paint_body(drawing, (width as f32, body as f32), self.ghost.borrow().as_ref(), &mut pen);
            pen.target.PopAxisAlignedClip();
            pen.down = 0.0;
            page.paint_head(drawing, (width as f32, head as f32), &mut pen);
            pen.target.EndDraw(None, None)
        }
    }
}

/// The window's font for DirectWrite, plain and bold.
struct Font {
    dwrite: IDWriteFactory,
    plain: IDWriteTextFormat,
    bold: IDWriteTextFormat,
    /// Pixels per 96 DPI pixel.
    scale: f32,
}

impl Font {
    fn of(font: &LOGFONTW, scale: f32) -> windows::core::Result<Self> {
        let (_, dwrite) = swatch::factories()?;
        let length = font.lfFaceName.iter().position(|&c| c == 0).unwrap_or(font.lfFaceName.len());
        let face = HSTRING::from(String::from_utf16_lossy(&font.lfFaceName[..length]));
        let size = (font.lfHeight.unsigned_abs() as f32).max(8.0);
        let made = |weight| unsafe {
            let format = dwrite.CreateTextFormat(&face, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok::<_, windows::core::Error>(format)
        };
        let (plain, bold) = (made(DWRITE_FONT_WEIGHT_NORMAL)?, made(DWRITE_FONT_WEIGHT_SEMI_BOLD)?);
        Ok(Self { dwrite, plain, bold, scale })
    }

    fn format(&self, bold: bool) -> &IDWriteTextFormat {
        if bold { &self.bold } else { &self.plain }
    }
}

impl Ruler for Font {
    fn measure(&self, text: &str, bold: bool) -> (f32, f32) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            if let Ok(layout) = self.dwrite.CreateTextLayout(&wide, self.format(bold), f32::MAX, f32::MAX) {
                let _ = layout.GetMetrics(&mut metrics);
            }
        }
        (metrics.width, metrics.height)
    }

    fn unit(&self) -> f32 {
        self.scale
    }
}

/// The colours it is painted in: the window's own in its appearance, or under a high-contrast theme
/// the system's, a block then told by its edge.
struct Paints {
    back: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    held: D2D1_COLOR_F,
    now: D2D1_COLOR_F,
    /// Under a high-contrast theme.
    contrast: bool,
}

impl Paints {
    fn now() -> Self {
        let system = |index: SYS_COLOR_INDEX| {
            let value = unsafe { GetSysColor(index) };
            hex((value & 0xFF) << 16 | (value & 0xFF00) | (value >> 16) & 0xFF)
        };
        let contrast = dark::high_contrast();
        if contrast {
            let (text, held) = (system(COLOR_WINDOWTEXT), system(COLOR_HIGHLIGHT));
            Self { back: system(COLOR_WINDOW), text, held, now: held, contrast }
        } else if dark::on() {
            Self { back: hex(0x0020_2020), text: hex(0x00FF_FFFF), held: hex(0x0060_CDFF), now: hex(0x00FF_99A4), contrast }
        } else {
            Self { back: system(COLOR_WINDOW), text: system(COLOR_WINDOWTEXT), held: hex(0x0000_5FB8), now: hex(0x00C4_2B1C), contrast }
        }
    }

    fn of_ink(&self, ink: Ink) -> D2D1_COLOR_F {
        let faint = |colour: D2D1_COLOR_F, much: f32| if self.contrast { colour } else { D2D1_COLOR_F { a: much, ..colour } };
        match ink {
            Ink::Text => self.text,
            Ink::Quiet => faint(self.text, 0.75),
            Ink::Edge => faint(self.text, 0.2),
            Ink::Held => self.held,
            Ink::Now => self.now,
            // What fills a block would be over its words, were it whole.
            Ink::Swatch(_, much) if self.contrast => if much < 0.5 { self.back } else { self.text },
            Ink::Swatch(swatch, much) => {
                let palette = swatch.map(|swatch| if dark::on() { &swatch.dark } else { &swatch.light });
                let colour = palette.and_then(|value| u32::from_str_radix(value.strip_prefix('#')?, 16).ok()).map(hex);
                colour.map_or(D2D1_COLOR_F { a: 0.75 * much, ..self.text }, |colour| D2D1_COLOR_F { a: much, ..colour })
            }
        }
    }
}

/// `0xRRGGBB`, as Direct2D has a colour.
fn hex(value: u32) -> D2D1_COLOR_F {
    let part = |shift: u32| ((value >> shift) & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a: 1.0 }
}

fn bounds(at: Area) -> D2D_RECT_F {
    D2D_RECT_F { left: at.left, top: at.top, right: at.left + at.width, bottom: at.top + at.height }
}

/// The window being painted.
struct Brush<'a> {
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    font: &'a Font,
    paints: Paints,
    /// How far down the window what is painted begins.
    down: f32,
}

impl Brush<'_> {
    fn rounded(&self, at: Area, corner: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT { rect: bounds(Area { top: at.top + self.down, ..at }), radiusX: corner, radiusY: corner }
    }

    fn ink(&self, ink: Ink) {
        unsafe { self.brush.SetColor(&self.paints.of_ink(ink)) };
    }
}

impl Ruler for Brush<'_> {
    fn measure(&self, text: &str, bold: bool) -> (f32, f32) {
        self.font.measure(text, bold)
    }

    fn unit(&self) -> f32 {
        self.font.scale
    }
}

impl Pen for Brush<'_> {
    fn write(&mut self, text: &str, bold: bool, at: Area, ink: Ink, says_so: bool) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let format = self.font.format(bold);
        self.ink(ink);
        unsafe {
            let sign = says_so.then(|| self.font.dwrite.CreateEllipsisTrimmingSign(format).ok()).flatten();
            let granularity = if says_so { DWRITE_TRIMMING_GRANULARITY_CHARACTER } else { Default::default() };
            let _ = format.SetTrimming(&DWRITE_TRIMMING { granularity, ..Default::default() }, sign.as_ref());
            self.target.DrawText(
                &wide,
                format,
                &self.rounded(at, 0.0).rect,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    fn fill(&mut self, at: Area, corner: f32, ink: Ink) {
        self.ink(ink);
        unsafe { self.target.FillRoundedRectangle(&self.rounded(at, corner), &self.brush) };
        if self.paints.contrast && matches!(ink, Ink::Swatch(_, much) if much < 0.5) {
            self.border(at, corner, self.font.scale, Ink::Text);
        }
    }

    fn border(&mut self, at: Area, corner: f32, thick: f32, ink: Ink) {
        self.ink(ink);
        // A line is drawn either side of where it goes.
        let half = thick / 2.0;
        let inside = Area::new(at.left + half, at.top + half, (at.width - thick).max(0.0), (at.height - thick).max(0.0));
        unsafe { self.target.DrawRoundedRectangle(&self.rounded(inside, corner), &self.brush, thick, None) };
    }

    fn clip(&mut self, at: Area) {
        unsafe { self.target.PushAxisAlignedClip(&self.rounded(at, 0.0).rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }

    fn unclip(&mut self) {
        unsafe { self.target.PopAxisAlignedClip() };
    }
}

/// What UI Automation is told the drawing is: nothing a person would go to, its rows being the list's.
#[implement(IRawElementProviderSimple)]
struct Hidden(isize);

impl IRawElementProviderSimple_Impl for Hidden_Impl {
    fn ProviderOptions(&self) -> windows::core::Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> windows::core::Result<IUnknown> {
        Err(windows::core::Error::empty())
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> windows::core::Result<VARIANT> {
        let hides = property == UIA_IsControlElementPropertyId || property == UIA_IsContentElementPropertyId;
        Ok(if hides { VARIANT::from(false) } else { VARIANT::default() })
    }

    fn HostRawElementProvider(&self) -> windows::core::Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(HWND(self.0 as _)) }
    }
}

/// Gives up a drag under way, as Escape does; whether there was one.
pub fn give_up() -> bool {
    let captured = unsafe { GetCapture() };
    let ours = !captured.is_invalid() && controls::class(captured) == CLASS;
    if ours {
        unsafe {
            let _ = ReleaseCapture();
        }
    }
    ours
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if message == WM_GETOBJECT && lparam.0 as i32 == UiaRootObjectId {
            let hidden: IRawElementProviderSimple = Hidden(hwnd.0 as isize).into();
            return UiaReturnRawElementProvider(hwnd, wparam, lparam, &hidden);
        }
        let kept = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Timeline;
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if !kept.is_null() {
                drop(Rc::from_raw(kept));
            }
        } else if !kept.is_null() {
            // One of its own, for as long as this runs: what it calls may have the view replaced.
            Rc::increment_strong_count(kept);
            let timeline = Rc::from_raw(kept);
            let mut answer = None;
            super::app::with(|app| answer = timeline.message(app, message, wparam, lparam));
            if let Some(answer) = answer {
                return answer;
            }
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}
