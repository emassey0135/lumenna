//! The task in hand's details, in the right-hand pane, drawn from the app's view
//! (`view.details`): which task, its fields as typed or as stored, and saving are the app's.
//!
//! Labelled stock fields: a static label before each control is what Windows names the
//! control by, and its mnemonic is the field's Alt shortcut. What each field takes is its
//! accessible description. Typing goes to the app as it happens (`DetailsEvent::Field`), which
//! keeps it through a change elsewhere and saves only what changed; the buttons are the task's
//! own actions, run as the app's.
//!
//! A field is written only when what the app holds differs from what it shows, so drawing
//! never moves the caret in a field being typed in.
//!
//! What is taller than the pane is scrolled to, focus bringing a field into view (`scroll.rs`).

use std::cell::{Cell, RefCell};

use lumenna_app::details::DetailsEvent;
use lumenna_app::lines::Lines;
use lumenna_app::{ActingOn, DetailsView, ViewModel};
use lumenna_ffi::ShellEvent;
use lumenna_records::custom::ANOTHER;
use lumenna_records::fields::DetailsWords;
use lumenna_records::{ActionKind, Choice, FormField, Offered, Syntax, TaskDetail, priorities, task_form};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::SystemServices::{SS_CENTER, SS_NOPREFIX};
use windows::Win32::UI::Controls::{WC_BUTTONW, WC_COMBOBOXW, WC_EDITW, WC_LISTBOXW, WC_STATICW};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_TAB};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CBN_SELCHANGE, CBS_DROPDOWNLIST,
    DLGC_WANTALLKEYS, DLGC_WANTMESSAGE, DLGC_WANTTAB, EN_CHANGE, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY,
    ES_WANTRETURN, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, LB_SETCURSEL, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY, MSG,
    DestroyWindow, GetWindowRect, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, WM_GETDLGCODE, WM_GETFONT, WM_KEYDOWN,
    WM_NCDESTROY, WM_SETFONT, WS_EX_CLIENTEDGE, WS_TABSTOP, WS_VSCROLL,
};
use windows::core::HSTRING;

use super::{a11y, completion, dark};
use super::app::App;
use super::controls::{self, rect};
use super::view::Metrics;
use super::{actions, scroll};
use crate::devices;

const TITLE: u16 = 300;
const DUE: u16 = 301;
const REPEAT: u16 = 302;
const PRIORITY: u16 = 303;
const ESTIMATE: u16 = 304;
const PROJECT: u16 = 305;
const LABELS: u16 = 306;
const NOTES: u16 = 307;
const WAITS: u16 = 308;
const ABOUT: u16 = 309;
const SITTINGS: u16 = 310;
const START: u16 = 311;
const DEADLINE: u16 = 312;
const ENERGY: u16 = 313;
const SECTION: u16 = 314;
const EMOJI: u16 = 315;
const ANOTHER_FIELD: u16 = 316;

/// How wide a field is: the pane's width, or half of it beside another such, all of it where the next
/// shown is none.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Width {
    Full,
    Half,
}

/// A field: its key in the core's form, none for what is not of it (what it waits for, About), its
/// label, its control, how wide it is, and how many lines tall.
struct Field {
    key: Option<&'static str>,
    label: HWND,
    control: HWND,
    width: Width,
    lines: i32,
}

