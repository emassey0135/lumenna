//! Settings: a window of tabs, opened with Ctrl+Comma, its pages the core's
//! (`settings_pages`, `SettingsView::pages`): each one's title, settings in order, buttons and
//! caption, as on every platform. The app's settings (`ViewModel::settings`) and Devices page
//! (`ViewModel::devices`), drawn; only the mnemonics are this app's.
//!
//! Every page applies a change as it is made; a text field when it is left or Enter is pressed
//! in it. What each setting is called, its control and its options are the core's; what a
//! field holds while typed, and why a line was refused, are the app's: the line stays as typed
//! beside why. What the app says while the window is in front is said on the page's own status
//! line: the main window's is behind this one.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use lumenna_app::devices::marked;
use lumenna_app::{ActingOn, Asks, DevicesEvent, Offered, Side, SettingsEvent, SettingsView};
use lumenna_ffi::ShellEvent;
use lumenna_records::fields::{sentence_case, setting_words};
use lumenna_records::{ExportFormat, Setting, SettingKind};

use crate::prompts;
use crate::tree::{Item, Landing, Tree};
use crate::window::{App, spawn};
use crate::windows::Each;

/// Each setting's and page button's mnemonic, by key or id: the one thing about them that is
/// this app's. One missing here, or whose letter its page has used, takes the first letter of
/// its name the page has not.
const MNEMONICS: &[(&str, char)] = &[
    ("background", 'O'),
    ("clock", 'C'),
    ("day-start", 's'),
    ("day-end", 'e'),
    ("week-start", 'W'),
    ("week-numbers", 'n'),
    ("period", 'p'),
    ("drawing", 'D'),
    ("task-order", 'k'),
    ("show-completed-subtasks", 'h'),
    ("cascade-complete-subtasks", 'C'),
    ("verbosity", 'm'),
    ("urgency-weights", 'u'),
    ("reminders", 'R'),
    ("default-task-reminders", 't'),
    ("default-block-reminders", 'b'),
    ("all-day-reminder-hour", 'A'),
    ("backup-every", 'A'),
    ("backup-keep", 'k'),
    ("backup-dir", 'g'),
    ("sync-now", 'N'),
    ("pair", 'P'),
    ("back-up", 'B'),
    ("restore-backup", 'R'),
    ("import", 'I'),
];

/// The mnemonic of `key`, named `title`, among the letters a page has `used`.
fn mnemonic(key: &str, title: &str, used: &mut Vec<char>) -> char {
    let fits = |c: char| title.contains(c) && c.is_alphanumeric() && !used.contains(&c.to_ascii_lowercase());
    let letter = MNEMONICS
        .iter()
        .find(|(of, _)| *of == key)
        .map(|(_, letter)| *letter)
        .filter(|letter| fits(*letter))
        .or_else(|| title.chars().find(|c| fits(*c)))
        .unwrap_or_default();
    used.push(letter.to_ascii_lowercase());
    letter
}

/// The pages and the column of tabs beside them: beside, since a row of all the pages' names was wider than
/// many a screen, and a window wider than the screen has its lists' choices nowhere to open.
///
/// A stack switcher, not a notebook: a notebook keeps keyboard focus itself, so Orca reached
/// its tab bar as an unnamed "grouping". A stack switcher's tabs take focus and are read as
/// tabs, but each is a Tab stop of its own; so only the current one takes Tab, and the arrows
/// move to the next and open it, as a tab bar does.
struct Tabs {
    stack: gtk::Stack,
    switcher: gtk::StackSwitcher,
    /// The pages' ids, in order.
    ids: Vec<String>,
}

impl Tabs {
    fn buttons(&self) -> Vec<gtk::Widget> {
        std::iter::successors(self.switcher.first_child(), |button| button.next_sibling()).collect()
    }

    fn current(&self) -> usize {
        let name = self.stack.visible_child_name();
        self.ids.iter().position(|page| name.as_deref() == Some(page.as_str())).unwrap_or(0)
    }

    /// Only the current tab is a Tab stop.
    fn settle(&self) {
        let current = self.current();
        for (index, button) in self.buttons().iter().enumerate() {
            button.set_focusable(index == current);
        }
    }

    /// Opens a page, and puts focus on its tab when `focus`.
    fn go(&self, index: usize, focus: bool) {
        let index = index.min(self.ids.len().saturating_sub(1));
        if let Some(id) = self.ids.get(index) {
            self.stack.set_visible_child_name(id);
        }
        self.settle();
        if focus && let Some(button) = self.buttons().get(index) {
            button.grab_focus();
        }
    }

    /// Opens the page `step` along, wrapping round.
    fn step(&self, step: isize, focus: bool) {
        let count = self.ids.len().max(1) as isize;
        let next = (self.current() as isize + step).rem_euclid(count) as usize;
        self.go(next, focus);
    }
}

/// A setting's control.
enum Control {
    Toggle(gtk::CheckButton),
    Choice(gtk::DropDown, RefCell<Vec<String>>),
    Line(gtk::Entry, gtk::Label),
}

