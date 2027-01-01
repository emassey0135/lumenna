//! The main window: three panes and a status line, the menu bar, and the message loop.
//!
//! The panes are the places (a tree), the view for the place chosen, and the chosen task's
//! details, as Outlook and Explorer lay theirs out. **F6 and Shift+F6 move between them.**
//! Nothing provides that for free — the dialog manager does Tab, arrows, Escape and
//! mnemonics only — and without it a screen reader user reaches the details by tabbing
//! through everything in between.
//!
//! The status line along the bottom is a live region: what a change did is written there
//! and read out, after the row focus moved to.
//!
//! Closing the first window hides it; the app stays resident, syncing, until Exit. One opened beside it
//! (`screens.rs`) goes as it closes.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use lumenna_records::{Change, Result};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, CreateFontIndirectW, DeleteObject, GetDC, GetTextMetricsW, HBRUSH, HFONT, LOGFONTW,
    ReleaseDC, SelectObject, TEXTMETRICW,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Controls::{
    ICC_BAR_CLASSES, ICC_DATE_CLASSES, ICC_HOTKEY_CLASS, ICC_STANDARD_CLASSES, ICC_TAB_CLASSES, ICC_TREEVIEW_CLASSES, INITCOMMONCONTROLSEX,
    InitCommonControlsEx, LIM_LARGE, LIM_SMALL, LoadIconMetric, NM_RCLICK, NMHDR,
    WC_STATICW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::System::SystemServices::{SS_ENDELLIPSIS, SS_NOPREFIX};
use windows::Win32::UI::Controls::{EM_SETSEL, EM_UNDO};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use lumenna_app::{Abilities, ActingOn, Capitals, FilePurpose};
use lumenna_ffi::ShellEvent;

use super::asking;
use super::block_form;
use super::blocks::BlockList;
use super::clock::Formats;
use super::{pairing, proposal, reminders, swatch, system};
use super::shell::{Relay, WM_TURN};
use super::controls::{self, rect};
use super::core::{Poster, WM_EVENT, WM_SAY, said, taken};
use super::toast::{Answered, Toasts, WM_REMINDER};
use super::dark;
use super::day::DayView;
use super::font;
use super::help;
use super::detail::Detail;
use super::menu;
use super::prompts;
use super::quick_add;
use super::sidebar::Sidebar;
use super::tasks::TaskList;
use super::screens::{self, Screen};
use super::{settings, sharing};
use super::shortcuts;
use lumenna_app::hotkeys::{self, HotKind};
use super::tray::{self, WM_SHOW_RUNNING, WM_TRAY};
use super::view::{Metrics, View};
use super::{a11y, core::sentence};
use lumenna_records::calendar_accounts::ComesBack;
use lumenna_records::hooks::{HookAbilities, HookPrograms};
use lumenna_records::places::{Place, SidebarGroup};
use lumenna_records::reminders::ReminderFiring;
use crate::{keys, profile, speech};
use lumenna_app::keys::Runs;

/// Runs a deferred action: something a notification asked for that changes the window it
/// came from, so it waits until that window has finished sending it.
const WM_DEFERRED: u32 = WM_APP + 3;

/// Runs what a thread beside the window finished, on the window's thread: a backup taken, the
/// reminders due.
pub const WM_THEN: u32 = WM_APP + 9;

/// The app's icon, as build.rs embeds it.
pub const ICON: u16 = 1;

const TIMER_REFRESH: usize = 1;
/// Looks every 50 milliseconds whether the app is still, to write the field being typed in
/// where the app's value differs.
const TIMER_SETTLE: usize = 3;
/// Looks every 50 milliseconds whether the app is still, to do a way in from outside.
const TIMER_LAUNCH: usize = 4;
/// Gives up waiting for the windows beside the first to close as Lumenna exits.
const TIMER_LEAVE: usize = 5;

/// Lumenna is exiting: a window beside the first closes, whatever is open over it.
const WM_LEAVE: u32 = WM_APP + 10;

/// Something to do once the notification being handled has returned.
type Deferred = Box<dyn FnOnce(&App)>;

/// Something a thread beside the window hands back to it to finish.
pub type Then = Box<dyn FnOnce(&App) + Send>;

/// What this device's hooks are given to act with here: this window's own toasts, and programs.
struct Hooks(Poster);

impl lumenna_ffi::Hands for Hooks {
    fn abilities(&self) -> HookAbilities {
        HookAbilities { runs: true, programs: HookPrograms::Any, shortcuts: false, apps: false }
    }

    fn notify(&self, text: &str) -> Option<String> {
        let (text, window) = (text.to_owned(), self.0);
        use std::sync::mpsc::RecvTimeoutError;
        let (answer, answered) = std::sync::mpsc::channel();
        // Posted and not sent: Windows' notifications are another process's, which nothing handling a
        // message sent from another thread may call.
        let then: Then = Box::new(move |app: &App| {
            let _ = answer.send(app.toasts.as_ref().filter(|toasts| toasts.allowed()).map(|toasts| toasts.hook(&text, window)));
        });
        window.send(WM_THEN, then);
        match answered.recv_timeout(std::time::Duration::from_secs(5)) {
            // Not answered yet, it is given once the window gets to it.
            Ok(Some(Ok(()))) | Err(RecvTimeoutError::Timeout) => None,
            Ok(Some(Err(error))) => Some(error.message()),
            // None may be shown, or the window went before it could be.
            Ok(None) | Err(RecvTimeoutError::Disconnected) => Some(super::words().hooks.notifications_off.clone()),
        }
    }
}

/// The icon chosen from the keyboard: `NIN_SELECT | NINF_KEY`, which the bindings lack.
const NIN_KEYSELECT: u32 = windows::Win32::UI::Shell::NIN_SELECT | 1;

/// A dialog's own status line, while the dialog is in front.
struct Live {
    status: HWND,
    /// Closed by the app this turn: what it says now waits for the dialog to go.
    closing: bool,
    after: Vec<String>,
}

/// The view in the middle pane.
#[derive(Clone)]
pub enum Content {
    Tasks(Rc<TaskList>),
    Day(Rc<DayView>),
    Blocks(Rc<BlockList>),
}

impl Content {
    fn view(&self) -> &dyn View {
        match self {
            Self::Tasks(view) => &**view,
            Self::Day(view) => &**view,
            Self::Blocks(view) => &**view,
        }
    }
}

/// What every window has of the app's, handed to the thread of one opened beside another.
pub struct Shared {
    device: Arc<lumenna_ffi::Device>,
    directory: std::path::PathBuf,
}

pub struct App {
    /// This window's screen of the Crux app, over this profile's store: what it shows, and where it
    /// sends what the person does.
    pub crux: Screen,
    /// The store as the app's own connection holds it, for what runs without the screens:
    /// reminders, backups.
    device: Arc<lumenna_ffi::Device>,
    /// Where the profile is.
    pub directory: std::path::PathBuf,
    /// The last turn's sequence and its landing count: focus moves only when the count does.
    seq: Cell<u32>,
    landing: Cell<u32>,
    /// The app's count of the times a command went somewhere (`ViewModel::went`), as last drawn.
    went: Cell<u32>,
    /// Whether the app's open question is being asked now.
    asking: Cell<bool>,
    /// The number of the question last asked (`Asking::number`), and whether it has been
    /// answered since: a new number is a new question, and a refusal of one answered asks again.
    asked: Cell<u32>,
    answered: Cell<bool>,
    /// The app's block form, while its dialog is open.
    block_form: RefCell<Option<Rc<block_form::Form>>>,
    /// The app's proposal screen, while its dialog is open.
    proposal: RefCell<Option<Rc<proposal::Screen>>>,
    /// The status lines of the dialogs open in front, the frontmost last: where what the app
    /// says goes.
    live: RefCell<Vec<Live>>,
    pub main: HWND,
    accelerators: HACCEL,
    font: Cell<HFONT>,
    /// The message font's height and face the font was made from, to tell whether a setting
    /// change changed it.
    font_made_from: Cell<(i32, [u16; 32])>,
    metrics: Cell<Metrics>,
    panes: [HWND; 3],
    status: HWND,
    pub sidebar: Sidebar,
    content: RefCell<Option<Content>>,
    pub detail: Detail,
    /// The screen's own actions, above the list (`toolbar.rs`).
    pub toolbar: super::toolbar::Toolbar,
    deferred: RefCell<VecDeque<Deferred>>,
    /// Where focus was when the window was last active, to put it back on return.
    last_focus: Cell<HWND>,
    /// The Settings sheet, while it is open.
    settings: RefCell<Option<Rc<settings::Sheet>>>,
    /// The pairing dialog, while it is open.
    pairing: RefCell<Option<Rc<pairing::Pairing>>>,
    icon: HICON,
    taskbar_created: u32,
    /// Windows' notifications, for reminders: the first window's alone, and `None` where Windows has
    /// none to give.
    toasts: Option<Toasts>,
    /// Whether this process gives this device's reminders: another may.
    reminders: Cell<bool>,
    /// A task's or block's reminder list, while its dialog is open.
    reminder_list: RefCell<Option<Rc<reminders::Reminders>>>,
    /// Quick add, while its dialog is open.
    quick_add: RefCell<Option<Rc<quick_add::QuickAdd>>>,
    /// Seconds since the app started, for what is done every few of them.
    ticks: Cell<u32>,
    /// A way in from outside (`--launch`, a Jump List's task) waiting for the app to be still.
    launching: RefCell<Option<String>>,
    /// One in the afternoon as Windows writes it, to tell when its clock changed.
    clock: RefCell<String>,
    /// Whether the reminders due are being asked for off the window's thread now.
    delivering: Cell<bool>,
    /// Whether what it drew last was dark.
    dark: Cell<bool>,
    /// Whether Lumenna is exiting, once the windows beside this one have closed.
    leaving: Cell<bool>,
}

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

/// This thread's window, if it has started. Cloned out, so no borrow is held while it runs — window
/// procedures are re-entered whenever a control sends a notification.
pub fn app() -> Option<Rc<App>> {
    APP.with(|app| app.borrow().clone())
}

pub fn run() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_TREEVIEW_CLASSES | ICC_TAB_CLASSES | ICC_HOTKEY_CLASS | ICC_DATE_CLASSES | ICC_BAR_CLASSES,
        };
        let _ = InitCommonControlsEx(&controls);
    }
    let mut arguments = profile::arguments(std::env::args().skip(1));
    // A package's Jump List hands its arguments to Windows' activation, not the command line.
    if arguments.launch.is_none() {
        arguments.launch = profile::arguments(super::package::launched_with()).launch;
    }
    let Some(directory) = profile::directory(arguments.profile) else {
        prompts::fail(HWND::default(), &super::words().no_data_folder);
        return;
    };
    let Some(_instance) = tray::claim(&directory, arguments.launch.as_deref()) else { return };
    let device = match lumenna_ffi::Device::new(directory.display().to_string()) {
        Ok(device) => device,
        Err(error) => {
            prompts::fail(HWND::default(), &lumenna_ffi::store_unopened(sentence(&error)));
            return;
        }
    };
    let Some(app) = App::create(device, directory.clone(), &tray::class_name(&directory)) else { return };
    APP.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&app)));
    if arguments.no_shortcuts {
        shortcuts::leave_to_another_copy();
    }
    // Opened at sign-in: by the Run key with `--background`, or by a package's startup task.
    // A way in from outside is shown, whatever else it was started with.
    app.start(arguments.launch.is_none() && (arguments.background || super::package::started_at_sign_in()));
    if let Some(id) = arguments.launch {
        app.launch(id);
    }
    message_loop(&app);
    screens::remove(0);
    app.device.stop_hooks();
    APP.with(|slot| slot.borrow_mut().take());
}

