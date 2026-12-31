//! Reminders: giving this device's while the app runs, and a task's or block's list of them.
//!
//! When each fires and what it says are the core's (`Device::deliver_reminders`); this shows
//! each as a desktop notification, so GNOME shows it, Orca reads it as it reads every other one,
//! and the notification's own buttons dismiss, snooze, carry forward, replan or stop a timer. One process per
//! device gives them: while `lum notify` or another copy has the right, the device says so
//! (`elsewhere`), and this asks again every few seconds, as the sync service waits its turn.
//!
//! A task's or block's list of reminders is the app's (`ViewModel::reminders`), drawn as a
//! dialog while the app has it open.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use lumenna_app::{ActingOn, Side};
use lumenna_ffi::ShellEvent;
use lumenna_records::ActionKind;
use lumenna_records::reminders::{ReminderFiring, ReminderList};

use crate::actions;
use crate::tree::{Item, Landing, Tree};
use crate::window::App;
use crate::windows::Each;

/// How often a waiting copy asks for the reminders, and how often the holder gives them.
const ASK_EVERY: u32 = 5;
const DELIVER_EVERY: u32 = 20;

/// Starts giving reminders, now if no other process gives them, else when it stops.
pub fn start(app: &Rc<App>) {
    add_actions(app);
    // Seconds since the last look, and whether this process gives them: until it does, it
    // looks every few seconds for its turn.
    let since = Rc::new(Cell::new(DELIVER_EVERY));
    let giving = Rc::new(Cell::new(false));
    // A look still under way: the next waits for it rather than asking twice at once.
    let looking = Rc::new(Cell::new(false));
    let tick = move || {
        let Some(app) = crate::window::app() else { return };
        since.set(since.get() + ASK_EVERY);
        if looking.get() || (giving.get() && since.get() < DELIVER_EVERY) {
            return;
        }
        since.set(0);
        looking.set(true);
        // Off the main thread: a look reads the store, and the window must not wait on it.
        let device = std::sync::Arc::clone(&app.model.device);
        let (giving, looking) = (Rc::clone(&giving), Rc::clone(&looking));
        let shown = SHOWN.with_borrow(|shown| shown.iter().flat_map(|(_, firings)| firings.clone()).collect::<Vec<_>>());
        glib::spawn_future_local(async move {
            let (found, gone) = crate::off_main(move || {
                let now = crate::clock::pinned_instant();
                // First, so what was snoozed and is due again is given, and not taken away.
                let gone = device.reminders_dealt_with(shown, now.clone()).unwrap_or_default();
                (device.deliver_reminders(now), gone)
            })
            .await;
            looking.set(false);
            let Some(app) = crate::window::app() else { return };
            match found {
                Ok(found) => {
                    giving.set(!found.elsewhere);
                    withdraw(&app, &gone);
                    deliver(&app, &found);
                }
                Err(error) => eprintln!("Reminders: {}", error.message()),
            }
        });
    };
    tick();
    glib::timeout_add_seconds_local(ASK_EVERY, move || {
        tick();
        glib::ControlFlow::Continue
    });
}

fn deliver(app: &App, found: &lumenna_records::reminders::DueReminders) {
    // Each with its buttons in the core's order (`Due::buttons`): what it offers of its own,
    // then Dismiss and Snooze; the summary of what was missed, if any, first, with Dismiss alone.
    for (at, due) in lumenna_app::due::arrived(found).iter().enumerate() {
        notify(app, due, at == 0 && !found.missed_summary.is_empty());
    }
}

thread_local! {
    /// The notifications shown and not yet dealt with: each one's id, and the firings it stands for.
    static SHOWN: RefCell<Vec<(String, Vec<ReminderFiring>)>> = const { RefCell::new(Vec::new()) };
}

/// Takes away the notifications whose every firing is `gone`: dealt with on another device, in
/// the app, or its task done.
fn withdraw(app: &App, gone: &[ReminderFiring]) {
    let dealt_with = |firings: &[ReminderFiring]| firings.iter().all(|firing| gone.contains(firing));
    SHOWN.with_borrow_mut(|shown| {
        shown.retain(|(id, firings)| {
            let keep = !dealt_with(firings);
            if !keep {
                app.application.withdraw_notification(id);
            }
            keep
        });
    });
}

