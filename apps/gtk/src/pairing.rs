//! Pairing this computer with another of the person's devices: the app's pairing screen
//! (`DevicesView::pairing`), drawn as a dialog over Settings while the app has it open.
//!
//! On one network both look, and DNS-SD does the rest. Anywhere else, one waits with a code and
//! the other enters it. Either way both show the same three words, and only if the person says
//! they match on both does anything get paired — the one mechanism for every platform. Running
//! it, the code shown, the words and how it ended are the app's; this asks the words and sends
//! what the person does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::AdwDialogExt;
use gtk::prelude::*;
use gtk::{gdk, glib};
use lumenna_app::devices::marked;
use lumenna_app::{DevicesEvent, PairEvent};
use lumenna_ffi::ShellEvent;
use lumenna_records::PairingWords;

use crate::prompts;
use crate::window::{App, spawn};
use crate::windows::Each;

fn send(event: PairEvent) {
    if let Some(app) = crate::window::app() {
        app.model.send(ShellEvent::Devices(DevicesEvent::Pair(event)));
    }
}

struct Dialog {
    window: gtk::Window,
    /// Finds a device on this network, where the words name it.
    find: Option<gtk::Button>,
    wait: gtk::Button,
    my_code_label: gtk::Label,
    my_code: gtk::Entry,
    copy_code: gtk::Button,
    their_code: gtk::Entry,
    with_code: gtk::Button,
    cancel: gtk::Button,
    status: gtk::Label,
    /// Whether the person gave up while a pairing ran: the screen closes once it has stopped.
    closing: Cell<bool>,
    /// The question about words the app asks now, by its number (`PairingView::number`): each is
    /// asked once.
    asked: Cell<Option<u32>>,
    /// That question's dialog, while it is open: closed when the app asks it no more.
    question: RefCell<Option<adw::AlertDialog>>,
    /// The problem last drawn, so the need for a code is told once.
    problem: RefCell<Option<String>>,
    /// Whether the code shown was drawn yet, so focus goes to it once.
    shown_code: Cell<bool>,
    /// Whether a pairing was running when last drawn.
    running: Cell<bool>,
    /// The screen's words, the app's, as this computer is called in them.
    words: PairingWords,
}

thread_local! {
    static OPEN: Each<Dialog> = const { Each::new() };
}

/// Says `text` on the dialog's status line, if it is open: whether it was.
pub fn say(text: &str) -> bool {
    let Some(dialog) = OPEN.with(Each::open) else { return false };
    // The need for a code is told in an alert of its own.
    if text == dialog.words.need_code {
        return true;
    }
    dialog.status.set_label(text);
    crate::window::announce(&dialog.status, text);
    true
}

/// Draws the pairing screen the app has open, over `parent`.
pub fn draw(app: &App, view: Option<&lumenna_app::network::PairingView>, words: &PairingWords, parent: &gtk::Window) {
    let open = OPEN.with(Each::open);
    match (view, open) {
        (None, None) => {}
        (None, Some(_)) => close(),
        (Some(view), open) => {
            let dialog = open.unwrap_or_else(|| {
                let dialog = build(parent, words.clone());
                OPEN.with(|all| all.set(Some(Rc::clone(&dialog))));
                dialog.window.present();
                prompts::focus_on(dialog.first());
                dialog
            });
            dialog.show(app, view);
        }
    }
}

/// Closes the screen, if it is open: the app has closed it, or Settings, which it is over, goes.
pub fn close() {
    if let Some(dialog) = OPEN.with(Each::open) {
        OPEN.with(|all| all.set(None));
        dialog.take_back();
        dialog.window.destroy();
    }
}

