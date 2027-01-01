//! The main window: three panes and a status line, the menu bar, and the actions.
//!
//! The panes are the places (a tree), the view for the place chosen, and the chosen task's
//! details, as Files and Evolution lay theirs out. **F6 and Shift+F6 move between them**;
//! GTK has no pane traversal of its own.
//!
//! What a change did is written on the status line along the bottom and announced through
//! `gtk_accessible_announce`, after focus has moved to the row it lands on — Orca reads an
//! announcement as a message, which would otherwise be cut off by the focus change.
//!
//! Every command is an action in the menu bar (GMenu), with its shortcut beside it, so the
//! menu bar is how anyone finds out what the app can do. The shortcuts are GTK's
//! application accelerators. Some keys are shown in the menu without being bound, because the
//! widget with focus answers them itself: Space and Delete on a list, Enter.
//!
//! Closing the first window hides it; the app stays resident, syncing, until Quit. One opened beside it
//! (`windows`) goes as it closes.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use lumenna_app::ActingOn;
use lumenna_records::places::Place;
use lumenna_records::words::folded_said;

use crate::clock::Locale;
use crate::core::Event;
use crate::detail::Detail;
use crate::sidebar::Sidebar;
use crate::day::DayView;
use crate::tasks::TaskList;
use crate::toolbar::Toolbar;
use crate::prompts;

/// The view in the middle pane.
#[derive(Clone)]
pub enum Content {
    Tasks(Rc<TaskList>),
    Day(Rc<DayView>),
}

impl Content {
    fn widget(&self) -> gtk::Widget {
        match self {
            Self::Tasks(list) => list.widget.clone().upcast(),
            Self::Day(day) => day.widget.clone().upcast(),
        }
    }

    fn reload(&self, app: &App) {
        match self {
            Self::Tasks(list) => list.draw(app),
            Self::Day(day) => day.draw(app),
        }
    }

    fn has_focus(&self) -> bool {
        prompts::within(&self.widget())
    }
}

/// What a row's command is for, by where focus is: the menu bar, which takes focus as it opens,
/// counts as nowhere.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Acting {
    /// The row the app has in hand.
    #[default]
    InHand,
    /// The place in hand in the sidebar.
    Places,
    /// The task the details show.
    Details,
}

/// One of the app's windows, and what it draws.
pub struct App {
    /// The app's screen this window draws.
    pub model: crate::model::Model,
    pub application: gtk::Application,
    pub window: gtk::ApplicationWindow,
    pub clock: Locale,
    status: gtk::Label,
    pub sidebar: Rc<Sidebar>,
    /// The place shown's own actions, over it.
    toolbar: Rc<Toolbar>,
    content_slot: gtk::Box,
    content: RefCell<Option<Content>>,
    pub detail: Rc<Detail>,
    /// Whether focus goes into the middle pane once the app shows a reminder's block on its day.
    focus_on_show: Cell<bool>,
    /// The app's count of the times a command went somewhere (`ViewModel::went`), as last drawn.
    went: Cell<u32>,
    /// Where a row's command goes, by where focus last was in the window.
    acting: Cell<Acting>,
    /// Whether a field being typed in waits for the app to be still (`draw_forms`).
    settling: Cell<bool>,
    /// The question asked over it.
    pub asked: crate::asking::Asked,
    /// Opening at sign-in, which the app's background setting asks for.
    autostart: Rc<crate::autostart::Autostart>,
}

pub use crate::windows::app;

thread_local! {
    /// Whether a popover menu is open, and what waits for it to close.
    static MENU_OPEN: Cell<bool> = const { Cell::new(false) };
    static AFTER_MENU: RefCell<Vec<std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>>> =
        RefCell::new(Vec::new());
}

/// Runs a future on the main thread: what awaits a dialog.
///
/// A command chosen from a popover menu runs while the menu is still up, and a dialog mapped
/// then is not given focus — the compositor hands it back to the main window as the menu goes,
/// and typing meant for the dialog's field is lost. So while a menu is open, the future waits
/// for it to close.
///
/// It goes on for the window it was asked in (`windows::kept`).
pub fn spawn(future: impl std::future::Future<Output = ()> + 'static) {
    let future = crate::windows::kept(future);
    if MENU_OPEN.with(Cell::get) {
        AFTER_MENU.with(|waiting| waiting.borrow_mut().push(Box::pin(future)));
    } else {
        glib::spawn_future_local(future);
    }
}