/// The window, while it is open.
struct Window {
    window: gtk::Window,
    tabs: Rc<Tabs>,
    /// Each page's status line, by its place.
    statuses: Vec<gtk::Label>,
    /// Where each page's settings go once the app has said what they are.
    slots: Vec<gtk::Box>,
    /// Each setting's control, once made.
    controls: RefCell<HashMap<String, Control>>,
    /// Whether the controls are being filled from the app, not changed by the person.
    filling: Rc<Cell<bool>>,
    /// The refusal last told for each line, so each is told once.
    told: RefCell<HashMap<String, String>>,
    folder: gtk::Entry,
    /// The folder's label: the setting's own title, once the app has said it.
    folder_label: gtk::Label,
    devices: Rc<DevicesPage>,
    /// Where what each page says and offers goes, by its place: its lines, and a button each with the
    /// core's caption under them; and what was last drawn there.
    offers: Vec<(gtk::Box, RefCell<Offers>)>,
}

/// What a page says and offers, as last drawn: its lines, its actions, and its caption of them.
type Offers = (Vec<String>, Vec<Offered>, String);

thread_local! {
    static OPEN: Each<Window> = const { Each::new() };
    /// Where each export the app is making goes, by its format, named by its file's extension, and the
    /// window it was asked for in: kept though Settings closes before it is made, or another is asked for.
    static SAVING: RefCell<Vec<((u32, &'static str), PathBuf)>> = const { RefCell::new(Vec::new()) };
}

fn open() -> Option<Rc<Window>> {
    OPEN.with(Each::open)
}

fn send(event: ShellEvent) {
    if let Some(app) = crate::window::app() {
        app.model.send(event);
    }
}

/// The settings window, when it is in front: where the app's questions are asked from.
pub fn in_front() -> Option<gtk::Window> {
    open().map(|open| open.window.clone()).filter(GtkWindowExt::is_active)
}

/// Says `text` on the page shown, if the window is in front: whether it was.
pub fn say(text: &str) -> bool {
    let Some(open) = open().filter(|open| open.window.is_active()) else { return false };
    if let Some(status) = open.statuses.get(open.tabs.current()) {
        status.set_label(text);
        crate::window::announce(status, text);
    }
    true
}

/// Takes the place chosen on `screen` for the file called `name` out of `saving`: that of its own format.
fn destination(saving: &mut Vec<((u32, &'static str), PathBuf)>, screen: u32, name: &str) -> Option<PathBuf> {
    let at = saving.iter().position(|((of, extension), _)| *of == screen && name.rsplit('.').next() == Some(*extension))?;
    Some(saving.remove(at).1)
}

/// Where the person said the file called `name` goes, an export they asked for here.
pub fn destination_of(name: &str) -> Option<PathBuf> {
    let screen = crate::window::app()?.model.screen;
    SAVING.with_borrow_mut(|saving| destination(saving, screen, name))
}

/// Closes Settings, if it is open, as its window goes.
pub fn close() {
    if let Some(open) = open() {
        open.window.close();
    }
}

/// Opens Settings on the page the core calls `page` (`SettingsPage::id`).
pub fn show(app: &Rc<App>, page: &str) {
    if let Some(open) = open() {
        open.tabs.go(open.tabs.ids.iter().position(|id| id == page).unwrap_or(0), false);
        open.window.present();
        return;
    }
    app.model.send(ShellEvent::Settings(SettingsEvent::Open));
    // Those this device lists, which the app knows at once; what they hold comes after.
    let pages = app.model.current().0.settings.map(|settings| settings.pages).unwrap_or_default();
    let index = pages.iter().position(|shown| shown.id == page).unwrap_or(0);
    let stack = gtk::Stack::new();
    let mut statuses = Vec::new();
    let mut slots = Vec::new();
    let mut folder = None;
    let mut devices = None;
    let mut offers = Vec::new();
    let ids: Vec<String> = pages.iter().map(|shown| shown.id.clone()).collect();
    for spec in &pages {
        let built = match spec.id.as_str() {
            "devices" => devices_page(spec),
            "backups" => backups(app, spec),
            "export" => export(app, spec),
            _ => settings_only(spec),
        };
        stack.add_titled(&built.widget, Some(&spec.id), &spec.title);
        statuses.push(built.status);
        slots.push(built.slot);
        folder = folder.or(built.folder);
        devices = devices.or(built.devices);
        offers.push((built.offers, RefCell::default()));
    }
    let switcher = gtk::StackSwitcher::builder().stack(&stack).orientation(gtk::Orientation::Vertical).valign(gtk::Align::Start).margin_top(6).margin_start(6).build();
    let tabs = Rc::new(Tabs { stack: stack.clone(), switcher: switcher.clone(), ids });
    tabs.go(index, false);
    {
        // A click on a tab opens its page too; the Devices page asks the app to list them.
        let tabs = Rc::downgrade(&tabs);
        stack.connect_visible_child_name_notify(move |stack| {
            if let Some(tabs) = tabs.upgrade() {
                tabs.settle();
            }
            if stack.visible_child_name().as_deref() == Some("devices") {
                send(ShellEvent::Devices(DevicesEvent::Show));
            }
        });
    }
    let arrows = gtk::EventControllerKey::new();
    {
        let tabs = Rc::downgrade(&tabs);
        arrows.connect_key_pressed(move |_, key, _, modifiers| {
            let Some(tabs) = tabs.upgrade() else { return glib::Propagation::Proceed };
            if !modifiers.is_empty() {
                return glib::Propagation::Proceed;
            }
            match key {
                gdk::Key::Right | gdk::Key::KP_Right | gdk::Key::Down | gdk::Key::KP_Down => tabs.step(1, true),
                gdk::Key::Left | gdk::Key::KP_Left | gdk::Key::Up | gdk::Key::KP_Up => tabs.step(-1, true),
                gdk::Key::Home | gdk::Key::KP_Home => tabs.go(0, true),
                gdk::Key::End | gdk::Key::KP_End => tabs.go(tabs.ids.len().saturating_sub(1), true),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
    }
    switcher.add_controller(arrows);

    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.append(&switcher);
    stack.set_hexpand(true);
    body.append(&stack);
    let window = gtk::Window::builder()
        .title(crate::command_title("settings"))
        .transient_for(&app.window)
        .destroy_with_parent(true)
        .default_width(720)
        .default_height(480)
        .child(&body)
        .build();
    // From anywhere in the window: Escape closes it; Control with Tab or Page Up and Down
    // goes to the next or previous page, onto its tab.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let (closing, tabs) = (window.downgrade(), Rc::downgrade(&tabs));
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let control = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
            let step = match key {
                gdk::Key::Escape if modifiers.is_empty() => {
                    if let Some(window) = closing.upgrade() {
                        window.close();
                    }
                    return glib::Propagation::Stop;
                }
                gdk::Key::Tab | gdk::Key::KP_Tab if control && !shift => 1,
                gdk::Key::Tab | gdk::Key::KP_Tab | gdk::Key::ISO_Left_Tab if control && shift => -1,
                gdk::Key::Page_Down | gdk::Key::KP_Page_Down if control => 1,
                gdk::Key::Page_Up | gdk::Key::KP_Page_Up if control => -1,
                _ => return glib::Propagation::Proceed,
            };
            if let Some(tabs) = tabs.upgrade() {
                tabs.step(step, true);
            }
            glib::Propagation::Stop
        });
    }
    window.add_controller(keys);
    let owner = crate::windows::owner();
    window.connect_close_request(move |_| {
        owner.run(|| {
            OPEN.with(|all| all.set(None));
            crate::pairing::close();
            send(ShellEvent::Settings(SettingsEvent::Close));
        });
        glib::Propagation::Proceed
    });
    let open = Rc::new(Window {
        window: window.clone(),
        tabs: Rc::clone(&tabs),
        statuses,
        slots,
        controls: RefCell::new(HashMap::new()),
        filling: Rc::new(Cell::new(false)),
        told: RefCell::new(HashMap::new()),
        folder: folder.as_ref().map(|(entry, _)| entry.clone()).unwrap_or_default(),
        folder_label: folder.map(|(_, label)| label).unwrap_or_default(),
        devices: devices.unwrap_or_else(|| Rc::new(DevicesPage::empty())),
        offers,
    });
    OPEN.with(|all| all.set(Some(open)));
    if page == "devices" {
        app.model.send(ShellEvent::Devices(DevicesEvent::Show));
    }
    window.present();
    // Opening on the tab says where Settings opened.
    let tabs = Rc::downgrade(&tabs);
    glib::idle_add_local_once(move || {
        if let Some(tabs) = tabs.upgrade()
            && let Some(button) = tabs.buttons().get(tabs.current())
        {
            prompts::focus_on(button);
        }
    });
}

/// Draws what the app says of the settings and devices, while the window is open.
pub fn draw(app: &App) {
    let Some(open) = open() else { return };
    let view = app.model.view();
    if let Some(settings) = view.settings.as_ref().filter(|settings| !settings.settings.is_empty()) {
        open.fill(app, settings);
    }
    if let Some(settings) = &view.settings {
        for page in &settings.pages {
            open.offer(page);
        }
    }
    if let Some(devices) = &view.devices {
        open.devices.draw(app, devices, &view.devices_held);
        crate::pairing::draw(app, devices.pairing.as_ref(), &devices.words, &open.window);
    }
}

impl Window {
    /// Draws what `page` says (what this device signs in with) a line each, and what it offers (Erase
    /// Everything Deleted, what each account does) as a button each, in its title, destructive ones
    /// drawn as such, with the core's caption under them; each is handed back to the app, which asks
    /// its question over this window.
    fn offer(&self, page: &lumenna_records::fields::SettingsPage) {
        let Some((area, drawn)) = self.tabs.ids.iter().position(|id| *id == page.id).and_then(|at| self.offers.get(at)) else { return };
        let (offered, caption) = (&page.offered, &page.offered_caption);
        let now = (page.lines.clone(), offered.clone(), caption.clone());
        if *drawn.borrow() == now {
            return;
        }
        // Focus stays on the button pressed or the line read, or among them all where that is one that goes.
        let within = gtk::prelude::GtkWindowExt::focus(&self.window).filter(|focus| focus.is_ancestor(area));
        let named = |widget: &gtk::Widget| Some(widget.downcast_ref::<gtk::Button>()?.label()?.replace('_', ""));
        let pressed = within.as_ref().and_then(named);
        let place = within.as_ref().and_then(|within| std::iter::successors(area.first_child(), WidgetExt::next_sibling).position(|child| child == *within)).unwrap_or(0);
        while let Some(child) = area.first_child() {
            area.remove(&child);
        }
        for line in &page.lines {
            // One that can be selected takes focus, so it is reached, and read, by Tab.
            area.append(&gtk::Label::builder().label(line).selectable(true).wrap(true).xalign(0.0).build());
        }
        let mut used = Vec::new();
        for action in offered {
            let title = if action.asks == Asks::Nothing { action.title.clone() } else { format!("{}…", action.title) };
            let button = gtk::Button::with_mnemonic(&marked(&title, mnemonic("", &title, &mut used), '_'));
            button.set_halign(gtk::Align::Start);
            if action.destructive {
                button.add_css_class("destructive-action");
            }
            // Orca says the caption with the button, as it says a field's hint; a label beside it
            // is read only by moving through the page's text.
            describe(&button, caption);
            let action = action.clone();
            button.connect_clicked(move |_| send(ShellEvent::ActOn(ActingOn::Settings, action.clone())));
            area.append(&button);
        }
        if !offered.is_empty() && !caption.is_empty() {
            // Libadwaita's caption: smaller, never dimmed, so it keeps its contrast.
            let label = gtk::Label::builder().label(caption).wrap(true).xalign(0.0).css_classes(["caption"]).build();
            area.append(&label);
        }
        if within.is_some() {
            let drawn = || std::iter::successors(area.first_child(), WidgetExt::next_sibling);
            let line = || drawn().nth(place).filter(|_| pressed.is_none());
            if let Some(widget) = drawn().find(|widget| pressed.is_some() && named(widget) == pressed).or_else(line).or_else(|| area.first_child()) {
                widget.grab_focus();
            }
        }
        *drawn.borrow_mut() = now;
    }

    /// Makes each page's controls the first time the app says what the settings are, then
    /// shows what each holds — except a line focus is in, which holds the newest.
    fn fill(&self, app: &App, view: &SettingsView) {
        let find = |key: &str| view.settings.iter().find(|shown| shown.setting.key == key);
        if self.controls.borrow().is_empty() {
            for page in &view.pages {
                let Some(slot) = self.tabs.ids.iter().position(|id| *id == page.id).and_then(|at| self.slots.get(at)) else { continue };
                let mut used = Vec::new();
                // The folder has a row of its own, with a button that chooses one.
                for key in page.keys.iter().filter(|key| key.as_str() != "backup-dir") {
                    if let Some(shown) = find(key) {
                        let letter = mnemonic(key, &shown.setting.title, &mut used);
                        let control = make(slot, &shown.setting, letter, &view.words, &self.filling);
                        self.controls.borrow_mut().insert(key.clone(), control);
                    }
                }
            }
        }
        self.filling.set(true);
        for (key, control) in self.controls.borrow().iter() {
            let Some(shown) = find(key) else { continue };
            match control {
                Control::Toggle(check) => {
                    if check.is_active() != (shown.typed == "true") {
                        check.set_active(shown.typed == "true");
                    }
                }
                Control::Choice(dropdown, values) => {
                    // A value set elsewhere — `lum config set backup-every 3d` — is shown as it is.
                    let mut known = values.borrow_mut();
                    if !shown.typed.is_empty() && !known.contains(&shown.typed) {
                        known.push(shown.typed.clone());
                        if let Some(list) = dropdown.model().and_downcast::<gtk::StringList>() {
                            list.append(&shown.typed);
                        }
                    }
                    if let Some(position) = known.iter().position(|value| *value == shown.typed)
                        && dropdown.selected() != position as u32
                    {
                        dropdown.set_selected(position as u32);
                    }
                }
                Control::Line(entry, problem) => {
                    // A time is shown in this desktop's clock until it is typed over.
                    let text = if shown.setting.kind == SettingKind::Time && shown.typed == shown.setting.value && !shown.typed.is_empty() {
                        lumenna_app::speech::Clock::time(&app.clock, &shown.typed)
                    } else {
                        shown.typed.clone()
                    };
                    let typing = entry.root().and_then(|root| root.focus()).is_some_and(|focus| focus.is_ancestor(entry));
                    if entry.text() != text && !typing {
                        entry.set_text(&text);
                    }
                    problem.set_label(shown.problem.as_deref().unwrap_or_default());
                    problem.set_visible(shown.problem.is_some());
                    // A line refused is told once, and stays as typed beside why.
                    let told = self.told.borrow().get(key).cloned();
                    match &shown.problem {
                        Some(why) if told.as_ref() != Some(why) => {
                            self.told.borrow_mut().insert(key.clone(), why.clone());
                            prompts::fail(&self.window, why);
                        }
                        Some(_) => {}
                        None => {
                            self.told.borrow_mut().remove(key);
                        }
                    }
                }
            }
        }
        if let Some(folder) = find("backup-dir") {
            if self.folder_label.label().is_empty() {
                let title = &folder.setting.title;
                self.folder_label.set_label(&marked(title, mnemonic("backup-dir", title, &mut vec!['a', 'k']), '_'));
            }
            if self.folder.text() != folder.typed {
                self.folder.set_text(&folder.typed);
            }
        }
        self.filling.set(false);
    }
}

/// A setting's control, by its kind, with its name above it — `mnemonic` marked in it — and
/// its hint as its description, put in `slot`.
fn make(slot: &gtk::Box, setting: &Setting, mnemonic: char, words: &lumenna_records::fields::SettingWords, filling: &Rc<Cell<bool>>) -> Control {
    let label = marked(&setting.title, mnemonic, '_');
    let key = setting.key.clone();
    let field = |widget: &gtk::Widget| {
        let named = gtk::Label::builder().label(&label).use_underline(true).xalign(0.0).margin_top(6).build();
        named.set_mnemonic_widget(Some(widget));
        slot.append(&named);
        slot.append(widget);
    };
    match setting.kind {
        SettingKind::Toggle => {
            let check = prompts::check(&label);
            describe(&check, &setting.hint);
            slot.append(&check);
            let filling = Rc::clone(filling);
            check.connect_toggled(move |check| {
                if !filling.get() {
                    send(ShellEvent::Settings(SettingsEvent::Set { key: key.clone(), value: check.is_active().to_string() }));
                }
            });
            Control::Toggle(check)
        }
        SettingKind::Choice => {
            let titles: Vec<&str> = setting.options.iter().map(|option| option.title.as_str()).collect();
            let dropdown = gtk::DropDown::from_strings(&titles);
            describe(&dropdown, &setting.hint);
            field(dropdown.upcast_ref());
            let values = RefCell::new(setting.options.iter().map(|option| option.id.clone()).collect::<Vec<_>>());
            let control = Control::Choice(dropdown.clone(), values);
            let filling = Rc::clone(filling);
            dropdown.connect_selected_notify(move |dropdown| {
                if filling.get() {
                    return;
                }
                let value = dropdown
                    .model()
                    .and_downcast::<gtk::StringList>()
                    .and_then(|_| open())
                    .and_then(|open| match open.controls.borrow().get(&key) {
                        Some(Control::Choice(_, values)) => values.borrow().get(dropdown.selected() as usize).cloned(),
                        _ => None,
                    });
                if let Some(value) = value {
                    send(ShellEvent::Settings(SettingsEvent::Set { key: key.clone(), value }));
                }
            });
            control
        }
        SettingKind::Time | SettingKind::Number | SettingKind::Folder | SettingKind::Line => {
            let entry = gtk::Entry::new();
            if setting.kind == SettingKind::Time {
                entry.set_placeholder_text(Some(&words.time_example));
            }
            describe(&entry, &setting.hint);
            field(entry.upcast_ref());
            let problem = gtk::Label::builder().wrap(true).xalign(0.0).visible(false).build();
            slot.append(&problem);
            entry.update_relation(&[gtk::accessible::Relation::DescribedBy(&[problem.upcast_ref()])]);
            {
                // Typed, the line is the app's to keep until it is applied.
                let (filling, key) = (Rc::clone(filling), key.clone());
                entry.connect_changed(move |entry| {
                    if !filling.get() {
                        send(ShellEvent::Settings(SettingsEvent::Type { key: key.clone(), value: entry.text().to_string() }));
                    }
                });
            }
            // Applied when it is left or Enter is pressed in it, if it changed.
            let commit = {
                let (key, owner) = (key.clone(), crate::windows::owner());
                move |entry: &gtk::Entry| owner.run(|| {
                    let Some(app) = crate::window::app() else { return };
                    let typed = entry.text().trim().to_owned();
                    let now = app
                        .model
                        .view()
                        .settings
                        .as_ref()
                        .and_then(|settings| settings.settings.iter().find(|shown| shown.setting.key == key).map(|shown| shown.setting.clone()));
                    let Some(now) = now else { return };
                    let shown = if now.kind == SettingKind::Time && !now.value.is_empty() {
                        lumenna_app::speech::Clock::time(&app.clock, &now.value)
                    } else {
                        now.value.clone()
                    };
                    if typed != shown && typed != now.value {
                        app.model.send(ShellEvent::Settings(SettingsEvent::Set { key: key.clone(), value: typed }));
                    }
                })
            };
            let leave = gtk::EventControllerFocus::new();
            {
                let entry = entry.clone();
                let commit = commit.clone();
                leave.connect_leave(move |_| commit(&entry));
            }
            entry.add_controller(leave);
            // A time has GTK's own clock beneath its line, applied, as the line is, once left.
            if setting.kind == SettingKind::Time {
                let clock = crate::pickers::clock(&entry, Some(&setting.value), Some(&setting.title));
                let leave = gtk::EventControllerFocus::new();
                {
                    let (entry, commit) = (entry.clone(), commit.clone());
                    leave.connect_leave(move |_| commit(&entry));
                }
                clock.add_controller(leave);
                slot.append(&clock);
            }
            entry.connect_activate(commit);
            Control::Line(entry, problem)
        }
    }
}

fn describe(widget: &impl IsA<gtk::Accessible>, hint: &str) {
    if !hint.is_empty() {
        widget.update_property(&[gtk::accessible::Property::Description(hint)]);
    }
}

/// The window a page is in, for the dialogs it opens.
fn window_of(widget: &impl IsA<gtk::Widget>, app: &App) -> gtk::Window {
    widget.root().and_downcast::<gtk::Window>().unwrap_or_else(|| app.window.clone().upcast())
}

// ---------------------------------------------------------------------------------------
// What every page shares
// ---------------------------------------------------------------------------------------

/// A page: its controls (some in a slot filled once the app says what the settings are), a
/// footer if it has one, and its status line at the bottom.
struct Built {
    widget: gtk::Widget,
    status: gtk::Label,
    slot: gtk::Box,
    folder: Option<(gtk::Entry, gtk::Label)>,
    devices: Option<Rc<DevicesPage>>,
    /// Where what the page says and offers goes (`Window::offer`).
    offers: gtk::Box,
}

struct PageBox {
    body: gtk::Box,
    slot: gtk::Box,
    offers: gtk::Box,
    status: gtk::Label,
}

impl PageBox {
    fn new() -> Self {
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let slot = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
        let offers = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).margin_top(6).build();
        let status = gtk::Label::builder().wrap(true).xalign(0.0).vexpand(true).valign(gtk::Align::End).build();
        Self { body, slot, offers, status }
    }

    fn add(&self, widget: &impl IsA<gtk::Widget>) {
        self.body.append(widget);
    }

    /// Where the settings go, here among the rest.
    fn settings(&self) {
        self.body.append(&self.slot);
    }

    /// Where what the page says and offers goes, once the app says what that is.
    fn offers(&self) {
        self.body.append(&self.offers);
    }

    /// A field with its label above it, whose mnemonic names it.
    fn field(&self, label: &str, widget: &impl IsA<gtk::Widget>) {
        let label = gtk::Label::builder().label(label).use_underline(true).xalign(0.0).margin_top(6).build();
        label.set_mnemonic_widget(Some(widget));
        self.add(&label);
        self.add(widget);
    }

    fn footer(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.add(&gtk::Label::builder().label(text).wrap(true).xalign(0.0).margin_top(12).build());
    }

    fn finish(self) -> Built {
        self.body.append(&self.status);
        let scrolled = gtk::ScrolledWindow::builder().child(&self.body).hscrollbar_policy(gtk::PolicyType::Never).build();
        Built { widget: scrolled.upcast(), status: self.status, slot: self.slot, folder: None, devices: None, offers: self.offers }
    }
}

/// Says something on a page's status line: what the shell does itself, not the app.
fn tell(status: &gtk::Label, text: &str) {
    status.set_label(text);
    crate::window::announce(status, text);
}

/// A page's own buttons, as the core lists them (`SettingsPage::buttons`), each doing what its
/// id names.
fn page_buttons(app: &Rc<App>, spec: &lumenna_records::fields::SettingsPage, status: &gtk::Label) -> gtk::Box {
    let row = gtk::Box::builder().spacing(6).margin_top(6).build();
    let mut used = Vec::new();
    for button in &spec.buttons {
        let title = marked(&button.title, mnemonic(&button.id, &button.title, &mut used), '_');
        let made = gtk::Button::with_mnemonic(&if button.asks { format!("{title}…") } else { title });
        let (id, name, app, status) = (button.id.clone(), button.title.clone(), Rc::downgrade(app), status.clone());
        made.connect_clicked(move |made| {
            let Some(app) = app.upgrade() else { return };
            let window = window_of(made, &app);
            match id.as_str() {
                "sync-now" => send(ShellEvent::Devices(DevicesEvent::SyncNow)),
                "pair" => send(ShellEvent::Devices(DevicesEvent::Pair(lumenna_app::PairEvent::Open(glib::host_name().to_string())))),
                "back-up" => {
                    let status = status.clone();
                    app.model.back_up(move |done| match done {
                        Ok(done) => tell(&status, &lumenna_records::words::spoken(&done.announcement, &done.notices)),
                        Err(error) => prompts::fail(&window, error.message()),
                    });
                }
                "restore-backup" | "import" => {
                    let (name, files) = (name.clone(), if id == "import" { importable_files() } else { backup_files() });
                    spawn(async move { import(&window, &name, files).await });
                }
                _ => {}
            }
        });
        row.append(&made);
    }
    row
}

// ---------------------------------------------------------------------------------------
// General, Planning, Reminders: settings alone; Accounts: what the app says and offers alone
// ---------------------------------------------------------------------------------------

fn settings_only(spec: &lumenna_records::fields::SettingsPage) -> Built {
    let page = PageBox::new();
    page.settings();
    page.offers();
    page.footer(&spec.caption);
    page.finish()
}

// ---------------------------------------------------------------------------------------
// Devices: sync status, pairing, renaming, unpairing
// ---------------------------------------------------------------------------------------

struct DevicesPage {
    sync_status: gtk::Entry,
    label: gtk::Label,
    list: Rc<Tree>,
    devices: RefCell<Vec<lumenna_records::DeviceView>>,
    landing: Landing,
}

impl DevicesPage {
    fn empty() -> Self {
        Self {
            sync_status: prompts::read_only_text(),
            label: gtk::Label::new(None),
            list: Tree::new(&sentence_case(setting_words().devices)),
            devices: RefCell::new(Vec::new()),
            landing: Landing::default(),
        }
    }

    fn draw(&self, app: &App, view: &lumenna_app::DevicesView, held: &lumenna_app::HeldView) {
        if self.sync_status.text() != view.status {
            self.sync_status.set_text(&view.status);
        }
        let devices = view.list.as_ref().map(|list| list.devices.clone()).unwrap_or_default();
        let lines = app.model.lines();
        let items = devices
            .iter()
            .enumerate()
            .map(|(at, device)| Item {
                key: device.node_id.clone(),
                text: lines.devices.get(at).map_or_else(|| device.name.clone(), |line| line.text.clone()),
                ..Default::default()
            })
            .collect();
        // An empty list is no use to reach: the sync status already says nothing is paired.
        self.label.set_visible(!devices.is_empty());
        self.list.widget.set_visible(!devices.is_empty());
        *self.devices.borrow_mut() = devices;
        let rebuilt = self.list.set(items);
        if let Some(window) = self.list.view.root().and_downcast::<gtk::Window>() {
            self.landing.land(&self.list, &window, held.focus.as_deref(), held.landing, rebuilt);
        }
    }

    /// Presses `key` on the chosen device, held there so what it changes lands there. A device
    /// without its action (Unpair on this one) is refused by the app, which says why.
    fn press(&self, app: &App, key: &str) {
        let Some(device) = self.list.selected().and_then(|index| self.devices.borrow().get(index).cloned()) else { return };
        app.model.send(ShellEvent::KeyOn(ActingOn::Held(Side::Devices, device.node_id), key.to_owned()));
    }
}

fn devices_page(spec: &lumenna_records::fields::SettingsPage) -> Built {
    let page = PageBox::new();
    let devices = Rc::new(DevicesPage::empty());
    // The core's words, a label in GNOME's sentence case and a button in Title Case, with this
    // app's mnemonics; a button that asks first ends in "…".
    let words = setting_words();
    let marked = |text: &str, letter: char| lumenna_app::devices::marked(text, letter, '_');
    page.field(&sentence_case(marked(&words.sync_status, 'y')), &devices.sync_status);
    devices.list.fit(160);
    devices.list.view.update_property(&[gtk::accessible::Property::Description(&crate::words().delete_unpairs)]);
    devices.label.set_label(&sentence_case(marked(&words.devices, 'D')));
    devices.label.set_use_underline(true);
    devices.label.set_xalign(0.0);
    devices.label.set_margin_top(6);
    devices.label.set_mnemonic_widget(Some(&devices.list.view));
    page.add(&devices.label);
    page.add(&devices.list.widget);
    let row = match crate::window::app() {
        Some(app) => page_buttons(&app, spec, &page.status),
        None => gtk::Box::new(gtk::Orientation::Horizontal, 6),
    };
    // A device's own actions, held there before they run.
    let rename = gtk::Button::with_mnemonic(&format!("{}…", marked(&words.rename, 'R')));
    let unpair = gtk::Button::with_mnemonic(&format!("{}…", marked(&words.unpair, 'U')));
    row.append(&rename);
    row.append(&unpair);
    page.add(&row);
    for (button, key) in [(&rename, "rename"), (&unpair, "delete")] {
        let devices = Rc::downgrade(&devices);
        button.connect_clicked(move |_| {
            if let (Some(app), Some(devices)) = (crate::window::app(), devices.upgrade()) {
                devices.press(&app, key);
            }
        });
    }
    {
        // The person's moves in the list are the app's to know, so a change lands back here.
        let weak = Rc::downgrade(&devices);
        devices.list.connect_selected(move |index| {
            let Some(devices) = weak.upgrade() else { return };
            if let Some(key) = index.and_then(|index| devices.list.key(index)) {
                send(ShellEvent::Hold(Side::Devices, key));
            }
        });
    }
    {
        // Delete in the list unpairs, as it removes in every other list: the core's to say.
        let weak = Rc::downgrade(&devices);
        devices.list.connect_key(move |key, modifiers, _| {
            if !matches!(key, gdk::Key::Delete | gdk::Key::KP_Delete) || !modifiers.is_empty() {
                return glib::Propagation::Proceed;
            }
            if let (Some(app), Some(devices)) = (crate::window::app(), weak.upgrade()) {
                devices.press(&app, "delete");
            }
            glib::Propagation::Stop
        });
    }
    let mut built = page.finish();
    built.devices = Some(devices);
    built
}

// ---------------------------------------------------------------------------------------
// Backups: this device's alone
// ---------------------------------------------------------------------------------------

fn backups(app: &Rc<App>, spec: &lumenna_records::fields::SettingsPage) -> Built {
    let page = PageBox::new();
    page.settings();
    let folder = gtk::Entry::builder().editable(false).hexpand(true).build();
    let choose = gtk::Button::with_mnemonic(&format!("{}…", marked(&crate::words().choose, 'h', '_')));
    let row = gtk::Box::builder().spacing(6).build();
    row.append(&folder);
    row.append(&choose);
    // Back to the folder the app keeps them in by itself: the line cannot be emptied.
    let default = gtk::Button::with_label(&crate::words().settings.use_default_folder);
    row.append(&default);
    {
        let app = Rc::downgrade(app);
        default.connect_clicked(move |_| {
            if let Some(app) = app.upgrade() {
                app.model.send(ShellEvent::Settings(SettingsEvent::Set { key: "backup-dir".to_owned(), value: "default".to_owned() }));
            }
        });
    }
    let label = gtk::Label::builder().use_underline(true).xalign(0.0).margin_top(6).build();
    label.set_mnemonic_widget(Some(&folder));
    page.add(&label);
    page.add(&row);
    page.add(&page_buttons(app, spec, &page.status));
    page.footer(&spec.caption);
    let mut built = page.finish();
    built.folder = Some((folder.clone(), label));
    {
        let (app, folder) = (Rc::downgrade(app), folder.clone());
        choose.connect_clicked(move |button| {
            let Some(app) = app.upgrade() else { return };
            let (folder, window) = (folder.clone(), window_of(button, &app));
            spawn(async move {
                let dialog = gtk::FileDialog::builder().title(crate::words().back_up_here.as_str()).modal(true).build();
                let current = folder.text().to_string();
                if !current.is_empty() {
                    dialog.set_initial_folder(Some(&gio::File::for_path(&current)));
                }
                let Ok(chosen) = dialog.select_folder_future(Some(&window)).await else { return };
                if let Some(path) = chosen.path() {
                    app.model.send(ShellEvent::Settings(SettingsEvent::Set {
                        key: "backup-dir".to_owned(),
                        value: path.display().to_string(),
                    }));
                }
            });
        });
    }
    built
}

/// Reads a file in, whichever kind it is, and the app says what it did.
pub async fn import(window: &gtk::Window, title: &str, (kind, extensions): (&str, &[String])) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(kind));
    for extension in extensions {
        filter.add_suffix(extension);
    }
    let filters = gio::ListStore::from_iter([filter]);
    let dialog = gtk::FileDialog::builder().title(title).modal(true).filters(&filters).build();
    let Some(path) = dialog.open_future(Some(window)).await.ok().and_then(|file| file.path()) else { return };
    let read = path.clone();
    match crate::off_main(move || lumenna_ffi::read_path(&read)).await {
        Ok(bytes) => {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            send(ShellEvent::Settings(SettingsEvent::Import { name, bytes }));
        }
        Err(error) => prompts::tell(window, error.message()).await,
    }
}

/// The kinds a restore opens, by their extensions: backups.
pub fn backup_files() -> (&'static str, &'static [String]) {
    (&crate::words().backups, &crate::words().backup_extensions)
}

/// The kinds an import opens.
fn importable_files() -> (&'static str, &'static [String]) {
    (&crate::words().importable, &crate::words().importable_extensions)
}

// ---------------------------------------------------------------------------------------
// Export and import: what you have now, and reading it back
// ---------------------------------------------------------------------------------------

fn export(app: &Rc<App>, spec: &lumenna_records::fields::SettingsPage) -> Built {
    let page = PageBox::new();
    let mut buttons = Vec::new();
    for export in lumenna_records::exports::EXPORTS {
        let button = gtk::Button::with_mnemonic(&marked(export.label, export.key, '_'));
        button.set_halign(gtk::Align::Start);
        page.add(&button);
        buttons.push((export.format, button));
    }
    page.add(&page_buttons(app, spec, &page.status));
    page.offers();
    page.footer(&spec.caption);
    let built = page.finish();
    for (format, button) in buttons {
        let app = Rc::downgrade(app);
        button.connect_clicked(move |button| {
            let Some(app) = app.upgrade() else { return };
            let window = window_of(button, &app);
            spawn(async move { export_to(&window, format).await });
        });
    }
    built
}

/// Asks where an export goes, then has the app make it: the file it makes is saved there
/// (`save`), and the app says what it did.
async fn export_to(window: &gtk::Window, format: ExportFormat) {
    let today = jiff::ZonedDateTime::now().date();
    let name = lumenna_records::exports::export_name(format, today);
    let dialog = gtk::FileDialog::builder().title(crate::words().files.export.as_str()).initial_name(&name).modal(true).build();
    // The dialog already asked about replacing a file that was there.
    let Some(path) = dialog.save_future(Some(window)).await.ok().and_then(|file| file.path()) else { return };
    let extension = lumenna_records::exports::EXPORTS.iter().find(|export| export.format == format).map_or("", |export| export.extension);
    let Some(app) = crate::window::app() else { return };
    let asked = (app.model.screen, extension);
    SAVING.with_borrow_mut(|saving| {
        // One of this format that could not be made is asked for again, and left nothing.
        saving.retain(|(kept, _)| *kept != asked);
        saving.push((asked, path));
    });
    send(ShellEvent::Settings(SettingsEvent::Export(format)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_exports_asked_for_before_either_is_made_each_go_where_they_were_sent() {
        let mut saving = vec![((0, "json"), PathBuf::from("/a")), ((0, "md"), PathBuf::from("/b"))];
        assert_eq!(destination(&mut saving, 0, "Lumenna 2026-10-04.md"), Some(PathBuf::from("/b")));
        assert_eq!(destination(&mut saving, 0, "Lumenna 2026-10-04.json"), Some(PathBuf::from("/a")));
        assert_eq!(destination(&mut saving, 0, "Lumenna 2026-10-04.json"), None, "nothing else was asked for");
    }
}