impl Dialog {
    fn show(self: &Rc<Self>, _app: &App, view: &lumenna_app::network::PairingView) {
        let was_running = self.running.replace(view.running);
        // While it looks or waits, another way may be chosen, or a code entered: that gives up what
        // is under way. Left as they are while words are asked about, the question being over
        // them, so that focus is where it was if they are taken back.
        if view.words.is_none() {
            let may = !view.running || view.waiting;
            let cancel: [&gtk::Widget; 1] = [self.cancel.upcast_ref()];
            if let Some(find) = &self.find {
                prompts::set_sensitive(find, may, &cancel);
            }
            prompts::set_sensitive(&self.wait, may, &cancel);
            prompts::set_sensitive(&self.their_code, may, &cancel);
            prompts::set_sensitive(&self.with_code, may, &cancel);
        }
        let code = view.mine.clone().unwrap_or_default();
        if self.my_code.text() != code {
            self.my_code.set_text(&code);
        }
        let showing = view.mine.is_some();
        self.my_code_label.set_visible(showing);
        self.my_code.set_visible(showing);
        self.copy_code.set_visible(showing);
        if showing && !self.shown_code.replace(true) {
            self.my_code.grab_focus();
        }
        if !showing {
            self.shown_code.set(false);
        }
        if !view.running && was_running {
            if self.closing.take() {
                send(PairEvent::Cancel);
                return;
            }
            // Back to the start, unless the person is at what they would do next.
            let near = [self.wait.upcast_ref::<gtk::Widget>(), self.their_code.upcast_ref(), self.with_code.upcast_ref()];
            if !near.iter().any(|widget| prompts::within(*widget)) {
                self.first().grab_focus();
            }
        }
        // The need for a code is told, then the person is back at the field for it.
        let need = self.words.need_code.clone();
        let told = self.problem.replace(view.problem.clone());
        if view.problem.as_deref() == Some(need.as_str()) && told.as_deref() != Some(need.as_str()) {
            let dialog = Rc::clone(self);
            spawn(async move {
                prompts::tell(&dialog.window, &need).await;
                prompts::focus_on(&dialog.their_code);
            });
        }
        // The words, asked about once each time they come: whether they match on the other device.
        let asked = view.words.as_ref().map(|_| view.number);
        if self.asked.replace(asked) != asked {
            self.take_back();
            if let Some(number) = asked {
                // The question whole, as the core words it: what it asks, then the words.
                self.ask(number, view.matching.clone().unwrap_or_default());
            }
        }
    }

    /// Asks whether the words of question `number` match, in `detail`, and says what was answered.
    /// One taken back answers nothing, however it closed.
    fn ask(self: &Rc<Self>, number: u32, detail: String) {
        let dialog = Rc::clone(self);
        spawn(async move {
            // Taken back before it could be asked, a menu having been open.
            if dialog.asked.get() != Some(number) {
                return;
            }
            let said = &dialog.words;
            let question = prompts::question(&said.match_title, &detail, &said.match_no, &said.match_yes);
            dialog.question.replace(Some(question.clone()));
            let matched = prompts::yes_to(&dialog.window, &question).await;
            if dialog.asked.get() == Some(number) {
                dialog.question.replace(None);
                send(PairEvent::Answer { number, matched });
            }
        });
    }

    /// Closes the question open, if one is: the app says why it is asked no more.
    fn take_back(&self) {
        if let Some(question) = self.question.take() {
            question.force_close();
        }
    }

    /// The first thing to do here.
    fn first(&self) -> &gtk::Button {
        self.find.as_ref().unwrap_or(&self.wait)
    }

    /// Gives up: the pairing under way, and then the screen.
    fn give_up(&self) {
        if self.running.get() {
            self.closing.set(true);
        }
        send(PairEvent::Cancel);
    }
}