/// No popover menu is open now: what waited for that goes on.
pub fn menu_gone() {
    MENU_OPEN.with(|open| open.set(false));
    for future in AFTER_MENU.with(|waiting| waiting.take()) {
        glib::spawn_future_local(future);
    }
}

/// Has the pointer count in `menu` only as it moves, so that one left resting there takes nothing from the
/// keys. GTK says again where it is each time anything in the window is laid out, and the item under it took
/// focus each time: the menu opened on that item, every arrow key, which renames the menu bar's commands, was
/// undone, and some items could not be come to. So its items do not watch for it until it moves; a click or a
/// touch is theirs from the start.
fn only_as_it_moves(menu: &gtk::PopoverMenu) {
    let mut watching = Vec::new();
    hovers(menu.upcast_ref(), &mut watching);
    // Taken off: one with no phase is still told that the pointer came in.
    for (item, hover) in &watching {
        item.remove_controller(hover);
    }
    let pointer = gtk::EventControllerLegacy::new();
    pointer.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (at, watching) = (Cell::new(None), RefCell::new(watching));
    pointer.connect_event(move |_, event| {
        if event.event_type() != gtk::gdk::EventType::MotionNotify {
            return glib::Propagation::Proceed;
        }
        let now = event.position();
        let before = at.replace(now);
        // GTK's own saying-again has no time; where it was as the menu opened is no move either.
        if event.time() == 0 || before.is_none() || before == now {
            return glib::Propagation::Stop;
        }
        for (item, hover) in watching.take() {
            item.add_controller(hover);
        }
        glib::Propagation::Proceed
    });
    menu.add_controller(pointer);
}

/// What watches for the pointer in `widget` and all it holds.
fn hovers(widget: &gtk::Widget, found: &mut Vec<(gtk::Widget, gtk::EventControllerMotion)>) {
    let controllers = widget.observe_controllers();
    let motions = (0..controllers.n_items()).filter_map(|index| controllers.item(index).and_downcast::<gtk::EventControllerMotion>());
    found.extend(motions.map(|hover| (widget.clone(), hover)));
    let mut child = widget.first_child();
    while let Some(inner) = child {
        hovers(&inner, found);
        child = inner.next_sibling();
    }
}

/// Announces `text` from the window `widget` is in.
///
/// From the window, not the status line that shows it: GTK dropped an announcement from a
/// label in the settings window, whose accessible object was never made, while one from the
/// window itself always arrives.
pub fn announce(widget: &impl IsA<gtk::Widget>, text: &str) {
    match widget.root() {
        Some(root) => root.announce(text, gtk::AccessibleAnnouncementPriority::Medium),
        None => widget.as_ref().announce(text, gtk::AccessibleAnnouncementPriority::Medium),
    }
}

thread_local! {
    /// Whether a fold the tree asked for is on its way: the tree reports the row's state, so the
    /// app's "Expanded" or "Collapsed" for it is not said as well.
    pub static QUIET_FOLD: Cell<bool> = const { Cell::new(false) };
}

/// Opens a meeting or a block's place with the first of its addresses the desktop has something for;
/// says so where it has nothing. Which that is is asked first: GTK opens through the portal wherever
/// there is one, and the portal asks the person about an address nothing takes, rather than refuse it.
async fn open_outside(opening: lumenna_app::Opening) {
    let Some(app) = app() else { return };
    for (at, address) in opening.addresses.iter().enumerate() {
        if !something_opens(address).await.unwrap_or(at + 1 == opening.addresses.len()) {
            continue;
        }
        match gtk::UriLauncher::new(address).launch_future(Some(&app.window)).await {
            Ok(()) => return,
            // The desktop asked which app, and the person chose none.
            Err(error) if error.matches(gtk::DialogError::Dismissed) => return,
            Err(_) => {}
        }
    }
    app.say(&opening.unopened);
}

/// Whether the desktop has something for `address`, by its scheme. A sandbox sees none of the
/// desktop's apps, so the portal is asked there: `None` where it is too old to say.
async fn something_opens(address: &str) -> Option<bool> {
    let scheme = glib::Uri::peek_scheme(address)?;
    if !crate::sandboxed() {
        return Some(gio::AppInfo::default_for_uri_scheme(&scheme).is_some());
    }
    let portal = ashpd::desktop::open_uri::OpenURIProxy::new().await.ok()?;
    portal.scheme_supported(&scheme, Default::default()).await.ok()
}

