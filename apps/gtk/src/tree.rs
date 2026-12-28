//! The tree every list in the app is: a `GtkListView` over a `GtkTreeListModel`, annotated so
//! a screen reader is told it is a tree.
//!
//! Left alone, GTK 4 reports a list view as a flat list: each row's position is counted over
//! every visible row ("3 of 60"), and the level is on the expander button inside the row —
//! one too deep for a leaf, two for a leaf under a leaf's sibling. Orca says levels only
//! inside a tree, and reads what has focus. So the view is made with the `tree` role, the
//! focusable thing in each row is a `TreeExpander` made with the `tree item` role, and each
//! is given its level, its position among its siblings and their number. Expansion is the
//! expander's own state, which GTK keeps right. The `GtkTreeView` that GTK 4 deprecated was no
//! alternative: it reports no rows at all.
//!
//! A row the app marks as heading those beneath it (`Item::heading`: a project's section, a
//! day of Upcoming) is a heading instead of a tree item, its level its depth's, so Orca says it
//! as one; GTK fixes a widget's role as it is made, so such a row has a widget of its own.
//!
//! What the tree reports is left out of each row's text (`speech`): saying it in words as
//! well would say it twice. The checked state is not reported — Orca does not read it on a
//! tree item — so a done task says "completed" in its text.
//!
//! GTK binds no keys to expanding and collapsing a row in a list view, so the tree does what
//! every other tree does: Right expands, or goes to the first child; Left collapses, or goes
//! to the parent.
//!
//! Nor has a list view type-ahead, which the Windows and Mac trees have: typing a row's first
//! letters goes to it (`type_ahead`).
//!
//! A row with a colour (a project, a label, a block) has a dot of it before its text, out of
//! the accessible tree: the colour's name is in the text already (`swatches`). A row with an
//! emoji (a task, a project, a block) has it drawn after the colour (`Emoji`), with no text of
//! its own for a screen reader: an emoji is never said.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use lumenna_app::outline;

/// One row as the tree shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[derive(Default)]
pub struct Item {
    /// What identifies it across a reload.
    pub key: String,
    /// The line as read.
    pub text: String,
    /// How deep the core put it; the tree nests it under the nearest shallower row above.
    pub depth: u32,
    /// Said after it, never in its name: a choice's reason, say. Empty for none.
    pub description: String,
    /// Whether what is under it shows, where the app decides it (`Some`); `None` leaves it to
    /// the tree, which starts it expanded and keeps what the person did.
    pub expanded: Option<bool>,
    /// Its colour, drawn before it.
    pub swatch: Option<lumenna_records::types::Swatch>,
    /// Its emoji, drawn after the colour and before the text, never in the text (`Emoji`).
    pub emoji: Option<String>,
    /// Whether it heads the rows beneath it, as the app says (`list::Item::heading`): a
    /// heading to a screen reader rather than a tree item.
    pub heading: bool,
}

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk::glib;
    use gtk::glib::Properties;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    /// One row's object in the model.
    #[derive(Default, Properties)]
    #[properties(wrapper_type = super::Row)]
    pub struct Row {
        /// The line as the view gave it.
        #[property(get, set)]
        pub text: RefCell<String>,
        /// The line as the row's label shows it: the text, with its level after it where
        /// GTK cannot report the level itself (`Tree::word_levels`).
        #[property(get, set)]
        pub shown: RefCell<String>,
        /// Its colour's name, drawn before it; empty for none.
        #[property(get, set)]
        pub colour: RefCell<String>,
        /// Its emoji, drawn before it; empty for none.
        #[property(get, set)]
        pub emoji: RefCell<String>,
        /// Its accessible description, if any.
        pub description: RefCell<String>,
        /// Whether it heads the rows beneath it.
        pub heading: Cell<bool>,
        /// Where it is in the flat list the tree was given.
        pub index: Cell<usize>,
        /// Its position among its siblings, from one, and how many siblings there are.
        pub position: Cell<u32>,
        pub siblings: Cell<u32>,
        /// What is under it, if anything.
        pub children: RefCell<Option<gtk::gio::ListStore>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Row {
        const NAME: &'static str = "LumennaRow";
        type Type = super::Row;
    }

    #[glib::derived_properties]
    impl ObjectImpl for Row {}
}

glib::wrapper! {
    /// One row's object in the model.
    pub struct Row(ObjectSubclass<imp::Row>);
}

impl Row {
    fn new(item: &Item, index: usize) -> Self {
        let (text, description) = (item.text.as_str(), item.description.as_str());
        let row: Self = glib::Object::builder()
            .property("text", text)
            .property("shown", text)
            .property("colour", colour_of(item))
            .property("emoji", emoji_of(item))
            .build();
        row.imp().index.set(index);
        *row.imp().description.borrow_mut() = description.to_owned();
        row.imp().heading.set(item.heading);
        row
    }

    fn index(&self) -> usize {
        self.imp().index.get()
    }
}

/// The name of the colour an item is drawn with, or empty.
fn colour_of(item: &Item) -> String {
    item.swatch.as_ref().map(|swatch| swatch.name.clone()).unwrap_or_default()
}

