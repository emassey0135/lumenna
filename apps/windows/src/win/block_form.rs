//! Adding or changing a block, drawn from the app's block form (`view.block_form`): what it is
//! for, which fields it shows, what they hold and why saving was refused are the app's.
//!
//! Every setting a block has, in two columns: what it is, when and where on the left, and how it
//! repeats and behaves on the right. What a block with a time of day has and one without has not
//! share their places (how long it lasts, in minutes or in days), since only one is shown. The
//! flags start from the kind, and follow it while it changes; a new block's start follows its
//! day until the person changes it. The form for one day of a repeating block has only the
//! left column: that is all one day can change. Until shows only while it repeats.
//!
//! What is typed goes to the app as it is typed; Save is the app's, which sends only what
//! changed and closes the form, or keeps it open with why. The dialog closes when the app's
//! form does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use lumenna_app::{BlockEvent, BlockFormView, ViewModel};
use lumenna_ffi::ShellEvent;
use lumenna_records::{Choice, FieldKind, FormField, block_form, custom};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBN_SELCHANGE,
    CBS_DROPDOWNLIST, EN_CHANGE, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_NUMBER, ES_WANTRETURN, EndDialog, IDCANCEL,
    IDOK, WS_BORDER, WS_TABSTOP, WS_VSCROLL,
};
use windows::core::HSTRING;

use super::app::{self, App};
use super::dialog::{self, Class, Dialog, Template};
use super::{a11y, completion, controls, picker, prompts};
use crate::devices;

const TITLE: u16 = 100;
const START: u16 = 101;
const MINUTES: u16 = 102;
const KIND: u16 = 103;
const REPEAT: u16 = 104;
const DATE: u16 = 105;
const TAKES_TASKS: u16 = 106;
const CAPACITY: u16 = 107;
const ANCHORED: u16 = 108;
const UNTIL: u16 = 109;
const SHORTEST: u16 = 110;
const FILTER: u16 = 111;
const COLOUR: u16 = 112;
const NOTES: u16 = 113;
const EMOJI: u16 = 114;
const HOURS: u16 = 115;
const ALL_DAY: u16 = 116;
const DAYS: u16 = 117;
const DAY_MINUTES: u16 = 118;
const LOCATION: u16 = 119;
const START_PICKER: u16 = 120;
const DATE_PICKER: u16 = 121;
const TRAVEL: u16 = 122;
const LINK: u16 = 123;
const ANOTHER_FIELD: u16 = 124;
/// The first of the person's own fields the block has, the rest after it.
const OWN: u16 = 200;

/// The fields a picker fills, beside them: its key, the field, the picker and what it picks.
const PICKERS: [(&str, u16, u16, picker::Kind); 2] =
    [("start", START, START_PICKER, picker::Kind::Time), ("date", DATE, DATE_PICKER, picker::Kind::Date)];

/// How wide a picker is, beside its field, in dialog units.
const PICKER: i16 = 80;

/// Each field's control, by the key the core's `block_form()` names it by, with the letter
/// that is its access key here: the words are the core's, the keys this dialog's. A letter is used
/// twice only by two fields never shown together.
const FIELDS: [(&str, u16, char); 23] = [
    ("title", TITLE, 'N'),
    ("all_day", ALL_DAY, 's'),
    ("start", START, 'a'),
    ("minutes", MINUTES, 'L'),
    ("days", DAYS, 'L'),
    ("day_minutes", DAY_MINUTES, 'i'),
    ("location", LOCATION, 'P'),
    ("travel_minutes", TRAVEL, 'i'),
    ("link", LINK, 'j'),
    ("kind", KIND, 'K'),
    ("accepts_tasks", TAKES_TASKS, 'T'),
    ("counts_capacity", CAPACITY, 'C'),
    ("anchored", ANCHORED, 'h'),
    ("date", DATE, 'D'),
    ("repeat", REPEAT, 'R'),
    ("until", UNTIL, 'U'),
    ("min_minutes", SHORTEST, 'g'),
    ("task_filter", FILTER, 'f'),
    ("colour", COLOUR, 'o'),
    ("emoji", EMOJI, 'm'),
    ("hours", HOURS, 'y'),
    ("notes", NOTES, 'e'),
    (custom::ANOTHER, ANOTHER_FIELD, '\0'),
];