fn build(parent: &gtk::Window, words: PairingWords) -> Rc<Dialog> {
    let intro = gtk::Label::builder().label(&words.intro).wrap(true).xalign(0.0).build();
    let find = words.find.as_ref().map(|find| gtk::Button::with_mnemonic(&marked(find, 'F', '_')));
    let wait = gtk::Button::with_mnemonic(&marked(&words.wait, 'W', '_'));
    let my_code = gtk::Entry::builder().editable(false).visible(false).build();
    let my_code_label = gtk::Label::builder().label(marked(&words.my_code, 'c', '_')).use_underline(true).xalign(0.0).visible(false).build();
    my_code_label.set_mnemonic_widget(Some(&my_code));
    let copy_code = gtk::Button::builder().label(&words.copy_code).visible(false).halign(gtk::Align::Start).build();
    let their_code = gtk::Entry::builder().activates_default(false).build();
    let their_label = gtk::Label::builder().label(marked(&words.their_code, 'o', '_')).use_underline(true).xalign(0.0).build();
    their_label.set_mnemonic_widget(Some(&their_code));
    let with_code = gtk::Button::with_mnemonic(&marked(&words.join, 'P', '_'));
    let status = gtk::Label::builder().wrap(true).xalign(0.0).build();
    let cancel = gtk::Button::with_mnemonic(&lumenna_app::devices::marked(&crate::words().cancel, 'C', '_'));
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    body.append(&intro);
    if let Some(find) = &find {
        find.set_halign(gtk::Align::Start);
        find.connect_clicked(|_| send(PairEvent::Find));
        body.append(find);
    }
    for widget in [
        wait.upcast_ref::<gtk::Widget>(),
        my_code_label.upcast_ref(),
        my_code.upcast_ref(),
        copy_code.upcast_ref(),
        their_label.upcast_ref(),
        their_code.upcast_ref(),
        with_code.upcast_ref(),
        status.upcast_ref(),
    ] {
        body.append(widget);
    }
    cancel.set_halign(gtk::Align::End);
    body.append(&cancel);
    wait.set_halign(gtk::Align::Start);
    with_code.set_halign(gtk::Align::Start);
    let window = gtk::Window::builder()
        .title(&words.title)
        .modal(true)
        .transient_for(parent)
        .destroy_with_parent(true)
        .default_width(480)
        .child(&body)
        .build();
    let dialog = Rc::new(Dialog {
        window: window.clone(),
        find,
        wait: wait.clone(),
        my_code_label,
        my_code: my_code.clone(),
        copy_code: copy_code.clone(),
        their_code: their_code.clone(),
        with_code: with_code.clone(),
        cancel: cancel.clone(),
        status,
        closing: Cell::new(false),
        asked: Cell::new(None),
        question: RefCell::new(None),
        problem: RefCell::new(None),
        shown_code: Cell::new(false),
        running: Cell::new(false),
        words,
    });
    wait.connect_clicked(|_| send(PairEvent::Wait));
    {
        let weak = Rc::downgrade(&dialog);
        copy_code.connect_clicked(move |_| {
            if let Some(dialog) = weak.upgrade() {
                dialog.my_code.clipboard().set_text(&dialog.my_code.text());
                say(&dialog.words.copied);
            }
        });
    }
    // The code typed or pasted is the app's to keep; the clipboard is never read unasked:
    // nobody could tell it was, and it would send whatever happened to be copied.
    their_code.connect_changed(|entry| send(PairEvent::Code(entry.text().to_string())));
    with_code.connect_clicked(|_| send(PairEvent::Join));
    their_code.connect_activate(|_| send(PairEvent::Join));
    {
        let weak = Rc::downgrade(&dialog);
        cancel.connect_clicked(move |_| {
            if let Some(dialog) = weak.upgrade() {
                dialog.give_up();
            }
        });
    }
    {
        let (weak, owner) = (Rc::downgrade(&dialog), crate::windows::owner());
        window.connect_close_request(move |_| {
            if let Some(dialog) = weak.upgrade() {
                owner.run(|| dialog.give_up());
            }
            glib::Propagation::Stop
        });
    }
    let escape = gtk::EventControllerKey::new();
    {
        let weak = Rc::downgrade(&dialog);
        escape.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if let Some(dialog) = weak.upgrade() {
                    dialog.give_up();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    window.add_controller(escape);
    dialog
}