pub struct Detail {
    pane: HWND,
    /// Its words, the core's (`details_words`).
    words: DetailsWords,
    placeholder: HWND,
    fields: Vec<Field>,
    title: HWND,
    due: HWND,
    repeat: HWND,
    priority: HWND,
    /// What it takes of the person's energy: the form's own choices, Not Rated first.
    energy: HWND,
    estimate: HWND,
    sittings: HWND,
    start: HWND,
    deadline: HWND,
    project: HWND,
    /// Which of the project's headings it sits under, offering what the app's form offers.
    section: HWND,
    labels: HWND,
    emoji: HWND,
    notes: HWND,
    /// The line that adds a field of the person's own.
    another: HWND,
    /// Those the task has, a line each before it, as the app's form has them now.
    own: RefCell<Vec<(FormField, Field)>>,
    waits: HWND,
    /// Wait for Another Task and Stop Waiting for the Selected Task, under the list of what it
    /// waits for.
    add_wait: HWND,
    stop_wait: HWND,
    /// What the details list besides the form, a line each (`Lines::details`): its state, what
    /// it waits for, its history, on the task's own screen and never in a list.
    about: HWND,
    save: HWND,
    /// The task's primary actions, as it offers them now, a button each after Save.
    offered: RefCell<Vec<(HWND, Offered)>>,
    /// Every action it offers, a menu away.
    more: HWND,
    /// Where the pane was last laid out, to lay it out again when its buttons change.
    laid: Cell<Option<(i32, i32, Metrics)>>,
    shown: RefCell<Option<TaskDetail>>,
    /// What the Energy list offers, Not Rated first.
    energies: Vec<Choice>,
    /// What the Project list offers, as the core gives it.
    projects: RefCell<Vec<Choice>>,
    /// What the Section list offers, as the app's form gives it.
    sections: RefCell<Vec<Choice>>,
    /// The keys of the fields the app's form has now, the rest hidden: a section while the project
    /// chosen has any, and nothing a task's source alone sets.
    formed: RefCell<Vec<String>>,
    /// The fields are being written from the app, not typed.
    filling: Cell<bool>,
}