/// A turn the app left, now on the main thread: drawn, then said.
pub fn take(turn: lumenna_ffi::Turn) {
    // Its own window's, unless that has closed.
    let Some(app) = crate::windows::of(turn.screen) else { return };
    if app.model.take(&turn) {
        crate::windows::within(&app, || taken(&app, turn));
    }
}

fn taken(app: &Rc<App>, turn: lumenna_ffi::Turn) {
    app.draw();
    for file in &turn.files {
        crate::files::take(app, file);
    }
    // Opening at sign-in is this desktop's to do, as the person chose; the app says how it went.
    if let Some(on) = turn.background {
        if crate::sandboxed() {
            // The portal asks the person, over the window, and answers later.
            spawn(async move {
                let Some(app) = self::app() else { return };
                let event = app.autostart.ask(on, Some(&app.window)).await;
                app.model.send(event);
            });
        } else {
            app.model.send(app.autostart.keep(on));
        }
    }
    // A meeting or a block's place, opened by whatever the person has for it.
    for opening in turn.opening {
        spawn(open_outside(opening));
    }
    for shows in turn.windows {
        crate::windows::open(app, shows);
    }
    for said in &turn.said {
        if (*said == folded_said(true) || *said == folded_said(false)) && QUIET_FOLD.replace(false) {
            continue;
        }
        // A screen in front says it on its own status line: the main window's is behind it.
        if !(crate::quick_add::say(said) || crate::pairing::say(said) || crate::reminders::say(said) || crate::proposal::say(said) || crate::settings::say(said)) {
            app.say(said);
        }
    }
}

/// An event from another thread, now on the main one.
pub fn receive(event: Event) {
    let Some(app) = app() else { return };
    match event {
        // From the tray, quick add comes up over whatever is in front, as from anywhere.
        Event::Command(id) if id == "new-task" => app.quick_add(true),
        Event::Command(id) => app.command(&id),
        Event::ToggleTimer => crate::tray::toggle_timer(&app),
        Event::PauseTimer => crate::tray::pause_timer(&app),
    }
}

/// A launch shortcut chosen from outside (`--launch <id>`, a desktop entry's action), a link opened or
/// a file, on the first start or from another: the window comes up and the app does it.
pub fn launch(id: &str) {
    let Some(app) = crate::windows::first() else { return };
    app.show_window();
    let id = id.to_owned();
    let window = Rc::clone(&app);
    crate::windows::within(&window, || spawn(async move {
        match crate::off_main(move || lumenna_ffi::from_outside(id)).await {
            Ok(event) => app.model.send(event),
            Err(why) => crate::prompts::tell(&app.window, &why).await,
        }
    }));
}

/// The application was activated: the first time, opens the store and the window; after
/// that — the app started again, which GApplication turns into this — shows the window.
pub fn activate(application: &gtk::Application, directory: &Path, background: bool, shortcuts: bool) {
    if let Some(app) = crate::windows::first() {
        app.show_window();
        return;
    }
    let clock = Locale::new();
    let id = application.application_id().map_or_else(|| crate::ID.to_owned(), |id| id.to_string());
    let autostart = crate::autostart::Autostart::new(&id, directory);
    let model = match crate::model::Model::open(directory, &clock, &autostart) {
        Ok(model) => model,
        Err(error) => {
            let message = lumenna_ffi::store_unopened(error.message().to_string());
            let dialog = gtk::AlertDialog::builder().message(message).build();
            let application = application.clone();
            let hold = application.hold();
            dialog.choose(None::<&gtk::Window>, None::<&gio::Cancellable>, move |_| {
                drop(hold);
                application.quit();
            });
            return;
        }
    };
    let app = App::build(application, model, clock, Rc::new(autostart));
    crate::windows::add(&app);
    app.start(background, shortcuts);
    // In a sandbox, opening at sign-in is the portal's, renewed at each start while it is on.
    spawn(async move {
        let Some(app) = self::app() else { return };
        if let Some(event) = app.autostart.renew().await {
            app.model.send(event);
        }
    });
}