/// A window beside the others drawing `screen`, on what it `shows`, until it closes: its whole thread.
pub fn run_beside(screen: Screen, shared: Shared, shows: String) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let number = screen.number;
    if let Some(main) = main_window("LumennaBeside") {
        let app = App::build(main, screen, shared, None);
        APP.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&app)));
        // From now, when there is something to take what is sent to it.
        screens::add(number, main);
        // Shown first, since focus stays only in a window that is.
        app.show_window();
        // The first event of its screen.
        app.crux.send(ShellEvent::Window(shows));
        app.present(app.crux.view().place.unwrap_or(Place::Today));
        app.focus_content();
        message_loop(&app);
        app.crux.close();
        APP.with(|slot| slot.borrow_mut().take());
    }
    screens::remove(number);
    unsafe {
        CoUninitialize();
    }
    if let Some(first) = screens::of(0) {
        let then: Then = Box::new(App::one_closed);
        first.send(WM_THEN, then);
    }
}

/// Every setting as the app holds it this moment, with what its field shows: empty until the
/// app has them.
pub fn current_settings() -> Vec<(lumenna_records::Setting, String)> {
    app()
        .and_then(|app| app.crux.view().settings)
        .map(|settings| settings.settings.into_iter().map(|shown| (shown.setting, shown.typed)).collect())
        .unwrap_or_default()
}

/// Runs `then` with the window, from a dialog that holds no reference to it.
pub fn with(then: impl FnOnce(&App)) {
    if let Some(app) = app() {
        then(&app);
    }
}

/// Sends what the person did to the app, from a dialog that holds no reference to the window.
pub fn send(event: ShellEvent) {
    if let Some(app) = app() {
        app.crux.send(event);
    }
}

fn message_loop(app: &App) {
    let mut message = MSG::default();
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let ours = controls::within(app.main, message.hwnd);
            if ours && TranslateAcceleratorW(app.main, app.accelerators, &message) != 0 {
                continue;
            }
            // The dialog manager, over the whole window: Tab and Shift+Tab through every
            // pane, mnemonics, Enter and Escape.
            if ours && IsDialogMessageW(app.main, &message).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// The app's own icon (build.rs), at the sizes this display wants: the small one for the title bar and the
/// notification area, the large for Alt+Tab.
fn icons() -> (HICON, HICON) {
    // Loaded once, for every window there will be.
    static LOADED: OnceLock<(isize, isize)> = OnceLock::new();
    let load = |size| unsafe {
        LoadIconMetric(Some(controls::instance()), PCWSTR(ICON as usize as _), size)
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
    };
    let (small, large) = LOADED.get_or_init(|| (load(LIM_SMALL).0 as isize, load(LIM_LARGE).0 as isize));
    (HICON(*small as _), HICON(*large as _))
}

/// A main window of this thread's, with its menu bar and nothing in it yet, of the class `class`.
fn main_window(class: &str) -> Option<HWND> {
    let instance = controls::instance();
    let (icon, large) = icons();
    let class = HSTRING::from(class);
    unsafe {
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let background = HBRUSH((COLOR_BTNFACE.0 + 1) as usize as _);
        let main_class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(main_procedure),
            hInstance: instance,
            hIcon: large,
            hIconSm: icon,
            hCursor: cursor,
            hbrBackground: background,
            lpszClassName: windows::core::PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&main_class);
        let pane_class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(pane_procedure),
            hInstance: instance,
            hCursor: cursor,
            hbrBackground: background,
            lpszClassName: w!("LumennaPane"),
            ..Default::default()
        };
        RegisterClassExW(&pane_class);
    }
    let main = unsafe {
        CreateWindowExW(
            WS_EX_CONTROLPARENT,
            &class,
            &HSTRING::from(&super::words().metadata.name),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1100,
            720,
            None,
            Some(menu::bar()),
            Some(instance),
            None,
        )
        .ok()?
    };
    fit_to_screen(main);
    Some(main)
}

impl App {
    /// The first window, over an app of its own.
    fn create(device: lumenna_ffi::Device, directory: std::path::PathBuf, class: &str) -> Option<Rc<Self>> {
        // Before any window, so menus are made in the mode.
        dark::refresh();
        let main = main_window(class)?;
        screens::add(0, main);
        let relay = Arc::new(Relay);
        // Before the app starts, so its settings list them.
        device.run_hooks_by(Arc::new(Hooks(Poster::new(main))));
        let crux = match lumenna_ffi::App::new(&device, "windows".to_owned(), Arc::new(Formats), relay) {
            Ok(crux) => crux,
            Err(error) => {
                prompts::fail(main, &lumenna_app::words::could_not_start(&sentence(&error)));
                return None;
            }
        };
        crux.send(ShellEvent::Clock(proposal::style()));
        // Title Case, as Windows writes its buttons and menus.
        crux.send(ShellEvent::Capitals(Capitals::Title));
        // A task list's rows have the tree's checkboxes, which say a task is done: the app's
        // lines leave it out.
        crux.send(ShellEvent::Checkboxes(true));
        // What a shell that never says can, links, and it comes with a `lum` for Claude Desktop.
        crux.send(ShellEvent::Abilities(Abilities { links: true, claude_desktop: true, draws: true, prints: true, browser: ComesBack::ToAPort, windows: true, ..Abilities::default() }));
        // How pairing's sentences call this device; it finds devices on its own network.
        crux.send(ShellEvent::PairingAs { called: super::words().this_device.clone(), nearby: true });
        // Whether it opens at sign-in, the app's setting of keeping Lumenna running.
        crux.send(settings::background(&directory));
        // Resident, so in front for as long as it runs: the device's sync process once another
        // device is paired, which then answers the command surface at the profile's pipe, as
        // the daemon would, so Emacs and the BTSpeak app reach it.
        crux.serve_commands(lumenna_app::words::lumenna_for("Windows"), system::computer_name());
        Some(Self::build(main, Screen::first(crux), Shared { device: Arc::new(device), directory }, Toasts::new()))
    }

