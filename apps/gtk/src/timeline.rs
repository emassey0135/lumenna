//! The day to scale, and a week, a month, a quarter or a year as one, with the list of the same rows:
//! what the core drew (`ViewModel::drawing`), painted as `lumenna_app::paint` lays it out. Beside the list where there is room, over it
//! where there is not.
//!
//! Where everything goes is the core's, as shares of the space. It is a second way to see the list and
//! never to reach it: a presentation to a screen reader and out of the tab order, and focus stays the
//! list's (`tree.rs`), which a click here moves to the row pressed.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use adw::prelude::BreakpointBinExt;
use gtk::{gdk, glib};
use lumenna_app::{ActingOn, Offered};
use lumenna_ffi::ShellEvent;
use lumenna_app::paint::{Area, Ink, Page, Pen, Ruler};
use lumenna_records::drawing::{Drawing, DrawnBox, Grip, dragged};

use crate::tree::Tree;

/// How near an edge of what shows a drag scrolls it on.
const EDGE: f64 = 24.0;

mod imp {
    use super::{Drawing, DrawnBox};
    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use std::cell::{Cell, RefCell};

    /// A part of the drawing: what stays as the rest scrolls (`head`), or what scrolls.
    #[derive(Default)]
    pub struct Canvas {
        pub head: Cell<bool>,
        pub drawing: RefCell<Option<Drawing>>,
        /// The box being dragged, by its place, painted in place of itself.
        pub ghost: RefCell<Option<(usize, DrawnBox)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "LumennaTimeline";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }

    impl ObjectImpl for Canvas {}