impl App {
    fn build(application: &gtk::Application, model: crate::model::Model, clock: Locale, autostart: Rc<crate::autostart::Autostart>) -> Rc<Self> {
        let window = gtk::ApplicationWindow::builder()
            .application(application)
            .title(crate::words().metadata.name.as_str())
            .default_width(1100)
            .default_height(700)
            .show_menubar(true)
            .build();
        let sidebar = Sidebar::new();
        let content_slot = gtk::Box::builder().orientation(gtk::Orientation::Vertical).vexpand(true).build();
        // The toolbar over the place shown, before it in Tab order: the places, the toolbar, the
        // filter, the list, the details.
        let toolbar = Toolbar::new();
        let middle = gtk::Box::new(gtk::Orientation::Vertical, 0);
        middle.append(&toolbar.widget);
        middle.append(&content_slot);
        let detail = Detail::new();
        detail.widget.update_property(&[gtk::accessible::Property::Label(&crate::words().details.title)]);
        let sidebar_pane = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(8)
            .margin_end(4)
            .build();
        sidebar_pane.append(&sidebar.tree.widget);
        let inner = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(&middle)
            .end_child(&detail.widget)
            .resize_start_child(true)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .position(460)
            .build();
        let outer = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(&sidebar_pane)
            .end_child(&inner)
            .resize_start_child(false)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .position(240)
            .vexpand(true)
            .build();
        let status = gtk::Label::builder()
            .xalign(0.0)
            .margin_top(4)
            .margin_bottom(4)
            .margin_start(8)
            .margin_end(8)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.append(&outer);
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        body.append(&status);
        window.set_child(Some(&body));

        let app = Rc::new(Self {
            model,
            application: application.clone(),
            window,
            clock,
            status,
            sidebar,
            toolbar,
            content_slot,
            content: RefCell::new(None),
            detail,
            focus_on_show: Cell::new(false),
            went: Cell::new(0),
            acting: Cell::default(),
            settling: Cell::new(false),
            asked: crate::asking::Asked::default(),
            autostart,
        });
        app.add_actions();

        let first = app.model.screen == 0;
        // The bar and its keys are the application's, each window running its own.
        if first {
            crate::menus::make(application);
            crate::menus::accelerators(application);
        }
        let weak = Rc::downgrade(&app);
        let moved = move || {
            if let Some(app) = weak.upgrade() {
                app.focus_moved();
            }
        };
        // The bar is every window's, and names what the one come to would act on.
        app.window.connect_is_active_notify({
            let (moved, weak) = (moved.clone(), Rc::downgrade(&app));
            move |window| {
                moved();
                // With focus nowhere in it yet, the bar would keep the other's names.
                if window.is_active()
                    && let Some(app) = weak.upgrade()
                {
                    app.name_menus();
                }
            }
        });
        app.window.connect_focus_widget_notify(move |_| moved());
        let weak = Rc::downgrade(&app);
        app.window.connect_close_request(move |window| {
            // The first is hidden, not closed: the app stays resident, syncing.
            if first {
                window.set_visible(false);
                return glib::Propagation::Stop;
            }
            if let Some(app) = weak.upgrade() {
                crate::windows::closed(&app);
            }
            glib::Propagation::Proceed
        });
        app
    }

    /// A window beside `from`, drawing a screen of its own on what it `shows`.
    pub fn beside(from: &Self, shows: String) -> Rc<Self> {
        Self::build(&from.application, from.model.beside(shows), from.clock.clone(), Rc::clone(&from.autostart))
    }

    /// Shows a window opened beside the first on the place its screen was opened on, focus in its list: left
    /// to GTK it is in the sidebar, whose place would then be in hand, not the row the window was opened with.
    pub fn open_beside(self: &Rc<Self>) {
        let place = self.model.view().place.clone();
        self.set_content(place.unwrap_or(Place::Today));
        self.draw();
        self.window.present();
        self.focus_content();
    }