/// The fields that are one of the core's choices, each a drop-down list.
const CHOICES: [(&str, u16); 3] = [("kind", KIND), ("colour", COLOUR), ("hours", HOURS)];

fn is_choice(key: &str) -> bool {
    CHOICES.iter().any(|(choice, _)| *choice == key)
}

/// The fields that are yes or no, each a check box.
fn is_check(key: &str) -> bool {
    matches!(key, "all_day" | "accepts_tasks" | "counts_capacity" | "anchored")
}

/// A column's width, and where the second starts, in dialog units.
const COLUMN: i16 = 216;
const RIGHT: i16 = 7 + COLUMN + 14;

/// What a choice of the form offers (the kinds a block can be, its colours, its energy), as the
/// core names them.
fn options(key: &str) -> Vec<Choice> {
    block_form().into_iter().find(|f| f.key == key).map(|f| f.options).unwrap_or_default()
}

/// The form open, while it is.
pub struct Form {
    hwnd: Cell<HWND>,
    /// What it was first drawn from: its heading, its button, and which fields it can show.
    first: BlockFormView,
    /// The fields it has controls for: what the app shows, and while a series' form, what it
    /// shows only while the block repeats.
    keys: Vec<String>,
    /// The fields are being written from the app, not typed.
    filling: Cell<bool>,
    /// The app's count of refusals when one was last said (`ViewModel::refusals`), so each is
    /// said once.
    refusals: Cell<u32>,
    /// Whether the app has closed it.
    closed: Cell<bool>,
    /// Each field's description as last set.
    hints: RefCell<std::collections::HashMap<String, String>>,
}


impl Form {
    /// The dialog, once it exists.
    pub fn window(&self) -> Option<HWND> {
        Some(self.hwnd.get()).filter(|hwnd| !hwnd.is_invalid())
    }

    fn once(&self) -> bool {
        self.first.second_column.is_none()
    }

    fn has(&self, key: &str) -> bool {
        self.keys.iter().any(|k| k == key)
    }

    /// Each field it can have a control for, by its key, with that control's number: the core's, then
    /// the person's own.
    fn controls(&self) -> impl Iterator<Item = (&str, u16)> {
        FIELDS.iter().map(|(key, id, _)| (*key, *id)).chain(self.own().zip(OWN..).map(|(field, id)| (field.key.as_str(), id)))
    }

    /// The person's own fields the block had as the form opened: one it is given goes with the save
    /// that closes it.
    fn own(&self) -> impl Iterator<Item = &FormField> {
        self.first.fields.iter().filter(|field| field.key.starts_with("field:"))
    }

    /// The core's words for a field, and whether it is a check box.
    fn field(&self, key: &str) -> Option<FormField> {
        self.first.fields.iter().find(|f| f.key == key).cloned().or_else(|| block_form().into_iter().find(|f| f.key == key))
    }

    /// Draws the app's form as it now is, or closes the dialog when the app has closed it.
    /// Returns whether it held back the field being typed in, for once the app is `still`.
    pub fn draw(&self, app: &App, now: &ViewModel, still: bool) -> bool {
        let hwnd = self.hwnd.get();
        if hwnd.is_invalid() {
            return false;
        }
        let Some(view) = &now.block_form else {
            if !self.closed.replace(true) {
                unsafe {
                    let _ = EndDialog(hwnd, 1);
                }
            }
            return false;
        };
        // A new block typed on as it was saved is changed from here on.
        controls::set_text(hwnd, &view.heading);
        controls::set_text(dialog::item(hwnd, IDOK.0 as u16), &view.yes);
        let typing = self.fill(hwnd, view, still);
        // A refusal is said once, after this turn, over the form, which stays as typed.
        if self.refusals.replace(now.refusals) != now.refusals
            && let Some(refusal) = view.refusal.clone()
        {
            app.defer(move |app| prompts::fail(app.block_form_window().unwrap_or(app.main), &crate::speech::sentence(&refusal)));
        }
        typing
    }

