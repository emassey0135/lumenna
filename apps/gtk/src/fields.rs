//! The fields a form holds, the details' and the block form's alike: each control read and
//! written as the text the app takes a field as.
//!
//! What the app holds is written into a control wherever it differs. The one being typed in waits
//! until the app is still, since a turn before then can come from typing a moment old, and writing
//! it back would undo what was typed since.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use lumenna_records::Choice;

use crate::prompts::within;

/// A field's control.
pub enum Control {
    Line(gtk::Entry),
    /// One of these choices, by their identifiers in the order it lists them.
    Choice(gtk::DropDown, RefCell<Vec<String>>),
    Flag(gtk::CheckButton),
    Notes(gtk::TextView),
}

/// One writing of a form's fields from what the app holds.
pub struct Filling {
    /// Whether the app is still, so what it holds is no older than what was typed.
    pub still: bool,
    /// Whether a field being typed in was left as it is, to be written once the app is still.
    held: Cell<bool>,
}

impl Filling {
    pub const fn new(still: bool) -> Self {
        Self { still, held: Cell::new(false) }
    }

    pub const fn held(&self) -> bool {
        self.held.get()
    }

    /// Writes `value` into `control` where it differs. A flag is always written: it changes whole,
    /// never a letter at a time.
    pub fn write(&self, control: &Control, value: &str) {
        if control.value() == value {
            return;
        }
        let typing = within(&control.widget());
        if typing && !self.still && !matches!(control, Control::Flag(_)) {
            self.held.set(true);
            return;
        }
        match control {
            Control::Line(entry) => {
                entry.set_text(value);
                if typing {
                    // Where typing would go on, not at the start.
                    entry.set_position(-1);
                }
            }
            Control::Choice(choice, ids) => choice.set_selected(position(&ids.borrow(), value)),
            Control::Flag(check) => check.set_active(value == "true"),
            Control::Notes(notes) => {
                let buffer = notes.buffer();
                buffer.set_text(value);
                if typing {
                    buffer.place_cursor(&buffer.end_iter());
                }
            }
        }
    }
}

/// Where `id` is among `ids`: nothing chosen where it is none of them.
fn position(ids: &[String], id: &str) -> u32 {
    ids.iter().position(|known| known == id).and_then(|at| u32::try_from(at).ok()).unwrap_or(gtk::INVALID_LIST_POSITION)
}

impl Control {
    /// A choice of the core's options, which never change.
    pub fn choice(options: &[Choice]) -> Self {
        let titles: Vec<&str> = options.iter().map(|option| option.title.as_str()).collect();
        let ids = options.iter().map(|option| option.id.clone()).collect();
        Self::Choice(gtk::DropDown::from_strings(&titles), RefCell::new(ids))
    }

    pub fn widget(&self) -> gtk::Widget {
        match self {
            Self::Line(entry) => entry.clone().upcast(),
            Self::Choice(choice, _) => choice.clone().upcast(),
            Self::Flag(check) => check.clone().upcast(),
            Self::Notes(notes) => notes.clone().upcast(),
        }
    }

    /// What it holds, as the app takes a field: a flag as `true` or `false`.
    pub fn value(&self) -> String {
        match self {
            Self::Line(entry) => entry.text().to_string(),
            Self::Choice(choice, ids) => ids.borrow().get(choice.selected() as usize).cloned().unwrap_or_default(),
            Self::Flag(check) => check.is_active().to_string(),
            Self::Notes(notes) => {
                let buffer = notes.buffer();
                buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string()
            }
        }
    }

    /// Hands `changed` what it holds whenever that changes, typed or written.
    pub fn connect_changed(self: &Rc<Self>, changed: impl Fn(String) + 'static) {
        let weak = Rc::downgrade(self);
        let changed = move || {
            if let Some(control) = weak.upgrade() {
                changed(control.value());
            }
        };
        match &**self {
            Self::Line(entry) => drop(entry.connect_changed(move |_| changed())),
            Self::Choice(choice, _) => drop(choice.connect_selected_notify(move |_| changed())),
            Self::Flag(check) => drop(check.connect_toggled(move |_| changed())),
            Self::Notes(notes) => drop(notes.buffer().connect_changed(move |_| changed())),
        }
    }
}