    /// Shows the window on Today — unless started in the background, at sign-in — and
    /// starts what runs beside it.
    fn start(self: &Rc<Self>, background: bool, shortcuts: bool) {
        // Resident: closing the window does not end the app.
        std::mem::forget(self.application.hold());
        self.go(Place::Today, false);
        crate::appimage::keep_current(&self.application);
        if !background {
            self.show_window();
        }
        glib::timeout_add_seconds_local(1, || {
            if let Some(app) = app() {
                app.tick();
            }
            glib::ControlFlow::Continue
        });
        glib::timeout_add_seconds_local(60 * 60, || {
            if let Some(app) = app() {
                app.model.back_up_if_due();
            }
            glib::ControlFlow::Continue
        });
        // Resident, so in front for as long as it runs: the device's sync process once another
        // device is paired, when the app starts syncing, serving the command surface meanwhile.
        self.model.in_front(true);
        self.model.serve_commands();
        self.model.back_up_if_due();
        crate::reminders::start(self);
        crate::tray::start();
        if shortcuts {
            let parent = self.window.is_visible().then(|| self.window.clone().upcast::<gtk::Window>());
            // The app's own identifier, whatever the profile: the portal knows an app by its
            // desktop entry, and there is one. A second profile's copy runs --no-shortcuts.
            crate::shortcuts::start(
                crate::ID.to_owned(),
                parent,
                |kind| {
                    let Some(app) = app() else { return };
                    match kind {
                        crate::shortcuts::Kind::Show => crate::windows::first().unwrap_or(app).show_window(),
                        crate::shortcuts::Kind::QuickAdd => app.quick_add(true),
                    }
                },
                |said| {
                    if let Some(app) = app() {
                        app.say(&said);
                    }
                },
            );
        }
    }

    /// Once a second: what another process wrote — `lum` shares this store — and once a
    /// minute, the clock.
    fn tick(&self) {
        // The app looks for itself whether the store or the minute moved: another process's
        // writes, a sync's arrivals, the clock.
        self.model.tick();
    }

    // -------------------------------------------------------------------------------------
    // Saying, failing, changing
    // -------------------------------------------------------------------------------------

    /// Writes a sentence on the status line, and announces it — once focus has landed
    /// on the row a change put it on (`tree::when_settled`).
    pub fn say(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let status = self.status.clone();
        let text = text.to_owned();
        crate::tree::when_settled(move || {
            status.set_label(&text);
            announce(&status, &text);
        });
    }

    pub fn fail(&self, message: &str) {
        prompts::fail(&self.window, message);
    }