impl Detail {
    pub fn create(pane: HWND) -> Self {
        // Before anything is made in it: the pane scrolls where its fields are taller than it.
        scroll::attach(pane, &[], 0, 1, true);
        let words = super::words().details.clone();
        let placeholder = controls::create(pane, WC_STATICW, &words.none, SS_CENTER.0 | SS_NOPREFIX.0, 0, 0);
        let mut fields = Vec::new();
        let mut field = |key: Option<&'static str>, label: &str, class, style: u32, id: u16, width: Width, lines: i32, description: &str| {
            let label = controls::create(pane, WC_STATICW, label, 0, 0, 0);
            let control = controls::create(pane, class, "", style | WS_TABSTOP.0, WS_EX_CLIENTEDGE.0, id);
            if !description.is_empty() {
                a11y::set_description(control, description);
            }
            fields.push(Field { key, label, control, width, lines });
            control
        };
        let line = ES_AUTOHSCROLL as u32;
        let list = CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0;
        // The names and what each takes are the core's; the access keys are this pane's.
        let form = task_form();
        let named = |key: &str, letter: char| {
            let found = form.iter().find(|f| f.key == key);
            let label = found.map_or(key, |f| f.label.as_str());
            // A colon after, as every Windows label has.
            (format!("{}:", devices::marked(label, letter, '&')), found.map(|f| f.hint.clone()).unwrap_or_default())
        };
        // Made in reading order, which is also Tab's.
        let (label, hint) = named("title", 'i');
        let title = field(Some("title"), &label, WC_EDITW, line, TITLE, Width::Full, 1, &hint);
        let (label, hint) = named("due", 'u');
        let due = field(Some("due"), &label, WC_EDITW, line, DUE, Width::Half, 1, &hint);
        let (label, hint) = named("repeat", 'p');
        let repeat = field(Some("repeat"), &label, WC_EDITW, line, REPEAT, Width::Half, 1, &hint);
        // The start and the deadline, under the due date they stand apart from. Every letter of
        // "Deadline" is another field's or a menu's, so it has no access key.
        let (label, hint) = named("start", 'r');
        let start = field(Some("start"), &label, WC_EDITW, line, START, Width::Half, 1, &hint);
        let (label, hint) = named("deadline", '\0');
        let deadline = field(Some("deadline"), &label, WC_EDITW, line, DEADLINE, Width::Half, 1, &hint);
        let (label, hint) = named("estimate", 'm');
        let estimate = field(Some("estimate"), &label, WC_EDITW, line, ESTIMATE, Width::Half, 1, &hint);
        // Beside the estimate it divides.
        let (label, hint) = named("sittings", 'g');
        let sittings = field(Some("sittings"), &label, WC_EDITW, line, SITTINGS, Width::Half, 1, &hint);
        let (label, hint) = named("priority", 'o');
        let priority = field(Some("priority"), &label, WC_COMBOBOXW, list, PRIORITY, Width::Half, 1, &hint);
        let (label, hint) = named("project", 'j');
        let project = field(Some("project"), &label, WC_COMBOBOXW, list, PROJECT, Width::Half, 1, &hint);
        // Under the project whose headings it offers, a row of its own since it comes and goes.
        let (label, hint) = named("section", 'c');
        let section = field(Some("section"), &label, WC_COMBOBOXW, list, SECTION, Width::Full, 1, &hint);
        let (label, hint) = named("labels", 'L');
        let labels = field(Some("labels"), &label, WC_EDITW, line, LABELS, Width::Half, 1, &hint);
        // One emoji, from Windows' own picker (Win+.). Every letter of "Emoji" is another
        // field's or a menu's, so it has no access key.
        let (label, hint) = named("emoji", '\0');
        let emoji = field(Some("emoji"), &label, WC_EDITW, line, EMOJI, Width::Half, 1, &hint);
        // What it takes of the person's energy, a choice of the core's, under them.
        let (label, hint) = named("energy", 'y');
        let energy = field(Some("energy"), &label, WC_COMBOBOXW, list, ENERGY, Width::Full, 1, &hint);
        let multiline = (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32 | WS_VSCROLL.0;
        let (label, hint) = named("notes", 'N');
        let notes = field(Some("notes"), &label, WC_EDITW, multiline, NOTES, Width::Full, 4, &hint);
        // Every letter of "Another field" is another field's or a menu's.
        let (label, hint) = named(ANOTHER, '\0');
        let another = field(Some(ANOTHER), &label, WC_EDITW, line, ANOTHER_FIELD, Width::Full, 1, &hint);
        let waits_style = (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32 | WS_VSCROLL.0;
        let waits = field(None, &format!("{}:", devices::marked(&words.waits, 'W', '&')), WC_LISTBOXW, waits_style, WAITS, Width::Full, 3, &words.waits_hint);
        let button = |text: &str| controls::create(pane, WC_BUTTONW, text, BS_PUSHBUTTON as u32 | WS_TABSTOP.0, 0, 0);
        // Wait for Another Task asks which: an ellipsis says so.
        let add_wait = button(&format!("{}...", words.add_wait.replace('&', "&&")));
        let stop_wait = button(&words.stop_wait.replace('&', "&&"));
        let read_only = (ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32 | WS_VSCROLL.0;
        let about = field(None, &format!("{}:", devices::marked(&words.about, 'b', '&')), WC_EDITW, read_only, ABOUT, Width::Full, 4, "");
        let save = button(&devices::marked(&words.save, 'S', '&'));
        // Every action the task offers, as its row's menu offers them.
        let more = button(&format!("{}...", devices::marked(&words.actions, 'A', '&')));

        // An example of what each line takes, greyed while it is empty.
        for (key, edit) in [("title", title), ("due", due), ("start", start), ("deadline", deadline), ("repeat", repeat), ("estimate", estimate), ("sittings", sittings), ("labels", labels), (ANOTHER, another)] {
            if let Some(field) = form.iter().find(|f| f.key == key) {
                controls::cue(edit, &field.example);
            }
        }
        // The names in use, and what each has said, are offered as it is typed.
        completion::attach(another, Syntax::Field);
        for choice in priorities() {
            let text = HSTRING::from(choice.title);
            controls::send(priority, CB_ADDSTRING, 0, text.as_ptr() as isize);
        }
        let energies = form.iter().find(|f| f.key == "energy").map(|f| f.options.clone()).unwrap_or_default();
        for choice in &energies {
            let text = HSTRING::from(choice.title.as_str());
            controls::send(energy, CB_ADDSTRING, 0, text.as_ptr() as isize);
        }
        unsafe {
            let _ = SetWindowSubclass(notes, Some(leaves_on_tab), 1, 0);
            let _ = SetWindowSubclass(about, Some(leaves_on_tab), 1, 0);
        }
        let detail = Self {
            pane,
            words,
            placeholder,
            fields,
            title,
            due,
            repeat,
            priority,
            energy,
            estimate,
            sittings,
            start,
            deadline,
            project,
            section,
            labels,
            emoji,
            notes,
            another,
            own: RefCell::default(),
            waits,
            add_wait,
            stop_wait,
            about,
            save,
            offered: RefCell::new(Vec::new()),
            more,
            laid: Cell::new(None),
            shown: RefCell::new(None),
            energies,
            projects: RefCell::new(Vec::new()),
            sections: RefCell::default(),
            formed: RefCell::default(),
            filling: Cell::new(false),
        };
        detail.show_fields(false);
        detail
    }

    /// The task shown, if any.
    pub fn task_id(&self) -> Option<String> {
        self.shown.borrow().as_ref().map(|task| task.id.clone())
    }

    /// Where focus goes when F6 reaches the pane; nowhere while it shows nothing.
    pub fn focus_target(&self) -> Option<HWND> {
        self.shown.borrow().is_some().then(|| self.first())
    }

    /// The first field shown: the title, unless its source sets it.
    fn first(&self) -> HWND {
        self.fields.iter().find(|field| self.offers(field)).map_or(self.save, |field| field.control)
    }

    fn show_fields(&self, visible: bool) {
        controls::show(self.placeholder, !visible);
        for (_, field) in self.own.borrow().iter() {
            controls::show(field.label, visible);
            controls::show(field.control, visible);
        }
        for field in &self.fields {
            let visible = visible && self.offers(field);
            controls::show(field.label, visible);
            controls::show(field.control, visible);
        }
        let offered: Vec<HWND> = self.offered.borrow().iter().map(|(button, _)| *button).collect();
        for button in [self.add_wait, self.stop_wait, self.save, self.more].into_iter().chain(offered) {
            controls::show(button, visible);
        }
    }

    /// Whether `field` is shown now: what the app's form has, and what is not of the form.
    fn offers(&self, field: &Field) -> bool {
        field.key.is_none_or(|key| self.formed.borrow().iter().any(|formed| formed == key))
    }

    /// Shows the fields the app's `form` has now and hides the rest, focus in one that goes moving to
    /// the one before it, else to the first.
    fn show_formed(&self, form: &[FormField]) {
        let formed: Vec<String> = form.iter().map(|field| field.key.clone()).collect();
        let fixed = |keys: &[String]| self.fields.iter().filter_map(|field| field.key).filter(|key| keys.iter().any(|k| k == key)).collect::<Vec<_>>();
        if fixed(&formed) == fixed(&self.formed.borrow()) {
            return;
        }
        *self.formed.borrow_mut() = formed;
        if let Some(left) = self.fields.iter().position(|field| field.control == controls::focused() && !self.offers(field)) {
            let before = self.fields[..left].iter().rfind(|field| self.offers(field));
            let to = before.map_or_else(|| self.first(), |field| field.control);
            controls::show(to, true);
            controls::focus(to);
        }
        self.show_fields(true);
        self.lay_out_again();
    }

    /// The person's own fields as the app's form has them, changed only when they are others: one
    /// that stays keeps its line, with focus and the cursor in it, and focus on one that goes moves
    /// to the line that adds one, which outlasts them.
    fn draw_own(&self, form: &[FormField]) {
        if let Some(another) = form.iter().find(|field| field.key == ANOTHER) {
            a11y::set_description(self.another, &another.hint);
        }
        let now: Vec<&FormField> = form.iter().filter(|field| field.key.starts_with("field:")).collect();
        let same = {
            let had = self.own.borrow();
            had.len() == now.len() && had.iter().zip(&now).all(|((field, _), now)| field.key == now.key && field.label == now.label)
        };
        if same {
            return;
        }
        let had: Vec<(FormField, Field)> = self.own.borrow_mut().drain(..).collect();
        let (mut kept, gone): (Vec<_>, Vec<_>) = had.into_iter().partition(|(field, _)| now.iter().any(|now| now.key == field.key));
        if gone.iter().any(|(_, field)| field.control == controls::focused()) {
            controls::focus(self.another);
        }
        for window in gone.iter().flat_map(|(_, field)| [field.label, field.control]) {
            unsafe {
                let _ = DestroyWindow(window);
            }
        }
        let font = controls::send(self.save, WM_GETFONT, 0, 0);
        let mut after = self.notes;
        let mut made = Vec::new();
        for field in now {
            let name = format!("{}:", devices::marked(&field.label, '\0', '&'));
            let (label, control) = match kept.iter().position(|(had, _)| had.key == field.key).map(|at| kept.swap_remove(at).1) {
                Some(had) => {
                    controls::set_text(had.label, &name);
                    (had.label, had.control)
                }
                None => (
                    controls::create(self.pane, WC_STATICW, &name, 0, 0, 0),
                    controls::create(self.pane, WC_EDITW, "", ES_AUTOHSCROLL as u32 | WS_TABSTOP.0, WS_EX_CLIENTEDGE.0, 0),
                ),
            };
            a11y::set_description(control, &field.hint);
            // In Tab's order after the notes, each with the label that names it just before it.
            for window in [label, control] {
                controls::send(window, WM_SETFONT, font as usize, 0);
                unsafe {
                    let _ = SetWindowPos(window, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
                after = window;
            }
            made.push((field.clone(), Field { key: None, label, control, width: Width::Full, lines: 1 }));
        }
        *self.own.borrow_mut() = made;
        dark::controls_in(self.pane);
        self.lay_out_again();
    }

    /// The buttons after Save: the task's primary actions as it offers them now, made again
    /// only when they change, focus moving to the first field if it was on one going. What it
    /// waits for has its own buttons, and its own form is this pane.
    fn draw_offered(&self, task: &TaskDetail) {
        let wanted: Vec<Offered> = task
            .offered
            .iter()
            .filter(|action| action.primary && !matches!(action.kind, ActionKind::WaitFor | ActionKind::StopWaiting))
            .filter(|action| !actions::opens_details(action))
            .cloned()
            .collect();
        let same = {
            let had = self.offered.borrow();
            had.len() == wanted.len() && had.iter().zip(&wanted).all(|((_, a), b)| a.kind == b.kind && a.title == b.title)
        };
        if same {
            // The same buttons, each now standing for the task's own.
            for ((_, action), offered) in self.offered.borrow_mut().iter_mut().zip(wanted) {
                *action = offered;
            }
            return;
        }
        let old: Vec<HWND> = self.offered.borrow_mut().drain(..).map(|(button, _)| button).collect();
        if old.contains(&controls::focused()) {
            controls::focus(self.first());
        }
        for button in old {
            unsafe {
                let _ = DestroyWindow(button);
            }
        }
        let font = controls::send(self.save, WM_GETFONT, 0, 0);
        let mut after = self.save;
        let mut made = Vec::new();
        for action in wanted {
            let button = controls::create(self.pane, WC_BUTTONW, &actions::label(&action), BS_PUSHBUTTON as u32 | WS_TABSTOP.0, 0, 0);
            controls::send(button, WM_SETFONT, font as usize, 0);
            // In Tab's order after Save, or the one before it, and before Actions.
            unsafe {
                let _ = SetWindowPos(button, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            after = button;
            made.push((button, action));
        }
        *self.offered.borrow_mut() = made;
        dark::controls_in(self.pane);
        self.lay_out_again();
    }

    /// Lays the pane out where it was, what it shows having changed.
    fn lay_out_again(&self) {
        if let Some((width, height, m)) = self.laid.get() {
            self.layout(width, height, m);
        }
    }

    /// Draws the app's details of the task in hand, or none.
    pub fn draw(&self, view: &ViewModel, lines: &Lines, still: bool) -> bool {
        let Some(details) = &view.details else {
            // Never hide the control that has focus: focus would go nowhere, and the task stays
            // shown, as it was, until focus leaves.
            if self.typed().iter().any(|(control, _)| *control == controls::focused()) || self.fields.iter().any(|f| f.control == controls::focused()) {
                return false;
            }
            if self.shown.replace(None).is_some() {
                self.show_fields(false);
                self.lay_out_again();
            }
            return false;
        };
        let other = self.task_id().as_deref() != Some(details.task.id.as_str());
        if other {
            self.show_fields(true);
            if !controls::within(self.pane, controls::focused()) {
                scroll::to_top(self.pane);
            }
        }
        self.filling.set(true);
        let held = self.fill(details, lines, other || still);
        self.filling.set(false);
        let first = self.shown.borrow_mut().replace(details.task.clone()).is_none();
        if first {
            self.lay_out_again();
        }
        held
    }

    fn fill(&self, details: &DetailsView, lines: &Lines, still: bool) -> bool {
        let mut held = false;
        let task = &details.task;
        self.show_formed(&details.form);
        self.draw_own(&details.form);
        for (control, key) in self.typed() {
            // An edit control's lines end in CR LF.
            let value = details.value(&key).replace("\r\n", "\n").replace('\n', "\r\n");
            held |= controls::write_typed(control, &value, still);
        }
        choose(self.priority, priorities().iter().position(|p| p.id == details.value("priority")));
        choose(self.energy, self.energies.iter().position(|c| c.id == details.value("energy")));
        if *self.projects.borrow() != details.projects || self.chosen_project() != details.fields.project {
            self.fill_projects(&details.projects, &lines.projects, &details.fields.project);
        }
        self.fill_sections(details);
        let waits: Vec<&str> = task.depends.iter().map(|other| other.title.as_str()).collect();
        let had: Vec<String> = self.shown.borrow().as_ref().map(|t| t.depends.iter().map(|d| d.title.clone()).collect()).unwrap_or_default();
        if had != waits || self.task_id().as_deref() != Some(task.id.as_str()) {
            controls::send(self.waits, LB_RESETCONTENT, 0, 0);
            // An empty list says so, in the core's word.
            let listed = if waits.is_empty() { vec![self.words.waits_none.as_str()] } else { waits.clone() };
            for title in listed {
                let text = HSTRING::from(title);
                controls::send(self.waits, LB_ADDSTRING, 0, text.as_ptr() as isize);
            }
            controls::send(self.waits, LB_SETCURSEL, 0, 0);
        }
        // Never disable the button that has focus: focus would go nowhere.
        for (button, on) in [
            (self.add_wait, actions::of_kind(&task.offered, &[ActionKind::WaitFor]).is_some()),
            (self.stop_wait, !task.depends.is_empty()),
        ] {
            if !on && controls::focused() == button {
                controls::focus(self.waits);
            }
            controls::enable(button, on);
        }
        // Its state, the rule it repeats by, what it waits for and its history, a line each.
        let about: Vec<String> = lines.details.iter().map(|line| line.text.clone()).collect();
        controls::set_text(self.about, &about.join("\r\n"));
        self.draw_offered(task);
        held
    }

    /// The projects to choose from, in tree order, the task's own chosen, each the core's line with
    /// its level where it changes (`lines::with_level`), which a drop-down list has no other way
    /// to say; typing its first letters still finds it. The app lists an archived project the task
    /// is in too, so it is not lost.
    fn fill_projects(&self, projects: &[Choice], shown: &[lumenna_app::speech::Line], current: &str) {
        *self.projects.borrow_mut() = projects.to_vec();
        controls::send(self.project, CB_RESETCONTENT, 0, 0);
        for (at, project) in projects.iter().enumerate() {
            let text = shown.get(at).map_or_else(|| project.title.clone(), lumenna_app::lines::with_level);
            let text = HSTRING::from(text);
            controls::send(self.project, CB_ADDSTRING, 0, text.as_ptr() as isize);
        }
        let position = projects.iter().position(|p| p.id == current);
        controls::send(self.project, CB_SETCURSEL, position.unwrap_or(usize::MAX), 0);
    }

    /// What the Section field offers, the project's sections as the app's form has them. Its value is
    /// the app's (`fields.section`), which it clears as the project changes.
    fn fill_sections(&self, details: &DetailsView) {
        let offered = details.form.iter().find(|field| field.key == "section").map(|field| field.options.clone()).unwrap_or_default();
        if *self.sections.borrow() != offered {
            controls::send(self.section, CB_RESETCONTENT, 0, 0);
            for choice in &offered {
                let text = HSTRING::from(choice.title.as_str());
                controls::send(self.section, CB_ADDSTRING, 0, text.as_ptr() as isize);
            }
            *self.sections.borrow_mut() = offered;
        }
        choose(self.section, self.sections.borrow().iter().position(|c| c.id == details.fields.section));
    }

    /// The section chosen, by name; none chosen is empty.
    fn chosen_section(&self) -> String {
        chosen(self.section).and_then(|i| self.sections.borrow().get(i).map(|c| c.id.clone())).unwrap_or_default()
    }

    /// The project chosen, by name; none chosen is empty.
    fn chosen_project(&self) -> String {
        chosen(self.project).and_then(|i| self.projects.borrow().get(i).map(|p| p.id.clone())).unwrap_or_default()
    }

    /// The fields typed into, each with its key in the core's form.
    fn typed(&self) -> Vec<(HWND, String)> {
        let lines = [
            (self.title, "title"),
            (self.due, "due"),
            (self.start, "start"),
            (self.deadline, "deadline"),
            (self.repeat, "repeat"),
            (self.estimate, "estimate"),
            (self.sittings, "sittings"),
            (self.labels, "labels"),
            (self.emoji, "emoji"),
            (self.notes, "notes"),
            (self.another, ANOTHER),
        ];
        let own = self.own.borrow();
        let own = own.iter().map(|(field, line)| (line.control, field.key.clone()));
        lines.into_iter().map(|(control, key)| (control, key.to_owned())).chain(own).collect()
    }

    /// Has the details keep the task they show through what is about to be done to it here, which
    /// can take its row out of the list: a second Ctrl+K never marks done a task nobody chose. The
    /// next row moved to in the list is shown instead.
    pub fn keep(&self, app: &App) {
        if let Some(details) = app.crux.view().details {
            app.crux.send(ShellEvent::Details(DetailsEvent::Show(details.task.id)));
        }
    }

    /// Saves what changed, as the app does: it says what that did, or that nothing changed.
    pub fn save(&self, app: &App) {
        if self.shown.borrow().is_some() {
            self.keep(app);
            app.crux.send(ShellEvent::Details(DetailsEvent::Save));
        }
    }

    pub fn command(&self, app: &App, control: HWND, _id: u16, code: u16) -> bool {
        let code = u32::from(code);
        // Typing and choosing, as it happens: the app keeps it until it is saved.
        if let Some((_, key)) = self.typed().into_iter().find(|(edit, _)| *edit == control) {
            if code == EN_CHANGE && !self.filling.get() {
                let value = controls::text(control).replace("\r\n", "\n");
                app.crux.send(ShellEvent::Details(DetailsEvent::Field { key, value }));
            }
            return true;
        }
        if [self.priority, self.project, self.section, self.energy].contains(&control) {
            if code == CBN_SELCHANGE && !self.filling.get() {
                let (key, value) = if control == self.priority {
                    ("priority", chosen(self.priority).and_then(|i| priorities().get(i).map(|p| p.id.clone())).unwrap_or_default())
                } else if control == self.energy {
                    ("energy", chosen(self.energy).and_then(|i| self.energies.get(i).map(|c| c.id.clone())).unwrap_or_default())
                } else if control == self.section {
                    ("section", self.chosen_section())
                } else {
                    ("project", self.chosen_project())
                };
                app.crux.send(ShellEvent::Details(DetailsEvent::Field { key: key.to_owned(), value }));
            }
            return true;
        }
        if code != BN_CLICKED {
            return false;
        }
        if control == self.save {
            self.save(app);
            return true;
        }
        let Some(task) = self.shown.borrow().clone() else {
            return [self.add_wait, self.stop_wait, self.more].contains(&control) || self.offered.borrow().iter().any(|(b, _)| *b == control);
        };
        let offered = if control == self.add_wait {
            actions::of_kind(&task.offered, &[ActionKind::WaitFor])
        } else if control == self.stop_wait {
            // The task chosen in the list, whose Stop Waiting names it.
            let index = controls::send(self.waits, LB_GETCURSEL, 0, 0);
            let other = usize::try_from(index).ok().and_then(|i| task.depends.get(i)).map(|d| d.id.clone());
            task.offered.iter().find(|a| a.kind == ActionKind::StopWaiting && a.other == other).cloned()
        } else if control == self.more {
            // Every action the task offers, as its row's menu offers them, under the button.
            let mut placed = RECT::default();
            unsafe {
                let _ = GetWindowRect(self.more, &mut placed);
            }
            let items = actions::menu(&task.offered);
            let items: Vec<(u16, &str)> = items.iter().map(|(id, text)| (*id, text.as_str())).collect();
            app.popup(&items, POINT { x: placed.left, y: placed.bottom }).and_then(|command| actions::chosen(&task.offered, command))
        } else {
            let found = self.offered.borrow().iter().find(|(b, _)| *b == control).map(|(_, action)| action.clone());
            let Some(found) = found else { return false };
            Some(found)
        };
        if let Some(offered) = offered {
            self.act(app, offered);
        }
        true
    }

    /// Runs one of the task's own actions as the app's; its form is this pane.
    pub fn act(&self, app: &App, action: Offered) {
        if actions::opens_details(&action) {
            app.open_detail();
        } else {
            self.keep(app);
            app.crux.send(ShellEvent::ActOn(ActingOn::Details, action));
        }
    }

    /// Lays the pane out, scrolling to what does not fit in its height.
    pub fn layout(&self, width: i32, height: i32, m: Metrics) {
        self.laid.set(Some((width, height, m)));
        controls::place(self.placeholder, rect(m.gap(), height / 3, width - 2 * m.gap(), m.line * 2));
        if self.shown.borrow().is_none() {
            return scroll::lay_out(self.pane, width, height, m.line, |_, _| 0);
        }
        scroll::lay_out(self.pane, width, height, m.line, |width, up| self.place_fields(width, up, m));
    }

    /// Puts the fields and buttons where they go in a pane `width` wide, `up` higher than at its
    /// top; how tall they all are.
    fn place_fields(&self, width: i32, up: i32, m: Metrics) -> i32 {
        let gap = m.gap();
        let inner = width - 2 * gap;
        let half = (inner - gap) / 2;
        let mut y = gap - up;
        let own = self.own.borrow();
        // The person's own before the line that adds one, as the app's form has them.
        let fields = self.fields.iter().filter(|field| self.offers(field));
        let fields = fields.flat_map(|field| own.iter().map(|(_, own)| own).filter(move |_| field.control == self.another).chain(std::iter::once(field)));
        let mut fields = fields.peekable();
        // Whether the field before it is the left half of this one's row.
        let mut beside = false;
        while let Some(field) = fields.next() {
            let shares = !beside && field.width == Width::Half && fields.peek().is_some_and(|next| next.width == Width::Half);
            let (x, w) = match (beside, shares) {
                (true, _) => (gap + half + gap, half),
                (_, true) => (gap, half),
                _ => (gap, inner),
            };
            beside = shares;
            let tall = if field.lines > 1 { m.line * field.lines + m.px(8) } else { m.field };
            controls::place(field.label, rect(x, y, w, m.line));
            // A drop-down list's height includes its list.
            let list = if [self.priority, self.project, self.section, self.energy].contains(&field.control) { m.line * 8 } else { 0 };
            controls::place(field.control, rect(x, y + m.line + m.px(2), w, tall + list));
            if !shares {
                y += m.line + m.px(2) + tall + m.px(6);
            }
            if field.control == self.waits {
                // Their names are long: a row each.
                for button in [self.add_wait, self.stop_wait] {
                    controls::place(button, rect(gap, y - m.px(2), inner, m.button));
                    y += m.button + m.px(6);
                }
                y += m.px(2);
            }
        }
        let buttons: Vec<HWND> =
            std::iter::once(self.save).chain(self.offered.borrow().iter().map(|(button, _)| *button)).chain([self.more]).collect();
        for chunk in buttons.chunks(3) {
            row_of_buttons(chunk, gap, y, inner, m);
            y += m.button + m.px(6);
        }
        y + gap + up
    }
}

/// Chooses one of a drop-down list's lines, or none, where it is not chosen already.
fn choose(list: HWND, line: Option<usize>) {
    if chosen(list) != line {
        controls::send(list, CB_SETCURSEL, line.unwrap_or(usize::MAX), 0);
    }
}

/// Which of a drop-down list's lines is chosen.
fn chosen(list: HWND) -> Option<usize> {
    usize::try_from(controls::send(list, CB_GETCURSEL, 0, 0)).ok()
}

/// Lays buttons out in a row, three to its width.
fn row_of_buttons(buttons: &[HWND], x: i32, y: i32, width: i32, m: Metrics) {
    let each = (width - 2 * m.px(6)) / 3;
    for (index, button) in buttons.iter().enumerate() {
        controls::place(*button, rect(x + index as i32 * (each + m.px(6)), y, each, m.button));
    }
}

/// A multi-line field keeps Enter for new lines but gives Tab and Escape back to the window:
/// otherwise Tab is typed into the notes and a keyboard user cannot leave them.
unsafe extern "system" fn leaves_on_tab(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        match message {
            WM_GETDLGCODE => {
                let code = DefSubclassProc(hwnd, message, wparam, lparam);
                let asked = lparam.0 as *const MSG;
                if !asked.is_null() && (*asked).message == WM_KEYDOWN {
                    let key = (*asked).wParam.0 as u16;
                    if key == VK_TAB.0 || key == VK_ESCAPE.0 {
                        return LRESULT(code.0 & !((DLGC_WANTALLKEYS | DLGC_WANTTAB | DLGC_WANTMESSAGE) as isize));
                    }
                }
                code
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(leaves_on_tab), id);
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            _ => DefSubclassProc(hwnd, message, wparam, lparam),
        }
    }
}