/// One reminder as a notification: its title and message, the core's buttons, and activating
/// it opens what it is about (a summary of what was missed, the window).
fn notify(app: &App, due: &lumenna_app::due::Due, missed: bool) {
    let notification = gio::Notification::new(&due.title);
    notification.set_body(Some(&due.text));
    let firings: Vec<ReminderFiring> = due.firings.iter().map(Into::into).collect();
    // What was missed, as one, has no firing of its own: dismissing it dismisses every one.
    let id = match due.firings.first().filter(|_| !missed) {
        Some(first) => {
            notification.set_priority(gio::NotificationPriority::High);
            let target = (first.kind.clone(), first.target.clone(), first.occurrence.clone()).to_variant();
            notification.set_default_action_and_target_value("app.reminder-open", Some(&target));
            format!("reminder-{}-{}", first.key, first.occurrence)
        }
        None => {
            notification.set_default_action("app.show-window");
            MISSED.to_owned()
        }
    };
    // Each button is the application's action, handed the button and the firings it answers.
    let answers: Vec<_> = firings.iter().map(|f| (f.key.as_str(), f.occurrence.as_str(), f.target.as_str(), f.sitting.as_str())).collect();
    for button in &due.buttons {
        let target = (id.as_str(), button.id.as_str(), answers.clone()).to_variant();
        notification.add_button_with_target_value(&button.title, "app.reminder-answer", Some(&target));
    }
    app.application.send_notification(Some(&id), &notification);
    SHOWN.with_borrow_mut(|shown| {
        shown.retain(|(other, _)| *other != id);
        shown.push((id, firings));
    });
}

/// The summary of what was missed, as the desktop knows it: one at a time.
const MISSED: &str = "reminders-missed";

/// The notifications' buttons and their opening, as the application's actions: a
/// notification reaches the app by name, whether its window is up or not.
fn add_actions(app: &App) {
    let answer = gio::SimpleAction::new("reminder-answer", Some(glib::VariantTy::new("(ssa(ssss))").expect("a valid type")));
    answer.connect_activate(|_, parameter| {
        type Answers = Vec<(String, String, String, String)>;
        let (Some(app), Some((shown, button, answers))) =
            (crate::window::app(), parameter.and_then(|p| p.get::<(String, String, Answers)>()))
        else {
            return;
        };
        let firings: Vec<ReminderFiring> =
            answers.into_iter().map(|(key, occurrence, target, sitting)| ReminderFiring { key, occurrence, target, sitting }).collect();
        answered(&app, &shown, button, firings);
    });
    app.application.add_action(&answer);
    let open = gio::SimpleAction::new("reminder-open", Some(glib::VariantTy::new("(sss)").expect("a valid type")));
    open.connect_activate(|_, parameter| {
        let (Some(app), Some((kind, target, occurrence))) =
            (crate::windows::first(), parameter.and_then(|p| p.get::<(String, String, String)>()))
        else {
            return;
        };
        crate::windows::within(&app, || open_target(&app, &kind, &target, &occurrence));
    });
    app.application.add_action(&open);
    let show = gio::SimpleAction::new("show-window", None);
    show.connect_activate(|_, _| {
        if let Some(app) = crate::windows::first() {
            app.show_window();
        }
    });
    app.application.add_action(&show);
}