    /// The fields as the app holds them: which are shown, and what each holds, written only
    /// where it differs, so the caret in a field being typed in stays put.
    fn fill(&self, hwnd: HWND, view: &BlockFormView, still: bool) -> bool {
        self.filling.set(true);
        self.show_fields(hwnd, view);
        let mut typing = false;
        for (key, id) in self.controls() {
            if !self.has(key) {
                continue;
            }
            let control = dialog::item(hwnd, id);
            let shown = view.fields.iter().find(|f| f.key == key);
            let picked = picker_of(hwnd, key);
            // What it takes, read with it: set again only when the app words it otherwise.
            if let Some(field) = shown
                && !field.hint.is_empty()
                && self.hints.borrow().get(key) != Some(&field.hint)
            {
                a11y::set_description(control, &field.hint);
                self.hints.borrow_mut().insert(key.to_owned(), field.hint.clone());
            }
            // A multi-line edit control breaks lines at CR LF.
            let held = view.value(key).replace("\r\n", "\n").replace('\n', "\r\n");
            match key {
                key if is_choice(key) => {
                    // A colour the palette lacks, stored before it, is said by the app and
                    // shows here as none chosen.
                    let at = options(key).iter().position(|k| k.id.eq_ignore_ascii_case(&held));
                    if usize::try_from(controls::send(control, CB_GETCURSEL, 0, 0)).ok() != at {
                        controls::send(control, CB_SETCURSEL, at.unwrap_or(usize::MAX), 0);
                    }
                }
                key if is_check(key) => {
                    if controls::checked(control) != (held == "true") {
                        controls::check(control, held == "true");
                    }
                }
                _ => typing |= controls::write_typed(control, &held, still),
            }
            if let Some((picker, kind)) = picked {
                picker::show(picker, kind, &controls::text(control));
            }
        }
        self.filling.set(false);
        typing
    }

    /// Shows the fields the app shows and hides the rest: Until comes and goes as the block repeats
    /// or not, and its times as it is all day or not. Focus in one that goes moves to the next one
    /// shown before it does, which would leave focus nowhere.
    fn show_fields(&self, hwnd: HWND, view: &BlockFormView) {
        let (shown, gone): (Vec<_>, Vec<_>) =
            self.controls().filter(|(key, _)| self.has(key)).partition(|(key, _)| view.fields.iter().any(|field| field.key == *key));
        let show = |fields: &[(&str, u16)], shown: bool| {
            for (key, id) in fields {
                let control = dialog::item(hwnd, *id);
                for control in [control, label_of(hwnd, control)] {
                    controls::show(control, shown);
                    // A hidden control's access key still works unless it is disabled too.
                    controls::enable(control, shown);
                }
                if let Some((picker, _)) = picker_of(hwnd, key) {
                    controls::show(picker, shown);
                }
            }
        };
        show(&shown, true);
        let focused = controls::focused();
        let left = gone.iter().find(|(key, id)| dialog::item(hwnd, *id) == focused || picker_of(hwnd, key).is_some_and(|(picker, _)| picker == focused));
        if let Some((left, _)) = left {
            let mut after = self.controls().skip_while(|(key, _)| key != left);
            if let Some((_, id)) = after.find(|field| shown.contains(field)) {
                controls::focus(dialog::item(hwnd, id));
            }
        }
        show(&gone, false);
    }

    /// What a control now holds, as the app takes it: a flag as `true` or `false`, a choice as
    /// its identifier, the notes with plain line ends.
    fn read(&self, hwnd: HWND, key: &str, id: u16) -> String {
        let control = dialog::item(hwnd, id);
        match key {
            key if is_choice(key) => {
                let at = usize::try_from(controls::send(control, CB_GETCURSEL, 0, 0)).ok();
                let fallback = if key == "kind" { "work" } else { "" };
                at.and_then(|i| options(key).get(i).map(|k| k.id.clone())).unwrap_or_else(|| fallback.to_owned())
            }
            key if is_check(key) => controls::checked(control).to_string(),
            _ => controls::text(control).replace("\r\n", "\n"),
        }
    }
}

