//! Printing: a page of the core's, laid out by the system's own web view (WebView2, which Windows 11 and
//! nearly every Windows 10 has) and given to Windows' print dialog. Where there is none, it opens in the
//! browser, to be printed from there.
//!
//! The web view is out of sight in the main window, and is let go of once the dialog has closed: its
//! processes would otherwise stay for as long as the app runs.

use std::cell::RefCell;

use lumenna_app::SaveFile;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PRINT_DIALOG_KIND_SYSTEM, CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_16, ICoreWebView2Controller,
    ICoreWebView2Environment,
};
use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler, NavigationCompletedEventHandler, WebMessageReceivedEventHandler,
};
use windows::Win32::Foundation::HWND;
use windows_webview2::Win32::Foundation::{E_FAIL, HWND as WebHwnd, RECT};
use windows_webview2::core::{HSTRING, Interface, PCWSTR, Result, w};

thread_local! {
    /// The web view with the page being printed.
    static PRINTING: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
}

/// Opens the print dialog on `page` over `owner`, else the page in the browser, saying so, else asks where
/// to save it.
pub fn print(owner: HWND, page: SaveFile) {
    let browse = page.clone();
    if with_web_view(owner, page).is_err() {
        in_browser(owner, &browse);
    }
}

fn in_browser(owner: HWND, page: &SaveFile) {
    let opened = super::sharing::written(page).is_ok_and(|path| super::system::open_outside(&path.display().to_string()));
    if opened {
        if let Some(app) = super::app::app() {
            app.say(&super::words().files.in_browser);
        }
    } else {
        super::settings::save(owner, page);
    }
}

/// Has a web view made, its answers coming as messages of this thread's: an error where there is none to make.
fn with_web_view(owner: HWND, page: SaveFile) -> Result<()> {
    let_go();
    // What it keeps of its own, which is nothing of the page: nothing here is loaded from an address.
    let kept = HSTRING::from(std::env::temp_dir().join("Lumenna").join("WebView2").as_path());
    let raw = owner.0;
    let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |failed, environment: Option<ICoreWebView2Environment>| {
        let (page, again) = (page.clone(), page);
        let done = failed.and_then(|()| environment.ok_or_else(|| E_FAIL.into())).and_then(|environment| controller(&environment, raw, page));
        if done.is_err() {
            in_browser(HWND(raw), &again);
        }
        Ok(())
    }));
    unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &kept, None, &made) }
}

fn controller(environment: &ICoreWebView2Environment, owner: *mut core::ffi::c_void, page: SaveFile) -> Result<()> {
    let made = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |failed, controller: Option<ICoreWebView2Controller>| {
        let done = failed.and_then(|()| controller.ok_or_else(|| E_FAIL.into())).and_then(|controller| lay_out(controller, &page));
        if done.is_err() {
            in_browser(HWND(owner), &page);
        }
        Ok(())
    }));
    unsafe { environment.CreateCoreWebView2Controller(WebHwnd(owner), &made) }
}

/// Lays `page` out in `controller`'s view, and opens the dialog once it is.
fn lay_out(controller: ICoreWebView2Controller, page: &SaveFile) -> Result<()> {
    let text = HSTRING::from(String::from_utf8_lossy(&page.bytes).as_ref());
    unsafe {
        controller.SetIsVisible(false)?;
        controller.SetBounds(RECT { left: 0, top: 0, right: 816, bottom: 1056 })?;
        let view = controller.CoreWebView2()?;
        // Said by the page as the dialog closes, whatever was chosen in it.
        let mut token = 0;
        view.add_WebMessageReceived(&WebMessageReceivedEventHandler::create(Box::new(|_, _| {
            // Not in the midst of its own call.
            if let Some(app) = super::app::app() {
                app.defer(|_| let_go());
            }
            Ok(())
        })), &mut token)?;
        view.add_NavigationCompleted(&NavigationCompletedEventHandler::create(Box::new(|view: Option<ICoreWebView2>, _| {
            let Some(view) = view else { return Ok(()) };
            view.ExecuteScript(w!("addEventListener('afterprint', () => chrome.webview.postMessage('printed'))"), None)?;
            view.cast::<ICoreWebView2_16>()?.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_SYSTEM)
        })), &mut token)?;
        // An older one, which shows no such dialog, is found out before anything is waited for.
        view.cast::<ICoreWebView2_16>()?;
        view.NavigateToString(&text)?;
    }
    PRINTING.set(Some(controller));
    Ok(())
}

fn let_go() {
    if let Some(controller) = PRINTING.take() {
        let _ = unsafe { controller.Close() };
    }
}
