//! Adding or changing a block, in a form: the app's block form (`ViewModel::block_form`),
//! drawn as a window of its own while the app has it open.
//!
//! What the form holds, which fields it shows, what a kind brings with it and what saving
//! sends are the app's: each field typed or chosen goes to it (`BlockEvent::Field`), and the
//! fields are refilled from what it says — the three flags when the kind changes, Starts at when
//! a new block's day does — the one being typed in once the app is still (`fields`). A
//! field the form does not show now (Until while nothing repeats, Starts at while it is all day) is
//! hidden, not removed.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use lumenna_app::{BlockEvent, BlockFormView, ViewModel};
use lumenna_ffi::ShellEvent;
use lumenna_records::FieldKind;

use crate::fields::{Control, Filling};
use crate::prompts;
use crate::window::App;
use crate::windows::Each;

/// Each field's mnemonic, none used twice by fields shown together nor by the Save button: how long
/// it lasts in minutes and in days are never both shown, nor are the time to get there and the time
/// for it each day.
fn mnemonic(key: &str) -> char {
    match key {
        "title" => 'm',
        "date" => 'D',
        "start" => 'a',
        "minutes" => 'L',
        "kind" => 'K',
        "accepts_tasks" => 'T',
        "counts_capacity" => 'h',
        "anchored" => 'w',
        "repeat" => 'R',
        "until" => 'U',
        "all_day" => 's',
        "days" => 'L',
        "day_minutes" | "travel_minutes" => 'i',
        "location" => 'P',
        "link" => 'j',
        "min_minutes" => 'e',
        "task_filter" => 'f',
        "colour" => 'C',
        "emoji" => 'o',
        "hours" => 'y',
        "notes" => 'N',
        _ => '\0',
    }
}

/// A field's description: the core's hint, and for a line that completes how to have
/// it completed.
pub fn described(field: &lumenna_records::FormField) -> String {
    match field.syntax {
        Some(_) => format!("{} {}", field.hint, crate::words().completion_hint).trim().to_owned(),
        _ => field.hint.clone(),
    }
}

/// Whether focus is in a field: in its control, or in the picker beneath it.
fn holds_focus((control, with): &(Rc<Control>, Vec<gtk::Widget>)) -> bool {
    prompts::within(&control.widget()) || with.iter().any(prompts::within)
}

/// The form open.
struct Open {
    window: gtk::Window,
    heading: String,
    /// Each field's control, and what shows or hides with it (its label, its scroller).
    fields: HashMap<String, (Rc<Control>, Vec<gtk::Widget>)>,
    /// Whether the controls are being filled from the app, not typed.
    filling: Rc<Cell<bool>>,
    /// The app's count of refusals when one was last told, so each is told once.
    refusals: Cell<u32>,
}

thread_local! {
    static OPEN: Each<Open> = const { Each::new() };
}

/// Draws the form the app has open: opens its window when it opens, refills it as the app
/// changes it, closes it when the app closes it. Returns whether it left the field being typed in
/// as it was, to be written once the app is `still`.
pub fn draw(app: &App, view: &ViewModel, still: bool) -> bool {
    let open = OPEN.with(Each::open);
    match (&view.block_form, open) {
        (None, None) => false,
        (None, Some(open)) => {
            OPEN.with(|all| all.set(None));
            open.window.destroy();
            false
        }
        (Some(form), Some(open)) if open.heading == form.heading => fill(&open, form, view.refusals, still),
        (Some(form), before) => {
            // A new block saved while the person typed on is the same form, now changing it:
            // focus stays in the field it was in.
            let typing = before.as_ref().and_then(|open| open.fields.iter().find(|(_, field)| holds_focus(field)));
            let first = typing.map(|(key, _)| key).or_else(|| Some(&form.fields.first()?.key));
            let open = build(app, form, view.refusals);
            let held = fill(&open, form, view.refusals, still);
            open.window.present();
            if let Some((control, _)) = first.and_then(|key| open.fields.get(key)) {
                prompts::focus_on(&control.widget());
            }
            if let Some(before) = &before {
                before.window.destroy();
            }
            OPEN.with(|all| all.set(Some(open)));
            held
        }
    }
}

fn fill(open: &Rc<Open>, view: &BlockFormView, refusals: u32, still: bool) -> bool {
    open.filling.set(true);
    let filling = Filling::new(still);
    let shows = |key: &str| view.fields.iter().any(|field| field.key == key);
    // A field about to go with focus in it (its length in minutes or its start's clock, as it is
    // made all day by its mnemonic) leaves focus to the next one shown, which GTK would leave nowhere.
    let going = open.fields.iter().find(|(key, field)| !shows(key) && holds_focus(field));
    let going = going.map(|(key, _)| key.clone());
    for (key, (control, with)) in &open.fields {
        let shown = shows(key);
        control.widget().set_visible(shown);
        for widget in with {
            widget.set_visible(shown);
        }
        // A hint the app changed: the repetition kept by a rule the words cannot say.
        if let Some(field) = view.fields.iter().find(|field| &field.key == key)
            && !field.hint.is_empty()
        {
            control.widget().update_property(&[gtk::accessible::Property::Description(&described(field))]);
        }
        filling.write(control, &view.value(key));
    }
    if let Some(gone) = going {
        let after = lumenna_records::block_form().into_iter().map(|field| field.key).skip_while(|key| *key != gone);
        if let Some((control, _)) = after.into_iter().filter(|key| shows(key)).find_map(|key| open.fields.get(&key)) {
            control.widget().grab_focus();
        }
    }
    open.filling.set(false);
    // Each refusal is told once, the same words again too, and the form stays with what was typed
    // so it can be put right.
    if open.refusals.replace(refusals) != refusals
        && let Some(refusal) = &view.refusal
    {
        prompts::fail(&open.window, refusal);
    }
    filling.held()
}