    /// Opens a menu over `parent`: at a point in it after a right-click, else beside the
    /// widget with focus — the row a keyboard user asked about.
    ///
    /// `actions`, if given, are the row's own, under the `row.` prefix.
    pub fn popup(&self, menu: &gio::Menu, parent: &gtk::Widget, point: Option<(f64, f64)>, actions: Option<&gio::SimpleActionGroup>) {
        let popover = gtk::PopoverMenu::from_model(Some(menu));
        if let Some(actions) = actions {
            popover.insert_action_group("row", Some(actions));
        }
        popover.set_parent(parent);
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        let rectangle = match point {
            Some((x, y)) => Some(gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)),
            None => gtk::prelude::GtkWindowExt::focus(&self.window).and_then(|focus| focus.compute_bounds(parent)).map(|bounds| {
                gtk::gdk::Rectangle::new(
                    bounds.x() as i32 + 24,
                    bounds.y() as i32,
                    1,
                    bounds.height() as i32,
                )
            }),
        };
        popover.set_pointing_to(rectangle.as_ref());
        popover.connect_closed(|popover| {
            let popover = popover.clone();
            // After the action it chose has run, which the closing precedes.
            glib::idle_add_local_once(move || {
                popover.unparent();
                menu_gone();
            });
        });
        only_as_it_moves(&popover);
        MENU_OPEN.with(|open| open.set(true));
        popover.popup();
    }

    /// Draws what the app last left on every screen drawn from it, and asks what it has open.
    fn draw(self: &Rc<Self>) {
        self.follow_place();
        self.name_menus();
        self.sidebar.draw(self);
        self.toolbar.draw(self);
        if let Some(list) = self.task_list() {
            list.draw(self);
        }
        if let Some(day) = self.day() {
            day.draw(self);
        }
        // A command went to a place or a day: focus goes into it, wherever it was, but for a
        // toolbar button, to be pressed again. The details take it after, where they were asked for.
        let went = self.model.view().went;
        if self.went.replace(went) != went && !self.toolbar.has_focus() {
            self.focus_content();
        }
        self.draw_forms();
        crate::proposal::draw(self);
        crate::settings::draw(self);
        crate::reminders::draw(self);
        crate::asking::update(self);
    }

    /// Draws the dialogs over the window as the app has them open, those of a window that has closed being none.
    pub fn draw_dialogs(self: &Rc<Self>) {
        let view = self.model.view().clone();
        let _ = crate::block_form::draw(self, &view, true) | crate::quick_add::draw(self, &view, true);
        crate::proposal::draw(self);
        crate::reminders::draw(self);
    }

    /// Names the menu bar's commands for what they would act on: the details' task while focus is
    /// there, else what the app has in hand. Never while the bar is open, whose item in hand could
    /// be the one renamed.
    fn name_menus(&self) {
        // The one bar is named for the window in front.
        if crate::windows::front().is_some_and(|front| front.model.screen != self.model.screen) || self.in_menu_bar() {
            return;
        }
        let view = self.model.view();
        let commands = view.details.as_ref().filter(|_| self.acting.get() == Acting::Details).map_or(&view.commands, |details| &details.commands);
        crate::menus::follow(commands);
    }

    /// Focus moved in the window: what a row's command is for now, and its name in the menus.
    fn focus_moved(&self) {
        if gtk::prelude::GtkWindowExt::focus(&self.window).is_none() || self.in_menu_bar() {
            return;
        }
        self.acting.set(if self.detail.has_focus() {
            Acting::Details
        } else if self.sidebar.tree.has_focus() {
            Acting::Places
        } else {
            Acting::InHand
        });
        self.name_menus();
    }

    /// Whether focus is in the menu bar, or a menu open from it.
    fn in_menu_bar(&self) -> bool {
        gtk::prelude::GtkWindowExt::focus(&self.window)
            .is_some_and(|focus| focus.is::<gtk::PopoverMenuBar>() || focus.ancestor(gtk::PopoverMenuBar::static_type()).is_some())
    }

    /// Draws the details, the block form and quick add. Once the app is still they are drawn as it
    /// holds them now, a turn queued before the last typing being older; until then a field being
    /// typed in is left as it is, and looked at again.
    fn draw_forms(self: &Rc<Self>) {
        let still = self.model.is_still();
        let held = if still {
            let now = self.model.current().0;
            self.detail.draw(&now, true) | crate::block_form::draw(self, &now, true) | crate::quick_add::draw(self, &now, true)
        } else {
            let view = self.model.view().clone();
            self.detail.draw(&view, false) | crate::block_form::draw(self, &view, false) | crate::quick_add::draw(self, &view, false)
        };
        if held && !self.settling.replace(true) {
            let app = Rc::clone(self);
            glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
                if !app.model.is_still() {
                    return glib::ControlFlow::Continue;
                }
                app.settling.set(false);
                crate::windows::within(&app, || app.draw_forms());
                glib::ControlFlow::Break
            });
        }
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

    /// Names the window after what it shows.
    pub fn set_title(&self, title: &str) {
        self.window.set_title(Some(&format!("{title} – {}", crate::words().metadata.name)));
    }

    /// Goes to a place: shows it, and — when `focus` — moves focus into it. The sidebar
    /// selects it as it draws.
    pub fn go(&self, place: Place, focus: bool) {
        self.show_place(place);
        if focus {
            self.focus_content();
        }
    }

    /// Shows a place in the middle pane, and clears the details until something is chosen.
    pub fn show_place(&self, place: Place) {
        self.model.send(lumenna_ffi::ShellEvent::Open(place.clone()));
        self.set_content(place);
    }

    /// The place the middle pane shows.
    pub fn content_place(&self) -> Option<Place> {
        match self.content()? {
            Content::Tasks(list) => Some(list.place()),
            Content::Day(_) => Some(Place::Today),
        }
    }

    /// Follows the app to a place it went on to by itself — a place renamed, made or deleted —
    /// as the app holds it now: a turn made before the person last went somewhere still names
    /// where they were.
    fn follow_place(&self) {
        let Some(place) = self.model.view().place.clone() else { return };
        if let Some(shown) = self.content_place().filter(|shown| shown.id() == place.id()) {
            // Renamed, here or elsewhere: the same list, focus and what is typed in it left alone.
            if shown != place
                && let Some(Content::Tasks(list)) = self.content()
            {
                self.set_title(&place.title());
                list.rename(place);
            }
            return;
        }
        if self.model.current().0.place.is_some_and(|now| now.id() == place.id()) {
            // Focus in the list of a place that has gone goes to the list shown instead.
            let had_focus = self.content().is_some_and(|content| content.has_focus());
            self.set_content(place);
            if self.focus_on_show.take() || had_focus {
                self.focus_content();
            }
        }
    }

    /// Shows a block's day with the block in hand, as a reminder of it opens it.
    pub fn show_block(&self, series: &str, date: &str) {
        match self.day() {
            Some(day) => day.focus(),
            None => self.focus_on_show.set(true),
        }
        self.model.send(lumenna_ffi::ShellEvent::ShowBlock { series: series.to_owned(), date: date.to_owned() });
    }

    /// Puts a place's view in the middle pane, and clears the details until something is
    /// chosen.
    fn set_content(&self, place: Place) {
        let content = match &place {
            Place::Today => Content::Day(DayView::new()),
            _ => Content::Tasks(TaskList::new(place.clone())),
        };
        // Out of the borrow first: what goes may ask what is shown.
        let old = self.content.borrow_mut().take();
        if let Some(old) = old {
            self.content_slot.remove(&old.widget());
        }
        self.content_slot.append(&content.widget());
        *self.content.borrow_mut() = Some(content.clone());
        self.set_title(&place.title());
        content.reload(self);
    }

    /// Moves focus into the middle pane.
    pub fn focus_content(&self) {
        match self.content() {
            Some(Content::Tasks(list)) => list.focus(),
            Some(Content::Day(day)) => day.focus(),
            None => {}
        }
    }

    /// Moves focus to the next pane, or the previous: places, the view, the details — the
    /// details only when they show a task. The toolbar is the view's, reached by Tab: from it,
    /// F6 goes on to the view and Shift+F6 back to the places.
    fn move_pane(&self, step: isize) {
        let current = if self.toolbar.has_focus() {
            if step > 0 { 0 } else { 1 }
        } else if self.sidebar.tree.has_focus() {
            0
        } else if self.content().is_some_and(|c| c.has_focus()) {
            1
        } else if self.detail.has_focus() {
            2
        } else {
            // Nowhere in particular — the menu bar, the status line — counts as the places.
            if step > 0 { 2 } else { 1 }
        };
        let panes = if self.detail.task_id().is_some() { 3 } else { 2 };
        let next = (current as isize + step).rem_euclid(panes) as usize;
        match next {
            0 => self.sidebar.tree.focus(),
            1 => self.focus_content(),
            _ => {
                self.detail.focus();
            }
        }
    }

    // -------------------------------------------------------------------------------------
    // Showing and hiding
    // -------------------------------------------------------------------------------------

    pub fn show_window(&self) {
        self.window.present();
        // Run from an AppImage, the first window shown offers the applications menu, once.
        crate::appimage::offer(&self.window);
    }

    fn quit(&self) {
        // Serving stops before syncing does, and both before the app goes.
        self.model.in_front(false);
        self.model.device.stop_hooks();
        self.application.quit();
    }

    /// Quick add, from the menu or from anywhere (`quick_add`).
    fn quick_add(&self, from_anywhere: bool) {
        crate::quick_add::open(self, from_anywhere);
    }

    // -------------------------------------------------------------------------------------
    // Commands
    // -------------------------------------------------------------------------------------

    /// The text field with focus, where the edit commands are the field's own.
    fn editing(&self) -> Option<gtk::Widget> {
        let focus = gtk::prelude::GtkWindowExt::focus(&self.window)?;
        let editable = focus.is::<gtk::Text>() || focus.is::<gtk::TextView>() || focus.is::<gtk::Editable>();
        editable.then_some(focus)
    }

    /// Every command the core's menus and tray name, as a window action `win.<id>`: what a
    /// row's or the day's command runs is the core's (`keys::what_runs`), handed on by its id;
    /// the rest are this window's to do.
    fn add_actions(self: &Rc<Self>) {
        for command in lumenna_app::keys::COMMANDS {
            let id = command.id;
            let action = gio::SimpleAction::new(id, None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(app) = weak.upgrade() {
                    crate::windows::within(&app, || app.command(id));
                }
            });
            self.window.add_action(&action);
        }
    }

    /// Runs the command `id`, from the menu bar, its key, a button or the tray.
    pub fn command(self: &Rc<Self>, id: &str) {
        use lumenna_app::keys::Runs;
        use lumenna_ffi::ShellEvent;
        let key = || ShellEvent::Key(id.to_owned());
        match lumenna_app::keys::what_runs(id) {
            // A row's: the details' task's or the place's where focus is there, else the app's to
            // place, the row in hand's first. Whatever has none, the app says why.
            Runs::Row(_) => {
                let on = match self.acting.get() {
                    Acting::Details => self.detail.task_id().map(|_| ActingOn::Details),
                    Acting::Places => self.sidebar.held(),
                    Acting::InHand => None,
                };
                self.model.send(on.map_or_else(key, |on| ShellEvent::KeyOn(on, id.to_owned())));
            }
            // The day's own, on the day shown: from another place, Today first.
            Runs::Day(_) => {
                if self.day().is_none() {
                    self.go(Place::Today, true);
                }
                self.model.send(key());
            }
            Runs::App | Runs::Shell => self.own_command(id),
        }
    }

    /// The commands this window does itself, its windows, its panes and what focus decides; any
    /// other is the app's.
    fn own_command(self: &Rc<Self>, id: &str) {
        use lumenna_ffi::ShellEvent;
        match id {
            "show" => {
                if let Some(first) = crate::windows::first() {
                    first.show_window();
                }
            }
            "new-task" => self.quick_add(false),
            "settings" => crate::settings::show(self, "general"),
            "devices" | "export-import" => crate::settings::show(self, lumenna_app::keys::settings_page_of(id).unwrap_or("general")),
            "back-up" => self.model.back_up(|done| {
                let Some(app) = self::app() else { return };
                match done {
                    Ok(done) => app.say(&lumenna_records::words::spoken(&done.announcement, &done.notices)),
                    Err(error) => app.fail(error.message()),
                }
            }),
            "restore-backup" => {
                let window = self.window.clone().upcast::<gtk::Window>();
                spawn(async move { crate::settings::import(&window, crate::command_title("restore-backup"), crate::settings::backup_files()).await });
            }
            "new-project" => crate::sidebar::new_in(self, lumenna_records::places::SidebarGroup::Projects),
            "new-label" => crate::sidebar::new_in(self, lumenna_records::places::SidebarGroup::Labels),
            "new-filter" => crate::sidebar::new_in(self, lumenna_records::places::SidebarGroup::Filters),
            "new-calendar" => crate::sidebar::new_in(self, lumenna_records::places::SidebarGroup::Calendars),
            "close-window" => self.window.close(),
            "quit" => self.quit(),
            // In a field, its own typing; elsewhere, the store.
            "undo" => match self.editing() {
                Some(field) => drop(field.activate_action("text.undo", None)),
                None => self.model.send(ShellEvent::Undo),
            },
            "redo" => match self.editing() {
                Some(field) => drop(field.activate_action("text.redo", None)),
                None => self.model.send(ShellEvent::Redo),
            },
            "filter" => {
                if self.task_list().is_none_or(|list| !list.has_filter()) {
                    self.go(Place::Tasks, false);
                }
                if let Some(list) = self.task_list() {
                    list.focus_filter();
                }
            }
            "next-pane" => self.move_pane(1),
            "previous-pane" => self.move_pane(-1),
            "save-task" => self.detail.save(self),
            "keyboard-help" => crate::help::show(self),
            "about" => self.about(),
            // The app's own: a place, a day, a new block, the timer as it is, Energy Today, Sync
            // Now. Focus follows where it goes (`ViewModel::went`).
            _ => self.model.send(ShellEvent::Key(id.to_owned())),
        }
    }

    fn about(&self) {
        // What Lumenna is, from the one source every platform's files are checked against.
        let metadata = lumenna_records::words::metadata();
        let about = adw::AboutDialog::builder()
            .application_name(&metadata.name)
            .application_icon(&metadata.id)
            .comments(&metadata.description)
            .version(&metadata.version)
            .website(&metadata.homepage)
            .issue_url(&metadata.issues)
            .developer_name(&metadata.publisher)
            .build();
        // GTK names a licence by its own list; one it lacks is said by its SPDX name.
        match metadata.licence.as_str() {
            "AGPL-3.0-or-later" => about.set_license_type(gtk::License::Agpl30),
            "AGPL-3.0-only" => about.set_license_type(gtk::License::Agpl30Only),
            other => about.set_license(other),
        }
        about.add_legal_section("liblouis", None, gtk::License::Custom, Some(&metadata.credit));
        // Its own title is "About", so Orca never heard whose; focus starts on the version. The
        // command's own name says whose.
        let title = crate::command_title("about");
        adw::prelude::AdwDialogExt::set_title(&about, title);
        adw::prelude::AdwDialogExt::present(&about, Some(&self.window));
    }
}
