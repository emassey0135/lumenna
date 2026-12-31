//! The task in hand's details, to read and edit, in the right-hand pane: the app's details
//! (`ViewModel::details`), drawn.
//!
//! Stock fields, each named by the label above it through the label's mnemonic, which is also
//! the field's Alt shortcut. The mnemonics avoid the menu bar's letters (F E V T D H). What a
//! field takes is its accessible description. Which task is shown, the typing not yet saved and
//! what saving sends are the app's: each field typed goes to it (`DetailsEvent::Field`), and it
//! keeps the draft through a change elsewhere and saves only what changed. The buttons are the
//! task's primary actions as it offers them now (Mark Done or Mark Not Done, Move to Trash),
//! after Save; Actions… opens every one it offers, as a row's menu does. Every word around the
//! form is the core's (`details_words`), and what it says of the task its `DetailsView::lines`.
//!
//! While focus is here the details keep their task (`DetailsEvent::Show`), whatever the list
//! does: a change made here can move the list's row in hand off a task that leaves it (Mark
//! Done), and a second Ctrl+K must not complete a task nobody chose.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use lumenna_app::{ActingOn, Asks, DetailsEvent, Offered, ViewModel};
use lumenna_ffi::ShellEvent;
use lumenna_records::custom::ANOTHER;
use lumenna_records::fields::DetailsLine;
use lumenna_records::{ActionKind, Choice, FormField, TaskDetail};

use crate::actions;
use crate::fields::{Control, Filling};
use crate::prompts::within;
use crate::tree::{Item, Tree};
use crate::window::App;


pub struct Detail {
    /// The pane: the placeholder or the form, whichever is showing.
    pub widget: gtk::Stack,
    /// Each field by its key in the core's form, a project before its section.
    fields: Vec<(&'static str, Rc<Control>)>,
    /// The person's own fields, a line each under the notes: the core's words for each, by whose
    /// key it is sent, its label and its line.
    own: gtk::Box,
    own_fields: RefCell<Vec<(FormField, gtk::Label, Rc<Control>)>>,
    /// The projects to choose from, by identifier, and what each choice says of itself.
    projects: gtk::StringList,
    choices: Rc<RefCell<Vec<Choice>>>,
    /// The chosen project's sections, while the form has any to offer.
    sections: gtk::StringList,
    section_choices: RefCell<Option<Vec<Choice>>>,
    waits: Rc<Tree>,
    waits_label: gtk::Label,
    add_wait: gtk::Button,
    stop_waiting: gtk::Button,
    /// What the core says of the task (`DetailsView::lines`), under About: each line's key,
    /// its label and its text.
    about: gtk::Box,
    lines: RefCell<Vec<(String, gtk::Label, gtk::TextView)>>,
    /// The task's primary actions, each a button after Save, as last drawn.
    buttons: gtk::Box,
    primary: RefCell<Vec<(gtk::Button, Offered)>>,
    /// Every action the task offers, as a menu.
    more: gtk::Button,
    shown: RefCell<Option<TaskDetail>>,
    /// Whether the fields are being filled from the app, not typed.
    filling: Cell<bool>,
    /// A task whose details are to take focus once they show it.
    focus_wanted: RefCell<Option<String>>,
}

/// The choice of `choices` with this identifier, and where it is: the drop-down's items are the
/// identifiers, since two projects can share a name.
fn choice_of(choices: &[Choice], item: &str) -> Option<(usize, Choice)> {
    choices.iter().position(|choice| choice.id == item).map(|at| (at, choices[at].clone()))
}

/// The open project list's rows: each name, indented as deep as it sits in the tree, and
/// described as the core describes its choice, since Orca hears no indent. A row's name is what
/// is read.
fn project_rows(choices: &Rc<RefCell<Vec<Choice>>>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&gtk::Label::builder().xalign(0.0).build()));
        }
    });
    let choices = Rc::clone(choices);
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let (Some(label), Some(text)) =
            (item.child().and_downcast::<gtk::Label>(), item.item().and_downcast::<gtk::StringObject>())
        else {
            return;
        };
        let choices = choices.borrow();
        let Some((at, choice)) = choice_of(&choices, &text.string()) else { return };
        label.set_label(&choice.title);
        label.set_margin_start(i32::try_from(choice.depth * 16).unwrap_or(0));
        // The level in the core's words where it changes, which the indent alone never says:
        // against the list as a whole, since the drop-down's search does not say what it shows.
        let depths: Vec<u32> = choices.iter().map(|choice| choice.depth).collect();
        let level = lumenna_app::lines::levels(&depths).swap_remove(at);
        item.set_accessible_description(choice.reason.as_deref().or(choice.detail.as_deref()).or(level.as_deref()).unwrap_or_default());
    });
    factory
}