    impl WidgetImpl for Canvas {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let tall = if orientation == gtk::Orientation::Vertical { self.obj().tall() } else { 0 };
            (tall, tall, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let (width, height) = self.obj().size();
            snapshot.push_clip(&gtk::graphene::Rect::new(0.0, 0.0, width, height));
            self.obj().paint(snapshot);
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    /// A part of the drawing.
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Canvas {
    fn new(head: bool) -> Self {
        let canvas: Self = glib::Object::builder().property("focusable", false).property("hexpand", true).build();
        canvas.imp().head.set(head);
        canvas.add_css_class("caption");
        canvas
    }

    fn set(&self, drawing: Option<&Drawing>) {
        self.imp().drawing.replace(drawing.cloned());
        self.queue_resize();
        self.queue_draw();
    }

    fn size(&self) -> (f32, f32) {
        (self.width() as f32, self.height() as f32)
    }

    /// How tall it asks to be.
    fn tall(&self) -> i32 {
        let drawing = self.imp().drawing.borrow();
        drawing.as_ref().map_or(0, |drawing| {
            let page = Page::of(drawing, self);
            (if self.imp().head.get() { page.head(drawing) } else { page.body(drawing) }).ceil() as i32
        })
    }

    fn paint(&self, snapshot: &gtk::Snapshot) {
        let drawing = self.imp().drawing.borrow();
        let Some(drawing) = drawing.as_ref() else { return };
        let page = Page::of(drawing, self);
        let mut brush = Brush { canvas: self, snapshot, paints: Paints::of(self) };
        if self.imp().head.get() {
            page.paint_head(drawing, self.size(), &mut brush);
        } else {
            page.paint_body(drawing, self.size(), self.imp().ghost.borrow().as_ref(), &mut brush);
        }
    }

    /// The box at a point of what scrolls, by its place, and what is taken hold of there.
    fn at(&self, x: f64, y: f64) -> Option<(usize, DrawnBox, Grip)> {
        let drawing = self.imp().drawing.borrow();
        let drawing = drawing.as_ref()?;
        let (at, found, grip) = Page::of(drawing, self).box_at(drawing, (x as f32, y as f32), self.size())?;
        Some((at, found.clone(), grip))
    }

    /// The row what is at a point stands for.
    fn key_at(&self, x: f64, y: f64) -> Option<String> {
        if !self.imp().head.get() {
            return self.at(x, y).map(|(_, found, _)| found.key);
        }
        let drawing = self.imp().drawing.borrow();
        let drawing = drawing.as_ref()?;
        Page::of(drawing, self).head_key(drawing, (x as f32, y as f32), self.size())
    }
}

/// The colours it is painted in, in the desktop's appearance.
struct Paints {
    dark: bool,
    text: gdk::RGBA,
    /// Adwaita's accent and its error.
    held: gdk::RGBA,
    now: gdk::RGBA,
}

impl Paints {
    fn of(canvas: &Canvas) -> Self {
        let dark = adw::StyleManager::default().is_dark();
        let text = canvas.color();
        let of = |light: &str, darker: &str| gdk::RGBA::parse(if dark { darker } else { light }).unwrap_or(text);
        Self { dark, text, held: of("#1c71d8", "#78aeed"), now: of("#c01c28", "#ff7b63") }
    }

    fn of_ink(&self, ink: Ink) -> gdk::RGBA {
        let quiet = self.text.with_alpha(0.75);
        match ink {
            Ink::Text => self.text,
            Ink::Quiet => quiet,
            Ink::Edge => self.text.with_alpha(0.2),
            Ink::Held => self.held,
            Ink::Now => self.now,
            Ink::Swatch(swatch, much) => {
                let whole = swatch.and_then(|swatch| gdk::RGBA::parse(if self.dark { &swatch.dark } else { &swatch.light }).ok()).unwrap_or(quiet);
                whole.with_alpha(whole.alpha() * much)
            }
        }
    }
}

/// The canvas being painted.
struct Brush<'a> {
    canvas: &'a Canvas,
    snapshot: &'a gtk::Snapshot,
    paints: Paints,
}

fn layout(canvas: &Canvas, text: &str, bold: bool) -> gtk::pango::Layout {
    let layout = canvas.create_pango_layout(Some(text));
    if bold {
        let attributes = gtk::pango::AttrList::new();
        attributes.insert(gtk::pango::AttrInt::new_weight(gtk::pango::Weight::Bold));
        layout.set_attributes(Some(&attributes));
    }
    layout
}

fn rounded(at: Area, corner: f32) -> gtk::gsk::RoundedRect {
    gtk::gsk::RoundedRect::from_rect(gtk::graphene::Rect::new(at.left, at.top, at.width, at.height), corner)
}

impl Ruler for Canvas {
    fn measure(&self, text: &str, bold: bool) -> (f32, f32) {
        let (wide, tall) = layout(self, text, bold).pixel_size();
        (wide as f32, tall as f32)
    }
}

impl Ruler for Brush<'_> {
    fn measure(&self, text: &str, bold: bool) -> (f32, f32) {
        Ruler::measure(self.canvas, text, bold)
    }
}

impl Pen for Brush<'_> {
    fn write(&mut self, text: &str, bold: bool, at: Area, ink: Ink, says_so: bool) {
        let layout = layout(self.canvas, text, bold);
        if says_so {
            layout.set_width((at.width * gtk::pango::SCALE as f32) as i32);
            layout.set_ellipsize(gtk::pango::EllipsizeMode::End);
        }
        self.clip(at);
        self.snapshot.save();
        self.snapshot.translate(&gtk::graphene::Point::new(at.left, at.top));
        self.snapshot.append_layout(&layout, &self.paints.of_ink(ink));
        self.snapshot.restore();
        self.unclip();
    }

    fn fill(&mut self, at: Area, corner: f32, ink: Ink) {
        self.snapshot.push_rounded_clip(&rounded(at, corner));
        self.snapshot.append_color(&self.paints.of_ink(ink), rounded(at, 0.0).bounds());
        self.snapshot.pop();
    }

    fn border(&mut self, at: Area, corner: f32, thick: f32, ink: Ink) {
        self.snapshot.append_border(&rounded(at, corner), &[thick; 4], &[self.paints.of_ink(ink); 4]);
    }

    fn clip(&mut self, at: Area) {
        self.snapshot.push_clip(rounded(at, 0.0).bounds());
    }

    fn unclip(&mut self) {
        self.snapshot.pop();
    }
}

/// A drag under way: the box as it was, by its place, and by what it is held.
struct Drag {
    at: usize,
    drawn: DrawnBox,
    grip: Grip,
    /// How far down the drawing the pointer is from where it took hold, and where that was.
    down: f64,
    from: f64,
    /// Whether it has gone far enough to be one.
    going: bool,
}