/// Does what a notification's button does, and says what that did, or why it could not: a button
/// pressed with nothing to say would leave the person wondering whether it took.
fn answered(app: &App, shown: &str, button: String, firings: Vec<ReminderFiring>) {
    let withdraw = || {
        app.application.withdraw_notification(shown);
        SHOWN.with_borrow_mut(|all| all.retain(|(id, _)| id != shown));
    };
    // A screen of the app's: today with Replan from Now, the warning dismissed once something is
    // replanned, so other devices stop showing it too.
    if button == "replan" {
        withdraw();
        app.show_window();
        if let Some(ReminderFiring { key, occurrence, .. }) = firings.into_iter().next() {
            app.model.send(ShellEvent::Due(lumenna_app::due::DueEvent::ReplanFiring { key, occurrence }));
        }
        return;
    }
    match app.model.device.answer_reminder(button, firings) {
        Ok(change) => {
            withdraw();
            app.model.tick();
            app.say(&lumenna_records::words::spoken(&change.announcement, &change.notices));
        }
        // Nothing changed, and the reminder is due yet.
        Err(error) => app.fail(error.message()),
    }
}

/// Opens what a reminder is about, as the app opens it: a task in hand in the list with its
/// details beside (the launch a search result gives), or the block on its day. `kind` is the
/// core's.
fn open_target(app: &App, kind: &str, target: &str, occurrence: &str) {
    app.show_window();
    if kind == "block" {
        app.show_block(target, occurrence.get(..10).unwrap_or(occurrence));
    } else if kind == "day" {
        // The day's own, its energy check-in or its briefing: the launch it names.
        app.model.send(ShellEvent::Launch(target.to_owned()));
    } else {
        // The task in hand in the list, and focus in its details, where its due time is.
        app.detail.focus_when_shown(target);
        app.model.send(ShellEvent::Launch(format!("task:{target}")));
    }
}

// ---------------------------------------------------------------------------------------
// A task's or block's list of reminders
// ---------------------------------------------------------------------------------------

/// The Reminders dialog: the target's reminders, each with its own actions (Change Time, Remove
/// Reminder: a button each, and every one on its menu),
/// and the list's (Add Reminder). Their questions are asked over it, and what the app says
/// while it is in front is said on its status line.
struct List {
    window: gtk::Window,
    status: gtk::Label,
    tree: Rc<Tree>,
    add: gtk::Button,
    change: gtk::Button,
    remove: gtk::Button,
    shown: RefCell<Option<ReminderList>>,
    landing: Landing,
    /// What to say once the window is in front, until it is.
    waiting: RefCell<Option<Vec<String>>>,
}

thread_local! {
    static OPEN: Each<List> = const { Each::new() };
}

fn send(event: ShellEvent) {
    if let Some(app) = crate::window::app() {
        app.model.send(event);
    }
}

/// The list's window, when it is in front: where its questions are asked from.
pub fn in_front() -> Option<gtk::Window> {
    OPEN.with(Each::open).map(|list| list.window.clone()).filter(GtkWindowExt::is_active)
}

/// Says `text` on the list, if it is open: whether it was.
pub fn say(text: &str) -> bool {
    let Some(list) = OPEN.with(Each::open) else { return false };
    if let Some(waiting) = list.waiting.borrow_mut().as_mut() {
        waiting.push(text.to_owned());
        return true;
    }
    list.status.set_label(text);
    crate::window::announce(&list.status, text);
    true
}

/// Draws the list the app has open: opens its window when it opens, closes it when the app
/// closes it.
pub fn draw(app: &App) {
    let view = app.model.view();
    let open = OPEN.with(Each::open);
    match (view.reminders.clone(), open) {
        (None, None) => {}
        (None, Some(list)) => {
            OPEN.with(|all| all.set(None));
            list.window.destroy();
        }
        (Some(reminders), open) => {
            let list = open.unwrap_or_else(|| {
                let list = build(app);
                OPEN.with(|all| all.set(Some(Rc::clone(&list))));
                list
            });
            list.show(app, reminders, &view.reminders_held);
        }
    }
}