/// A label for `field`, whose mnemonic names it and reaches it.
fn label(text: &str, field: &impl IsA<gtk::Widget>) -> gtk::Label {
    let label = gtk::Label::builder().label(text).use_underline(true).xalign(0.0).build();
    label.set_mnemonic_widget(Some(field));
    label
}

/// Has Enter in `control`, where it is one line, save the task.
fn saves_on_enter(control: &Control) {
    if let Control::Line(entry) = control {
        entry.connect_activate(|entry| {
            let _ = entry.activate_action("win.save-task", None);
        });
    }
}

fn describe(widget: &impl IsA<gtk::Accessible>, description: &str) {
    if !description.is_empty() {
        widget.update_property(&[gtk::accessible::Property::Description(description)]);
    }
}

/// The task form's field `key` as the core words it, its label marked at `mnemonic` — the
/// one thing about it that is this app's.
fn field(form: &[FormField], key: &str, mnemonic: char) -> (String, String) {
    let field = form.iter().find(|f| f.key == key);
    let label = field.map_or(key, |f| f.label.as_str());
    (lumenna_app::devices::marked(label, mnemonic, '_'), field.map(|f| f.hint.clone()).unwrap_or_default())
}

impl Detail {
    pub fn new() -> Rc<Self> {
        let form = lumenna_records::task_form();
        let words = |key: &str, mnemonic: char| field(&form, key, mnemonic);
        let title = gtk::Entry::new();
        let due = gtk::Entry::new();
        let repeat = gtk::Entry::new();
        // One of the core's options, as the form names them.
        let choice = |key: &str| Control::choice(&form.iter().find(|f| f.key == key).map(|f| f.options.clone()).unwrap_or_default());
        let priority = choice("priority");
        let energy = choice("energy");
        let estimate = gtk::Entry::new();
        let sittings = gtk::Entry::new();
        let start = gtk::Entry::new();
        let deadline = gtk::Entry::new();
        let projects = gtk::StringList::new(&[]);
        let choices = Rc::new(RefCell::new(Vec::new()));
        let called = Rc::clone(&choices);
        // What the closed list shows, and what a search looks at: the project's name.
        let name = gtk::ClosureExpression::new::<String>(
            &[gtk::PropertyExpression::new(gtk::StringObject::static_type(), None::<gtk::Expression>, "string")],
            glib::closure_local!(move |_: Option<glib::Object>, id: &str| {
                choice_of(&called.borrow(), id).map(|(_, choice)| choice.title).unwrap_or_default()
            }),
        );
        // Chosen from the projects there are, so a typo cannot make one; typing finds one.
        let project = gtk::DropDown::builder()
            .model(&projects)
            .enable_search(true)
            .search_match_mode(gtk::StringFilterMatchMode::Substring)
            .expression(name)
            .build();
        project.set_list_factory(Some(&project_rows(&choices)));
        // Filled from the app's form as it draws, which offers the project's own sections.
        let sections = gtk::StringList::new(&[]);
        let section = gtk::DropDown::builder().model(&sections).build();
        let labels = gtk::Entry::new();
        let emoji = gtk::Entry::new();
        // Tab leaves the notes rather than being typed into them, or a keyboard user could
        // not get out.
        let notes = gtk::TextView::builder().accepts_tab(false).wrap_mode(gtk::WrapMode::WordChar).build();
        crate::prompts::leaves_on_tab(&notes);
        let said = lumenna_records::fields::details_words(false);
        let waits = Tree::new(&said.waits);
        waits.fit(120);
        describe(&waits.view, &said.waits_hint);
        // Said in full on the buttons themselves: GTK names a button by its text, whatever
        // accessible label it is given.
        let add_wait = gtk::Button::builder().label(format!("{}…", said.add_wait)).halign(gtk::Align::Start).action_name("win.wait-for").build();
        let stop_waiting = gtk::Button::builder().label(&said.stop_wait).halign(gtk::Align::Start).build();

        let save = gtk::Button::with_mnemonic(&lumenna_app::devices::marked(&said.save, 'S', '_'));
        save.set_action_name(Some("win.save-task"));
        let more = gtk::Button::with_label(&format!("{}…", said.actions));

        // In reading order, which is also Tab's.
        let grid = gtk::Grid::builder().row_spacing(4).column_spacing(12).column_homogeneous(true).build();
        let mut row = 0;
        // A field's name above it, its hint as its description.
        let named = |field: &gtk::Widget, (text, hint): &(String, String)| {
            describe(field, hint);
            label(text, field)
        };
        let mut full = |grid: &gtk::Grid, words: (String, String), field: &gtk::Widget| {
            grid.attach(&named(field, &words), 0, row, 2, 1);
            grid.attach(field, 0, row + 1, 2, 1);
            row += 2;
        };
        full(&grid, words("title", 'i'), title.upcast_ref());
        let pair = |grid: &gtk::Grid, row: i32, left: ((String, String), &gtk::Widget), right: ((String, String), &gtk::Widget)| {
            grid.attach(&named(left.1, &left.0), 0, row, 1, 1);
            grid.attach(left.1, 0, row + 1, 1, 1);
            grid.attach(&named(right.1, &right.0), 1, row, 1, 1);
            grid.attach(right.1, 1, row + 1, 1, 1);
        };
        pair(&grid, 2, (words("due", 'u'), due.upcast_ref()), (words("repeat", 'p'), repeat.upcast_ref()));
        // The start and the deadline, under the due date they stand apart from. Every letter of
        // "Deadline" is another field's or a menu's, so it has no mnemonic.
        pair(&grid, 4, (words("start", 'r'), start.upcast_ref()), (words("deadline", '\0'), deadline.upcast_ref()));
        // The sitting length beside the estimate it divides.
        pair(&grid, 6, (words("estimate", 'm'), estimate.upcast_ref()), (words("sittings", 'g'), sittings.upcast_ref()));
        pair(&grid, 8, (words("priority", 'o'), &priority.widget()), (words("project", 'j'), project.upcast_ref()));
        // Under the project whose headings it offers, a row of its own since it comes and goes:
        // hidden while the app's form has none, its rows then taking no room.
        let section_label = named(section.upcast_ref(), &words("section", 'c'));
        grid.attach(&section_label, 0, 10, 2, 1);
        grid.attach(&section, 0, 11, 2, 1);
        // The emoji beside the labels, one emoji from GNOME's own picker (Ctrl+.). Every letter
        // of "Emoji" is another field's or a menu's, so it has no mnemonic.
        pair(&grid, 12, (words("labels", 'L'), labels.upcast_ref()), (words("emoji", '\0'), emoji.upcast_ref()));
        // What it takes of the person's energy, a choice of the core's, under them.
        let energy_words = words("energy", 'y');
        grid.attach(&named(&energy.widget(), &energy_words), 0, 14, 2, 1);
        grid.attach(&energy.widget(), 0, 15, 2, 1);
        let notes_scroll = gtk::ScrolledWindow::builder()
            .child(&notes)
            .min_content_height(96)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .has_frame(true)
            .build();
        grid.attach(&named(notes.upcast_ref(), &words("notes", 'N')), 0, 16, 2, 1);
        grid.attach(&notes_scroll, 0, 17, 2, 1);
        // The person's own fields, a line each as the task has them, then the one that adds another.
        // Every letter of "Another field" is another field's or a menu's.
        let own = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).build();
        grid.attach(&own, 0, 18, 2, 1);
        let another = gtk::Entry::new();
        crate::completion::attach(&another, crate::completion::Source::Text(lumenna_records::Syntax::Field));
        grid.attach(&named(another.upcast_ref(), &words(ANOTHER, '\0')), 0, 19, 2, 1);
        grid.attach(&another, 0, 20, 2, 1);
        let waits_label = label(&lumenna_app::devices::marked(&said.waits, 'W', '_'), &waits.view);
        grid.attach(&waits_label, 0, 21, 2, 1);
        grid.attach(&waits.widget, 0, 22, 2, 1);
        // One over the other: side by side their words asked for so much width that the list beside the
        // details had little more than its least.
        grid.attach(&add_wait, 0, 23, 2, 1);
        grid.attach(&stop_waiting, 0, 24, 2, 1);
        // What the core says of the task, a read-only line each, named by its label: Tab
        // reaches them, the arrows read a long one a line at a time.
        let about_heading = gtk::Label::builder()
            .label(&said.about)
            .xalign(0.0)
            .margin_top(6)
            .accessible_role(gtk::AccessibleRole::Heading)
            .build();
        about_heading.add_css_class("heading");
        let about = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).build();
        grid.attach(&about_heading, 0, 25, 2, 1);
        grid.attach(&about, 0, 26, 2, 1);
        let buttons = gtk::Box::builder().spacing(6).build();
        let bar = gtk::Box::builder().spacing(6).build();
        bar.append(&save);
        bar.append(&buttons);
        bar.append(&more);
        let form = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(8)
            .margin_end(8)
            .build();
        form.append(&grid);
        form.append(&bar);
        // Named, so Orca says whose fields these are as focus comes in from the list.
        form.set_accessible_role(gtk::AccessibleRole::Group);
        form.update_property(&[gtk::accessible::Property::Label(&said.title)]);
        let scrolled = gtk::ScrolledWindow::builder().child(&form).hscrollbar_policy(gtk::PolicyType::Never).build();

        let placeholder = gtk::Label::builder().label(&said.none).build();
        let widget = gtk::Stack::new();
        widget.add_named(&placeholder, Some("none"));
        widget.add_named(&scrolled, Some("task"));
        widget.set_visible_child_name("none");

        let line = |entry: &gtk::Entry| Control::Line(entry.clone());
        let fields = [
            ("title", line(&title)),
            ("due", line(&due)),
            ("repeat", line(&repeat)),
            ("start", line(&start)),
            ("deadline", line(&deadline)),
            ("estimate", line(&estimate)),
            ("sittings", line(&sittings)),
            ("priority", priority),
            ("project", Control::Choice(project, RefCell::default())),
            ("section", Control::Choice(section, RefCell::default())),
            ("labels", line(&labels)),
            ("emoji", line(&emoji)),
            ("energy", energy),
            ("notes", Control::Notes(notes)),
            (ANOTHER, line(&another)),
        ];
        let detail = Rc::new(Self {
            widget,
            fields: fields.into_iter().map(|(key, control)| (key, Rc::new(control))).collect(),
            own,
            own_fields: RefCell::default(),
            projects,
            choices,
            sections,
            section_choices: RefCell::new(None),
            waits,
            waits_label,
            add_wait,
            stop_waiting,
            about,
            lines: RefCell::new(Vec::new()),
            buttons,
            primary: RefCell::new(Vec::new()),
            more,
            shown: RefCell::new(None),
            filling: Cell::new(false),
            focus_wanted: RefCell::new(None),
        });
        detail.connect(&form);
        detail
    }

    fn connect(self: &Rc<Self>, form: &gtk::Box) {
        // Enter in a one-line field saves, as a form's default button would.
        for (_, control) in &self.fields {
            saves_on_enter(control);
        }
        // Every action the task offers, as its row's menu offers them.
        let weak = Rc::downgrade(self);
        self.more.connect_clicked(move |button| {
            let (Some(detail), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
            let Some(task) = detail.shown.borrow().clone() else { return };
            let (menu, group) = actions::menu(&task.offered, &ActingOn::Details);
            app.popup(&menu, button.upcast_ref(), None, Some(&group));
        });
        let weak = Rc::downgrade(self);
        self.stop_waiting.connect_clicked(move |_| {
            let (Some(detail), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
            let Some(task) = detail.shown.borrow().clone() else { return };
            let Some(other) = detail.waits.selected().and_then(|i| task.depends.get(i)) else { return };
            let stop = task.offered.iter().find(|a| a.kind == ActionKind::StopWaiting && a.other.as_deref() == Some(&other.id));
            if let Some(action) = stop {
                app.model.act_on(lumenna_app::ActingOn::Details, action.clone());
            }
        });
        // Each field typed or chosen goes to the app, which keeps it until saved.
        for (key, control) in &self.fields {
            self.send_typing(key, control);
        }
        // Focus coming in keeps this task shown, whatever the list does meanwhile.
        let entering = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        entering.connect_enter(move |_| {
            let (Some(detail), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
            if let Some(id) = detail.task_id() {
                app.model.send(ShellEvent::Details(DetailsEvent::Show(id)));
            }
        });
        form.add_controller(entering);
        // Escape goes back to the list, from anywhere in the form.
        let escape = gtk::EventControllerKey::new();
        escape.connect_key_pressed(|_, key, _, _| {
            if key == gdk::Key::Escape
                && let Some(app) = crate::window::app() {
                    app.focus_content();
                    return glib::Propagation::Stop;
                }
            glib::Propagation::Proceed
        });
        form.add_controller(escape);
    }

    /// Sends what is typed or chosen in `control` as the field `key`'s.
    fn send_typing(self: &Rc<Self>, key: &str, control: &Rc<Control>) {
        let weak = Rc::downgrade(self);
        let key = key.to_owned();
        control.connect_changed(move |value| {
            let (Some(detail), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
            if !detail.filling.get() && detail.shown.borrow().is_some() {
                app.model.send(ShellEvent::Details(DetailsEvent::Field { key: key.clone(), value }));
            }
        });
    }

    /// The person's own fields as the app's form has them, changed only when they are others: one
    /// that stays keeps its line, with focus and the cursor in it, and focus on one that goes moves
    /// to the line that adds one, which outlasts it.
    fn draw_own(self: &Rc<Self>, form: &[FormField]) {
        if let Some(another) = form.iter().find(|field| field.key == ANOTHER)
            && let Some((_, control)) = self.fields.iter().find(|(key, _)| *key == ANOTHER)
        {
            describe(&control.widget(), &crate::block_form::described(another));
        }
        let own: Vec<&FormField> = form.iter().filter(|field| field.key.starts_with("field:")).collect();
        let same = {
            let had = self.own_fields.borrow();
            had.len() == own.len() && had.iter().zip(&own).all(|((field, _, _), now)| field.key == now.key && field.label == now.label)
        };
        if same {
            return;
        }
        let (mut kept, gone): (Vec<_>, Vec<_>) = self.own_fields.take().into_iter().partition(|(field, _, _)| own.iter().any(|now| now.key == field.key));
        if gone.iter().any(|(_, _, control)| within(&control.widget())) {
            self.focus_field(ANOTHER);
        }
        for (_, label, control) in gone {
            self.own.remove(&label);
            self.own.remove(&control.widget());
        }
        // Always in the order of their names, so those kept are in it already, and only a new one
        // is put in its place among them.
        let mut after: Option<gtk::Widget> = None;
        let mut made = Vec::new();
        for field in own {
            let text = lumenna_app::devices::marked(&field.label, '\0', '_');
            let (label, control) = match kept.iter().position(|(had, _, _)| had.key == field.key).map(|at| kept.remove(at)) {
                Some((_, label, control)) => {
                    label.set_label(&text);
                    (label, control)
                }
                None => {
                    let entry = gtk::Entry::new();
                    let label = label(&text, &entry);
                    self.own.insert_child_after(&label, after.as_ref());
                    self.own.insert_child_after(&entry, Some(&label));
                    let control = Rc::new(Control::Line(entry));
                    saves_on_enter(&control);
                    self.send_typing(&field.key, &control);
                    (label, control)
                }
            };
            describe(&control.widget(), &field.hint);
            after = Some(control.widget());
            made.push((field.clone(), label, control));
        }
        *self.own_fields.borrow_mut() = made;
    }

    /// The task shown, if any.
    pub fn task_id(&self) -> Option<String> {
        self.shown.borrow().as_ref().map(|task| task.id.clone())
    }

    /// Whether focus is somewhere in the details.
    pub fn has_focus(&self) -> bool {
        within(&self.widget)
    }

    /// Moves focus to the first field; nowhere while it shows nothing. Returns whether it did.
    pub fn focus(&self) -> bool {
        self.shown.borrow().is_some() && self.first().grab_focus()
    }

    /// Shows a task's details, whatever is in hand, and puts focus in them once they do: a
    /// task opened from a row, a reminder.
    pub fn open(&self, app: &App, id: &str) {
        if self.focus_when_shown(id) {
            app.model.send(ShellEvent::Details(DetailsEvent::Show(id.to_owned())));
        }
    }

    /// Puts focus in the details once they show task `id`, now if they do: whether they do not
    /// yet, and something must have the app show it.
    pub fn focus_when_shown(&self, id: &str) -> bool {
        if self.task_id().as_deref() == Some(id) {
            self.focus();
            return false;
        }
        *self.focus_wanted.borrow_mut() = Some(id.to_owned());
        true
    }

    /// Draws the details in `view`. Another task's fields are all written; the same one's where
    /// they differ from what the app holds, the one being typed in only once the app is `still`
    /// (`fields`). Returns whether it was left as it was, to be written then.
    pub fn draw(self: &Rc<Self>, view: &ViewModel, still: bool) -> bool {
        let details = view.details.as_ref().filter(|_| view.ready);
        self.widget.set_visible_child_name(if details.is_some() { "task" } else { "none" });
        let Some(details) = details else {
            *self.shown.borrow_mut() = None;
            return false;
        };
        let task = &details.task;
        let other = self.task_id().as_deref() != Some(task.id.as_str());
        self.filling.set(true);
        if *self.choices.borrow() != details.projects {
            // Kept before the list is spliced, which binds its rows again.
            self.choices.borrow_mut().clone_from(&details.projects);
            self.offer("project", &details.projects);
            let ids: Vec<&str> = details.projects.iter().map(|project| project.id.as_str()).collect();
            self.projects.splice(0, self.projects.n_items(), &ids);
        }
        self.draw_section(details);
        self.show_fields(&details.form);
        self.draw_own(&details.form);
        let filling = Filling::new(still || other);
        for (key, control) in &self.fields {
            filling.write(control, &details.value(key));
        }
        for (field, _, control) in self.own_fields.borrow().iter() {
            filling.write(control, &details.value(&field.key));
        }
        self.filling.set(false);
        let same = self.shown.borrow().as_ref().is_some_and(|shown| shown.depends == task.depends);
        if !same {
            let items =
                task.depends.iter().map(|other| Item { key: other.id.clone(), text: other.title.clone(), depth: 0, ..Default::default() }).collect();
            if self.waits.set(items) {
                self.waits.select_key_or_near(None, Some(0));
            }
        }
        // An empty list is not worth a stop: Wait for Another Task says what to do.
        self.waits_label.set_visible(!task.depends.is_empty());
        self.waits.widget.set_visible(!task.depends.is_empty());
        // Wait for Another Task while the task offers it; the last wait stopped from Stop
        // Waiting, focus goes beside it, else to the first field, never nowhere.
        let waits_for = task.offered.iter().any(|action| action.kind == ActionKind::WaitFor);
        crate::prompts::set_sensitive(&self.add_wait, waits_for, &[&self.first()]);
        crate::prompts::set_sensitive(&self.stop_waiting, !task.depends.is_empty(), &[self.add_wait.upcast_ref(), &self.first()]);
        self.draw_lines(&details.lines);
        self.draw_buttons(&task.offered);
        *self.shown.borrow_mut() = Some(task.clone());
        let wanted = self.focus_wanted.borrow().clone();
        if wanted.as_deref() == Some(task.id.as_str()) {
            self.focus_wanted.take();
            self.focus();
        }
        filling.held()
    }

    /// Has the choice `key` choose from `choices`, by their identifiers.
    fn offer(&self, key: &str, choices: &[Choice]) {
        if let Some((_, control)) = self.fields.iter().find(|(field, _)| *field == key)
            && let Control::Choice(_, ids) = &**control
        {
            *ids.borrow_mut() = choices.iter().map(|choice| choice.id.clone()).collect();
        }
    }

    /// The fields the app's form has now, the rest hidden: a section while the project chosen has
    /// any, and nothing a task's source alone sets. Focus in one that goes moves to the one before
    /// it, else to the first.
    fn show_fields(&self, form: &[FormField]) {
        let has = |key: &str| form.iter().any(|field| field.key == key);
        let show = |control: &Control, shown: bool| {
            let widget = control.widget();
            for label in widget.list_mnemonic_labels() {
                label.set_visible(shown);
            }
            // The notes are in a scroller of their own.
            if let (Control::Notes(_), Some(scroller)) = (control, widget.parent()) {
                scroller.set_visible(shown);
            }
            widget.set_visible(shown);
        };
        let (shown, gone): (Vec<_>, Vec<_>) = self.fields.iter().partition(|(key, _)| has(key));
        for (_, control) in shown {
            show(control, true);
        }
        if let Some((left, _)) = gone.iter().find(|(_, control)| within(&control.widget())) {
            let before = self.fields.iter().take_while(|(key, _)| key != left).filter(|(key, _)| has(key)).last();
            if let Some((_, control)) = before.or_else(|| self.fields.iter().find(|(key, _)| has(key))) {
                control.widget().grab_focus();
            }
        }
        for (_, control) in gone {
            show(control, false);
        }
    }

    /// The first field shown: the title, unless its source sets it.
    fn first(&self) -> gtk::Widget {
        let shown = self.fields.iter().map(|(_, control)| control.widget()).find(WidgetExt::get_visible);
        shown.unwrap_or_else(|| self.more.clone().upcast())
    }

    /// What the Section field offers, the project's sections as the app's form has them. Its value is
    /// the app's (`fields.section`), which it clears as the project changes. Drawn while the
    /// fields are being filled, so nothing here is sent back as typed.
    fn draw_section(&self, details: &lumenna_app::DetailsView) {
        let offered = details.form.iter().find(|field| field.key == "section").map(|field| field.options.clone());
        if *self.section_choices.borrow() != offered {
            self.offer("section", offered.as_deref().unwrap_or_default());
            let titles: Vec<&str> = offered.iter().flatten().map(|choice| choice.title.as_str()).collect();
            self.sections.splice(0, self.sections.n_items(), &titles);
            *self.section_choices.borrow_mut() = offered;
        }
    }

    fn focus_field(&self, key: &str) {
        if let Some((_, control)) = self.fields.iter().find(|(field, _)| *field == key) {
            control.widget().grab_focus();
        }
    }

    /// What the core says of the task, each line kept where its label is the same, so a line
    /// being read is not made again under the reader.
    fn draw_lines(&self, said: &[DetailsLine]) {
        let same = {
            let lines = self.lines.borrow();
            lines.len() == said.len() && lines.iter().zip(said).all(|((key, label, _), line)| *key == line.key && label.label() == line.label.as_str())
        };
        if !same {
            while let Some(child) = self.about.first_child() {
                self.about.remove(&child);
            }
            let made = said
                .iter()
                .map(|line| {
                    let label = gtk::Label::builder().label(&line.label).xalign(0.0).build();
                    let text = gtk::TextView::builder().editable(false).cursor_visible(false).wrap_mode(gtk::WrapMode::WordChar).build();
                    text.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
                    crate::prompts::leaves_on_tab(&text);
                    self.about.append(&label);
                    self.about.append(&text);
                    (line.key.clone(), label, text)
                })
                .collect();
            *self.lines.borrow_mut() = made;
        }
        for ((_, _, text), line) in self.lines.borrow().iter().zip(said) {
            let buffer = text.buffer();
            if buffer.text(&buffer.start_iter(), &buffer.end_iter(), false) != line.value.as_str() {
                buffer.set_text(&line.value);
            }
        }
    }

    /// The task's primary actions as buttons, each named as the core titles it now: Mark Done
    /// is Mark Not Done on a done task, the same button. Waits For's own are beside its list.
    fn draw_buttons(&self, offered: &[Offered]) {
        let primary: Vec<Offered> = offered
            .iter()
            .filter(|action| action.primary && !matches!(action.kind, ActionKind::WaitFor | ActionKind::StopWaiting))
            .cloned()
            .collect();
        let label = |action: &Offered| if action.asks == Asks::Nothing { action.title.clone() } else { format!("{}…", action.title) };
        let mut shown = self.primary.borrow_mut();
        if shown.len() == primary.len() {
            for ((button, held), action) in shown.iter_mut().zip(&primary) {
                if button.label().is_none_or(|text| text != label(action).as_str()) {
                    button.set_label(&label(action));
                }
                set_destructive(button, action.destructive);
                *held = action.clone();
            }
            return;
        }
        // Made again: focus on one that goes moves to the first that comes, else the first field.
        let had_focus = shown.iter().any(|(button, _)| within(button));
        while let Some(child) = self.buttons.first_child() {
            self.buttons.remove(&child);
        }
        *shown = primary
            .into_iter()
            .map(|action| {
                let button = gtk::Button::with_label(&label(&action));
                set_destructive(&button, action.destructive);
                let index = self.buttons.observe_children().n_items() as usize;
                button.connect_clicked(move |_| {
                    let Some(app) = crate::window::app() else { return };
                    let held = app.detail.primary.borrow().get(index).map(|(_, action)| action.clone());
                    if let Some(action) = held {
                        app.model.act_on(ActingOn::Details, action);
                    }
                });
                self.buttons.append(&button);
                (button, action)
            })
            .collect();
        if had_focus && !shown.first().is_some_and(|(button, _)| button.grab_focus()) {
            self.first().grab_focus();
        }
    }

    /// Saves what changed: the app's to work out, and to say.
    pub fn save(&self, app: &App) {
        if self.shown.borrow().is_some() {
            app.model.send(ShellEvent::Details(DetailsEvent::Save));
        }
    }
}

/// Draws `button` as libadwaita draws what removes something, or not.
fn set_destructive(button: &gtk::Button, destructive: bool) {
    if destructive {
        button.add_css_class("destructive-action");
    } else {
        button.remove_css_class("destructive-action");
    }
}