/// The emoji an item is drawn with, or empty.
fn emoji_of(item: &Item) -> String {
    item.emoji.clone().unwrap_or_default()
}

mod drawn {
    use std::cell::RefCell;

    use gtk::glib;
    use gtk::glib::Properties;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    /// An emoji drawn as a picture is: its text is laid out and painted, and given to no one,
    /// so no accessible name can take it in, whatever GTK's version counts as a row's name.
    #[derive(Default, Properties)]
    #[properties(wrapper_type = super::Emoji)]
    pub struct Emoji {
        /// What is drawn; empty draws nothing.
        #[property(get, set = Self::set_text)]
        pub text: RefCell<String>,
    }

    impl Emoji {
        fn set_text(&self, text: String) {
            if *self.text.borrow() != text {
                *self.text.borrow_mut() = text;
                self.obj().queue_resize();
            }
        }

        fn layout(&self) -> gtk::pango::Layout {
            self.obj().create_pango_layout(Some(&self.text.borrow()))
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Emoji {
        const NAME: &'static str = "LumennaEmoji";
        type Type = super::Emoji;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for Emoji {}

    impl WidgetImpl for Emoji {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            if self.text.borrow().is_empty() {
                return (0, 0, -1, -1);
            }
            let (width, height) = self.layout().pixel_size();
            let size = if orientation == gtk::Orientation::Horizontal { width } else { height };
            (size, size, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            if !self.text.borrow().is_empty() {
                // In colour where the font has it; the text's colour where it has not.
                snapshot.append_layout(&self.layout(), &self.obj().color());
            }
        }
    }
}

glib::wrapper! {
    /// A row's emoji, beside its text and out of it: a widget with the presentation role and no
    /// text of its own to read.
    pub struct Emoji(ObjectSubclass<drawn::Emoji>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// Draws the palette's colours (`.swatch-<name>`) in the desktop's appearance, light or dark,
/// and again whenever it changes. Called once, at startup.
pub fn swatches() {
    let Some(display) = gdk::Display::default() else { return };
    let provider = gtk::CssProvider::new();
    let style = |provider: &gtk::CssProvider, dark: bool| {
        let mut css = String::from(".swatch { min-width: 10px; min-height: 10px; border-radius: 9999px; }\n");
        for swatch in lumenna_records::colours::colour_choices(None).into_iter().filter_map(|choice| choice.swatch) {
            let value = if dark { &swatch.dark } else { &swatch.light };
            css.push_str(&format!(".swatch-{} {{ background-color: {value}; }}\n", swatch.name));
        }
        provider.load_from_string(&css);
    };
    let manager = adw::StyleManager::default();
    style(&provider, manager.is_dark());
    gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    manager.connect_dark_notify(move |manager| style(&provider, manager.is_dark()));
}

/// A row's focusable widget, of `role`: a tree item, or a heading for a row that heads those
/// beneath it. GTK fixes a widget's role as it is made, so a row bound to a widget of the other
/// kind is given one of its own (`connect_bind`). A heading's level is its depth, as a tree
/// item's is.
fn row_widget(role: gtk::AccessibleRole) -> gtk::TreeExpander {
    gtk::TreeExpander::builder().accessible_role(role).focusable(true).build()
}

/// The role of a row's widget.
fn role_of(row: &Row) -> gtk::AccessibleRole {
    if row.imp().heading.get() { gtk::AccessibleRole::Heading } else { gtk::AccessibleRole::TreeItem }
}

/// Whether a row has to say its level in words: GTK reports a tree item's level to AT-SPI
/// only from 4.16. (Its position among its siblings it reports from 4.22; that is left to the
/// platform, as the other apps leave it.) `LUMENNA_LEVEL_IN_TEXT=1` forces it, to test.
fn level_in_text() -> bool {
    std::env::var_os("LUMENNA_LEVEL_IN_TEXT").is_some_and(|value| value == "1")
        || (gtk::major_version(), gtk::minor_version()) < (4, 16)
}

thread_local! {
    /// How many moves of focus are waiting for their row's widget.
    static PENDING: Cell<u32> = const { Cell::new(0) };
    /// What runs once they have all landed.
    static SETTLED: RefCell<Vec<Box<dyn FnOnce()>>> = RefCell::new(Vec::new());
}

/// Runs `action` once focus has landed wherever it is on its way to — at once, if it is not
/// on its way anywhere. `App::say` waits this way, so an announcement follows the row focus
/// lands on rather than being cut off by it: Orca reads an announcement as a message, and a
/// focus change after it would interrupt it.
pub fn when_settled(action: impl FnOnce() + 'static) {
    if PENDING.with(Cell::get) == 0 && SETTLED.with(|settled| settled.borrow().is_empty()) {
        action();
    } else {
        SETTLED.with(|settled| settled.borrow_mut().push(Box::new(action)));
    }
}

/// A move of focus waiting for its row's widget: counted while it is held, and no longer once it
/// is let go, however that comes about. GTK lets go of the frame callback holding it when the
/// list is destroyed before focus could land in it: a place left at once, a picker closed.
struct Moving {
    /// Where the move was going, forgotten with it.
    target: Rc<Cell<Option<u32>>>,
}

impl Moving {
    fn new(target: &Rc<Cell<Option<u32>>>) -> Self {
        PENDING.with(|pending| pending.set(pending.get() + 1));
        Self { target: Rc::clone(target) }
    }
}

impl Drop for Moving {
    fn drop(&mut self) {
        self.target.set(None);
        settle();
    }
}

/// One move fewer to wait for. What waited runs once GTK is done with what let the move go, which
/// may be a list half destroyed.
fn settle() {
    let left = PENDING.with(|pending| {
        pending.set(pending.get().saturating_sub(1));
        pending.get()
    });
    if left == 0 && SETTLED.with(|settled| !settled.borrow().is_empty()) {
        glib::idle_add_local_once(|| {
            // Focus set off again meanwhile: they wait for that too.
            if PENDING.with(Cell::get) == 0 {
                for action in SETTLED.with(|settled| settled.take()) {
                    action();
                }
            }
        });
    }
}

/// Tries to put focus and the selection on a visible position, and says whether focus is
/// there now.
fn land(view: &gtk::ListView, position: u32) -> bool {
    view.scroll_to(position, gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT, None);
    let focus_within = |view: &gtk::ListView| {
        view.root().and_then(|root| root.focus()).filter(|focus| focus.is_ancestor(view))
    };
    if focus_within(view).is_none() {
        // Scrolling moves focus within the list, but not into it from elsewhere; the list
        // takes it onto the item just scrolled to.
        view.grab_focus();
    }
    let Some(focus) = focus_within(view) else { return false };
    let expander = match focus.clone().downcast::<gtk::TreeExpander>() {
        Ok(expander) => Some(expander),
        Err(_) => focus.ancestor(gtk::TreeExpander::static_type()).and_downcast::<gtk::TreeExpander>(),
    };
    let wanted = view
        .model()
        .and_then(|selection| selection.item(position))
        .and_downcast::<gtk::TreeListRow>();
    expander.and_then(|expander| expander.list_row()).is_some_and(|row| Some(row) == wanted)
}

/// Which key went to a row, for the view that owns the tree.
pub type KeyHandler = dyn Fn(gdk::Key, gdk::ModifierType, usize) -> glib::Propagation;

/// Where a row's context menu was asked for: its flat index, and the point of a right-click.
pub type MenuHandler = dyn Fn(usize, Option<(f64, f64)>);

/// Where a view's handler for something the tree reports is kept.
type Callback<F> = RefCell<Option<Box<F>>>;

/// A tree, and the rows it was last given.
pub struct Tree {
    pub view: gtk::ListView,
    /// The view inside its scrolled window, which is what goes in a layout.
    pub widget: gtk::ScrolledWindow,
    /// The key that asked for a context menu, until it is let go.
    /// And whether it has been let go yet.
    menu_key: Cell<Option<(gdk::Key, bool)>>,
    root: gio::ListStore,
    model: gtk::TreeListModel,
    selection: gtk::SingleSelection,
    items: RefCell<Vec<Item>>,
    rows: RefCell<Vec<Row>>,
    collapsed: RefCell<HashSet<String>>,
    busy: Cell<bool>,
    /// Whether rows say their level in words, because this GTK does not report it.
    level_in_text: bool,
    /// Whether focus was on the tree when it was last rebuilt, until the selection is put back.
    had_focus: Cell<bool>,
    /// The visible position focus is on its way to, while its row has no widget yet.
    target: Rc<Cell<Option<u32>>>,
    /// What has been typed to find a row, and when it was last added to.
    typed: RefCell<(String, Option<Instant>)>,
    on_selected: Callback<dyn Fn(Option<usize>)>,
    on_activate: Callback<dyn Fn(usize)>,
    on_key: Callback<KeyHandler>,
    on_menu: Callback<MenuHandler>,
    on_fold: Callback<dyn Fn(usize, bool)>,
    on_entered: Callback<dyn Fn()>,
}

impl Tree {
    /// Creates one, named `name` for screen readers.
    pub fn new(name: &str) -> Rc<Self> {
        let root = gio::ListStore::new::<Row>();
        let model = gtk::TreeListModel::new(root.clone(), false, false, |item| {
            let row = item.downcast_ref::<Row>()?;
            let children = row.imp().children.borrow().clone()?;
            Some(children.upcast())
        });
        let selection = gtk::SingleSelection::builder().model(&model).autoselect(true).can_unselect(false).build();
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            // The row's own widget would be a list item, positioned among every visible row;
            // the tree item inside it takes focus instead.
            item.set_focusable(false);
            let label = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
            // The row's colour, a mark beside its text and nothing a screen reader is given.
            let mark = gtk::Box::builder().accessible_role(gtk::AccessibleRole::Presentation).valign(gtk::Align::Center).visible(false).build();
            // Its emoji, drawn and never read: the row's name stays its line.
            let emoji: Emoji = glib::Object::builder().property("valign", gtk::Align::Center).property("visible", false).build();
            let content = gtk::Box::builder().spacing(8).build();
            content.append(&mark);
            content.append(&emoji);
            content.append(&label);
            let expander = row_widget(gtk::AccessibleRole::TreeItem);
            expander.set_child(Some(&content));
            item.set_child(Some(&expander));
            item.property_expression("item")
                .chain_property::<gtk::TreeListRow>("item")
                .chain_property::<Row>("shown")
                .bind(&label, "label", gtk::Widget::NONE);
            let colour = item.property_expression("item").chain_property::<gtk::TreeListRow>("item").chain_property::<Row>("colour");
            colour
                .chain_closure::<Vec<String>>(glib::closure!(|_: Option<glib::Object>, colour: &str| {
                    if colour.is_empty() { Vec::new() } else { vec!["swatch".to_owned(), format!("swatch-{colour}")] }
                }))
                .bind(&mark, "css-classes", gtk::Widget::NONE);
            colour
                .chain_closure::<bool>(glib::closure!(|_: Option<glib::Object>, colour: &str| !colour.is_empty()))
                .bind(&mark, "visible", gtk::Widget::NONE);
            let worn = item.property_expression("item").chain_property::<gtk::TreeListRow>("item").chain_property::<Row>("emoji");
            worn.bind(&emoji, "text", gtk::Widget::NONE);
            worn
                .chain_closure::<bool>(glib::closure!(|_: Option<glib::Object>, emoji: &str| !emoji.is_empty()))
                .bind(&emoji, "visible", gtk::Widget::NONE);
        });
        factory.connect_bind(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            let Some(list_row) = item.item().and_downcast::<gtk::TreeListRow>() else { return };
            let Some(mut expander) = item.child().and_downcast::<gtk::TreeExpander>() else { return };
            let row = list_row.item().and_downcast::<Row>();
            if let Some(role) = row.as_ref().map(role_of).filter(|role| *role != expander.accessible_role()) {
                // The row's content moves to a widget of the row's own role.
                let content = expander.child();
                expander.set_child(gtk::Widget::NONE);
                expander = row_widget(role);
                expander.set_child(content.as_ref());
                item.set_child(Some(&expander));
            }
            expander.set_list_row(Some(&list_row));
            let Some(row) = row else { return };
            let level = i32::try_from(list_row.depth()).unwrap_or(i32::MAX - 1) + 1;
            expander.update_property(&[gtk::accessible::Property::Level(level)]);
            let description = row.imp().description.borrow();
            if description.is_empty() {
                expander.reset_property(gtk::AccessibleProperty::Description);
            } else {
                expander.update_property(&[gtk::accessible::Property::Description(&description)]);
            }
            expander.update_relation(&[
                gtk::accessible::Relation::PosInSet(row.imp().position.get() as i32),
                gtk::accessible::Relation::SetSize(row.imp().siblings.get() as i32),
            ]);
        });
        factory.connect_unbind(|_, item| {
            if let Some(expander) = item.downcast_ref::<gtk::ListItem>().and_then(|i| i.child()).and_downcast::<gtk::TreeExpander>() {
                expander.set_list_row(None);
            }
        });
        let view = gtk::ListView::builder()
            .accessible_role(gtk::AccessibleRole::Tree)
            .model(&selection)
            .factory(&factory)
            .build();
        view.update_property(&[gtk::accessible::Property::Label(name)]);
        // Tab goes past the tree, as from any one control; the arrows move between its rows.
        // Left at GTK's default, Tab went through every row.
        view.set_tab_behavior(gtk::ListTabBehavior::Item);
        let widget = gtk::ScrolledWindow::builder()
            .child(&view)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .hexpand(true)
            .has_frame(true)
            .build();
        let tree = Rc::new(Self {
            view,
            widget,
            menu_key: Cell::new(None),
            root,
            model,
            selection,
            items: RefCell::new(Vec::new()),
            rows: RefCell::new(Vec::new()),
            collapsed: RefCell::new(HashSet::new()),
            busy: Cell::new(false),
            level_in_text: level_in_text(),
            had_focus: Cell::new(false),
            target: Rc::new(Cell::new(None)),
            typed: RefCell::new((String::new(), None)),
            on_selected: RefCell::new(None),
            on_activate: RefCell::new(None),
            on_key: RefCell::new(None),
            on_menu: RefCell::new(None),
            on_fold: RefCell::new(None),
            on_entered: RefCell::new(None),
        });
        tree.connect_signals();
        let weak = Rc::downgrade(&tree);
        tree.model.connect_items_changed(move |_, _, _, _| {
            // A row expanded or collapsed changes which row each is read after.
            if let Some(tree) = weak.upgrade() {
                tree.word_levels();
            }
        });
        tree
    }

    fn connect_signals(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.selection.connect_selected_item_notify(move |_| {
            let Some(tree) = weak.upgrade() else { return };
            if tree.busy.get() {
                return;
            }
            let selected = tree.selected();
            if let Some(callback) = tree.on_selected.borrow().as_ref() {
                callback(selected);
            }
        });

        let weak = Rc::downgrade(self);
        self.view.connect_activate(move |_, position| {
            let Some(tree) = weak.upgrade() else { return };
            if let Some(index) = tree.index_at(position)
                && let Some(callback) = tree.on_activate.borrow().as_ref() {
                    callback(index);
                }
        });

        // In the capture phase, so the tree sees a key before the row it is going to.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak: Weak<Self> = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let Some(tree) = weak.upgrade() else { return glib::Propagation::Proceed };
            tree.key_pressed(key, modifiers)
        });
        let weak: Weak<Self> = Rc::downgrade(self);
        keys.connect_key_released(move |_, key, _, modifiers| {
            if let Some(tree) = weak.upgrade() {
                tree.key_released(key, modifiers);
            }
        });
        self.view.add_controller(keys);

        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_enter(move |_| {
            if let Some(tree) = weak.upgrade().filter(|tree| !tree.busy.get())
                && let Some(callback) = tree.on_entered.borrow().as_ref()
            {
                callback();
            }
        });
        self.view.add_controller(focus);