impl List {
    fn show(&self, app: &App, reminders: ReminderList, held: &lumenna_app::HeldView) {
        let first = self.shown.borrow().is_none();
        let lines = app.model.lines();
        let items = reminders
            .reminders
            .iter()
            .enumerate()
            .map(|(at, reminder)| Item {
                key: reminder.id.clone(),
                text: lines.reminders.get(at).map_or_else(|| reminder.words.clone(), |line| line.text.clone()),
                ..Default::default()
            })
            .collect();
        // The list's own buttons, as the core titles them: Add Reminder, and a reminder's
        // Change Time and Remove Reminder, where one offers them.
        if let Some(add) = actions::find(&reminders.offered, &[ActionKind::New]) {
            self.add.set_label(&format!("{}…", add.title.replace('_', "__")));
        }
        if let Some(change) = reminders.reminders.iter().find_map(|reminder| actions::find(&reminder.offered, &[ActionKind::Edit])) {
            self.change.set_label(&format!("{}…", change.title.replace('_', "__")));
        }
        if let Some(remove) = reminders.reminders.iter().find_map(|reminder| actions::find(&reminder.offered, &[ActionKind::Delete])) {
            self.remove.set_label(&remove.title.replace('_', "__"));
        }
        if let Some(title) = app.model.view().reminders_title.as_ref().filter(|title| self.window.title().is_none_or(|shown| shown != title.as_str())) {
            self.window.set_title(Some(title));
        }
        let had_focus = self.tree.has_focus();
        let before: Vec<String> =
            self.shown.borrow().as_ref().map(|list| list.reminders.iter().map(|r| r.id.clone()).collect()).unwrap_or_default();
        let added = (!first).then(|| reminders.reminders.iter().map(|r| r.id.clone()).find(|id| !before.contains(id))).flatten();
        let rebuilt = self.tree.set(items);
        self.tree.fit(8);
        let empty = reminders.reminders.is_empty();
        if first {
            let said = lumenna_records::words::spoken(&reminders.announcement, &reminders.notices);
            self.status.set_label(&said);
            if let Some(waiting) = self.waiting.borrow_mut().as_mut() {
                waiting.push(said);
            }
            self.window.present();
            if empty {
                crate::prompts::focus_on(&self.add);
            } else {
                self.tree.focus();
            }
        }
        *self.shown.borrow_mut() = Some(reminders);
        // The last one removed: focus goes to Add Reminder, never nowhere.
        if empty && had_focus {
            self.add.grab_focus();
            return;
        }
        // A reminder just added: focus goes to it, where the person can hear what it says.
        if let Some(index) = added.and_then(|id| self.tree.index_of(&id)) {
            self.tree.focus();
            self.tree.select(index);
            return;
        }
        self.landing.land(&self.tree, &self.window, held.focus.as_deref(), held.landing, rebuilt);
    }

    /// Presses `id`, a key of the shared table, on the reminder chosen, held there so the change
    /// lands there: `open` changes its time and `delete` removes it. One of the defaults is refused
    /// by the app, which says why.
    fn press(&self, id: &str) {
        if let Some(key) = self.tree.selected().and_then(|index| self.tree.key(index)) {
            send(ShellEvent::KeyOn(ActingOn::Held(Side::Reminders, key), id.to_owned()));
        }
    }
}


