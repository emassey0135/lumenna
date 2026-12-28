//! The planner: a day as it is lived, as a tree. The app's day (`ViewModel::day`), drawn.
//!
//! The first row is the summary — what a glance at a timeline gives a sighted user. Then
//! blocks in time order with their sittings beneath them, free time as rows of its own, and
//! now as a position rather than a highlight. Which day is shown, and that today opens on now,
//! are the app's.
//!
//! A row's actions are the core's, and the keys mean what they mean on every row: on a
//! sitting, Space starts, pauses or resumes its timer and Delete takes it out of the block; on a
//! block, Enter changes it and Delete deletes it; on free time, Enter adds a block there. Left
//! and Right fold a block's sittings. Everything else is in the row's context menu.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use lumenna_app::{ActingOn, DayItem, DayKind};
use lumenna_ffi::ShellEvent;
use lumenna_records::ActionKind;

use crate::actions;
use crate::tree::{Item, Landing, Tree};
use crate::window::App;

pub struct DayView {
    pub widget: gtk::Box,
    pub tree: Rc<Tree>,
    /// The rows as last drawn.
    rows: RefCell<Vec<DayItem>>,
    /// When focus goes to the row in hand.
    landing: Landing,
}

impl DayView {
    pub fn new() -> Rc<Self> {
        let widget = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(8)
            .margin_end(8)
            .build();
        let tree = Tree::new(&lumenna_records::sentence_case(crate::words().the_day.clone()));
        widget.append(&tree.widget);
        let day = Rc::new(Self {
            widget,
            tree,
            rows: RefCell::new(Vec::new()),
            landing: Landing::default(),
        });
        day.connect();
        day
    }

    fn connect(self: &Rc<Self>) {
        // The person's moves are the app's to know, so the row in hand follows them.
        let weak = Rc::downgrade(self);
        self.tree.connect_selected(move |index| {
            let (Some(day), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
            let Some(key) = index.and_then(|index| day.tree.key(index)) else { return };
            if app.model.view().focus.as_deref() != Some(key.as_str()) {
                app.model.send(ShellEvent::Focus(key));
            }
        });
        // What each key does to the row is the core's (`keys::runs`), on the row it was pressed on.
        let weak = Rc::downgrade(self);
        let press = move |index: usize, id: &str| {
            let (Some(day), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
            if let Some(key) = day.tree.key(index) {
                app.model.send(ShellEvent::KeyOn(ActingOn::Row(key), id.to_owned()));
            }
        };
        let open = press.clone();
        self.tree.connect_activate(move |index| open(index, "open"));
        self.tree.connect_key(move |key, modifiers, index| {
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
        let weak = Rc::downgrade(self);
        self.tree.connect_menu(move |index, point| {
            let (Some(day), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
            let Some(row) = day.rows.borrow().get(index).cloned() else { return };
            // Every action the row has, folding too, as the task list's menu offers it: which a
            // row has is the core's.
            if row.offered.is_empty() {
                return;
            }
            let (menu, group) = actions::menu(&row.offered, &ActingOn::Row(row.key.clone()));
            app.popup(&menu, day.tree.view.upcast_ref(), point, Some(&group));
        });
        let weak = Rc::downgrade(self);
        self.tree.connect_fold(move |index, expand| {
            let (Some(day), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
            let Some(row) = day.rows.borrow().get(index).cloned() else { return };
            let kind = if expand { ActionKind::Expand } else { ActionKind::Collapse };
            if let Some(action) = row.offered.iter().find(|action| action.kind == kind) {
                crate::window::QUIET_FOLD.set(true);
                app.model.act_on(ActingOn::Row(row.key), action.clone());
            }
        });
    }

    /// Draws the day the app last left, if the app shows the day.
    pub fn draw(&self, app: &App) {
        let view = app.model.view();
        let Some(day) = view.day.as_ref().filter(|_| view.ready) else { return };
        let lines = app.model.lines();
        let items = day
            .items
            .iter()
            .enumerate()
            .map(|(at, item)| Item {
                key: item.key.clone(),
                text: lines.day.get(at).map_or_else(|| item.key.clone(), |line| line.text.clone()),
                depth: item.depth,
                expanded: item.expanded,
                // A block's colour; its sittings are drawn beneath it, without.
                swatch: item.block.as_ref().filter(|_| item.kind == DayKind::Block).and_then(|block| block.swatch.clone()),
                // A block's emoji, and a sitting's, its task's.
                emoji: match item.kind {
                    DayKind::Block => item.block.as_ref().and_then(|block| block.emoji.clone()),
                    DayKind::Sitting => item.sitting.as_ref().and_then(|sitting| sitting.emoji.clone()),
                    _ => None,
                },
                ..Default::default()
            })
            .collect();
        *self.rows.borrow_mut() = day.items.clone();
        app.set_title(&lines.day_title);
        let rebuilt = self.tree.set(items);
        self.landing.land(&self.tree, app.window.upcast_ref(), view.focus.as_deref(), view.landing, rebuilt);
    }

    /// Moves focus into the day, once it is drawn.
    pub fn focus(&self) {
        self.landing.want(&self.tree);
    }
}