        let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |gesture, _, x, y| {
            let Some(tree) = weak.upgrade() else { return };
            let Some(position) = tree.position_at(x, y) else { return };
            gesture.set_state(gtk::EventSequenceState::Claimed);
            tree.view.scroll_to(position, gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT, None);
            if let (Some(index), Some(callback)) = (tree.index_at(position), tree.on_menu.borrow().as_ref()) {
                callback(index, Some((x, y)));
            }
        });
        self.view.add_controller(click);
    }

    fn key_pressed(&self, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        let Some(list_row) = self.selection.selected_item().and_downcast::<gtk::TreeListRow>() else {
            return glib::Propagation::Proceed;
        };
        let position = list_row.position();
        let plain = !modifiers.intersects(
            gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SHIFT_MASK,
        );
        match key {
            gdk::Key::Right | gdk::Key::KP_Right if plain => {
                if list_row.is_expandable() && !list_row.is_expanded() {
                    if !self.fold(position, true) {
                        list_row.set_expanded(true);
                    }
                } else if list_row.is_expanded() {
                    self.move_to(position + 1);
                }
                return glib::Propagation::Stop;
            }
            gdk::Key::Left | gdk::Key::KP_Left if plain => {
                if list_row.is_expanded() {
                    if !self.fold(position, false) {
                        list_row.set_expanded(false);
                    }
                } else if let Some(parent) = list_row.parent() {
                    self.move_to(parent.position());
                }
                return glib::Propagation::Stop;
            }
            gdk::Key::Menu => return self.menu(key),
            gdk::Key::F10 if modifiers.contains(gdk::ModifierType::SHIFT_MASK) => return self.menu(key),
            _ => {}
        }
        if self.type_ahead(key, modifiers, position) {
            return glib::Propagation::Stop;
        }
        let Some(index) = self.index_at(position) else { return glib::Propagation::Proceed };
        match self.on_key.borrow().as_ref() {
            Some(callback) => callback(key, modifiers, index),
            None => glib::Propagation::Proceed,
        }
    }

    /// Goes to the next row whose line starts with what has been typed, as the Windows and Mac
    /// trees do: letters typed within a second of each other build one prefix; one letter typed
    /// again goes on to the next row starting with it. Whether the key was taken. A space is
    /// taken only partway through a prefix, so a pause gives Space back to the row's own action.
    fn type_ahead(&self, key: gdk::Key, modifiers: gdk::ModifierType, position: u32) -> bool {
        if modifiers.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK) {
            return false;
        }
        let Some(typed) = key.to_unicode().filter(|c| !c.is_control()) else { return false };
        let mut buffer = self.typed.borrow_mut();
        let now = Instant::now();
        let going_on = buffer.1.is_some_and(|last| now.duration_since(last) < Duration::from_secs(1));
        if !going_on {
            buffer.0.clear();
        }
        if typed.is_whitespace() && buffer.0.is_empty() {
            return false;
        }
        buffer.0.extend(typed.to_lowercase());
        buffer.1 = Some(now);
        let prefix = buffer.0.clone();
        drop(buffer);
        let mut letters = prefix.chars();
        let first = letters.next();
        // One letter again and again steps through the rows starting with it; a longer prefix
        // may still be the row in hand.
        let (wanted, from) = if letters.all(|c| Some(c) == first) && prefix.chars().count() > 1 {
            (first.map(String::from).unwrap_or_default(), position + 1)
        } else if prefix.chars().count() == 1 {
            (prefix, position + 1)
        } else {
            (prefix, position)
        };
        let items = self.items.borrow();
        let count = self.model.n_items();
        let found = (0..count).map(|step| (from + step) % count).find(|&at| {
            self.index_at(at).and_then(|index| items.get(index)).is_some_and(|item| item.text.to_lowercase().starts_with(&wanted))
        });
        drop(items);
        match found {
            Some(at) if at != position => self.move_to(at),
            Some(_) => {}
            None => self.view.error_bell(),
        }
        true
    }

    /// Hands expanding or collapsing the row at a visible position to whoever folds it, if
    /// anyone does: whether someone did.
    fn fold(&self, position: u32, expand: bool) -> bool {
        let Some(index) = self.index_at(position) else { return false };
        match self.on_fold.borrow().as_ref() {
            Some(callback) => {
                callback(index, expand);
                true
            }
            None => false,
        }
    }

    /// Asks for a row's context menu from the keyboard. It opens when the keys are let go: a
    /// popover opened while Shift+F10 is still down is closed again by the release.
    fn menu(&self, key: gdk::Key) -> glib::Propagation {
        self.menu_key.set(Some((key, false)));
        glib::Propagation::Stop
    }

    /// Opens the menu asked for once its key and every modifier are up.
    fn key_released(&self, key: gdk::Key, modifiers: gdk::ModifierType) {
        let Some((menu_key, mut up)) = self.menu_key.get() else { return };
        up |= key == menu_key;
        // The state is from before this release, so a Shift being let go still shows as held.
        let mut held = modifiers & gtk::accelerator_get_default_mod_mask();
        if matches!(key, gdk::Key::Shift_L | gdk::Key::Shift_R) {
            held.remove(gdk::ModifierType::SHIFT_MASK);
        }
        if up && held.is_empty() {
            self.menu_key.set(None);
            self.open_menu();
        } else {
            self.menu_key.set(Some((menu_key, up)));
        }
    }

    fn open_menu(&self) {
        let Some(list_row) = self.selection.selected_item().and_downcast::<gtk::TreeListRow>() else { return };
        if let (Some(index), Some(callback)) = (self.index_at(list_row.position()), self.on_menu.borrow().as_ref()) {
            callback(index, None);
        }
    }

    /// Moves focus and the selection to a visible position.
    ///
    /// A row has no widget until GTK lays the list out — after a rebuild, or in a list just
    /// made — and until then focus cannot go to it: it stays on whatever row holds the old
    /// one's place, or outside the list. So when the first try does not land, it is tried
    /// again each frame until it does. Announcements wait for it (`when_settled`).
    fn move_to(&self, position: u32) {
        let chasing = self.target.get().is_some();
        self.target.set(Some(position));
        if chasing {
            // A move already waiting for its row goes to this one instead.
            return;
        }
        if land(&self.view, position) {
            self.target.set(None);
            return;
        }
        let moving = Moving::new(&self.target);
        let frames = Cell::new(0);
        self.view.add_tick_callback(move |view, _| {
            frames.set(frames.get() + 1);
            let landed = moving.target.get().is_none_or(|position| land(view, position));
            if landed || frames.get() >= 30 { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
        });
    }

    /// The visible row under a point in the view's coordinates.
    fn position_at(&self, x: f64, y: f64) -> Option<u32> {
        let picked = self.view.pick(x, y, gtk::PickFlags::DEFAULT)?;
        let expander = if let Ok(expander) = picked.clone().downcast::<gtk::TreeExpander>() {
            expander
        } else {
            picked.ancestor(gtk::TreeExpander::static_type()).and_downcast::<gtk::TreeExpander>()?
        };
        expander.list_row().map(|row| row.position())
    }

    /// The flat index of the row at a visible position.
    fn index_at(&self, position: u32) -> Option<usize> {
        let list_row = self.model.item(position).and_downcast::<gtk::TreeListRow>()?;
        list_row.item().and_downcast::<Row>().map(|row| row.index())
    }

    /// The visible position of a flat index, or of its nearest visible ancestor when it is
    /// inside something collapsed.
    fn position_of(&self, index: usize) -> Option<u32> {
        let items = self.items.borrow();
        let depths: Vec<u32> = items.iter().map(|item| item.depth).collect();
        let parents = outline::parents(&depths);
        let mut target = Some(index);
        while let Some(wanted) = target {
            for position in 0..self.model.n_items() {
                if self.index_at(position) == Some(wanted) {
                    return Some(position);
                }
            }
            target = parents.get(wanted).copied().flatten();
        }
        None
    }

    /// Sizes the tree to its rows, up to `most` pixels high: a short list in a form.
    pub fn fit(&self, most: i32) {
        self.widget.set_vexpand(false);
        self.widget.set_propagate_natural_height(true);
        self.widget.set_max_content_height(most);
    }

    /// Calls `callback` with the flat index of the row selected, as the selection moves.
    pub fn connect_selected(&self, callback: impl Fn(Option<usize>) + 'static) {
        *self.on_selected.borrow_mut() = Some(Box::new(callback));
    }

    /// Calls `callback` when a row is activated: Enter, or a double click.
    pub fn connect_activate(&self, callback: impl Fn(usize) + 'static) {
        *self.on_activate.borrow_mut() = Some(Box::new(callback));
    }

    /// Offers every key on a row, other than the tree's own, to `callback` first.
    pub fn connect_key(&self, callback: impl Fn(gdk::Key, gdk::ModifierType, usize) -> glib::Propagation + 'static) {
        *self.on_key.borrow_mut() = Some(Box::new(callback));
    }

    /// Calls `callback` with a row's flat index when Right or Left would expand or collapse
    /// it, in place of the tree doing it: for rows whose folding is the app's, which come back
    /// with `Item::expanded` saying how they now are.
    pub fn connect_fold(&self, callback: impl Fn(usize, bool) + 'static) {
        *self.on_fold.borrow_mut() = Some(Box::new(callback));
    }

    /// Calls `callback` when a row's context menu is asked for: Shift+F10 or the Menu key,
    /// with no point, or a right-click, at a point in the view.
    pub fn connect_menu(&self, callback: impl Fn(usize, Option<(f64, f64)>) + 'static) {
        *self.on_menu.borrow_mut() = Some(Box::new(callback));
    }

    /// Calls `callback` as focus comes into the tree from elsewhere, whichever row it comes to.
    pub fn connect_entered(&self, callback: impl Fn() + 'static) {
        *self.on_entered.borrow_mut() = Some(Box::new(callback));
    }

    /// Names the tree again, for screen readers.
    pub fn rename(&self, name: &str) {
        self.view.update_property(&[gtk::accessible::Property::Label(name)]);
    }

    /// Shows `items`. When they are the same rows as before — the same keys at the same
    /// depths, in the same order — each row's text is updated where it stands, so the row
    /// in focus is not read again. Otherwise the tree is rebuilt, keeping what was collapsed,
    /// and the caller puts the selection back. Returns whether it was rebuilt.
    pub fn set(&self, items: Vec<Item>) -> bool {
        let same = {
            let old = self.items.borrow();
            old.len() == items.len()
                && old.iter().zip(&items).all(|(a, b)| a.key == b.key && a.depth == b.depth && a.description == b.description && a.heading == b.heading)
        };
        if same {
            for (row, item) in self.rows.borrow().iter().zip(&items) {
                if row.text() != item.text {
                    row.set_text(item.text.clone());
                }
                if row.colour() != colour_of(item) {
                    row.set_colour(colour_of(item));
                }
                if row.emoji() != emoji_of(item) {
                    row.set_emoji(emoji_of(item));
                }
            }
            *self.items.borrow_mut() = items;
            // A row the app folded or unfolded since; what the person folded stays folded.
            self.remember_expansion();
            self.busy.set(true);
            self.expand();
            self.busy.set(false);
            self.word_levels();
            return false;
        }
        self.remember_expansion();
        self.had_focus.set(self.has_focus());
        self.busy.set(true);
        let depths: Vec<u32> = items.iter().map(|item| item.depth).collect();
        let parents = outline::parents(&depths);
        let rows: Vec<Row> = items.iter().enumerate().map(|(index, item)| Row::new(item, index)).collect();
        let mut tops = Vec::new();
        let mut children: Vec<Vec<Row>> = vec![Vec::new(); rows.len()];
        for (index, parent) in parents.iter().enumerate() {
            match parent {
                Some(parent) => children[*parent].push(rows[index].clone()),
                None => tops.push(rows[index].clone()),
            }
        }
        let number = |siblings: &[Row]| {
            let count = u32::try_from(siblings.len()).unwrap_or(u32::MAX);
            for (position, row) in siblings.iter().enumerate() {
                row.imp().position.set(u32::try_from(position).unwrap_or(u32::MAX - 1) + 1);
                row.imp().siblings.set(count);
            }
        };
        number(&tops);
        for (index, under) in children.iter().enumerate() {
            if under.is_empty() {
                continue;
            }
            number(under);
            let store = gio::ListStore::new::<Row>();
            store.extend_from_slice(under);
            *rows[index].imp().children.borrow_mut() = Some(store);
        }
        *self.items.borrow_mut() = items;
        *self.rows.borrow_mut() = rows;
        self.root.splice(0, self.root.n_items(), &tops);
        self.expand();
        self.word_levels();
        self.busy.set(false);
        true
    }

    /// Words each shown row's level where GTK cannot report it: only where it changes against
    /// the row shown before, as the BTSpeak, iPhone and Android apps say it, so a run of
    /// siblings is not each told its level. Elsewhere a row shows its text as given.
    fn word_levels(&self) {
        let shown: Vec<(gtk::TreeListRow, Row)> = (0..self.model.n_items())
            .filter_map(|position| {
                let list_row = self.model.item(position).and_downcast::<gtk::TreeListRow>()?;
                let row = list_row.item().and_downcast::<Row>()?;
                Some((list_row, row))
            })
            .collect();
        let depths: Vec<u32> = shown.iter().map(|(list_row, _)| list_row.depth()).collect();
        for ((_, row), level) in shown.iter().zip(lumenna_app::lines::levels(&depths)) {
            let text = match level.filter(|_| self.level_in_text) {
                Some(level) => format!("{}, {level}", row.text()),
                None => row.text(),
            };
            if row.shown() != text {
                row.set_shown(text);
            }
        }
    }

    /// Notes which visible rows are collapsed and which expanded, before a rebuild. Rows out
    /// of sight keep what was noted last.
    fn remember_expansion(&self) {
        let items = self.items.borrow();
        let mut collapsed = self.collapsed.borrow_mut();
        for position in 0..self.model.n_items() {
            let Some(list_row) = self.model.item(position).and_downcast::<gtk::TreeListRow>() else { continue };
            if !list_row.is_expandable() {
                continue;
            }
            let Some(item) = list_row.item().and_downcast::<Row>().and_then(|row| items.get(row.index()).cloned()) else {
                continue;
            };
            if list_row.is_expanded() {
                collapsed.remove(&item.key);
            } else {
                collapsed.insert(item.key);
            }
        }
    }

    /// Expands every row but those collapsed, top to bottom, so children are reached too; a
    /// row whose expansion is the app's is as the app says.
    fn expand(&self) {
        let items = self.items.borrow();
        let collapsed = self.collapsed.borrow();
        let mut position = 0;
        while position < self.model.n_items() {
            if let Some(list_row) = self.model.item(position).and_downcast::<gtk::TreeListRow>() {
                let item = list_row.item().and_downcast::<Row>().and_then(|row| items.get(row.index()));
                if list_row.is_expandable() && let Some(item) = item {
                    let expanded = item.expanded.unwrap_or_else(|| !collapsed.contains(&item.key));
                    if list_row.is_expanded() != expanded {
                        list_row.set_expanded(expanded);
                    }
                }
            }
            position += 1;
        }
    }

    /// The flat index of the row selected.
    pub fn selected(&self) -> Option<usize> {
        let list_row = self.selection.selected_item().and_downcast::<gtk::TreeListRow>()?;
        list_row.item().and_downcast::<Row>().map(|row| row.index())
    }

    /// The key of the row at a flat index.
    pub fn key(&self, index: usize) -> Option<String> {
        self.items.borrow().get(index).map(|item| item.key.clone())
    }

    /// How many rows the tree holds, shown or not.
    pub fn len(&self) -> usize {
        self.items.borrow().len()
    }

    /// Whether focus is on the tree.
    pub fn has_focus(&self) -> bool {
        self.view.root().and_then(|root| root.focus()).is_some_and(|focus| focus == self.view || focus.is_ancestor(&self.view))
    }

    /// Selects the row at a flat index, moving focus to it if focus is on the tree, and
    /// tells whoever is listening.
    pub fn select(&self, index: usize) {
        self.select_quietly(index);
        if let Some(callback) = self.on_selected.borrow().as_ref() {
            callback(self.selected());
        }
    }

    /// Selects the row at a flat index, moving focus to it if focus is on the tree, without
    /// telling anyone: for putting back a selection that never meant to change.
    ///
    /// The selection moves at once; focus follows once the row has a widget (`move_to`).
    pub fn select_quietly(&self, index: usize) {
        let Some(position) = self.position_of(index) else { return };
        self.busy.set(true);
        self.view.scroll_to(position, gtk::ListScrollFlags::SELECT, None);
        // Replacing the rows takes focus out of the list for a moment, so a tree that had it
        // before a rebuild still counts as having it.
        if self.has_focus() || self.had_focus.take() || self.target.get().is_some() {
            self.move_to(position);
        }
        self.busy.set(false);
    }

    /// The flat index of the row with `key`.
    pub fn index_of(&self, key: &str) -> Option<usize> {
        self.items.borrow().iter().position(|item| item.key == key)
    }

    /// Selects the row with `key` if there still is one, else the row now at `near` — or the
    /// last, if the list got shorter: focus goes somewhere sensible, never nowhere.
    pub fn select_key_or_near(&self, key: Option<&str>, near: Option<usize>) {
        let count = self.len();
        if count == 0 {
            return;
        }
        let found = key.and_then(|key| self.items.borrow().iter().position(|item| item.key == key));
        if let Some(index) = found.or_else(|| near.map(|near| near.min(count - 1))) {
            self.select(index);
        }
    }

    /// Moves focus to the tree: to the row selected, or the first.
    pub fn focus(&self) {
        match self.selection.selected_item().and_downcast::<gtk::TreeListRow>() {
            Some(list_row) => self.move_to(list_row.position()),
            None if self.model.n_items() > 0 => self.move_to(0),
            None => {
                self.view.grab_focus();
            }
        }
    }
}

