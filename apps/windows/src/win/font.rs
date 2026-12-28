//! The system's message font, which the main window and every dialog are written in, so both
//! grow with Windows' Text size setting (Settings, Accessibility, Text size), not only with
//! DPI.
//!
//! `LUMENNA_TEXT_SCALE` multiplies it, for the UI tests: they check every dialog at the
//! largest Text size, 225%, without changing the person's own setting. `LUMENNA_WORK_AREA`
//! ("960x552", in pixels at 100%) makes the screen's work area no larger than that, for them too.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, GetDC, GetMonitorInfoW, GetTextExtentPoint32W, GetTextMetricsW, HFONT, HGDIOBJ, LOGFONTW,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, ReleaseDC, SelectObject,
    TEXTMETRICW,
};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::WindowsAndMessaging::{NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS};
use windows::core::PCWSTR;

/// The test override of Text size, if one is set.
fn scale_override() -> Option<f32> {
    std::env::var("LUMENNA_TEXT_SCALE").ok()?.parse::<f32>().ok().filter(|scale| *scale >= 1.0 && *scale <= 4.0)
}

/// The message font at `dpi`: its face, and its size with Text size applied.
pub fn message_font(dpi: u32) -> LOGFONTW {
    let mut metrics = NONCLIENTMETRICSW { cbSize: size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
    unsafe {
        let _ = SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, metrics.cbSize, Some((&raw mut metrics).cast()), 0, dpi);
    }
    let mut font = metrics.lfMessageFont;
    if let Some(scale) = scale_override() {
        font.lfHeight = (font.lfHeight as f32 * scale).round() as i32;
    }
    font
}

/// The font a dialog template names: the message font's face, and its size in points, which
/// the dialog manager scales by the monitor's DPI as it creates the dialog.
pub struct DialogFont {
    pub points: u16,
    pub face: String,
}

/// The message font as a dialog template takes it.
pub fn dialog_font() -> DialogFont {
    let font = message_font(96);
    let length = font.lfFaceName.iter().position(|&c| c == 0).unwrap_or(font.lfFaceName.len());
    let face = String::from_utf16_lossy(&font.lfFaceName[..length]);
    // At 96 DPI, a point is 96/72 pixels; lfHeight is the character height, negative.
    let points = (f64::from(font.lfHeight.unsigned_abs()) * 72.0 / 96.0).round() as u16;
    DialogFont { points: points.max(8), face: if face.is_empty() { "Segoe UI".to_owned() } else { face } }
}

/// The largest size up to `wanted` points at which `fits`, given the size and a letter's base
/// units, says a dialog fits: never under 8, which is as small as can be read.
pub fn largest(face: &str, wanted: u16, dpi: u32, fits: impl Fn(u16, (i32, i32)) -> bool) -> u16 {
    (8..=wanted).rev().find(|&points| fits(points, base_units(face, points, dpi))).unwrap_or(8)
}

/// The test override of the work area, in pixels at 100%, if one is set.
fn area_override() -> Option<(i32, i32)> {
    let set = std::env::var("LUMENNA_WORK_AREA").ok()?;
    let (width, height) = set.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

/// The DPI of `window` (the system's without one) and the work area of the monitor it is on
/// (the primary one without one): what a window has to fit.
pub fn screen(window: Option<HWND>) -> (u32, RECT) {
    unsafe {
        let monitor = match window {
            Some(window) => MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
            None => MonitorFromWindow(HWND::default(), MONITOR_DEFAULTTOPRIMARY),
        };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let dpi = window.map_or_else(|| GetDpiForSystem(), |window| GetDpiForWindow(window)).max(96);
        let mut work = info.rcWork;
        if let Some((width, height)) = area_override() {
            work.right = work.right.min(work.left + width * dpi as i32 / 96);
            work.bottom = work.bottom.min(work.top + height * dpi as i32 / 96);
        }
        (dpi, work)
    }
}

/// A font of `points` at `dpi`, for the caller to delete: of the height in pixels the dialog manager
/// makes of them, to the nearest. A pixel less is a dialog reckoned some twentieth shorter than it is.
pub fn create(face: &str, points: u16, dpi: u32) -> HFONT {
    let face: Vec<u16> = face.encode_utf16().chain(Some(0)).collect();
    let height = -((i32::from(points) * dpi as i32 + 36) / 72);
    unsafe { CreateFontW(height, 0, 0, 0, 400, 0, 0, 0, Default::default(), Default::default(), Default::default(), Default::default(), 0, PCWSTR(face.as_ptr())) }
}

/// A font's dialog base units at `dpi`: the average width of its letters and its height, in
/// pixels, as the dialog manager reckons them.
pub fn base_units(face: &str, points: u16, dpi: u32) -> (i32, i32) {
    unsafe {
        let font = create(face, points, dpi);
        let dc = GetDC(None);
        let old = SelectObject(dc, HGDIOBJ(font.0));
        let mut metrics = TEXTMETRICW::default();
        let _ = GetTextMetricsW(dc, &mut metrics);
        let letters: Vec<u16> = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz".encode_utf16().collect();
        let mut size = Default::default();
        let _ = GetTextExtentPoint32W(dc, &letters, &mut size);
        SelectObject(dc, old);
        ReleaseDC(None, dc);
        let _ = DeleteObject(HGDIOBJ(font.0));
        ((size.cx / 26 + 1) / 2, metrics.tmHeight)
    }
}