/// The picker beside the field `key`, and what it picks, where it has one.
fn picker_of(hwnd: HWND, key: &str) -> Option<(HWND, picker::Kind)> {
    PICKERS.iter().find(|(field, _, _, _)| *field == key).map(|(_, _, picker, kind)| (dialog::item(hwnd, *picker), *kind))
}

/// The static label made just before a control: what names it, shown and hidden with it.
fn label_of(hwnd: HWND, control: HWND) -> HWND {
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindow(control, windows::Win32::UI::WindowsAndMessaging::GW_HWNDPREV)
            .ok()
            .filter(|previous| windows::Win32::UI::WindowsAndMessaging::GetParent(*previous).ok() == Some(hwnd))
            .filter(|previous| controls::class(*previous).eq_ignore_ascii_case("Static"))
            .unwrap_or_default()
    }
}

impl Dialog for Form {
    fn template(&self) -> Template {
        let field = |template: Template, label: &str, id: u16, style: u32, x: i16, y: i16| {
            let template = template.item(Class::Static, label, u16::MAX, 0, x, y, COLUMN, 9);
            // A day or a time has the system's picker beside it, after it in tab order.
            match PICKERS.iter().find(|(_, field, _, _)| *field == id) {
                Some((_, _, picker, kind)) => template
                    .item(Class::Edit, "", id, style | WS_BORDER.0 | WS_TABSTOP.0, x, y + 10, COLUMN - PICKER - 4, 14)
                    .named(picker::CLASS, "", *picker, kind.style(), x + COLUMN - PICKER, y + 10, PICKER, 14),
                None => template.item(Class::Edit, "", id, style | WS_BORDER.0 | WS_TABSTOP.0, x, y + 10, COLUMN, 14),
            }
        };
        let check = |template: Template, label: &str, id: u16, y: i16| {
            template.item(Class::Button, label, id, BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0, 7, y, COLUMN, 10)
        };
        // A field's name as the core gives it, with this dialog's access key; a colon before a
        // field, none on a check box.
        let label = |key: &str, colon: bool| {
            let name = self.field(key).map_or_else(|| key.to_owned(), |f| f.label);
            let letter = FIELDS.iter().find(|(k, _, _)| *k == key).map_or('\0', |(_, _, l)| *l);
            format!("{}{}", devices::marked(&name, letter, '&'), if colon { ":" } else { "" })
        };
        let line = ES_AUTOHSCROLL as u32;
        let right = !self.once();
        let width = if right { RIGHT + COLUMN + 7 } else { 7 + COLUMN + 7 };
        let mut template = Template::new(&self.first.heading, width, 10);

        // What it is and when.
        let mut y = 7;
        // Whose the block is, over it all, where its source keeps fields of it to itself.
        let top = if let Some(comes_from) = &self.first.comes_from {
            template = template.item(Class::Static, &comes_from.replace('&', "&&"), u16::MAX, 0, 7, y, width - 14, 26);
            y += 30;
            y
        } else {
            y
        };
        if self.has("title") {
            template = field(template, &label("title", true), TITLE, line, 7, y);
            y += 28;
        }
        if self.has("date") {
            template = field(template, &label("date", true), DATE, line, 7, y);
            y += 28;
        }
        if self.has("all_day") {
            template = check(template, &label("all_day", false), ALL_DAY, y);
            y += 14;
        }
        // When and how long, by the clock or in days: each pair in one place. One day of a block with
        // no time of day has neither.
        for (timed, days, style) in [(("start", START), ("days", DAYS), line), (("minutes", MINUTES), ("day_minutes", DAY_MINUTES), ES_NUMBER as u32)] {
            let here = [(timed, style), (days, ES_NUMBER as u32)].into_iter().filter(|((key, _), _)| self.has(key));
            let before = y;
            for ((key, id), style) in here {
                template = field(template, &label(key, true), id, style, 7, before);
                y = before + 28;
            }
        }
        if self.has("kind") {
            template = template
                .item(Class::Static, &label("kind", true), u16::MAX, 0, 7, y, COLUMN, 9)
                .item(Class::ComboBox, "", KIND, CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0 | WS_TABSTOP.0, 7, y + 10, COLUMN, 60);
            y += 30;
        }
        for (key, id) in [("accepts_tasks", TAKES_TASKS), ("counts_capacity", CAPACITY), ("anchored", ANCHORED)] {
            if self.has(key) {
                template = check(template, &label(key, false), id, y);
                y += 14;
            }
        }
        y += 4;
        for (key, id, style) in [("location", LOCATION, line), ("travel_minutes", TRAVEL, ES_NUMBER as u32), ("link", LINK, line)] {
            if !self.has(key) {
                continue;
            }
            template = field(template, &label(key, true), id, style, 7, y);
            y += 28;
        }
        let mut bottom = y;

        if right {
            let mut y = top;
            for (key, id, style) in [
                ("repeat", REPEAT, line),
                ("until", UNTIL, line),
                ("min_minutes", SHORTEST, ES_NUMBER as u32),
                ("task_filter", FILTER, line),
            ] {
                if self.has(key) {
                    template = field(template, &label(key, true), id, style, RIGHT, y);
                    y += 28;
                }
            }
            // One of the palette's colours, or none, as Kind is one of the kinds.
            let choice = |template: Template, key: &str, id: u16, y: i16| {
                let list = CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0 | WS_TABSTOP.0;
                template
                    .item(Class::Static, &label(key, true), u16::MAX, 0, RIGHT, y, COLUMN, 9)
                    .item(Class::ComboBox, "", id, list, RIGHT, y + 10, COLUMN, 120)
            };
            template = choice(template, "colour", COLOUR, y);
            y += 30;
            // One emoji, from Windows' own picker (Win+.).
            template = field(template, &label("emoji", true), EMOJI, line, RIGHT, y);
            y += 28;
            template = choice(template, "hours", HOURS, y);
            y += 30;
            let notes = (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32 | WS_VSCROLL.0;
            if self.has("notes") {
                template = template
                    .item(Class::Static, &label("notes", true), u16::MAX, 0, RIGHT, y, COLUMN, 9)
                    .item(Class::Edit, "", NOTES, notes | WS_BORDER.0 | WS_TABSTOP.0, RIGHT, y + 10, COLUMN, 40);
                y += 54;
            }
            // The person's own fields, a line each, then the one that adds another.
            for (own, id) in self.own().zip(OWN..) {
                template = field(template, &label(&own.key, true), id, line, RIGHT, y);
                y += 28;
            }
            template = field(template, &label(custom::ANOTHER, true), ANOTHER_FIELD, line, RIGHT, y);
            y += 28;
            bottom = bottom.max(y);
        }

        template = template
            .item(Class::Button, &self.first.yes, IDOK.0 as u16, BS_DEFPUSHBUTTON as u32 | WS_TABSTOP.0, width - 111, bottom + 4, 50, 14)
            .item(Class::Button, &super::words().cancel, IDCANCEL.0 as u16, BS_PUSHBUTTON as u32 | WS_TABSTOP.0, width - 57, bottom + 4, 50, 14);
        // The height is known only once the fields are in.
        template.resize(width, bottom + 25)
    }

    fn init(&self, hwnd: HWND) -> bool {
        self.hwnd.set(hwnd);
        for (key, id) in CHOICES {
            let control = dialog::item(hwnd, id);
            for choice in options(key) {
                let text = HSTRING::from(choice.title.as_str());
                controls::send(control, CB_ADDSTRING, 0, text.as_ptr() as isize);
            }
        }
        // An example of what each takes, greyed while it is empty.
        for field in block_form() {
            let Some((_, id, _)) = FIELDS.iter().find(|(k, _, _)| *k == field.key) else { continue };
            let control = dialog::item(hwnd, *id);
            if !control.is_invalid() && matches!(field.kind, FieldKind::Line | FieldKind::Time | FieldKind::Date | FieldKind::Minutes | FieldKind::Number) {
                controls::cue(control, &field.example);
            }
            // A field in a language the core reads (Tasks from, a filter) completes as the list's
            // filter does.
            if let Some(syntax) = field.syntax.filter(|_| !control.is_invalid()) {
                completion::attach(control, syntax);
            }
        }
        for (key, _, id, kind) in PICKERS {
            let picker = dialog::item(hwnd, id);
            if !picker.is_invalid() {
                let name = self.field(key).map_or_else(|| key.to_owned(), |f| f.label);
                picker::ready(picker, kind, &name, &kind.choose());
            }
        }
        self.fill(hwnd, &self.first, true);
        false
    }

    fn message(&self, hwnd: HWND, message: u32, _wparam: WPARAM, lparam: LPARAM) -> Option<isize> {
        // A day or time picked fills its field, which sends it to the app as typing does.
        // Not while the app's value is shown in it, which is no one's typing: a new block's
        // start follows its day until the person changes it.
        let id = picker::changed(message, lparam)?;
        let (_, field, _, kind) = PICKERS.iter().find(|(_, _, picker, _)| *picker == id)?;
        let value = picker::read(dialog::item(hwnd, id), *kind)?;
        let field = dialog::item(hwnd, *field);
        if !self.filling.get() && controls::text(field) != value {
            controls::set_text(field, &value);
        }
        Some(0)
    }

    fn command(&self, hwnd: HWND, id: u16, code: u16) -> Option<isize> {
        let code = u32::from(code);
        match i32::from(id) {
            // Saving is the app's; the form closes when the app's does.
            id if id == IDOK.0 => {
                app::send(ShellEvent::Block(BlockEvent::Save));
                None
            }
            id if id == IDCANCEL.0 => {
                self.closed.set(true);
                app::send(ShellEvent::Block(BlockEvent::Cancel));
                Some(0)
            }
            _ => {
                let (key, _) = self.controls().find(|(_, field)| *field == id)?;
                let changed = match key {
                    key if is_choice(key) => code == CBN_SELCHANGE,
                    key if is_check(key) => code == BN_CLICKED,
                    _ => code == EN_CHANGE,
                };
                if changed && !self.filling.get() {
                    let value = self.read(hwnd, key, id);
                    app::send(ShellEvent::Block(BlockEvent::Field { key: key.to_owned(), value }));
                }
                None
            }
        }
    }
}

/// Runs the app's open block form as a dialog until the app closes it or the person cancels.
pub fn run(app: &App, view: BlockFormView) {
    let mut keys: Vec<String> = view.fields.iter().map(|f| f.key.clone()).collect();
    // Every field that comes and goes as the one here that decides it is filled in.
    for field in block_form() {
        if field.shown_while.is_some_and(|shown| keys.iter().any(|key| key == shown.decided_by())) && !keys.contains(&field.key) {
            keys.push(field.key);
        }
    }
    let form = Rc::new(Form {
        hwnd: Cell::new(HWND::default()),
        first: view,
        keys,
        filling: Cell::new(false),
        refusals: Cell::new(app.crux.view().refusals),
        closed: Cell::new(false),
        hints: RefCell::new(std::collections::HashMap::new()),
    });
    app.open_block_form(Some(Rc::clone(&form)));
    dialog::run(Some(app.main), &*form);
    app.open_block_form(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_of_the_cores_form_has_a_control() {
        let keys: Vec<&str> = FIELDS.iter().map(|(key, _, _)| *key).collect();
        for field in block_form() {
            assert!(keys.contains(&field.key.as_str()), "{} has none", field.key);
            assert_eq!(field.kind == FieldKind::Choice, is_choice(&field.key), "{}", field.key);
            assert_eq!(field.kind == FieldKind::Toggle, is_check(&field.key), "{}", field.key);
        }
    }

    #[test]
    fn fields_shown_together_have_access_keys_of_their_own() {
        use lumenna_records::fields::ShownWhile;
        for hidden in [ShownWhile::Timed, ShownWhile::AllDay] {
            let mut used = std::collections::HashSet::new();
            for field in block_form().into_iter().filter(|field| field.shown_while != Some(hidden)) {
                let (_, _, letter) = FIELDS.into_iter().find(|(key, _, _)| *key == field.key).unwrap();
                if letter == '\0' {
                    continue;
                }
                assert!(field.label.contains(letter), "{letter} is not in {}", field.label);
                assert!(used.insert(letter.to_ascii_lowercase()), "{letter} twice, {}", field.key);
            }
        }
    }
}