fn build(app: &App, view: &BlockFormView, refusals: u32) -> Rc<Open> {
    let adding = view.fields.iter().any(|field| field.key == "date");
    // With the person's own fields it has, a line each where the app's form has them.
    let own = view.fields.iter().filter(|field| field.key.starts_with("field:"));
    let mut form = lumenna_records::block_form();
    if let Some(at) = form.iter().position(|field| field.key == lumenna_records::custom::ANOTHER) {
        form.splice(at..at, own.cloned());
    }
    let marked = |key: &str, label: &str| lumenna_app::devices::marked(label, mnemonic(key), '_');
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    // Whose the block is, where its source keeps fields of it to itself.
    let comes_from = view.comes_from.as_ref().map(|line| gtk::Label::builder().label(line).wrap(true).xalign(0.0).build());
    if let Some(comes_from) = &comes_from {
        body.append(comes_from);
    }
    let filling = Rc::new(Cell::new(false));
    let mut fields = HashMap::new();
    // Every field the core's form has, in its order, the ones this form never shows left out:
    // a new block's day only when adding, and one day's change only what one day can change.
    let once = view.second_column.is_none();
    for described in form.iter().filter(|field| (field.key != "date" || adding) && (!once || field.one_day)) {
        let key = described.key.clone();
        let mut with: Vec<gtk::Widget> = Vec::new();
        let control = Rc::new(match described.kind {
            // The kind, the colour, its hours for energy: one of the core's options.
            FieldKind::Choice => Control::choice(&described.options),
            FieldKind::Toggle => {
                let check = prompts::check(&marked(&key, &described.label));
                check.set_margin_top(4);
                Control::Flag(check)
            }
            FieldKind::Lines => Control::Notes(gtk::TextView::builder().accepts_tab(false).wrap_mode(gtk::WrapMode::WordChar).build()),
            _ => Control::Line(gtk::Entry::builder().activates_default(true).build()),
        });
        let widget = control.widget();
        if !matches!(*control, Control::Flag(_)) {
            let label = gtk::Label::builder().label(marked(&key, &described.label)).use_underline(true).xalign(0.0).margin_top(6).build();
            label.set_mnemonic_widget(Some(&widget));
            body.append(&label);
            with.push(label.upcast());
        }
        if !described.hint.is_empty() {
            widget.update_property(&[gtk::accessible::Property::Description(&self::described(described))]);
        }
        // Tasks from is the filter language: it completes as the list's filter does.
        if let (Control::Line(entry), Some(syntax)) = (&*control, described.syntax) {
            crate::completion::attach(entry, crate::completion::Source::Text(syntax));
        }
        match &*control {
            Control::Notes(notes) => {
                prompts::leaves_on_tab(notes);
                let scroller = gtk::ScrolledWindow::builder()
                    .child(notes)
                    .min_content_height(64)
                    .hscrollbar_policy(gtk::PolicyType::Never)
                    .has_frame(true)
                    .build();
                body.append(&scroller);
                with.push(scroller.upcast());
            }
            Control::Line(entry) => {
                body.append(&widget);
                // A day or a time has GTK's own picker beneath its line, filling it.
                let picker: Option<gtk::Widget> = match described.kind {
                    FieldKind::Date => Some(crate::pickers::calendar(entry, None).upcast()),
                    FieldKind::Time => Some(crate::pickers::clock(entry, None, None).upcast()),
                    _ => None,
                };
                if let Some(picker) = picker {
                    body.append(&picker);
                    with.push(picker);
                }
            }
            _ => body.append(&widget),
        }
        // Each field typed or chosen goes to the app.
        {
            let filling = Rc::clone(&filling);
            let key = key.clone();
            control.connect_changed(move |value| {
                if filling.get() {
                    return;
                }
                if let Some(app) = crate::window::app() {
                    app.model.send(ShellEvent::Block(BlockEvent::Field { key: key.clone(), value }));
                }
            });
        }
        fields.insert(key, (control, with));
    }
    // The app's word for the button; its mnemonic this app's, clear of every field's.
    let yes = lumenna_app::devices::marked(&view.yes, 'v', '_');
    let ok = gtk::Button::with_mnemonic(&yes);
    ok.add_css_class("suggested-action");
    let cancel = gtk::Button::with_label(&crate::words().cancel);
    let buttons = gtk::Box::builder().spacing(8).halign(gtk::Align::End).margin_top(12).build();
    buttons.append(&cancel);
    buttons.append(&ok);
    body.append(&buttons);
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&body)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(640)
        .build();
    let window = gtk::Window::builder()
        .title(&view.heading)
        .modal(true)
        .transient_for(&app.window)
        .destroy_with_parent(true)
        .default_width(440)
        .child(&scrolled)
        .build();
    window.set_default_widget(Some(&ok));
    if let Some(comes_from) = &comes_from {
        window.update_relation(&[gtk::accessible::Relation::DescribedBy(&[comes_from.upcast_ref()])]);
    }
    let send = |event: BlockEvent| {
        if let Some(app) = crate::window::app() {
            app.model.send(ShellEvent::Block(event));
        }
    };
    ok.connect_clicked(move |_| send(BlockEvent::Save));
    cancel.connect_clicked(move |_| send(BlockEvent::Cancel));
    let owner = crate::windows::owner();
    window.connect_close_request(move |_| {
        owner.run(|| send(BlockEvent::Cancel));
        glib::Propagation::Stop
    });
    let escape = gtk::EventControllerKey::new();
    escape.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            send(BlockEvent::Cancel);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(escape);
    Rc::new(Open { window, heading: view.heading.clone(), fields, filling, refusals: Cell::new(refusals) })
}
