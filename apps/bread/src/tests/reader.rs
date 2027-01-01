//! A fake reader: what bread-ui asks of the firmware, kept as the firmware would show it (a stack
//! of screens and dialogs, each with its rows or fields), so a test reads what is on the reader and
//! answers it as a person would.

use std::collections::HashMap;
use std::time::Duration;

use bread_app::{FileChange, Frame, Pick, Picked, Presented, Result, Row, ScreenId, SurfaceFlags, SystemKind, Text, TextFlags, WaitFlags};
use bread_ui::{Key, Native, Notice, Positions};

/// A system question or message: its id, its text and its two answers.
pub type SystemDialog = (u32, String, Option<(String, String)>);

/// What kind of thing a screen of the reader's is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    List,
    Form,
    Ask,
    /// The firmware's own choice: a menu.
    Choice,
    /// bread-ui's options to pick one of, a list of its own.
    Pick,
    Line,
    Editor,
    Message,
    Document,
    Wait,
}

/// A control of a form, as the reader shows it.
#[derive(Clone, Debug)]
pub struct Control {
    pub id: u32,
    pub kind: &'static str,
    pub label: String,
}

/// One screen or dialog on the reader.
#[derive(Clone, Debug)]
pub struct Shown {
    pub id: ScreenId,
    pub kind: Kind,
    pub title: String,
    pub rows: Vec<(u32, String)>,
    pub controls: Vec<Control>,
}

#[derive(Default)]
pub struct Reader {
    pub stack: Vec<Shown>,
    pub said: Vec<String>,
    /// The messages taken off the display with a screen closed under them, before their time.
    pub lost: Vec<String>,
    pub toasts: Vec<String>,
    /// System questions and messages, by id: the text and the two answers.
    pub system: Vec<SystemDialog>,
    /// What the person typed or chose in a form's controls and in a line, by control.
    pub texts: HashMap<(u32, u32), String>,
    /// The lines typed a letter at a time whatever braille the person types, by label.
    pub uncontracted: Vec<String>,
    pub choices: HashMap<(u32, u32), usize>,
    pub toggles: HashMap<(u32, u32), bool>,
    pub value: String,
    pub keys: HashMap<u32, Vec<u32>>,
    /// The file picker's last opening: the extensions it shows, or the name it saves as.
    pub filter: Option<Vec<String>>,
    pub saving: Option<String>,
    /// What the person picks there.
    pub pick: Option<std::path::PathBuf>,
    /// Where the app last put the cursor in a list.
    pub cursor: Option<usize>,
    next_system: u32,
    /// The system questions waiting, the one on the display first.
    pub waiting: Vec<u32>,
    /// The one on the display, closed by the app: it answers no in its turn.
    pub closed: Option<u32>,
    /// Whether another app is in front.
    pub behind: bool,
    /// How often the app brought itself to the front.
    pub brought: u32,
}

impl Reader {
    pub fn new() -> Self {
        let root = Shown { id: bread_app::ROOT, kind: Kind::List, title: String::new(), rows: Vec::new(), controls: Vec::new() };
        Self { stack: vec![root], ..Self::default() }
    }

    pub fn top(&self) -> &Shown {
        self.stack.last().expect("the reader always shows something")
    }

    fn at(&mut self, screen: ScreenId) -> &mut Shown {
        let at = self.stack.iter().position(|s| s.id == screen).unwrap_or_else(|| panic!("no screen {screen:?} on the reader"));
        &mut self.stack[at]
    }

    fn open(&mut self, id: ScreenId, kind: Kind, title: &str) {
        self.stack.push(Shown { id, kind, title: title.to_owned(), rows: Vec::new(), controls: Vec::new() });
    }

    fn control(&mut self, screen: ScreenId, id: u32, kind: &'static str, label: &str) {
        self.at(screen).controls.push(Control { id, kind, label: label.to_owned() });
    }
}

fn text(label: &Text<'_>) -> String {
    match label {
        Text::Str(s) => (*s).to_owned(),
        Text::Id(id) => format!("{id:?}"),
    }
}