/// A list with its drawing.
pub struct Timeline {
    /// Both, which goes where the list alone went.
    pub widget: adw::BreakpointBin,
    both: gtk::Box,
    side: gtk::Box,
    head: Canvas,
    body: Canvas,
    scroller: gtk::ScrolledWindow,
    /// Beside the list, and too little room for both: which of them applies.
    beside: adw::Breakpoint,
    /// Where there is no room for it over the list, nor beside it.
    short: adw::Breakpoint,
    fits: Cell<bool>,
    /// What it was last scrolled for (`Drawing::shows`).
    shown: RefCell<String>,
    dragging: RefCell<Option<Drag>>,
    tree: Rc<Tree>,
}

impl Timeline {
    /// `tree` with what is drawn of its rows, whose actions are `offered`'s, by their place.
    pub fn new(tree: &Rc<Tree>, offered: impl Fn(usize) -> Vec<Offered> + 'static) -> Rc<Self> {
        let (head, body) = (Canvas::new(true), Canvas::new(false));
        body.set_vexpand(true);
        let presentation = |orientation| gtk::Box::builder().orientation(orientation).accessible_role(gtk::AccessibleRole::Presentation);
        let scroller = gtk::ScrolledWindow::builder()
            .accessible_role(gtk::AccessibleRole::Presentation)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&body)
            .build();
        let side = presentation(gtk::Orientation::Vertical).can_focus(false).visible(false).build();
        side.append(&head);
        side.append(&scroller);
        // Over the list, or beside it, each has half.
        let both = gtk::Box::builder().orientation(gtk::Orientation::Vertical).homogeneous(true).spacing(8).build();
        tree.widget.set_vexpand(true);
        both.append(&tree.widget);
        both.append(&side);
        let widget = adw::BreakpointBin::builder().width_request(160).height_request(120).vexpand(true).child(&both).build();
        let beside = adw::Breakpoint::new(wide_enough(false));
        beside.add_setter(&both, "orientation", Some(&gtk::Orientation::Horizontal.to_value()));
        let short = adw::Breakpoint::new(too_short(false));
        let timeline = Rc::new(Self {
            widget,
            both,
            side,
            head,
            body,
            scroller,
            beside: beside.clone(),
            short: short.clone(),
            fits: Cell::new(true),
            shown: RefCell::default(),
            dragging: RefCell::default(),
            tree: Rc::clone(tree),
        });
        for (fits, applied) in [(false, true), (true, false)] {
            let weak = Rc::downgrade(&timeline);
            let settle = move |_: &adw::Breakpoint| {
                if let Some(timeline) = weak.upgrade() {
                    timeline.fits.set(fits);
                    timeline.show();
                }
            };
            if applied { short.connect_apply(settle) } else { short.connect_unapply(settle) };
        }
        // Over the list it comes first, beside it after.
        for (beside_it, applied) in [(true, true), (false, false)] {
            let weak = Rc::downgrade(&timeline);
            let order = move |_: &adw::Breakpoint| {
                if let Some(timeline) = weak.upgrade() {
                    timeline.order(beside_it);
                }
            };
            if applied { beside.connect_apply(order) } else { beside.connect_unapply(order) };
        }
        timeline.order(false);
        timeline.widget.add_breakpoint(beside);
        timeline.widget.add_breakpoint(short);
        timeline.connect(Rc::new(offered));
        timeline
    }

    fn order(&self, beside: bool) {
        let after = beside.then(|| self.tree.widget.clone().upcast::<gtk::Widget>());
        self.both.reorder_child_after(&self.side, after.as_ref());
    }

    fn connect(self: &Rc<Self>, offered: Rc<dyn Fn(usize) -> Vec<Offered>>) {
        for canvas in [&self.head, &self.body] {
            let click = gtk::GestureClick::new();
            let (weak, on) = (Rc::downgrade(self), canvas.downgrade());
            // As it is let go of, so that a drag is no click.
            click.connect_released(move |_, presses, x, y| {
                let (Some(timeline), Some(canvas), Some(app)) = (weak.upgrade(), on.upgrade(), crate::window::app()) else { return };
                let Some(key) = canvas.key_at(x, y) else { return };
                if presses > 1 {
                    app.model.send(ShellEvent::KeyOn(ActingOn::Row(key), "open".to_owned()));
                } else {
                    timeline.take(&key);
                }
            });
            canvas.add_controller(click);
            let menu = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
            let (weak, on, offered) = (Rc::downgrade(self), canvas.downgrade(), Rc::clone(&offered));
            menu.connect_pressed(move |_, _, x, y| {
                let (Some(timeline), Some(canvas), Some(app)) = (weak.upgrade(), on.upgrade(), crate::window::app()) else { return };
                let Some(key) = canvas.key_at(x, y) else { return };
                let offered = timeline.tree.index_of(&key).map(|index| offered(index)).unwrap_or_default();
                if offered.is_empty() {
                    return;
                }
                timeline.take(&key);
                let (menu, group) = crate::actions::menu(&offered, &ActingOn::Row(key));
                app.popup(&menu, canvas.upcast_ref(), Some((x, y)), Some(&group));
            });
            canvas.add_controller(menu);
        }
        let drag = gtk::GestureDrag::new();
        let weak = Rc::downgrade(self);
        drag.connect_drag_begin(move |drag, x, y| {
            let Some(timeline) = weak.upgrade() else { return };
            let touch = drag.device().is_some_and(|device| device.source() == gdk::InputSource::Touchscreen);
            // A finger drags only what is in hand, or it could not scroll over the rest.
            let taken = timeline.body.at(x, y).filter(|(_, drawn, grip)| (if *grip == Grip::End { drawn.stretches } else { drawn.moves }) && (drawn.taken || !touch));
            if taken.is_none() {
                drag.set_state(gtk::EventSequenceState::Denied);
            }
            *timeline.dragging.borrow_mut() = taken.map(|(at, drawn, grip)| Drag { at, drawn, grip, down: 0.0, from: y, going: false });
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_update(move |drag, _, down| {
            let Some(timeline) = weak.upgrade() else { return };
            let going = timeline.dragging.borrow_mut().as_mut().map(|dragging| {
                let started = !dragging.going && down.abs() > 4.0;
                dragging.going |= started;
                dragging.down = down;
                (dragging.going, started)
            });
            let Some((true, started)) = going else { return };
            if started {
                drag.set_state(gtk::EventSequenceState::Claimed);
                // Held near an edge it scrolls on, for as long as it is held there.
                let weak = Rc::downgrade(&timeline);
                glib::timeout_add_local(std::time::Duration::from_millis(40), move || match weak.upgrade() {
                    Some(timeline) if timeline.dragging.borrow().is_some() => {
                        timeline.scroll_on();
                        glib::ControlFlow::Continue
                    }
                    _ => glib::ControlFlow::Break,
                });
            }
            timeline.ghost();
        });
        let weak = Rc::downgrade(self);
        drag.connect_drag_end(move |_, _, _| {
            let (Some(timeline), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
            if timeline.dragging.borrow().as_ref().is_some_and(|dragging| dragging.going) {
                let moved = timeline.body.imp().ghost.borrow().as_ref().map(|(_, drawn)| drawn.clone());
                let grip = timeline.dragging.borrow().as_ref().map(|dragging| dragging.grip);
                if let (Some(DrawnBox { block: Some(block), start, end, .. }), Some(grip)) = (moved, grip) {
                    app.model.send(ShellEvent::MoveBlock { block, grip, start, end });
                }
            }
            timeline.let_go();
        });
        let weak = Rc::downgrade(self);
        drag.connect_cancel(move |_, _| {
            if let Some(timeline) = weak.upgrade() {
                timeline.let_go();
            }
        });
        self.body.add_controller(drag.clone());
        // Escape puts back what is being dragged: a key of the list's, which has focus.
        let escape = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        let weak = Rc::downgrade(self);
        escape.connect_key_pressed(move |_, key, _, _| {
            let Some(timeline) = weak.upgrade() else { return glib::Propagation::Proceed };
            if key != gdk::Key::Escape || timeline.dragging.borrow().as_ref().is_none_or(|dragging| !dragging.going) {
                return glib::Propagation::Proceed;
            }
            // First, since a gesture denied says it has ended.
            timeline.let_go();
            drag.set_state(gtk::EventSequenceState::Denied);
            glib::Propagation::Stop
        });
        self.widget.add_controller(escape);
    }

    /// Puts the row `key` in hand, focus with it.
    fn take(&self, key: &str) {
        if let Some(index) = self.tree.index_of(key) {
            self.tree.select(index);
            self.tree.focus();
        }
    }

    /// Scrolls a little while the pointer drags something near the top or the bottom of what shows.
    fn scroll_on(&self) {
        let scrolled = self.scroller.vadjustment();
        let was = scrolled.value();
        {
            let dragging = self.dragging.borrow();
            let Some(dragging) = dragging.as_ref() else { return };
            let y = dragging.from + dragging.down - was;
            if y > scrolled.page_size() - EDGE {
                scrolled.set_value(was + EDGE / 3.0);
            } else if y < EDGE {
                scrolled.set_value(was - EDGE / 3.0);
            }
        }
        // The pointer has stayed where it is over the window, and so has gone on over the drawing.
        let by = scrolled.value() - was;
        if by != 0.0 {
            if let Some(dragging) = self.dragging.borrow_mut().as_mut() {
                dragging.down += by;
            }
            self.ghost();
        }
    }

    /// Paints what is dragged where the pointer has it.
    fn ghost(&self) {
        let dragging = self.dragging.borrow();
        let (Some(dragging), drawing) = (dragging.as_ref(), self.body.imp().drawing.borrow()) else { return };
        let twelve_hour = drawing.as_ref().is_some_and(|drawing| drawing.twelve_hour);
        let by = (dragging.down / f64::from(self.body.height()).max(1.0)) as f32;
        self.body.imp().ghost.replace(Some((dragging.at, dragged(&dragging.drawn, dragging.grip, by, twelve_hour))));
        self.body.queue_draw();
    }

    fn let_go(&self) {
        self.dragging.replace(None);
        self.body.imp().ghost.replace(None);
        self.body.queue_draw();
    }

    fn show(&self) {
        self.side.set_visible(self.fits.get() && self.body.imp().drawing.borrow().is_some());
    }

    /// Paints what the app last drew, or leaves the list alone where it drew nothing.
    pub fn draw(self: &Rc<Self>, drawing: Option<&Drawing>) {
        if self.body.imp().drawing.borrow().as_ref() == drawing {
            return;
        }
        self.head.set(drawing);
        self.body.set(drawing);
        self.head.set_visible(drawing.is_some_and(|drawing| !drawing.columns.is_empty() || drawing.banner_lines > 0));
        self.show();
        let Some(drawing) = drawing else { return };
        self.beside.set_condition(Some(&wide_enough(!drawing.columns.is_empty())));
        self.short.set_condition(Some(&too_short(!drawing.columns.is_empty())));
        // Another day opens where the core says; the same one stays as it was scrolled.
        if self.shown.replace(drawing.shows.clone()) != drawing.shows {
            let (weak, open_at) = (Rc::downgrade(self), f64::from(drawing.open_at));
            // Once it has its height.
            self.body.add_tick_callback(move |body, _| {
                if body.height() == 0 {
                    return glib::ControlFlow::Continue;
                }
                if let Some(timeline) = weak.upgrade() {
                    timeline.scroller.vadjustment().set_value(open_at * f64::from(body.height()));
                }
                glib::ControlFlow::Break
            });
        }
    }
}

/// Where there is room beside the list: a week's columns need more of it than a day.
fn wide_enough(columns: bool) -> adw::BreakpointCondition {
    condition(&format!("min-width: {}px", least(columns)))
}

/// Where it would be over the list with too little height for both.
fn too_short(columns: bool) -> adw::BreakpointCondition {
    condition(&format!("max-height: 299px and max-width: {}px", least(columns) - 1))
}

/// The least width in which it is beside the list.
const fn least(columns: bool) -> u32 {
    if columns { 820 } else { 560 }
}

/// One of the conditions written here.
fn condition(text: &str) -> adw::BreakpointCondition {
    adw::BreakpointCondition::parse(text).expect("a condition as libadwaita writes them")
}