/// When focus goes to the row the app has in hand: when the app moved it
/// (`ViewModel::landing` went up) and focus is in the tree or nowhere, or once a tree gone to
/// from a key has rows. Otherwise a redraw — for a sync, a minute — leaves focus where it is,
/// putting the selection back only where a rebuild lost it.
#[derive(Default)]
pub struct Landing {
    /// The landing count last drawn.
    landed: Cell<Option<u32>>,
    /// Whether focus goes into the tree once it has rows.
    wanted: Cell<bool>,
}

impl Landing {
    /// Moves focus into `tree` now, and again once it has drawn rows if it has none yet: the
    /// rows may come after the tree is shown.
    pub fn want(&self, tree: &Tree) {
        tree.focus();
        if self.landed.get().is_none() || tree.len() == 0 {
            self.wanted.set(true);
        }
    }

    /// Puts the selection and, when it is the app's to move, focus on `focus`, after `tree` was
    /// given the rows of a turn whose landing count is `landing`; `rebuilt` is what `Tree::set`
    /// said.
    pub fn land(&self, tree: &Tree, window: &gtk::Window, focus: Option<&str>, landing: u32, rebuilt: bool) {
        let moved = self.landed.replace(Some(landing)).is_some_and(|landed| landed != landing);
        let wanted = self.wanted.get();
        match focus.and_then(|focus| tree.index_of(focus)) {
            Some(index) => {
                let here = tree.has_focus() || gtk::prelude::GtkWindowExt::focus(window).is_none();
                if (wanted || moved) && here {
                    self.wanted.set(false);
                    tree.select_quietly(index);
                    tree.focus();
                } else if rebuilt || tree.selected().is_none() {
                    tree.select_quietly(index);
                }
            }
            None if wanted => tree.focus(),
            None => {}
        }
    }
}
