//! The app's windows: the first, which is there for as long as the app runs, and those opened beside it
//! (New Window, a place's Open in New Window), each over a screen of its own of the one app
//! (`App::send_on`), so its place, row in hand, questions and forms are its own.
//!
//! What is chosen, typed or drawn is some window's, and [`app`] is that one: the window whose turn is being
//! drawn or whose dialog is being waited on ([`within`], which every future and wait keeps, [`kept`],
//! [`later`]), else the one in front, by the window with focus or the one that is over. What can come of a
//! window that is not in front (it is closed from the overview, a field is left as another window is gone to)
//! keeps whose it is ([`owner`]).

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;

use crate::window::App;

thread_local! {
    static ALL: RefCell<Vec<Rc<App>>> = const { RefCell::new(Vec::new()) };
    /// The window what runs now is for, where that is known.
    static HERE: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
    /// The screen of the window last seen in front.
    static FRONT: Cell<u32> = const { Cell::new(0) };
    /// A dialog over no window, and the screen it is for.
    static ALONE: RefCell<Option<(glib::WeakRef<gtk::Window>, u32)>> = const { RefCell::new(None) };
}

/// The window what runs now is for, once the app has started. Cloned out, so no borrow is held
/// while it runs.
pub fn app() -> Option<Rc<App>> {
    if let Some(here) = HERE.with_borrow(Clone::clone) {
        return Some(here);
    }
    front()
}

/// The window in front, or last there: whose names the menu bar has.
pub fn front() -> Option<Rc<App>> {
    if let Some(app) = with_focus() {
        FRONT.set(app.model.screen);
    }
    of(FRONT.get()).or_else(first)
}

/// The app's own window, which launches and reminders open.
pub fn first() -> Option<Rc<App>> {
    ALL.with_borrow(|all| all.first().cloned())
}

/// The window drawing `screen`, while it is open.
pub fn of(screen: u32) -> Option<Rc<App>> {
    ALL.with_borrow(|all| all.iter().find(|app| app.model.screen == screen).cloned())
}

/// The window with focus, or the one the dialog with focus is over.
fn with_focus() -> Option<Rc<App>> {
    let mut window = gtk::Window::list_toplevels().into_iter().filter_map(|window| window.downcast::<gtk::Window>().ok()).find(|window| window.is_active())?;
    loop {
        let shown = ALL.with_borrow(|all| all.iter().find(|app| *app.window.upcast_ref::<gtk::Window>() == window).cloned());
        if shown.is_some() {
            return shown;
        }
        window = match window.transient_for() {
            Some(over) => over,
            None => return ALONE.with_borrow(|alone| alone.as_ref().filter(|(alone, _)| alone.upgrade().as_ref() == Some(&window)).and_then(|(_, screen)| of(*screen))),
        };
    }
}

/// `window` is a dialog of `app`'s that is over no window: its own is hidden.
pub fn stands_alone(window: &gtk::Window, app: &App) {
    ALONE.set(Some((window.downgrade(), app.model.screen)));
}

/// The window something was made for, whichever is in front as it is run.
#[derive(Clone)]
pub struct Owner(Option<Weak<App>>);

/// The window what runs now is for, for a signal that can come while another is in front.
pub fn owner() -> Owner {
    Owner(app().map(|app| Rc::downgrade(&app)))
}

impl Owner {
    /// Runs `run` for it: not at all once it has gone.
    pub fn run(&self, run: impl FnOnce()) {
        if let Some(app) = self.0.as_ref().and_then(Weak::upgrade) {
            within(&app, run);
        }
    }
}

/// Runs `run` for the window `app`.
pub fn within<T>(app: &Rc<App>, run: impl FnOnce() -> T) -> T {
    /// Puts back what was there before, however `run` ends.
    struct Back(Option<Rc<App>>);
    impl Drop for Back {
        fn drop(&mut self) {
            HERE.set(self.0.take());
        }
    }
    let _back = Back(HERE.replace(Some(Rc::clone(app))));
    run()
}

/// `future`, run for the window it was made for at every step, whichever is in front by then.
pub fn kept<F: Future + 'static>(future: F) -> impl Future<Output = F::Output> + 'static {
    let app = app();
    let mut future = Box::pin(future);
    std::future::poll_fn(move |context| match &app {
        Some(app) => within(app, || future.as_mut().poll(context)),
        None => future.as_mut().poll(context),
    })
}

/// Runs `run` after `wait`, for the window it was asked for.
pub fn later(wait: Duration, run: impl FnOnce() + 'static) {
    let app = app();
    glib::timeout_add_local_once(wait, move || match &app {
        Some(app) => within(app, run),
        None => run(),
    });
}

/// Takes in the first window, or one opened beside it.
pub fn add(app: &Rc<App>) {
    ALL.with_borrow_mut(|all| all.push(Rc::clone(app)));
}

/// A window beside the others, on what the app said it `shows` (`Turn::windows`).
pub fn open(from: &App, shows: String) {
    let app = App::beside(from, shows);
    add(&app);
    within(&app, || app.open_beside());
}

/// `app`'s window is closing for good, and its screen with it.
pub fn closed(app: &Rc<App>) {
    within(app, crate::settings::close);
    app.model.close();
    // With nothing left on its screen, whatever dialog it had open goes, and is held no more.
    within(app, || app.draw_dialogs());
    crate::window::menu_gone();
    ALL.with_borrow_mut(|all| all.retain(|kept| !Rc::ptr_eq(kept, app)));
}

/// What each window has open of one kind of dialog or screen, held in a `thread_local`: that of the window
/// what runs now is for ([`app`]).
pub struct Each<T>(RefCell<Vec<(u32, Rc<T>)>>);

impl<T> Each<T> {
    pub const fn new() -> Self {
        Self(RefCell::new(Vec::new()))
    }

    pub fn open(&self) -> Option<Rc<T>> {
        let screen = app()?.model.screen;
        self.0.borrow().iter().find(|(of, _)| *of == screen).map(|(_, open)| Rc::clone(open))
    }

    pub fn set(&self, open: Option<Rc<T>>) {
        let Some(app) = app() else { return };
        let screen = app.model.screen;
        // Let go of outside the borrow: what goes may ask what is open.
        let before = {
            let mut all = self.0.borrow_mut();
            let at = all.iter().position(|(of, _)| *of == screen);
            let before = at.map(|at| all.remove(at));
            all.extend(open.map(|open| (screen, open)));
            before
        };
        drop(before);
    }
}