    /// What is in the window `main`, drawing `crux`.
    fn build(main: HWND, crux: Screen, shared: Shared, toasts: Option<Toasts>) -> Rc<Self> {
        let instance = controls::instance();
        let pane = |name: &str| unsafe {
            CreateWindowExW(
                WS_EX_CONTROLPARENT,
                w!("LumennaPane"),
                &HSTRING::from(name),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
                0,
                0,
                0,
                0,
                Some(main),
                None,
                Some(instance),
                None,
            )
            .unwrap_or_default()
        };
        // In this order, which is also the order Tab goes through them.
        let words = super::words();
        let panes = [pane(&words.places), pane(&words.list), pane(&words.details.title)];
        let status = controls::create(main, WC_STATICW, "", SS_NOPREFIX.0 | SS_ENDELLIPSIS.0, 0, 0);
        a11y::make_live(status);
        let sidebar = Sidebar::create(panes[0]);
        let detail = Detail::create(panes[2]);
        // The screen's own actions, between the places and the list in Tab's order as on the screen.
        let toolbar = super::toolbar::Toolbar::create(main);
        unsafe {
            let _ = SetWindowPos(toolbar.hwnd, Some(panes[0]), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        let app = Rc::new(Self {
            crux,
            device: shared.device,
            directory: shared.directory,
            seq: Cell::new(0),
            landing: Cell::new(0),
            went: Cell::new(0),
            asking: Cell::new(false),
            asked: Cell::new(0),
            answered: Cell::new(false),
            block_form: RefCell::new(None),
            proposal: RefCell::new(None),
            live: RefCell::new(Vec::new()),
            main,
            accelerators: menu::accelerators(),
            font: Cell::new(HFONT::default()),
            font_made_from: Cell::new((0, [0; 32])),
            metrics: Cell::new(Metrics { scale: 1.0, line: 16, field: 24, button: 26 }),
            panes,
            status,
            sidebar,
            content: RefCell::new(None),
            detail,
            toolbar,
            deferred: RefCell::new(VecDeque::new()),
            last_focus: Cell::new(HWND::default()),
            settings: RefCell::new(None),
            pairing: RefCell::new(None),
            icon: icons().0,
            taskbar_created: tray::taskbar_created(),
            toasts,
            reminders: Cell::new(false),
            reminder_list: RefCell::new(None),
            quick_add: RefCell::new(None),
            ticks: Cell::new(0),
            launching: RefCell::new(None),
            clock: RefCell::new(lumenna_ffi::Locale::time(&Formats, 13, 0)),
            delivering: Cell::new(false),
            dark: Cell::new(dark::on()),
            leaving: Cell::new(false),
        });
        app.update_font();
        dark::window(main);
        app
    }

    /// What a window opened beside this one has of the app's.
    pub fn shared(&self) -> Shared {
        Shared { device: Arc::clone(&self.device), directory: self.directory.clone() }
    }

    /// Whether this is the first window, which the app's own things are.
    fn is_first(&self) -> bool {
        self.crux.number == 0
    }

    /// Shows the window on Today — unless started in the background, at sign-in, when it
    /// waits in the notification area — and starts what runs beside it.
    fn start(&self, background: bool) {
        self.go(Place::Today, true);
        unsafe {
            if !background {
                let _ = ShowWindow(self.main, SW_SHOWDEFAULT);
            }
            let _ = SetTimer(Some(self.main), TIMER_REFRESH, 1000, None);
        }
        tray::add_icon(self.main, self.icon);
        super::jump_list::publish(self.directory.clone());
        let taken = shortcuts::register_all(self.main);
        self.back_up_if_due();
        self.give_reminders();
        if !taken.is_empty() {
            self.say(&hotkeys::taken(&taken, shortcuts::another_copy_open(self.main)));
        }
    }

    // -------------------------------------------------------------------------------------
    // Saying, failing, changing
    // -------------------------------------------------------------------------------------

    /// Writes a sentence on the status line, which reads it out: the proposal screen's own
    /// while it is open, since a dialog in front hides the window's.
    pub fn say(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let status = {
            let mut live = self.live.borrow_mut();
            match live.last_mut() {
                // Closing: said where it goes next, once the dialog has gone.
                Some(top) if top.closing => return top.after.push(text.to_owned()),
                Some(top) => top.status,
                None => self.status,
            }
        };
        controls::set_text(status, text);
        a11y::changed(status);
    }

    /// A dialog with a status line of its own opens: what the app says goes there until it
    /// closes, since a dialog in front hides the window's.
    pub fn open_live(&self, status: HWND) {
        self.live.borrow_mut().push(Live { status, closing: false, after: Vec::new() });
    }

    /// The dialog showing `status` now says through `to`: a property sheet's page turned.
    pub fn move_live(&self, status: HWND, to: HWND) {
        if let Some(live) = self.live.borrow_mut().iter_mut().find(|live| live.status == status) {
            live.status = to;
        }
    }

    /// The dialog showing `status` is closing: what the app says now is said once it has gone.
    pub fn closing_live(&self, status: HWND) {
        if let Some(live) = self.live.borrow_mut().iter_mut().find(|live| live.status == status) {
            live.closing = true;
        }
    }

    /// The dialog showing `status` has gone: what was said as it closed is said where it goes
    /// next.
    pub fn close_live(&self, status: HWND) {
        let after = {
            let mut live = self.live.borrow_mut();
            let Some(at) = live.iter().position(|live| live.status == status) else { return };
            live.remove(at).after
        };
        self.say(&after.join(" "));
    }

    /// Says what a change did, and anything else worth saying.
    pub fn say_change(&self, change: &Change) {
        self.say(&speech::sentence(&speech::announcement(&change.announcement, &change.notices)));
    }

    pub fn fail(&self, message: &str) {
        prompts::fail(self.main, message);
    }

    /// The store changed outside the app — a reminder's button, written through the device:
    /// the app takes it in.
    pub fn store_changed(&self) {
        self.crux.tick();
    }

    /// A turn the app left: drawn, its question asked once the app is still, then what it
    /// says said.
    fn take_turn(&self, turn: lumenna_ffi::Turn) {
        // A stale turn leaves the newest taken as it was.
        if turn.seq <= self.seq.get() {
            return;
        }
        self.seq.set(turn.seq);
        let landed = turn.view.landing != self.landing.replace(turn.view.landing);
        // What the app holds this moment, ahead of any turn still queued: where it is, and
        // which of its dialogs are open.
        let now = self.crux.view();
        self.follow(now.place.clone());
        // A command went to a place or a day: focus goes into it, wherever it was.
        if self.went.replace(now.went) != now.went
            && let Some(content) = self.content()
        {
            controls::focus(content.view().focus_target());
        }
        self.sidebar.draw(self, &turn.view);
        if self.toolbar.draw(&now.screen_actions) {
            self.layout();
        }
        let still = self.crux.is_still();
        // Once the app is still the details are drawn as it holds them now: this turn may be from
        // before the last typing, with others still in the window's queue.
        let mut typing = if still { self.detail.draw(&now, &self.crux.lines(), true) } else { self.detail.draw(&turn.view, &turn.lines, false) };
        let list = self.task_list().filter(|list| turn.view.place.as_ref().is_some_and(|place| place.id() == list.place().id()));
        if let Some(list) = &list {
            list.draw(self, &turn.view, &turn.lines, landed);
        }
        if let Some(blocks) = self.blocks().filter(|_| turn.view.place == Some(Place::Blocks)) {
            blocks.draw(self, &turn.view, &turn.lines, landed);
        }
        let day = self.day().filter(|_| turn.view.place == Some(Place::Today));
        if let Some(day) = &day {
            day.draw(self, &turn.view, &turn.lines, landed);
        }
        let form = self.block_form.borrow().clone();
        if let Some(form) = &form {
            typing |= form.draw(self, &now, still);
        }
        let screen = self.proposal.borrow().clone();
        if let Some(screen) = &screen {
            screen.draw(self, now.proposal.as_ref());
        }
        if let Some(sheet) = self.settings_open() {
            sheet.draw(self, &now, &self.crux.lines(), still);
        }
        let pairing = self.pairing.borrow().clone();
        if let Some(pairing) = pairing {
            pairing.draw(self, now.devices.as_ref().and_then(|devices| devices.pairing.as_ref()));
        }
        // Quick add closed by the app, its task added: what it says waits for the dialog to go,
        // which hides nothing of the window's but takes focus with it.
        let adding = self.quick_add.borrow().clone();
        let added = adding.as_ref().is_some_and(|open| {
            open.draw(self, &now);
            now.line.is_none()
        });
        let open_list = self.reminder_list.borrow().clone();
        if let Some(open_list) = &open_list {
            open_list.draw(self, now.reminders.as_ref(), &self.crux.lines(), &now.reminders_held);
        }
        if typing {
            unsafe {
                let _ = SetTimer(Some(self.main), TIMER_SETTLE, 50, None);
            }
        }
        // Opening at sign-in as the person chose it, done, and the app told how it went.
        if let Some(on) = turn.background {
            settings::keep_running(self, on);
        }
        // A meeting or a block's place, opened by whatever Windows has for it: its browser, or the
        // app that calls.
        for opening in turn.opening {
            self.defer(move |app| {
                if !opening.addresses.iter().any(|address| super::system::open_outside(address)) {
                    app.say(&opening.unopened);
                }
            });
        }
        for shows in turn.windows {
            self.defer(move |app| screens::open_beside(app, shows));
        }
        // An export the app made, saved where the person chooses, an event for somebody else given to
        // the Share sheet, and a page to print, once this turn is drawn.
        for file in turn.files {
            self.defer(move |app| match file.purpose {
                FilePurpose::Print => super::printing::print(app.owner(), file),
                FilePurpose::Share if sharing::share(app.owner(), &file).is_ok() => {}
                FilePurpose::Keep | FilePurpose::Share => settings::save(app.owner(), &file),
            });
        }
        let opens = (turn.view.block_form.is_some() && form.is_none())
            || (turn.view.proposal.is_some() && screen.is_none())
            || (turn.view.reminders.is_some() && open_list.is_none());
        if (self.to_ask(&now) || opens) && !self.asking.get() {
            self.defer(App::ask);
        }
        // The tree says a row it folded itself is expanded or collapsed; a proposal about to
        // open is said by its screen, once it is up.
        let folded = self.content().is_some_and(|content| content.view().took_fold()) | self.sidebar.folded_by_tree.replace(false);
        let opening = turn.view.proposal.as_ref().filter(|_| screen.is_none()).map(|p| p.announcement.clone());
        let said: Vec<String> = turn
            .said
            .into_iter()
            .filter(|said| !(folded && (*said == lumenna_records::words::folded_said(true) || *said == lumenna_records::words::folded_said(false))))
            .filter(|said| opening.as_ref() != Some(said))
            .collect();
        let said = said.join(" ");
        if added {
            self.defer(move |app| app.say(&said));
        } else {
            self.say(&said);
        }
    }

    /// Where the app went by itself — a place merged or deleted, the day — the window
    /// goes too. Judged by where the app is now: a turn made before the person opened a place
    /// still names the one they left.
    fn follow_place(&self) {
        self.follow(self.crux.view().place);
    }

    fn follow(&self, place: Option<Place>) {
        let Some(now) = place else { return };
        match self.place_shown() {
            Some(shown) if shown.id() == now.id() => {
                // Renamed, here or elsewhere: the same list, focus and what is typed in it left
                // alone.
                if shown != now
                    && let Some(list) = self.task_list()
                {
                    self.set_title(&now.title());
                    list.rename(now);
                }
            }
            _ => {
                // Focus in the list of a place that has gone goes to the list shown instead.
                let had_focus = controls::within(self.panes[1], controls::focused());
                self.present(now);
                if had_focus && let Some(content) = self.content() {
                    controls::focus(content.view().focus_target());
                }
            }
        }
    }

    /// Whether the app's open question is one to ask now: a new one, by its number, or the one
    /// last answered, refused (`Asking::number`). The same question while its answer is written
    /// is not asked again.
    fn to_ask(&self, now: &lumenna_app::ViewModel) -> bool {
        now.asking.as_ref().is_some_and(|asking| asking.number != self.asked.get() || (asking.refusal.is_some() && self.answered.get()))
    }

    /// The question it is answering has been answered: a refusal now asks it again.
    pub fn answered(&self) {
        self.answered.set(true);
    }

    /// Asks the app's open question, or opens the dialog of the app's it has open: the block
    /// form, a proposal's screen, a reminder list.
    fn ask(&self) {
        if self.asking.get() {
            return;
        }
        // Only a question counts as asking: a dialog of the app's — a reminder list — asks
        // questions of its own while it is open.
        let now = self.crux.view();
        if let Some(asking) = now.asking.as_ref().filter(|_| self.to_ask(&now)) {
            self.asked.set(asking.number);
            self.answered.set(false);
            self.asking.set(true);
            asking::ask(self);
            self.asking.set(false);
            // Another opened while that one was up: no turn may be coming to ask it.
            if self.to_ask(&self.crux.view()) {
                self.defer(App::ask);
            }
        } else if let Some(form) = now.block_form.filter(|_| self.block_form.borrow().is_none()) {
            block_form::run(self, form);
        } else if let Some(screen) = now.proposal.filter(|_| self.proposal.borrow().is_none()) {
            proposal::run(self, screen);
        } else if let Some(list) = now.reminders.filter(|_| self.reminder_list.borrow().is_none()) {
            reminders::run(self, list);
        }
    }

    /// Does a way in from outside (`lumenna_records::launch`), with the window shown: once the
    /// app is still, so it runs over the store the app has read.
    pub fn launch(&self, id: String) {
        // Quick add open already is what New Task shows, as it was typed.
        if let Some(open) = self.quick_add.borrow().clone().filter(|_| id == "new-task") {
            return open.show();
        }
        self.show_window();
        *self.launching.borrow_mut() = Some(id);
        unsafe {
            let _ = SetTimer(Some(self.main), TIMER_LAUNCH, 50, None);
        }
    }

    /// Hands the app the way in waiting, once it is still; once still again, the app having
    /// opened its quick-add line (New Task) opens the window's quick add, which draws it. Any
    /// question it asked is asked as every question is.
    fn launch_when_still(&self) {
        if !self.crux.is_still() {
            return;
        }
        let waiting = self.launching.borrow_mut().take();
        if let Some(id) = waiting {
            match lumenna_ffi::from_outside(id) {
                Ok(event) => self.crux.send(event),
                Err(why) => prompts::fail(self.main, &why),
            }
            return;
        }
        unsafe {
            let _ = KillTimer(Some(self.main), TIMER_LAUNCH);
        }
        if self.crux.view().line.is_some() && self.quick_add.borrow().is_none() {
            self.quick_add(false);
        }
    }

    /// Once the app is still, the field being typed in takes the app's value where it differs:
    /// a change from elsewhere, or the app's own correction of what was typed.
    fn settle_typing(&self) {
        if !self.crux.is_still() {
            return;
        }
        unsafe {
            let _ = KillTimer(Some(self.main), TIMER_SETTLE);
        }
        let now = self.crux.view();
        self.detail.draw(&now, &self.crux.lines(), true);
        let form = self.block_form.borrow().clone();
        if let Some(form) = form {
            form.draw(self, &now, true);
        }
    }

    /// Quick add opens, or closes.
    pub fn open_quick_add(&self, open: Option<Rc<quick_add::QuickAdd>>) {
        *self.quick_add.borrow_mut() = open;
    }

    /// A reminder list's dialog opens, or closes.
    pub fn open_reminders(&self, list: Option<Rc<reminders::Reminders>>) {
        *self.reminder_list.borrow_mut() = list;
    }

    /// The pairing dialog opens, or closes.
    pub fn open_pairing(&self, pairing: Option<Rc<pairing::Pairing>>) {
        *self.pairing.borrow_mut() = pairing;
    }

    /// Settings opens, or closes.
    pub fn open_settings(&self, sheet: Option<Rc<settings::Sheet>>) {
        *self.settings.borrow_mut() = sheet;
    }

    /// Settings, while it is open.
    pub fn settings_open(&self) -> Option<Rc<settings::Sheet>> {
        self.settings.borrow().clone()
    }

    /// Every setting as the core describes it — its name, what it takes, what it can be — for
    /// a settings page to lay itself out by before the app's own arrive.
    pub fn described_settings(&self) -> Vec<lumenna_records::Setting> {
        self.device.settings(None).map(|list| list.settings).unwrap_or_default()
    }

    /// Takes the automatic backup if one is due, off the window's thread, saying so only if it
    /// failed.
    fn back_up_if_due(&self) {
        let device = Arc::clone(&self.device);
        let window = Poster::new(self.main);
        std::thread::spawn(move || {
            if let Err(error) = device.back_up_if_due() {
                window.say(lumenna_records::words::backup_failed(&sentence(&error)));
            }
        });
    }

    /// Takes a backup now, into this device's backups, as the automatic ones are, off the
    /// window's thread; then says where, over whatever is in front, or why it failed.
    pub fn back_up(&self) {
        let device = Arc::clone(&self.device);
        let window = Poster::new(self.main);
        std::thread::spawn(move || {
            let done: Result<String> =
                device.backup().map(|done| speech::sentence(&speech::announcement(&done.announcement, &done.notices)));
            let then: Then = Box::new(move |app: &App| match done {
                Ok(said) => app.say(&said),
                Err(error) => prompts::fail(app.owner(), &sentence(&error)),
            });
            window.send(WM_THEN, then);
        });
    }

    /// What dialogs this window opens are owned by: the dialog in front, else the window.
    pub fn owner(&self) -> HWND {
        let status = self.live.borrow().last().map(|live| live.status);
        status.map_or(self.main, |status| unsafe { GetAncestor(status, GA_ROOT) })
    }

    /// The proposal screen's dialog opens, or closes.
    pub fn open_proposal(&self, screen: Option<Rc<proposal::Screen>>) {
        *self.proposal.borrow_mut() = screen;
    }

    /// The block form's dialog opens, or closes.
    pub fn open_block_form(&self, form: Option<Rc<block_form::Form>>) {
        *self.block_form.borrow_mut() = form;
    }

    /// The block form's dialog, while it is open: what a refusal is said over.
    pub fn block_form_window(&self) -> Option<HWND> {
        self.block_form.borrow().as_ref().and_then(|form| form.window())
    }

    /// Runs `action` once the notification being handled has returned.
    pub fn defer(&self, action: impl FnOnce(&App) + 'static) {
        self.deferred.borrow_mut().push_back(Box::new(action));
        unsafe {
            let _ = PostMessageW(Some(self.main), WM_DEFERRED, WPARAM(0), LPARAM(0));
        }
    }

    /// Opens a popup menu of `(command, text)` at a point on screen, and returns the command
    /// chosen.
    pub fn popup(&self, items: &[(u16, &str)], at: POINT) -> Option<u16> {
        let popup = menu::popup(items);
        let chosen = unsafe {
            let chosen = TrackPopupMenuEx(popup, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, self.main, None);
            let _ = DestroyMenu(popup);
            chosen.0
        };
        u16::try_from(chosen).ok().filter(|c| *c != 0)
    }

    pub fn set_title(&self, title: &str) {
        controls::set_text(self.main, &format!("{title} - {}", super::words().metadata.name));
    }

    // -------------------------------------------------------------------------------------
    // Places and panes
    // -------------------------------------------------------------------------------------

    fn content(&self) -> Option<Content> {
        self.content.borrow().clone()
    }

    pub fn task_list(&self) -> Option<Rc<TaskList>> {
        match self.content()? {
            Content::Tasks(list) => Some(list),
            _ => None,
        }
    }

    pub fn day(&self) -> Option<Rc<DayView>> {
        match self.content()? {
            Content::Day(day) => Some(day),
            _ => None,
        }
    }

    pub fn blocks(&self) -> Option<Rc<BlockList>> {
        match self.content()? {
            Content::Blocks(blocks) => Some(blocks),
            _ => None,
        }
    }

    /// Puts a row of the place shown in hand, focus with it: one pressed where it is drawn.
    pub fn take_row(&self, key: &str) {
        if let Some(content) = self.content() {
            content.view().take(key);
        }
    }

    /// Opens a row's menu at a point on screen, the row in hand first.
    pub fn row_menu(&self, key: &str, at: POINT) {
        self.take_row(key);
        if let Some(content) = self.content() {
            let list = content.view().focus_target();
            content.view().context_menu(self, list, Some(at));
        }
    }

    /// The place the middle pane shows.
    pub fn place_shown(&self) -> Option<Place> {
        Some(match self.content()? {
            Content::Tasks(list) => list.place(),
            Content::Day(_) => Place::Today,
            Content::Blocks(_) => Place::Blocks,
        })
    }

    /// Goes to a place: shows it, the sidebar following, and — when `focus` — moves focus
    /// into it.
    pub fn go(&self, place: Place, focus: bool) {
        self.show_place(place);
        if focus {
            self.focus_content();
        }
    }

    /// Moves focus into the middle pane.
    fn focus_content(&self) {
        if let Some(content) = self.content() {
            controls::focus(content.view().focus_target());
        }
    }

    /// Opens a place: the app goes there, and the middle pane shows it.
    pub fn show_place(&self, place: Place) {
        self.crux.send(ShellEvent::Open(place.clone()));
        self.present(place);
    }

    /// Shows a place in the middle pane, and clears the details until something is chosen.
    fn present(&self, place: Place) {
        // Out of the slot before its windows go, so the notifications their destruction
        // sends find no view to reach.
        let old = self.content.borrow_mut().take();
        if let Some(old) = old {
            for hwnd in old.view().windows() {
                a11y::clear(hwnd);
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
        let pane = self.panes[1];
        let content = match &place {
            Place::Today => Content::Day(DayView::create(self, pane)),
            Place::Blocks => Content::Blocks(BlockList::create(self, pane)),
            _ => Content::Tasks(TaskList::create(self, pane, place.clone())),
        };
        self.set_title(&place.title());
        *self.content.borrow_mut() = Some(content.clone());
        self.apply_font(pane);
        dark::controls_in(pane);
        self.layout();
    }

    /// The panes F6 goes through, by what takes focus in each: the details only when they
    /// show a task.
    fn pane_targets(&self) -> Vec<(HWND, HWND)> {
        let mut targets = vec![(self.panes[0], self.sidebar.tree.hwnd)];
        if let Some(content) = self.content() {
            targets.push((self.panes[1], content.view().focus_target()));
        }
        if let Some(target) = self.detail.focus_target() {
            targets.push((self.panes[2], target));
        }
        targets
    }

    fn move_pane(&self, step: isize) {
        let targets = self.pane_targets();
        if targets.is_empty() {
            return;
        }
        let focus = controls::focused();
        let count = targets.len() as isize;
        let current = targets.iter().position(|(pane, _)| controls::within(*pane, focus));
        let next = match current {
            Some(index) => (index as isize + step).rem_euclid(count),
            None if step > 0 => 0,
            None => count - 1,
        };
        controls::focus(targets[next as usize].1);
    }

    /// Opens the selected task's details: focus to the first field.
    pub fn open_detail(&self) {
        if let Some(target) = self.detail.focus_target() {
            controls::focus(target);
        }
    }

    // -------------------------------------------------------------------------------------
    // Layout and fonts
    // -------------------------------------------------------------------------------------

    /// The system's message font at the window's DPI: what Windows' Text size setting enlarges.
    fn message_font(&self) -> LOGFONTW {
        font::message_font(unsafe { GetDpiForWindow(self.main) }.max(96))
    }

    /// A setting changed. Windows' Text size, among others, changes the message font, and
    /// which message announces it is not documented, so any change is looked at, and the
    /// window is laid out again only if the font is not what it was.
    fn setting_changed(&self) {
        // Dark or light, and whether a high-contrast theme came or went.
        let dark = dark::refresh();
        if self.dark.replace(dark) != dark {
            // Every window of the app's: a dialog open is not a child of the main one.
            unsafe extern "system" fn tell(hwnd: HWND, main: LPARAM) -> windows::core::BOOL {
                if hwnd.0 as isize == main.0 || controls::is_visible(hwnd) {
                    dark::window(hwnd);
                }
                true.into()
            }
            unsafe {
                let _ = EnumThreadWindows(GetCurrentThreadId(), Some(tell), LPARAM(self.main.0 as isize));
            }
        }
        // Colours' marks in the appearance now, or none under high contrast.
        swatch::redraw_all();
        // Windows' clock as the regional settings now write it, which the app's sentences and
        // every line are said in.
        let clock = lumenna_ffi::Locale::time(&Formats, 13, 0);
        if *self.clock.borrow() != clock {
            *self.clock.borrow_mut() = clock;
            // Every screen's, whichever says it.
            self.crux.send(ShellEvent::Clock(proposal::style()));
        }
        let font = self.message_font();
        if self.font_made_from.get() != (font.lfHeight, font.lfFaceName) {
            self.update_font();
            self.layout();
        }
    }

    /// The system's message font at the window's DPI, given to every control.
    fn update_font(&self) {
        let dpi = unsafe { GetDpiForWindow(self.main) }.max(96);
        let message = self.message_font();
        self.font_made_from.set((message.lfHeight, message.lfFaceName));
        let font = unsafe { CreateFontIndirectW(&message) };
        let line = unsafe {
            let dc = GetDC(Some(self.main));
            let old = SelectObject(dc, font.into());
            let mut text = TEXTMETRICW::default();
            let _ = GetTextMetricsW(dc, &mut text);
            SelectObject(dc, old);
            ReleaseDC(Some(self.main), dc);
            text.tmHeight + text.tmExternalLeading
        };
        let scale = dpi as f32 / 96.0;
        let px = |n: f32| (n * scale).round() as i32;
        self.metrics.set(Metrics { scale, line, field: line + px(8.0), button: line + px(10.0) });
        let old = self.font.replace(font);
        self.apply_font(self.main);
        if !old.is_invalid() {
            unsafe {
                let _ = DeleteObject(old.into());
            }
        }
    }

    fn apply_font(&self, parent: HWND) {
        unsafe extern "system" fn give(hwnd: HWND, font: LPARAM) -> windows::core::BOOL {
            controls::send(hwnd, WM_SETFONT, font.0 as usize, 1);
            true.into()
        }
        unsafe {
            let _ = EnumChildWindows(Some(parent), Some(give), LPARAM(self.font.get().0 as isize));
        }
    }

    pub fn layout(&self) {
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.main, &mut client);
        }
        let (width, height) = (client.right, client.bottom);
        let m = self.metrics.get();
        let status_height = m.line + m.px(10);
        let body = (height - status_height).max(0);
        let sidebar = m.px(230).min(width / 4);
        let detail = m.px(340).min(width / 3);
        let middle = (width - sidebar - detail).max(0);
        // The screen's own actions over the list they act on.
        let bar = self.toolbar.height(middle, m.button).min(body);
        controls::place(self.panes[0], rect(0, 0, sidebar, body));
        controls::place(self.toolbar.hwnd, rect(sidebar, 0, middle, bar));
        controls::place(self.panes[1], rect(sidebar, bar, middle, body - bar));
        controls::place(self.panes[2], rect(sidebar + middle, 0, detail, body));
        controls::place(self.status, rect(m.gap(), body + m.px(5), width - 2 * m.gap(), m.line));
        self.sidebar.layout(sidebar, body, m);
        if let Some(content) = self.content() {
            content.view().layout(middle, body - bar, m);
        }
        self.detail.layout(detail, body, m);
    }

    // -------------------------------------------------------------------------------------
    // Showing and hiding
    // -------------------------------------------------------------------------------------

    pub fn show_window(&self) {
        unsafe {
            if IsIconic(self.main).as_bool() {
                let _ = ShowWindow(self.main, SW_RESTORE);
            } else {
                let _ = ShowWindow(self.main, SW_SHOW);
            }
            // The dialog open over it, if one is, which has disabled it: focus would be nowhere.
            let _ = SetForegroundWindow(GetLastActivePopup(self.main));
        }
    }

    /// The first is hidden, not closed: the app stays resident, syncing. One beside it goes.
    fn close_window(&self) {
        if !self.is_first() {
            return self.destroy();
        }
        unsafe {
            let _ = ShowWindow(self.main, SW_HIDE);
        }
    }

    /// Lumenna ends: the first window's to do, once those beside it have closed and let go of the app.
    fn exit(&self) {
        if !self.is_first() {
            if let Some(first) = screens::of(0) {
                let then: Then = Box::new(App::exit);
                first.send(WM_THEN, then);
            }
            return;
        }
        unsafe {
            let _ = KillTimer(Some(self.main), TIMER_REFRESH);
        }
        shortcuts::unregister_all(self.main);
        tray::remove_icon(self.main);
        self.leaving.set(true);
        for beside in screens::beside() {
            beside.send(WM_LEAVE, ());
        }
        unsafe {
            let _ = SetTimer(Some(self.main), TIMER_LEAVE, 3000, None);
        }
        self.one_closed();
    }

    /// Whether Lumenna is exiting.
    pub fn is_leaving(&self) -> bool {
        self.leaving.get()
    }

    /// A window beside this one has gone: the last one, as Lumenna exits, takes this one with it.
    fn one_closed(&self) {
        if self.leaving.get() && screens::beside().is_empty() {
            self.destroy();
        }
    }

    fn destroy(&self) {
        unsafe {
            let _ = DestroyWindow(self.main);
        }
    }

    /// Quick add, its line the app's (starting with the place shown's own, so a task added while
    /// looking at a project lands in it): from New Task, over the window; or from anywhere — the
    /// global shortcut, or the notification area's New Task — over whatever is in front. Open
    /// already, it comes to the front as it was typed: a second would take the app's line from it.
    fn quick_add(&self, from_anywhere: bool) {
        if let Some(open) = self.quick_add.borrow().clone() {
            return open.show();
        }
        let owner = (!from_anywhere || controls::is_visible(self.main)).then_some(self.main);
        // The app adds it, holds what it made, and says so.
        quick_add::run(self, owner);
    }

    // -------------------------------------------------------------------------------------
    // Commands
    // -------------------------------------------------------------------------------------

    /// Enter, from the dialog manager: what it does depends on where focus is.
    fn enter(&self) {
        let focus = controls::focused();
        if controls::within(self.panes[1], focus) {
            if let Some(content) = self.content() {
                content.view().enter(self, focus);
            }
        } else if controls::within(self.panes[2], focus) {
            self.detail.save(self);
        } else if focus == self.sidebar.tree.hwnd {
            self.move_pane(1);
        }
    }

    /// Escape: from the details or a field, back to the list.
    fn escape(&self) {
        // Something dragged goes back where it was.
        if super::timeline::give_up() {
            return;
        }
        let focus = controls::focused();
        if controls::within(self.panes[1], focus) {
            if let Some(content) = self.content() {
                content.view().escape(self, focus);
            }
        } else if controls::within(self.panes[2], focus)
            && let Some(content) = self.content() {
                controls::focus(content.view().focus_target());
            }
    }

    /// Whether focus is in a text field, where the edit commands are the field's own.
    fn editing(&self) -> Option<HWND> {
        let focus = controls::focused();
        controls::class(focus).eq_ignore_ascii_case("Edit").then_some(focus)
    }

    /// Whether focus is in the details, whose task a row's command then acts on.
    fn in_details(&self) -> bool {
        controls::within(self.panes[2], controls::focused())
    }

    /// Names the Task and Day menus' items as the app has them now, as a menu opens: Mark Not
    /// Done on a task done; and greys what the row in hand or the day shown does not offer
    /// (`ViewModel::commands`), or the details' task while focus is there (`DetailsView::commands`).
    fn name_menu(&self, popup: HMENU) {
        if self.sidebar.held().is_some() {
            self.sidebar.hold(self);
        }
        let view = self.crux.view();
        let today = self.day().is_some();
        let commands = view.details.as_ref().filter(|_| self.in_details()).map_or(&view.commands, |details| &details.commands);
        for state in commands {
            let Some(number) = menu::number(&state.id) else { continue };
            let Some(command) = keys::command_of(&state.id) else { continue };
            let keys: Vec<String> = keys::SHARED.iter().find(|s| s.id == state.id).map(|s| s.keys.iter().map(|&k| k.to_owned()).collect()).unwrap_or_default();
            let text = HSTRING::from(menu::text(&state.id, &state.title, command.asks, &keys, &[]));
            let applies = match keys::what_runs(&state.id) {
                Runs::Day(_) => !today || state.enabled,
                _ => state.enabled,
            };
            unsafe {
                if ModifyMenuW(popup, u32::from(number), MF_BYCOMMAND | MF_STRING, usize::from(number), &text).is_ok() {
                    let _ = EnableMenuItem(popup, u32::from(number), MF_BYCOMMAND | if applies { MF_ENABLED } else { MF_GRAYED });
                }
            }
        }
    }

    /// A menu closed: every item enabled again, since an accelerator does nothing while its item
    /// is grey, and the app refuses in its own words what the row in hand does not offer.
    fn unname_menu(&self, popup: HMENU) {
        for state in &self.crux.view().commands {
            if let Some(number) = menu::number(&state.id) {
                unsafe {
                    let _ = EnableMenuItem(popup, u32::from(number), MF_BYCOMMAND | MF_ENABLED);
                }
            }
        }
    }

    /// A menu's command, by the number the menu sends.
    pub fn menu_command(&self, number: u16) {
        match number {
            1 => return self.enter(),
            2 => return self.escape(),
            menu::CUT | menu::COPY | menu::PASTE | menu::SELECT_ALL => {
                if let Some(field) = self.editing() {
                    match number {
                        menu::CUT => controls::send(field, WM_CUT, 0, 0),
                        menu::COPY => controls::send(field, WM_COPY, 0, 0),
                        menu::PASTE => controls::send(field, WM_PASTE, 0, 0),
                        _ => controls::send(field, EM_SETSEL, 0, -1),
                    };
                }
                return;
            }
            menu::TIMER => return self.toggle_timer(),
            menu::PAUSE_TIMER => return self.pause_timer(),
            _ => {}
        }
        if let Some(id) = menu::command(number) {
            self.run_command(id);
        }
    }

    /// A command of the core's table, by its id (`keys::COMMANDS`): the window's own, or handed
    /// to the app as its key (`Key`, or `KeyOn` the details or the place where focus is there), what
    /// it runs the core's.
    fn run_command(&self, id: &str) {
        let in_details = self.in_details();
        match id {
            "show" => {
                screens::on_first(App::show_window);
            }
            "close-window" => self.close_window(),
            "quit" => self.exit(),
            "next-pane" => self.move_pane(1),
            "previous-pane" => self.move_pane(-1),
            "keyboard-help" => help::show(self.main),
            "about" => self.about(),
            "settings" => settings::show(self, "general"),
            "devices" | "export-import" => settings::show(self, keys::settings_page_of(id).unwrap_or("general")),
            "restore-backup" => settings::import(self.main, &super::words().files.restore, &settings::backups()),
            // This device's own backup, into its backups, as the automatic ones are.
            "back-up" => self.back_up(),
            "new-task" => self.quick_add(false),
            // Held in the sidebar first, so what it makes lands there.
            "new-project" => self.sidebar.add(self, SidebarGroup::Projects),
            "new-label" => self.sidebar.add(self, SidebarGroup::Labels),
            "new-filter" => self.sidebar.add(self, SidebarGroup::Filters),
            "new-calendar" => self.sidebar.add(self, SidebarGroup::Calendars),
            "filter" => {
                // The trash and History list what they hold, with no filter to change.
                if self.task_list().is_none_or(|list| !list.has_filter()) {
                    self.go(Place::Tasks, false);
                }
                if let Some(list) = self.task_list() {
                    list.focus_filter();
                }
            }
            // In a field, its own typing; elsewhere, the store.
            "undo" | "redo" => match self.editing() {
                Some(field) => {
                    controls::send(field, EM_UNDO, 0, 0);
                }
                None => self.crux.send(ShellEvent::Key(id.to_owned())),
            },
            // The details' fields as typed, saved as only what changed.
            "save-task" => self.detail.save(self),
            // The details are already the task's own form while focus is there.
            "open-task" | "properties" if in_details => self.open_detail(),
            _ => match keys::what_runs(id) {
                // The day's own, on the day shown, which is today from anywhere else.
                Runs::Day(_) => {
                    if self.day().is_none() {
                        self.go(Place::Today, true);
                    }
                    self.crux.send(ShellEvent::Key(id.to_owned()));
                }
                // A row command: the details' task's where focus is there, else the app's to place,
                // the row in hand's first; the app runs it, or says why not.
                Runs::Row(_) if in_details => {
                    self.detail.keep(self);
                    self.crux.send(ShellEvent::KeyOn(ActingOn::Details, id.to_owned()));
                }
                Runs::Row(_) if let Some(place) = self.sidebar.held() => self.crux.send(ShellEvent::KeyOn(place, id.to_owned())),
                Runs::Row(_) | Runs::App | Runs::Shell => self.crux.send(ShellEvent::Key(id.to_owned())),
            },
        }
    }

    /// About Lumenna: what it is, from the core's one source (`words::metadata`), and where this
    /// profile's data is.
    fn about(&self) {
        let m = &super::words().metadata;
        let text = format!(
            "{} {}\n{}.\n\n{}, {}\n{}\n{}\n{}\n\n{}",
            m.name,
            m.version,
            m.description,
            m.publisher,
            m.licence,
            m.credit,
            m.homepage,
            m.issues,
            lumenna_app::words::data_folder(&self.directory.display().to_string())
        );
        let title = lumenna_app::keys::command_of("about").map_or("About", |command| command.title);
        unsafe {
            MessageBoxW(Some(self.main), &HSTRING::from(text), &HSTRING::from(title), MB_OK | MB_ICONINFORMATION);
        }
    }

    /// The tray's timer pressed: the device's own toggle (`Device::toggle_timer`), which stops
    /// the timer running, else starts on what to work on now, its sentence said.
    fn toggle_timer(&self) {
        self.changed_outside(self.device.toggle_timer());
    }

    /// The tray's Pause Timer pressed: the timer running as it is now, its menu having been open.
    fn pause_timer(&self) {
        let paused = self.device.timer_control().and_then(|control| {
            let sitting = control.timer.map(|timer| timer.sitting).unwrap_or_default();
            let timer = self.device.pause_timer(sitting)?;
            Ok(Change { announcement: timer.announcement, notices: timer.notices, ..Change::unchanged(String::new()) })
        });
        self.changed_outside(paused);
    }

    /// What a write through the device did, said, the app having taken it in; or why it could not.
    fn changed_outside(&self, done: Result<Change>) {
        match done {
            Ok(change) => {
                self.store_changed();
                self.say_change(&change);
            }
            Err(error) => self.fail(&sentence(&error)),
        }
    }

    fn on_command(&self, wparam: WPARAM, lparam: LPARAM) {
        let id = controls::low_word(wparam.0);
        let code = controls::high_word(wparam.0);
        let control = HWND(lparam.0 as _);
        if control.is_invalid() {
            self.menu_command(id);
            return;
        }
        // A toolbar button: its command, as the menu runs the same one.
        if control == self.toolbar.hwnd {
            if let Some(action) = self.toolbar.action(id).filter(|action| action.enabled) {
                self.run_command(&action.id);
            }
            return;
        }
        if let Some(content) = self.content()
            && content.view().command(self, control, id, code) {
                return;
            }
        if self.detail.command(self, control, id, code) {
            return;
        }
        // A focused push button and Enter, which the dialog manager reports as the button.
        if i32::from(id) == IDOK.0 || i32::from(id) == IDCANCEL.0 {
            self.menu_command(id);
        }
    }

    fn on_notify(&self, lparam: LPARAM) -> Option<isize> {
        let header = unsafe { &*(lparam.0 as *const NMHDR) };
        if header.code == NM_RCLICK {
            // A right-click on a tree, at the pointer. Handled here rather than left to the
            // tree's own WM_CONTEXTMENU, which reaches the window naming the pane, not the tree.
            let position = unsafe { GetMessagePos() } as usize;
            let at = POINT {
                x: i32::from(controls::low_word(position) as i16),
                y: i32::from(controls::high_word(position) as i16),
            };
            self.context_menu(header.hwndFrom, Some(at));
            return Some(1);
        }
        if header.hwndFrom == self.sidebar.tree.hwnd {
            return self.sidebar.notify(self, header, lparam);
        }
        if header.hwndFrom == self.toolbar.hwnd {
            return super::toolbar::notify(header, lparam);
        }
        self.content()?.view().notify(self, header, lparam)
    }

    fn on_context_menu(&self, control: HWND, lparam: LPARAM) {
        // From the keyboard — Shift+F10 or the Applications key — the point is -1, -1, as two
        // 16-bit halves. A tree view passes that on altered, naming the pane it is in rather
        // than itself; so a request from a pane is from the keyboard, for what has focus in it.
        let (x, y) = (controls::low_word(lparam.0 as usize) as i16, controls::high_word(lparam.0 as usize) as i16);
        let from_pane = self.panes.contains(&control);
        let control = if from_pane { controls::focused() } else { control };
        let point = (!from_pane && (x, y) != (-1, -1)).then(|| POINT { x: i32::from(x), y: i32::from(y) });
        self.context_menu(control, point);
    }

    fn context_menu(&self, control: HWND, point: Option<POINT>) {
        if self.sidebar.context_menu(self, control, point) {
            return;
        }
        if let Some(content) = self.content() {
            content.view().context_menu(self, control, point);
        }
    }

    fn on_tray(&self, wparam: WPARAM, lparam: LPARAM) {
        let event = u32::from(controls::low_word(lparam.0 as usize));
        match event {
            windows::Win32::UI::Shell::NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONDBLCLK => {
                self.show_window();
            }
            WM_CONTEXTMENU => {
                let at = POINT {
                    x: i32::from(controls::low_word(wparam.0) as i16),
                    y: i32::from(controls::high_word(wparam.0) as i16),
                };
                // The documented dance for a notification-area menu: the window in front
                // first, or the menu does not close when focus leaves it.
                unsafe {
                    let _ = SetForegroundWindow(self.main);
                }
                // The core's tray menu, with the timer's control as the device has it now:
                // what a press does, beside what it runs or would start, or why nothing would.
                let timer = self.device.timer_control().ok();
                let name = timer.as_ref().map(|timer| lumenna_app::glance::control_line(timer, jiff::Timestamp::now(), false));
                let items = menu::tray(name.as_deref(), timer.as_ref().is_some_and(|timer| timer.timer.is_some()));
                let items: Vec<(u16, &str)> = items.iter().map(|(id, text)| (*id, text.as_str())).collect();
                let popup = menu::popup(&items);
                if timer.is_some_and(|timer| !timer.enabled) {
                    unsafe {
                        let _ = EnableMenuItem(popup, u32::from(menu::TIMER), MF_BYCOMMAND | MF_GRAYED);
                    }
                }
                let chosen = unsafe {
                    let chosen = TrackPopupMenuEx(popup, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, self.main, None);
                    let _ = DestroyMenu(popup);
                    u16::try_from(chosen.0).ok().filter(|c| *c != 0)
                };
                unsafe {
                    let _ = PostMessageW(Some(self.main), WM_NULL, WPARAM(0), LPARAM(0));
                }
                // New Task from the tray is quick add from anywhere, over whatever is in front.
                match chosen.and_then(|number| menu::command(number).map(|id| (number, id))) {
                    Some((_, "new-task")) => self.quick_add(true),
                    Some((number, _)) => self.menu_command(number),
                    None => chosen.into_iter().for_each(|number| self.menu_command(number)),
                }
            }
            _ => {}
        }
    }

    /// Once a second: the app looks whether another process wrote or the minute moved, and
    /// redraws for either.
    fn on_timer(&self) {
        self.crux.tick();
        let ticks = self.ticks.get().wrapping_add(1);
        self.ticks.set(ticks);
        // Every few seconds, while another process gives them, whether it has stopped; and
        // what has come due, every twenty.
        if (!self.reminders.get() && ticks.is_multiple_of(5)) || ticks.is_multiple_of(20) {
            self.give_reminders();
        }
    }

    // -------------------------------------------------------------------------------------
    // Reminders
    // -------------------------------------------------------------------------------------

    /// Shows what has come due as toasts, while this process is the one on the device that
    /// gives them: another (`lum notify`, another copy) may hold that right, and this takes
    /// it when that one stops.
    fn give_reminders(&self) {
        // One look at a time, off the window's thread: it reads the store.
        if self.toasts.is_none() || self.delivering.replace(true) {
            return;
        }
        let shown = self.toasts.as_ref().map(Toasts::firings).unwrap_or_default();
        let device = Arc::clone(&self.device);
        let window = Poster::new(self.main);
        std::thread::spawn(move || {
            // First, so what was snoozed and is due again is given, and not taken away.
            let gone = device.reminders_dealt_with(shown, None).unwrap_or_default();
            // The device's own, as the Mac gives them: it takes the right to give them while no
            // other process has it, and keeps it.
            let due = device.deliver_reminders(None);
            let then: Then = Box::new(move |app: &App| {
                if let Some(toasts) = &app.toasts {
                    toasts.withdraw(&gone);
                }
                app.reminders_due(due.ok());
            });
            window.send(WM_THEN, then);
        });
    }

    /// Shows as toasts what the device found due, on the window's thread, which the toasts are.
    fn reminders_due(&self, due: Option<lumenna_records::reminders::DueReminders>) {
        self.delivering.set(false);
        let (Some(toasts), Some(due)) = (&self.toasts, due) else { return };
        self.reminders.set(!due.elsewhere);
        let window = Poster::new(self.main);
        // As the app lists them: the summary of what was missed first, where there is one, then
        // each due, each with its buttons in the core's order.
        let summary = !due.missed_summary.is_empty() && !due.missed.is_empty();
        for (index, item) in lumenna_app::due::arrived(&due).iter().enumerate() {
            toasts.remind(item, summary && index == 0, window);
        }
    }

    /// A toast answered: one of its buttons, which is the core's to answer
    /// (`Device::answer_reminder`), or what it is about opened.
    fn reminder_answered(&self, answered: Answered) {
        let Answered::Button { id, firings } = answered else { return self.reminder_opened(answered) };
        // The app's Today with Replan from Now open over it, the window in front: the firing
        // named as the device delivered it, so the app dismisses its warning once something
        // is replanned.
        if id == "replan" {
            let Some(ReminderFiring { key, occurrence, .. }) = firings.into_iter().next() else { return };
            self.show_window();
            return self.crux.send(ShellEvent::Due(lumenna_app::DueEvent::ReplanFiring { key, occurrence }));
        }
        self.changed_outside(self.device.answer_reminder(id, firings));
    }

    /// A toast's body: the window, at what it is about.
    fn reminder_opened(&self, answered: Answered) {
        match answered {
            Answered::Button { .. } => {}
            Answered::Open(reminder) => {
                self.show_window();
                if reminder.kind == "block" {
                    // Its day, the block in hand, which the app lands on.
                    self.crux.send(ShellEvent::ShowBlock { series: reminder.target.clone(), date: reminder.occurrence.clone() });
                    self.follow_place();
                    if let Some(day) = self.day() {
                        controls::focus(day.rows.tree.hwnd);
                    }
                } else if reminder.kind == "day" {
                    // The day's own, its energy check-in or its briefing: the launch it names.
                    self.launch(reminder.target.clone());
                } else {
                    // The task's own way in, as a search result opens it: the app goes to Tasks
                    // with the task in hand and its details shown.
                    self.launch(format!("task:{}", reminder.target));
                }
            }
            Answered::Summary => self.show_window(),
        }
    }
}

/// Sizes the main window at 1100 by 720 at 100%, scaled to its screen's DPI, and keeps it
/// within the screen's work area. In pixels alone it was a postage stamp at 200% and wider
/// than a 1024-pixel screen.
fn fit_to_screen(window: HWND) {
    let (dpi, work) = font::screen(Some(window));
    let scaled = |size: i32| size * dpi as i32 / 96;
    let width = scaled(1100).min(work.right - work.left);
    let height = scaled(720).min(work.bottom - work.top);
    let mut placed = RECT::default();
    unsafe {
        let _ = GetWindowRect(window, &mut placed);
        let left = placed.left.clamp(work.left, work.right - width);
        let top = placed.top.clamp(work.top, work.bottom - height);
        let _ = SetWindowPos(window, None, left, top, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

unsafe extern "system" fn main_procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if message == WM_GETMINMAXINFO {
            let info = &mut *(lparam.0 as *mut MINMAXINFO);
            // Never more than the screen has: at 200% on a screen 1200 pixels high, 560 put the
            // status line behind the taskbar.
            let (dpi, work) = font::screen(Some(hwnd));
            let scaled = |size: i32| size * dpi as i32 / 96;
            info.ptMinTrackSize =
                POINT { x: scaled(860).min(work.right - work.left), y: scaled(560).min(work.bottom - work.top) };
            return LRESULT(0);
        }
        if let Some(drawn) = dark::menu_bar(hwnd, message, lparam) {
            return drawn;
        }
        if let WM_NCPAINT | WM_NCACTIVATE = message {
            let result = DefWindowProcW(hwnd, message, wparam, lparam);
            dark::under_menu_bar(hwnd);
            return result;
        }
        let Some(app) = app() else {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        };
        match message {
            WM_COMMAND => app.on_command(wparam, lparam),
            WM_NOTIFY => return LRESULT(app.on_notify(lparam).unwrap_or(0)),
            WM_CONTEXTMENU => app.on_context_menu(HWND(wparam.0 as _), lparam),
            WM_INITMENUPOPUP => app.name_menu(HMENU(wparam.0 as _)),
            WM_UNINITMENUPOPUP => app.unname_menu(HMENU(wparam.0 as _)),
            WM_SIZE => app.layout(),
            WM_SETTINGCHANGE => app.setting_changed(),
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                if let Some(answer) = dark::colour(message, wparam, lparam) {
                    return answer;
                }
                return DefWindowProcW(hwnd, message, wparam, lparam);
            }
            WM_ERASEBKGND => {
                return dark::erase(hwnd, wparam).unwrap_or_else(|| DefWindowProcW(hwnd, message, wparam, lparam));
            }
            // Common controls take the system's colours from this, which only a top-level
            // window is sent.
            WM_SYSCOLORCHANGE => {
                unsafe extern "system" fn tell(child: HWND, _: LPARAM) -> windows::core::BOOL {
                    controls::send(child, WM_SYSCOLORCHANGE, 0, 0);
                    true.into()
                }
                let _ = EnumChildWindows(Some(hwnd), Some(tell), LPARAM(0));
            }
            WM_DPICHANGED => {
                let suggested = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                app.update_font();
                app.layout();
                swatch::redraw_all();
            }
            WM_ACTIVATE => {
                // Put focus back where it was, as a dialog does: otherwise returning with
                // Alt+Tab leaves it on the window itself, where a screen reader finds nothing.
                if u32::from(controls::low_word(wparam.0)) == WA_INACTIVE {
                    let focus = controls::focused();
                    if controls::within(hwnd, focus) {
                        app.last_focus.set(focus);
                    }
                } else {
                    // Back in front, as from sleep: whatever came due meanwhile.
                    app.give_reminders();
                    let last = app.last_focus.get();
                    if !last.is_invalid() && IsWindow(Some(last)).as_bool() && IsWindowVisible(last).as_bool() {
                        controls::focus(last);
                    } else {
                        app.move_pane(1);
                    }
                    return LRESULT(0);
                }
            }
            WM_CLOSE => {
                app.close_window();
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == TIMER_SETTLE => app.settle_typing(),
            WM_TIMER if wparam.0 == TIMER_LAUNCH => app.launch_when_still(),
            WM_TIMER if wparam.0 == TIMER_LEAVE => app.destroy(),
            WM_LEAVE => {
                taken::<()>(lparam);
                app.destroy();
            }
            WM_TIMER => app.on_timer(),
            WM_TURN => app.take_turn(taken(lparam)),
            WM_SAY => app.say(&said(lparam)),
            WM_EVENT => app.crux.send(taken::<lumenna_ffi::ShellEvent>(lparam)),
            WM_REMINDER => app.reminder_answered(taken(lparam)),
            WM_THEN => taken::<Then>(lparam)(&app),
            WM_DEFERRED => {
                let action = app.deferred.borrow_mut().pop_front();
                if let Some(action) = action {
                    action(&app);
                }
            }
            WM_HOTKEY => match shortcuts::kind_of(wparam.0 as i32) {
                Some(HotKind::Show) => app.show_window(),
                Some(HotKind::QuickAdd) => app.quick_add(true),
                None => {}
            },
            WM_TRAY => app.on_tray(wparam, lparam),
            WM_SHOW_RUNNING => app.show_window(),
            WM_COPYDATA => match tray::launch_handed(lparam) {
                Some(id) => {
                    app.launch(id);
                    return LRESULT(1);
                }
                None => return DefWindowProcW(hwnd, message, wparam, lparam),
            },
            WM_DESTROY => PostQuitMessage(0),
            other if other == app.taskbar_created && other != 0 && app.is_first() => tray::add_icon(hwnd, app.icon),
            _ => return DefWindowProcW(hwnd, message, wparam, lparam),
        }
        LRESULT(0)
    }
}

/// A pane: a container that hands everything its controls send on to the main window.
unsafe extern "system" fn pane_procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_COMMAND | WM_NOTIFY => {
                let main = GetAncestor(hwnd, GA_ROOT);
                SendMessageW(main, message, Some(wparam), Some(lparam))
            }
            // A multi-line field sends its parent WM_CLOSE on Escape, which would destroy the
            // pane.
            WM_CLOSE => LRESULT(0),
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                dark::colour(message, wparam, lparam).unwrap_or_else(|| DefWindowProcW(hwnd, message, wparam, lparam))
            }
            WM_ERASEBKGND => dark::erase(hwnd, wparam).unwrap_or_else(|| DefWindowProcW(hwnd, message, wparam, lparam)),
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

