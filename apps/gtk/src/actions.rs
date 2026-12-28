//! Doing what a row offers. Which actions a row has, what each is called and what each asks
//! first are the core's (`Action`, on every record a list shows), and running one is the
//! app's: this offers them — a row's menu, the keys, the menu bar — and hands them on.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use lumenna_app::{ActingOn, Asks, Offered};
use lumenna_ffi::ShellEvent;
use lumenna_records::{Action, ActionKind, Subject};

use crate::tree::Tree;
use crate::window::{App, spawn};

/// What moving through the rows of the main pane's `tree`, and each key on one, does: the same on
/// the day as in a list. A row is named by its key in the tree, and what the one at an index
/// offers is `offered`'s.
pub fn connect(tree: &Rc<Tree>, offered: impl Fn(usize) -> Vec<Offered> + 'static) {
    // The person's moves are the app's to know, so the row in hand follows them: every one, since
    // what was last drawn may be from before the move ahead of it.
    let weak = Rc::downgrade(tree);
    tree.connect_selected(move |index| {
        let (Some(tree), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
        if let Some(key) = index.and_then(|index| tree.key(index)) {
            app.model.send(ShellEvent::Focus(key));
        }
    });
    tree.connect_entered(|| {
        if let Some(app) = crate::window::app() {
            app.sidebar.left(&app);
        }
    });
    // What each key does to the row is the core's (`keys::runs`), on the row it was pressed on.
    let weak = Rc::downgrade(tree);
    let press = move |index: usize, id: &str| {
        let (Some(tree), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
        if let Some(key) = tree.key(index) {
            app.model.send(ShellEvent::KeyOn(ActingOn::Row(key), id.to_owned()));
        }
    };
    let open = press.clone();
    tree.connect_activate(move |index| open(index, "open"));
    tree.connect_key(move |key, modifiers, index| {
        if modifiers.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
            return glib::Propagation::Proceed;
        }
        match key {
            gdk::Key::space | gdk::Key::KP_Space => press(index, "toggle"),
            gdk::Key::Delete | gdk::Key::KP_Delete => press(index, "delete"),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    let offered = Rc::new(offered);
    let (weak, offers) = (Rc::downgrade(tree), Rc::clone(&offered));
    tree.connect_menu(move |index, point| {
        let (Some(tree), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
        let Some(key) = tree.key(index) else { return };
        // Every action the row has, folding too: which a row has is the core's.
        let offered = offers(index);
        if offered.is_empty() {
            return;
        }
        let (menu, group) = menu(&offered, &ActingOn::Row(key));
        app.popup(&menu, tree.view.upcast_ref(), point, Some(&group));
    });
    // Folding is the app's: Left and Right run the row's Collapse or Expand.
    let weak = Rc::downgrade(tree);
    tree.connect_fold(move |index, expand| {
        let (Some(tree), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
        let Some(key) = tree.key(index) else { return };
        let kind = if expand { ActionKind::Expand } else { ActionKind::Collapse };
        if let Some(action) = offered(index).into_iter().find(|action| action.kind == kind) {
            // The tree reports the row's new state itself, so the app's word for it would say it
            // twice.
            crate::window::QUIET_FOLD.set(true);
            app.model.act_on(ActingOn::Row(key), action);
        }
    });
}

/// The first of `offered` of one of `kinds`.
pub fn find<'a>(offered: &'a [Offered], kinds: &[ActionKind]) -> Option<&'a Offered> {
    kinds.iter().find_map(|kind| offered.iter().find(|action| action.kind == *kind))
}

/// A menu of what a row offers, in short, each chosen handed to the app for the row `on`
/// names (`ActOn`). Those that remove something come last, apart.
pub fn menu(offered: &[Offered], on: &ActingOn) -> (gio::Menu, gio::SimpleActionGroup) {
    let menu = gio::Menu::new();
    let (keeping, removing) = (gio::Menu::new(), gio::Menu::new());
    let group = gio::SimpleActionGroup::new();
    for (index, action) in offered.iter().enumerate() {
        let name_of = format!("a{index}");
        // The core's titles, as spoken; an underscore in one is the title's, not a mnemonic.
        let title = action.title.replace('_', "__");
        let title = if action.asks == Asks::Nothing { title } else { format!("{title}…") };
        let section = if action.destructive { &removing } else { &keeping };
        section.append(Some(&title), Some(&format!("row.{name_of}")));
        let simple = gio::SimpleAction::new(&name_of, None);
        let (action, on) = (action.clone(), on.clone());
        simple.connect_activate(move |_, _| {
            if let Some(app) = crate::window::app() {
                app.model.act_on(on.clone(), action.clone());
            }
        });
        group.add_action(&simple);
    }
    menu.append_section(None, &keeping);
    menu.append_section(None, &removing);
    (menu, group)
}

/// Opens what a form the app hands back opens here: a task's details.
pub fn open_form(app: &Rc<App>, action: Action) {
    if action.subject == Subject::Task && matches!(action.kind, ActionKind::Edit | ActionKind::EditTask) {
        let app = Rc::clone(app);
        spawn(async move { app.detail.open(&app, &action.target) });
    }
}