fn build(app: &App) -> Rc<List> {
    // What it is for, as the core names it: "Reminders for Call the bank".
    let title = app.model.view().reminders_title.clone().unwrap_or_default();
    let status = gtk::Label::builder().xalign(0.0).wrap(true).build();
    let tree = Tree::new(&title);
    // Titled as the core titles them as the list is drawn (`List::show`); a reminder's own
    // before any reminder offers them, so no button goes nameless.
    let add = gtk::Button::new();
    let change = gtk::Button::with_label(&format!("{}…", lumenna_records::actions::CHANGE_TIME));
    let remove_title = lumenna_records::actions::remove_reminder("").title;
    let remove = gtk::Button::with_label(&remove_title);
    let close = gtk::Button::with_label(&crate::words().close);
    let buttons = gtk::Box::builder().spacing(8).margin_top(12).build();
    buttons.append(&add);
    buttons.append(&change);
    buttons.append(&remove);
    let spacer = gtk::Box::builder().hexpand(true).build();
    buttons.append(&spacer);
    buttons.append(&close);
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    body.append(&status);
    body.append(&tree.widget);
    body.append(&buttons);
    let window = gtk::Window::builder()
        .title(&title)
        .modal(true)
        .transient_for(&app.window)
        .destroy_with_parent(true)
        .default_width(420)
        .child(&body)
        .build();
    window.set_default_widget(Some(&close));
    let list = Rc::new(List {
        window: window.clone(),
        status,
        tree,
        add: add.clone(),
        change: change.clone(),
        remove: remove.clone(),
        shown: RefCell::new(None),
        landing: Landing::default(),
        waiting: RefCell::new(Some(Vec::new())),
    });
    {
        let weak = Rc::downgrade(&list);
        add.connect_clicked(move |_| {
            let Some(list) = weak.upgrade() else { return };
            let action = list.shown.borrow().as_ref().and_then(|shown| actions::find(&shown.offered, &[ActionKind::New]).cloned());
            if let Some(action) = action {
                send(ShellEvent::ActOn(ActingOn::Reminders, action));
            }
        });
    }
    for (button, id) in [(change, "open"), (remove, "delete")] {
        let weak = Rc::downgrade(&list);
        button.connect_clicked(move |_| {
            if let Some(list) = weak.upgrade() {
                list.press(id);
            }
        });
    }
    {
        let weak = Rc::downgrade(&list);
        list.tree.connect_activate(move |_| {
            if let Some(list) = weak.upgrade() {
                list.press("open");
            }
        });
    }
    {
        // The person's moves are the app's to know, so a change lands back on the row.
        let weak = Rc::downgrade(&list);
        list.tree.connect_selected(move |index| {
            let Some(list) = weak.upgrade() else { return };
            if let Some(key) = index.and_then(|index| list.tree.key(index)) {
                send(ShellEvent::Hold(Side::Reminders, key));
            }
        });
    }
    {
        let weak = Rc::downgrade(&list);
        list.tree.connect_key(move |key, modifiers, _| {
            let Some(list) = weak.upgrade() else { return glib::Propagation::Proceed };
            if matches!(key, gdk::Key::Delete | gdk::Key::KP_Delete) && modifiers.is_empty() {
                list.press("delete");
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    {
        let weak = Rc::downgrade(&list);
        list.tree.connect_menu(move |index, point| {
            let (Some(list), Some(app)) = (weak.upgrade(), crate::window::app()) else { return };
            let Some(shown) = list.shown.borrow().clone() else { return };
            let Some(reminder) = shown.reminders.get(index).cloned() else { return };
            // A reminder of the defaults offers nothing of its own: the list's own actions, then.
            let (offered, on) = if reminder.offered.is_empty() {
                (shown.offered.clone(), ActingOn::Reminders)
            } else {
                (reminder.offered.clone(), ActingOn::Held(Side::Reminders, reminder.id.clone()))
            };
            let (menu, group) = actions::menu(&offered, &on);
            app.popup(&menu, list.tree.view.upcast_ref(), point, Some(&group));
        });
    }
    close.connect_clicked(|_| send(ShellEvent::CloseReminders));
    let owner = crate::windows::owner();
    window.connect_close_request(move |_| {
        owner.run(|| send(ShellEvent::CloseReminders));
        glib::Propagation::Stop
    });
    let escape = gtk::EventControllerKey::new();
    escape.connect_key_pressed(|_, key, _, _| {
        if key == gdk::Key::Escape {
            send(ShellEvent::CloseReminders);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(escape);
    // What the list holds, and whether they are its own or the defaults, said once the
    // window is in front and Orca has read its title and focus, which would cut it off.
    let weak = Rc::downgrade(&list);
    let said = Cell::new(false);
    let owner = crate::windows::owner();
    window.connect_is_active_notify(move |window| {
        if !window.is_active() || said.replace(true) {
            return;
        }
        let weak = weak.clone();
        owner.run(|| crate::windows::later(std::time::Duration::from_millis(1000), move || {
            let Some(list) = weak.upgrade() else { return };
            for text in list.waiting.take().unwrap_or_default() {
                say(&text);
            }
        }));
    });
    list
}