impl Native for Reader {
    fn width(&self) -> usize {
        20
    }
    fn rows(&mut self, screen: ScreenId, rows: &[Row]) -> Result<()> {
        let shown = self.at(screen);
        // Options are numbered from 0 by their places, where a screen's rows are from 1.
        if shown.kind == Kind::List && screen != bread_app::ROOT && rows.first().is_some_and(|row| row.id == 0) {
            shown.kind = Kind::Pick;
        }
        shown.rows = rows.iter().map(|row| (row.id, text(&row.label))).collect();
        Ok(())
    }
    /// A form's rows by index are its controls: an action row among them is an "action".
    fn label(&mut self, screen: ScreenId, index: usize, label: &str) -> Result<()> {
        let shown = self.at(screen);
        if shown.kind == Kind::Form {
            if let Some(control) = shown.controls.get_mut(index) {
                control.label = label.to_owned();
            }
        } else if let Some(row) = shown.rows.get_mut(index) {
            row.1 = label.to_owned();
        }
        Ok(())
    }
    fn insert_row(&mut self, screen: ScreenId, index: usize, id: u32, label: &str) -> Result<()> {
        let shown = self.at(screen);
        if shown.kind == Kind::Form {
            let at = index.min(shown.controls.len());
            shown.controls.insert(at, Control { id, kind: "action", label: label.to_owned() });
        } else {
            let rows = &mut shown.rows;
            rows.insert(index.min(rows.len()), (id, label.to_owned()));
        }
        Ok(())
    }
    /// A form's rows by index are its controls.
    fn remove_row(&mut self, screen: ScreenId, index: usize) -> Result<()> {
        let shown = self.at(screen);
        if shown.kind == Kind::Form {
            if index < shown.controls.len() {
                shown.controls.remove(index);
            }
        } else if index < shown.rows.len() {
            shown.rows.remove(index);
        }
        Ok(())
    }
    fn move_row(&mut self, screen: ScreenId, from: usize, to: usize) -> Result<()> {
        let shown = self.at(screen);
        if shown.kind == Kind::Form {
            let control = shown.controls.remove(from);
            shown.controls.insert(to, control);
        } else {
            let row = shown.rows.remove(from);
            shown.rows.insert(to, row);
        }
        Ok(())
    }
    fn cursor(&mut self, _screen: ScreenId, index: usize) -> Result<()> {
        self.cursor = Some(index);
        Ok(())
    }
    fn can_back(&mut self, _screen: ScreenId, _can_back: bool) -> Result<()> {
        Ok(())
    }
    fn add_toggle(&mut self, screen: ScreenId, id: u32, label: &str, on: bool) -> Result<()> {
        self.toggles.insert((screen.0, id), on);
        self.control(screen, id, "check", label);
        Ok(())
    }
    fn set_toggle(&mut self, screen: ScreenId, id: u32, on: bool) -> Result<()> {
        self.toggles.insert((screen.0, id), on);
        Ok(())
    }
    fn toggle(&self, screen: ScreenId, id: u32) -> Result<bool> {
        Ok(self.toggles.get(&(screen.0, id)).copied().unwrap_or(false))
    }
    fn add_text(&mut self, screen: ScreenId, id: u32, label: &str, value: &str, flags: TextFlags) -> Result<()> {
        if flags.uncontracted {
            self.uncontracted.push(label.to_owned());
        }
        self.texts.insert((screen.0, id), value.to_owned());
        self.control(screen, id, "line", label);
        Ok(())
    }
    fn set_text(&mut self, screen: ScreenId, id: u32, value: &str) -> Result<()> {
        self.texts.insert((screen.0, id), value.to_owned());
        Ok(())
    }
    fn text(&self, screen: ScreenId, id: u32) -> Result<String> {
        Ok(self.texts.get(&(screen.0, id)).cloned().unwrap_or_default())
    }
    fn add_choice(&mut self, screen: ScreenId, id: u32, label: &str, _options: &[&str], selected: usize) -> Result<()> {
        self.choices.insert((screen.0, id), selected);
        self.control(screen, id, "choice", label);
        Ok(())
    }
    fn set_choice(&mut self, screen: ScreenId, id: u32, index: usize) -> Result<()> {
        self.choices.insert((screen.0, id), index);
        Ok(())
    }
    fn choice(&self, screen: ScreenId, id: u32) -> Result<usize> {
        Ok(self.choices.get(&(screen.0, id)).copied().unwrap_or(0))
    }
    fn add_status(&mut self, screen: ScreenId, id: u32, label: &str) -> Result<()> {
        self.control(screen, id, "text", label);
        Ok(())
    }
    fn set_status(&mut self, screen: ScreenId, id: u32, text: &str, _announce: bool) -> Result<()> {
        if let Some(control) = self.at(screen).controls.iter_mut().find(|c| c.id == id) {
            control.label = text.to_owned();
        }
        Ok(())
    }
    fn add_progress(&mut self, _screen: ScreenId, _id: u32, _label: &str, _step: bool) -> Result<()> {
        Ok(())
    }
    fn update_progress(&mut self, _screen: ScreenId, _id: u32, _done: u32, _total: u32, _step: Option<&str>) -> Result<()> {
        Ok(())
    }
    fn push(&mut self, screen: ScreenId) -> Result<()> {
        self.open(screen, Kind::List, "");
        Ok(())
    }
    fn push_surface(&mut self, screen: ScreenId, _flags: SurfaceFlags) -> Result<()> {
        self.open(screen, Kind::List, "surface");
        Ok(())
    }
    fn pop(&mut self, screen: ScreenId) -> Result<()> {
        if let Some(at) = self.stack.iter().position(|s| s.id == screen) {
            let gone = self.stack.split_off(at);
            self.lost.extend(gone.into_iter().skip(1).filter(|s| s.kind == Kind::Message).map(|s| s.title));
        }
        Ok(())
    }
    fn present(&mut self, _frame: &Frame) -> Result<Presented> {
        Ok(Presented { shown: true, extent: 0, occupied: 0 })
    }
    fn ask(&mut self, screen: ScreenId, question: &str) -> Result<()> {
        self.open(screen, Kind::Ask, question);
        Ok(())
    }
    fn ask_choice(&mut self, screen: ScreenId, options: &[&str], _initial: usize) -> Result<()> {
        self.open(screen, Kind::Choice, "");
        self.at(screen).rows = options.iter().enumerate().map(|(at, o)| (u32::try_from(at).unwrap_or(0), (*o).to_owned())).collect();
        Ok(())
    }
    fn value(&mut self, screen: ScreenId, label: &str, initial: &str) -> Result<()> {
        self.value = initial.to_owned();
        self.open(screen, Kind::Line, label);
        Ok(())
    }
    fn value_text(&self, _screen: ScreenId) -> Result<String> {
        Ok(self.value.clone())
    }
    fn editor(&mut self, screen: ScreenId, label: &str, initial: &str) -> Result<()> {
        self.value = initial.to_owned();
        self.open(screen, Kind::Editor, label);
        Ok(())
    }
    fn editor_text(&self, _screen: ScreenId) -> Result<String> {
        Ok(self.value.clone())
    }
    fn form(&mut self, screen: ScreenId, title: &str) -> Result<()> {
        self.open(screen, Kind::Form, title);
        Ok(())
    }
    /// Its confirm and cancel rows are its rows, after its controls.
    fn form_with(&mut self, screen: ScreenId, title: &str, confirm: &str, cancel: &str) -> Result<()> {
        self.open(screen, Kind::Form, title);
        self.at(screen).rows = vec![(0, confirm.to_owned()), (0, cancel.to_owned())];
        Ok(())
    }
    fn document(&mut self, screen: ScreenId, text: &str) -> Result<()> {
        self.open(screen, Kind::Document, text);
        Ok(())
    }
    fn pick_file(&mut self, screen: ScreenId, pick: &Pick) -> Result<()> {
        self.filter = pick.filter.map(|shown| shown.iter().map(|e| (*e).to_owned()).collect());
        self.saving = pick.name.map(str::to_owned);
        self.open(screen, Kind::Document, "file picker");
        Ok(())
    }
    fn picked(&self, _screen: ScreenId) -> Result<Picked> {
        Ok(Picked { path: self.pick.clone(), ..Picked::default() })
    }
    fn file_change(&self, _screen: ScreenId) -> Result<Option<FileChange>> {
        Ok(None)
    }
    fn message(&mut self, screen: ScreenId, text: &str, _timeout: Option<Duration>) -> Result<()> {
        self.said.push(text.to_owned());
        self.open(screen, Kind::Message, text);
        Ok(())
    }
    fn wait(&mut self, screen: ScreenId, message: &str, _flags: WaitFlags) -> Result<()> {
        self.open(screen, Kind::Wait, message);
        Ok(())
    }
    fn set_wait(&mut self, _screen: ScreenId, _message: &str) -> Result<()> {
        Ok(())
    }
    fn progress(&mut self, _screen: ScreenId, _done: u32, _total: u32) -> Result<()> {
        Ok(())
    }
    fn speak(&mut self, text: &str) -> Result<bool> {
        self.said.push(text.to_owned());
        Ok(true)
    }
    fn speak_after(&mut self, text: &str) -> Result<bool> {
        self.said.push(text.to_owned());
        Ok(true)
    }
    fn feedback(&mut self, _feedback: i32) -> Result<bool> {
        Ok(true)
    }
    fn system(&mut self, _kind: SystemKind, notice: &Notice) -> Result<u32> {
        self.next_system += 1;
        self.system.push((self.next_system, notice.text.clone(), notice.answers.clone()));
        self.waiting.push(self.next_system);
        Ok(self.next_system)
    }
    /// Only one on the display closes; one waiting behind it shows in its turn.
    fn system_close(&mut self, id: u32) -> Result<()> {
        if self.waiting.first() == Some(&id) {
            self.closed = Some(id);
        }
        Ok(())
    }
    fn backtranslate(&mut self, dots: u8) -> String {
        ('a'..='z').find(|&c| Key::typed(c).dots() == Some(dots)).map(String::from).unwrap_or_default()
    }
    fn keys(&mut self, screen: ScreenId, codes: &[u32], _unhandled: bool) -> Result<()> {
        self.keys.insert(screen.0, codes.to_vec());
        Ok(())
    }
    fn toast(&mut self, notice: &Notice) -> Result<()> {
        self.toasts.push(notice.text.clone());
        Ok(())
    }
    fn focus(&mut self, _activity: i32) -> Result<bool> {
        self.brought += 1;
        Ok(true)
    }
    // In front the app may sync, but asks to only with a device paired, and no test pairs one: none
    // reaches the network.
    fn foreground(&self) -> bool {
        !self.behind
    }
    fn home(&mut self) -> Result<()> {
        Ok(())
    }
    fn translate(&mut self, id: &str) -> String {
        id.to_owned()
    }
    // Surfaces: Lumenna draws none.
    fn surface(&mut self, _view: u64, _flags: SurfaceFlags) -> Result<()> {
        Ok(())
    }
    fn frame_serial(&self) -> u64 {
        0
    }
    fn input_frame(&self) -> u64 {
        0
    }
    fn translation_revision(&mut self) -> Result<u32> {
        Ok(0)
    }
    fn lost(&mut self) -> u64 {
        0
    }
    fn braille(&mut self, _text: &str, _computer: bool, _cursor: usize) -> Result<Box<dyn Positions>> {
        Err(bread_app::Error("no braille in the test reader".into()))
    }
    fn backtranslate_cells(&self, _cells: &[u8], _computer: bool) -> Result<String> {
        Ok(String::new())
    }
    fn input_command(&mut self, _context: &str) -> Result<Option<String>> {
        Ok(None)
    }
}
