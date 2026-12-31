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
use lumenna_app::DayItem;

use crate::actions;
use crate::timeline::Timeline;
use crate::tree::{Item, Landing, Tree};
use crate::window::App;

pub struct DayView {
    pub widget: gtk::Box,
    pub tree: Rc<Tree>,
    /// The day to scale, with the tree.
    timeline: Rc<Timeline>,
    /// The rows as last drawn.
    rows: Rc<RefCell<Vec<DayItem>>>,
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
        let rows: Rc<RefCell<Vec<DayItem>>> = Rc::default();
        let offered = {
            let rows = Rc::clone(&rows);
            move |index: usize| rows.borrow().get(index).map(|row| row.offered.clone()).unwrap_or_default()
        };
        actions::connect(&tree, offered.clone());
        let timeline = Timeline::new(&tree, offered);
        widget.append(&timeline.widget);
        Rc::new(Self { widget, tree, timeline, rows, landing: Landing::default() })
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
                swatch: item.swatch(),
                emoji: item.emoji(),
                ..Default::default()
            })
            .collect();
        *self.rows.borrow_mut() = day.items.clone();
        app.set_title(&lines.day_title);
        let rebuilt = self.tree.set(items);
        self.timeline.draw(view.drawing.as_ref());
        self.landing.land(&self.tree, app.window.upcast_ref(), view.focus.as_deref(), view.landing, rebuilt);
    }

    /// Moves focus into the day, once it is drawn.
    pub fn focus(&self) {
        self.landing.want(&self.tree);
    }
}
