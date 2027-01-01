//! The shell over a real store, on a fake reader: events in as the firmware sends them, and what
//! the reader then shows, as a person would find it. As Lumenna's own flow tests, but through this
//! shell's screens; the firmware itself is bread-ui's and the Bread SDK's to test.

mod reader;

use std::time::Duration;

use bread_app::{Event, Input, ScreenId};
use bread_ui::{Key, Ui};
use lumenna_app::{DevicesEvent, PairEvent};
use lumenna_ffi::ShellEvent;
use lumenna_records::places::Place;
use reader::{Kind, Reader};

use crate::home::HomeScreen;
use crate::state::Lumenna;

struct Flow {
    reader: Reader,
    ui: Ui<Lumenna>,
    lumenna: Lumenna,
    /// The row in hand on the reader: its screen, id and index.
    focused: Option<(ScreenId, u32, usize)>,
    /// How many turns a test has made up, each later than any of the app's.
    turns: u32,
    _dir: tempfile::TempDir,
}

impl Flow {
    fn start() -> Self {
        Self::start_in(tempfile::tempdir().expect("a profile of the test's own"))
    }

    /// Over the store in `dir`, as a reader started again over its own.
    fn start_in(dir: tempfile::TempDir) -> Self {
        Self::start_at(dir, false)
    }

    /// As it starts with the reader, whose own Home is in front.
    fn start_behind(dir: tempfile::TempDir) -> Self {
        Self::start_at(dir, true)
    }

    fn start_at(dir: tempfile::TempDir, behind: bool) -> Self {
        let mut lumenna = Lumenna::open(dir.path(), 2100).expect("the store opens");
        // Backups are kept outside the profile, where the person's own are: a test makes none by itself.
        lumenna.device.set_setting("backup-every".to_owned(), "off".to_owned()).expect("no backups");
        let mut reader = Reader::new();
        reader.behind = behind;
        let mut ui = Ui::new();
        ui.start(&mut reader, &mut lumenna, HomeScreen::default()).expect("the screens start");
        let mut flow = Self { reader, ui, lumenna, focused: None, turns: 0, _dir: dir };
        flow.settle();
        flow
    }

    /// Until the app is still and its turns are drawn; a message on the display times out, as a
    /// person waiting would have it.
    fn settle(&mut self) {
        let mut quiet = 0;
        for _ in 0..500 {
            for _ in 0..2000 {
                if self.lumenna.app.is_still() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            self.ui.receive(&mut self.reader, &mut self.lumenna).expect("turns are drawn");
            while let Some(message) = self.reader.stack.iter().rev().find(|s| s.kind == Kind::Message).map(|s| s.id) {
                self.reader.stack.retain(|s| s.id != message);
                self.event(Event::Closed { screen: message, timed_out: true });
            }
            if let Some(closed) = self.reader.closed.take() {
                self.answer_system(closed, false);
            }
            if self.lumenna.app.is_still() {
                quiet += 1;
                if quiet >= 3 {
                    return;
                }
            } else {
                quiet = 0;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the app never settled");
    }

    /// The person goes to another app, or comes back.
    fn behind(&mut self, behind: bool) {
        self.reader.behind = behind;
        self.ui.input(&mut self.reader, &mut self.lumenna, Input::State).expect("the change is handled");
        self.settle();
    }

    /// The system question `id` answered with its first answer, or its second.
    fn answer_system(&mut self, id: u32, first: bool) {
        self.reader.waiting.retain(|&waiting| waiting != id);
        self.event(Event::System { id, answer: i32::from(first) });
    }

    /// The reminders due looked for, back to `minutes` ago.
    fn look(&mut self, minutes: i64) {
        self.lumenna.app.tick();
        self.settle();
        self.lumenna.looked = jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_mins(minutes)).expect("a moment ago");
        self.timers();
    }

    /// The reminder saying `about` answered on another device with `button`, and that taken in.
    fn answered_elsewhere(&mut self, about: &str, button: &str) {
        let due = self.lumenna.view.due.iter().find(|due| due.text.contains(about)).expect("due");
        let firings = due.firings.iter().map(Into::into).collect();
        self.lumenna.device.answer_reminder(button.to_owned(), firings).expect("answered");
        self.lumenna.app.tick();
        self.settle();
    }

    /// The setting for syncing behind other apps, as its page has it: on or off, and as the check
    /// box on the reader shows it.
    fn syncs_behind(&self) -> (bool, bool) {
        let page = self.lumenna.app.settings_page_on(0, "general".to_owned()).expect("the page");
        let control = page.controls.into_iter().find(|c| c.key.ends_with("background")).expect("the setting is offered");
        let row = self.top().controls.iter().find(|c| c.label == control.label);
        let shown = row.map_or(control.checked, |row| self.reader.toggles[&(self.top().id.0, row.id)]);
        (control.checked, shown)
    }

    /// The setting's check box set to `on`.
    fn set_syncs_behind(&mut self, on: bool) {
        self.reader.said.clear();
        let event = lumenna_app::SettingsEvent::Set { key: "background".to_owned(), value: on.to_string() };
        self.lumenna.send(lumenna_ffi::ShellEvent::Settings(event));
        self.settle();
    }

    fn event(&mut self, event: Event) {
        self.ui.event(&mut self.reader, &mut self.lumenna, event).expect("the event is handled");
    }

    fn top(&self) -> &reader::Shown {
        self.reader.top()
    }

    /// The rows of the list or choice in front.
    fn rows(&self) -> Vec<String> {
        self.top().rows.iter().map(|(_, text)| text.clone()).collect()
    }

    fn row(&self, starting: &str) -> (usize, u32) {
        let rows = &self.top().rows;
        rows.iter()
            .enumerate()
            .find(|(_, (_, text))| text.starts_with(starting))
            .map(|(at, (id, _))| (at, *id))
            .unwrap_or_else(|| panic!("no row starting {starting:?} in {:?}", self.rows()))
    }

    /// The person moves to the row starting `starting`.
    fn focus(&mut self, starting: &str) {
        let (index, id) = self.row(starting);
        self.focus_at(index, id);
    }

    /// The person moves to the row at `index`, whose id is `id`.
    fn focus_at(&mut self, index: usize, id: u32) {
        let screen = self.top().id;
        self.focused = Some((screen, id, index));
        self.event(Event::Focused { screen, id, index: Some(index) });
        self.settle();
    }

    /// Enter on the row starting `starting`.
    fn enter(&mut self, starting: &str) {
        self.focus(starting);
        let (screen, id, _) = self.focused.expect("a row in hand");
        self.event(Event::Activated { screen, id });
        self.settle();
    }

    /// Exit on the list in front.
    fn exit(&mut self) {
        let screen = self.top().id;
        self.event(Event::Back { screen });
        self.settle();
    }

    /// The menu key on the row in hand: the menu's first level.
    fn menu(&mut self) -> Vec<String> {
        let (screen, id, index) = self.focused.expect("a row in hand");
        self.event(Event::Menu { screen, id, index: Some(index) });
        self.settle();
        assert_eq!(self.top().kind, Kind::Choice, "the menu opens");
        self.rows()
    }

    /// The option starting `starting` chosen from the choice in front.
    fn choose(&mut self, starting: &str) {
        assert!(matches!(self.top().kind, Kind::Choice | Kind::Pick), "a choice is offered, not {:?}", self.top().kind);
        self.answer(self.row(starting).0);
    }

    /// The option at `index` chosen from the choice in front.
    fn answer(&mut self, index: usize) {
        let (screen, id) = (self.top().id, self.top().rows[index].0);
        if self.top().kind == Kind::Pick {
            self.event(Event::Activated { screen, id });
        } else {
            self.reader.stack.pop();
            self.event(Event::Answered { screen, id, value: i32::try_from(index).unwrap_or(0) });
        }
        self.settle();
    }

    /// `text` typed into the line in front, and confirmed.
    fn type_line(&mut self, text: &str) {
        assert_eq!(self.top().kind, Kind::Line, "a line is asked");
        self.reader.value = text.to_owned();
        let screen = self.top().id;
        self.reader.stack.pop();
        self.event(Event::Answered { screen, id: 0, value: 1 });
        self.settle();
    }

    /// The form in front's line labelled `label` rewritten and confirmed, which the reader reports
    /// as it is.
    fn fill(&mut self, label: &str, text: &str) {
        let form = self.top();
        assert_eq!(form.kind, Kind::Form, "a form is open");
        let control = form.controls.iter().find(|c| c.label == label).unwrap_or_else(|| panic!("no {label:?} in {:?}", form.controls));
        let (screen, id) = (form.id, control.id);
        self.reader.texts.insert((screen.0, id), text.to_owned());
        self.event(Event::Activated { screen, id });
        self.settle();
    }

    /// The form or question in front confirmed.
    fn confirm(&mut self) {
        let screen = self.top().id;
        assert!(matches!(self.top().kind, Kind::Form | Kind::Ask), "a form or question is open, not {:?}", self.top().title);
        self.reader.stack.pop();
        self.event(Event::Answered { screen, id: 0, value: 1 });
        self.settle();
    }

    /// `path` picked in the file picker in front.
    fn pick(&mut self, path: &std::path::Path) {
        assert_eq!(self.top().title, "file picker");
        self.reader.pick = Some(path.to_owned());
        let screen = self.top().id;
        self.reader.stack.pop();
        self.event(Event::Answered { screen, id: 0, value: 1 });
        self.settle();
    }

    /// The app's next turn as it would come, but with `change` made to its view: what only another
    /// device, or a sync, would bring.
    fn turn(&mut self, change: impl FnOnce(&mut lumenna_app::ViewModel)) {
        self.turn_saying(change, None);
    }

    /// [`turn`](Self::turn), the app saying `said` in it.
    fn turn_saying(&mut self, change: impl FnOnce(&mut lumenna_app::ViewModel), said: Option<&str>) {
        self.turns += 1;
        let mut view = self.lumenna.app.view();
        change(&mut view);
        let (lines, described) = (self.lumenna.app.lines(), self.lumenna.app.screen_view());
        let turn = lumenna_ffi::Turn {
            screen: 0,
            view,
            lines,
            described,
            said: said.map(str::to_owned).into_iter().collect(),
            files: Vec::new(),
            notices: Vec::new(),
            background: None,
            opening: Vec::new(),
            windows: Vec::new(),
            seq: u32::MAX / 2 + self.turns,
        };
        self.ui.sender().send(move |lumenna: &mut Lumenna, ui| lumenna.take(turn, ui));
        self.settle();
    }

    /// The settings page starting `page`, opened from Home.
    fn settings_page(&mut self, page: &str) {
        self.enter("Settings");
        self.enter(page);
    }

    /// Every timer waiting gone off.
    fn timers(&mut self) {
        for (_, timer) in self.ui.take_timers() {
            self.ui.timer(&mut self.reader, &mut self.lumenna, timer).expect("the timer runs");
        }
        self.settle();
    }

    /// `key` pressed on the row in hand.
    fn key(&mut self, key: Key) {
        let (screen, id, _) = self.focused.expect("a row in hand");
        self.event(Event::Key { screen, id, code: key.code() });
        self.settle();
    }

    /// A task added as another process would add it.
    fn seed(&mut self, line: &str) {
        self.lumenna.device.add_task(line.to_owned()).expect("the task is added");
        self.lumenna.app.tick();
        self.settle();
    }
}

#[test]
fn home_lists_the_places_and_enter_opens_one_over_it() {
    let mut flow = Flow::start();
    assert!(flow.rows().iter().any(|r| r.starts_with("Today")), "{:?}", flow.rows());
    flow.enter("Tasks");
    assert_eq!(flow.lumenna.view.place, Some(Place::Tasks));
    assert_eq!(flow.reader.stack.len(), 2, "the place is a screen over Home");
}

#[test]
fn exit_on_a_place_goes_back_to_home() {
    let mut flow = Flow::start();
    flow.enter("Tasks");
    flow.exit();
    assert_eq!(flow.reader.stack.len(), 1);
    assert!(flow.lumenna.view.home.is_some(), "Home is asked for again");
    assert!(flow.rows().iter().any(|r| r.starts_with("Today")));
}

#[test]
fn new_task_on_home_asks_a_line_and_adds_it() {
    let mut flow = Flow::start();
    flow.enter("New task");
    flow.type_line("Buy milk");
    flow.enter("Tasks");
    assert!(flow.rows().iter().any(|r| r.starts_with("Buy milk")), "{:?}", flow.rows());
}

#[test]
fn enter_on_a_task_opens_its_form_and_saving_it_renames_the_task() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.enter("Buy milk");
    let title = flow.top().controls.iter().find(|c| c.kind == "line").map(|c| c.label.clone()).expect("the form has lines");
    flow.fill(&title, "Buy oat milk");
    flow.confirm();
    assert_eq!(flow.top().kind, Kind::List, "the form is closed");
    assert!(flow.rows().iter().any(|r| r.starts_with("Buy oat milk")), "{:?}", flow.rows());
}

#[test]
fn a_form_its_place_took_with_it_does_not_keep_the_next_from_opening() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.enter("Buy milk");
    assert_eq!(flow.top().kind, Kind::Form);
    // Exit on the place under the form, as the reader's Exit once reached it: the form goes with it.
    let place = flow.reader.stack[1].id;
    flow.reader.stack.truncate(1);
    flow.event(Event::Back { screen: place });
    flow.settle();
    flow.enter("Tasks");
    flow.enter("Buy milk");
    assert_eq!(flow.top().kind, Kind::Form, "the form opens again");
}

#[test]
fn the_menu_key_offers_the_row_s_actions_first_named_for_it() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.focus("Buy milk");
    let menu = flow.menu();
    assert!(menu[0].starts_with("Buy milk"), "{menu:?}");
    flow.choose("Buy milk");
    assert!(flow.rows().iter().any(|r| r.starts_with("Mark")), "the row's own actions: {:?}", flow.rows());
}

#[test]
fn space_with_c_marks_the_task_in_hand_done_through_the_app() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.focus("Buy milk");
    flow.key(Key::space('c'));
    let done = flow.lumenna.view.list.as_ref().is_some_and(|list| list.items.iter().all(|item| item.row.title != "Buy milk" || item.row.checked == Some(true)));
    assert!(done, "{:?}", flow.rows());
}

#[test]
fn the_row_s_menu_offers_every_action_it_has_delete_among_them() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.focus("Buy milk");
    flow.menu();
    flow.choose("Buy milk");
    let wanted: Vec<String> = flow.lumenna.view.list.as_ref().map(|list| list.offered.iter().map(|o| o.sentence.clone()).collect()).unwrap_or_default();
    let rows = flow.rows();
    assert!(rows.iter().any(|r| r.starts_with("Move to trash")), "{rows:?}, offered {wanted:?}");
}

#[test]
fn space_with_d_on_one_of_homes_own_actions_says_it_does_not_apply() {
    let mut flow = Flow::start();
    flow.focus("New task");
    flow.key(Key::space('d'));
    assert_eq!(flow.reader.said.last().map(String::as_str), Some("That does not apply here."), "{:?}", flow.reader.said);
}

#[test]
fn space_with_d_moves_the_task_in_hand_to_the_trash() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.focus("Buy milk");
    flow.key(Key::space('d'));
    if flow.top().kind == Kind::Ask {
        flow.confirm();
    }
    assert!(!flow.rows().iter().any(|r| r.starts_with("Buy milk")), "{:?}", flow.rows());
}

#[test]
fn the_export_page_lists_the_store_s_own_actions_once() {
    let mut flow = Flow::start();
    flow.enter("Settings");
    let page = flow.rows().into_iter().find(|row| row.starts_with("Export")).expect("the Export and Import page");
    flow.enter(page.split(',').next().unwrap_or_default());
    let erase: Vec<String> = flow.rows().into_iter().filter(|row| row.starts_with("Erase")).collect();
    assert_eq!(erase.len(), 1, "{:?}", flow.rows());
}

#[test]
fn settings_list_the_core_s_pages_and_a_page_shows_its_settings() {
    let mut flow = Flow::start();
    flow.enter("Settings");
    let pages = flow.rows();
    assert!(pages.len() > 1, "{pages:?}");
    let first = pages[0].split(',').next().unwrap_or_default().to_owned();
    flow.enter(&first);
    let page = flow.top();
    assert!(!page.rows.is_empty() || !page.controls.is_empty(), "the page {first:?} shows its settings");
    flow.exit();
    flow.exit();
    assert!(flow.lumenna.view.settings.is_none(), "settings close as the last of them goes");
}

#[test]
fn key_help_is_the_core_s_for_a_reader_each_command_by_its_keys() {
    let mut flow = Flow::start();
    flow.enter("Keyboard shortcuts");
    let rows = flow.rows();
    assert_eq!(rows.first(), Some(&flow.lumenna.words.braille.moving), "{rows:?}");
    assert!(rows.iter().any(|row| row == "Enter+A: New task"), "a command Space keeps for the firmware is pressed with Enter: {rows:?}");
    assert!(rows.iter().any(|row| row == "Space+D: Delete the row"), "{rows:?}");
}

#[test]
fn a_new_task_ending_in_a_project_begun_is_offered_what_would_finish_it() {
    let mut flow = Flow::start();
    for name in ["Work", "Workshop"] {
        flow.lumenna.device.add_project(name.to_owned(), None).expect("the project is made");
    }
    flow.lumenna.app.tick();
    flow.settle();
    flow.enter("New task");
    flow.type_line("Plan the week #wo");
    assert_eq!(flow.top().kind, Kind::Pick, "what would finish #wo is offered");
    let offered = flow.rows();
    assert_eq!(offered, ["Work, project", "Workshop, project"], "each by the core's line");
    flow.choose("Workshop");
    flow.enter("Workshop");
    assert!(flow.rows().iter().any(|row| row.starts_with("Plan the week")), "it went to the project chosen: {:?}", flow.rows());
}

#[test]
fn a_line_ending_in_a_whole_name_is_added_as_it_is() {
    let mut flow = Flow::start();
    flow.lumenna.device.add_project("Work".to_owned(), None).expect("the project is made");
    flow.lumenna.app.tick();
    flow.settle();
    flow.enter("New task");
    flow.type_line("Call the bank #Work");
    assert_ne!(flow.top().kind, Kind::Pick, "nothing to finish, nothing offered");
    flow.enter("Tasks");
    assert!(flow.rows().iter().any(|row| row.starts_with("Call the bank")), "{:?}", flow.rows());
}

/// The task form's line labelled `label`, as the app describes it now.
fn described(flow: &Flow, key: &str) -> String {
    let dialog = flow.lumenna.described.dialog.as_ref().expect("a dialog is open");
    dialog.controls.iter().find(|c| c.key == key).map(|c| c.value.clone()).unwrap_or_else(|| panic!("no {key:?}"))
}

#[test]
fn the_task_form_sends_each_line_as_it_is_confirmed() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.enter("Buy milk");
    assert_eq!(flow.top().rows.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>(), ["Save", "Cancel"], "its own buttons' words");
    flow.fill("Title", "Buy oat milk");
    assert_eq!(flow.top().kind, Kind::Form, "still open");
    assert_eq!(described(&flow, "field:title"), "Buy oat milk", "the app has it before Save");
    flow.confirm();
    assert_eq!(flow.top().kind, Kind::List, "the form is closed");
    assert!(flow.rows().iter().any(|r| r.starts_with("Buy oat milk")), "{:?}", flow.rows());
}

#[test]
fn the_task_forms_notes_are_a_row_whose_enter_writes_them_in_the_editor_over_the_form() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.enter("Buy milk");
    flow.fill("Title", "Buy oat milk");
    let form = flow.top().clone();
    let (index, notes) = form.controls.iter().enumerate().find(|(_, c)| c.label.starts_with("Notes")).expect("a notes row");
    assert_eq!((notes.kind, notes.label.as_str()), ("action", "Notes"), "an action row, not a one-line field");
    flow.focused = Some((form.id, notes.id, index));
    flow.event(Event::Activated { screen: form.id, id: notes.id });
    flow.settle();
    assert_eq!(flow.top().kind, Kind::Editor, "the firmware's editor, which keeps line breaks");
    assert_eq!(flow.reader.stack[flow.reader.stack.len() - 2].id, form.id, "over the form, which stays");
    flow.reader.value = "oat, not cow\nfrom the corner shop".to_owned();
    let editor = flow.top().id;
    flow.reader.stack.pop();
    flow.event(Event::Closed { screen: editor, timed_out: false });
    flow.settle();
    assert_eq!(flow.top().kind, Kind::Form, "back on the form");
    assert_eq!(described(&flow, "field:notes"), "oat, not cow\nfrom the corner shop", "the app has it before Save");
    let title = form.controls.iter().find(|c| c.label == "Title").expect("the title").id;
    assert_eq!(flow.reader.texts[&(form.id.0, title)], "Buy oat milk", "the title typed before is still there");
    let row = flow.top().controls.iter().find(|c| c.id == notes.id).expect("the notes row").label.clone();
    assert_eq!(row, "Notes: oat, not cow / from the corner shop");
    flow.confirm();
    assert_eq!(flow.top().kind, Kind::List, "saved");
}

#[test]
fn a_refused_save_leaves_the_form_open_with_its_reason_and_what_was_typed() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.enter("Buy milk");
    flow.fill("Title", "Buy oat milk");
    flow.fill("Due", "the thirty-third of never");
    flow.confirm();
    let form = flow.top().clone();
    assert_eq!(form.kind, Kind::Form, "asked again");
    assert_eq!(form.controls[0].kind, "text");
    assert!(form.controls[0].label.contains("could not read a date"), "the reason first: {:?}", form.controls[0]);
    let text = |label: &str| {
        let id = form.controls.iter().find(|c| c.label == label).expect("the line").id;
        flow.reader.texts[&(form.id.0, id)].clone()
    };
    assert_eq!((text("Title"), text("Due")), ("Buy oat milk".to_owned(), "the thirty-third of never".to_owned()), "kept");
    flow.fill("Due", "");
    flow.confirm();
    assert_eq!(flow.top().kind, Kind::List, "saved");
    assert!(flow.rows().iter().any(|r| r.starts_with("Buy oat milk")), "{:?}", flow.rows());
}

#[test]
fn cancelling_the_task_form_undoes_what_it_sent() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.enter("Buy milk");
    flow.fill("Title", "Buy oat milk");
    let screen = flow.top().id;
    flow.reader.stack.pop();
    flow.event(Event::Answered { screen, id: 0, value: 0 });
    flow.settle();
    assert_eq!(flow.top().kind, Kind::List, "closed");
    assert!(flow.rows().iter().any(|r| r.starts_with("Buy milk")), "unchanged: {:?}", flow.rows());
}

#[test]
fn enter_on_a_day_in_upcoming_shows_that_day_on_the_same_place_screen() {
    let mut flow = Flow::start();
    flow.seed("water plants tomorrow");
    flow.enter("Upcoming");
    assert_eq!(flow.lumenna.view.place, Some(Place::Upcoming));
    let rows = flow.rows();
    assert!(rows.iter().any(|r| r.starts_with("water plants")), "the task due tomorrow is listed: {rows:?}");
    flow.enter("Tomorrow");
    assert!(flow.lumenna.view.day.is_some(), "the day is shown");
    assert_eq!(flow.reader.stack.len(), 2, "the day is drawn on the place's screen, not a new one over it");
    flow.exit();
    assert!(flow.lumenna.view.home.is_some(), "Exit goes back to Home");
}

#[test]
fn weeks_and_months_move_by_letter_and_enter_goes_down_to_a_day() {
    let mut flow = Flow::start();
    flow.enter("Weeks and months");
    let year = jiff::ZonedDateTime::now().year();
    flow.lumenna.send(lumenna_ffi::ShellEvent::Key("show-year".to_owned()));
    flow.settle();
    // Two on, whose first day is never near enough to be "tomorrow".
    for _ in 0..2 {
        flow.lumenna.send(lumenna_ffi::ShellEvent::Key("next-day".to_owned()));
        flow.settle();
    }
    flow.enter("January");
    let list = flow.lumenna.view.list.as_ref().expect("a list");
    assert!(list.announcement.starts_with(&format!("January {}", year + 2)), "{}", list.announcement);
    assert_eq!(flow.reader.stack.len(), 2, "drawn on the place's screen");
    let first = flow.rows().iter().find(|row| row.contains("1 January")).cloned().expect("the first of the month");
    flow.enter(first.split(',').next().expect("its day"));
    assert!(flow.lumenna.view.day.is_some(), "the day is shown");
}

#[test]
fn the_time_report_and_the_review_open_from_home_as_any_place() {
    let mut flow = Flow::start();
    flow.enter("Time report");
    assert_eq!(flow.lumenna.view.place, Some(Place::Report));
    flow.exit();
    flow.enter("Review");
    assert_eq!(flow.lumenna.view.place, Some(Place::Review));
}

/// A block that began `minutes` ago.
fn block_begun(device: &lumenna_ffi::Device, title: &str, minutes: i64) {
    let start = jiff::ZonedDateTime::now().checked_sub(jiff::SignedDuration::from_mins(minutes)).expect("a moment ago");
    device
        .add_block(lumenna_records::NewBlock {
            title: title.to_owned(),
            at: start.strftime("%H:%M").to_string(),
            minutes: 120,
            date: Some(start.date().to_string()),
            kind: "work".to_owned(),
            ..lumenna_records::NewBlock::default()
        })
        .expect("the block is added");
}

#[test]
fn a_backup_lumenna_made_is_in_the_picker_that_restores_one() {
    let mut flow = Flow::start();
    let kept = tempfile::tempdir().expect("a folder of the test's own");
    flow.lumenna.device.set_setting("backup-dir".to_owned(), kept.path().display().to_string()).expect("a folder of the test's own");
    let made = flow.lumenna.device.backup().expect("a backup");
    let name = std::path::PathBuf::from(&made.path);
    let extension = name.extension().expect("an extension").to_string_lossy().into_owned();
    flow.settings_page("Backups");
    flow.enter("Restore");
    assert!(flow.reader.filter.as_ref().is_some_and(|shown| shown.contains(&extension)), "{extension} among {:?}", flow.reader.filter);
    flow.seed("Added since");
    flow.pick(&name);
    assert!(!flow.reader.said.is_empty(), "how the restore went is said");
    flow.exit();
    flow.exit();
    flow.settings_page("Export");
    flow.enter("Import");
    let shown = flow.reader.filter.clone().unwrap_or_default();
    assert!(shown.contains(&extension) && shown.contains(&"json".to_owned()), "{shown:?}");
}

#[test]
fn a_reminder_due_is_asked_once_and_shown_nowhere_else() {
    let mut flow = Flow::start();
    // Its reminder is five minutes before it: two minutes ago.
    block_begun(&flow.lumenna.device, "Deep work", -3);
    flow.lumenna.app.tick();
    flow.settle();
    flow.lumenna.looked = jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_mins(4)).expect("a moment ago");
    flow.timers();
    let asked: Vec<_> = flow.reader.system.iter().filter(|(_, text, _)| text.contains("Deep work")).collect();
    assert_eq!(asked.len(), 1, "{:?}", flow.reader.system);
    let dismiss = asked[0].2.as_ref().expect("two answers").1.clone();
    assert_eq!(dismiss, "Dismiss", "the core's own button");
    assert!(flow.reader.toasts.is_empty(), "no toast besides: {:?}", flow.reader.toasts);
    assert!(!flow.reader.said.iter().any(|said| said.contains("Deep work")), "nor a message: {:?}", flow.reader.said);
}

#[test]
fn what_came_due_while_the_reader_was_off_is_told_as_it_starts() {
    let dir = tempfile::tempdir().expect("a profile of the test's own");
    let device = lumenna_ffi::Device::new(dir.path().display().to_string()).expect("the store opens");
    block_begun(&device, "Deep work", 60);
    drop(device);
    let flow = Flow::start_in(dir);
    assert_eq!(flow.reader.toasts.len(), 1, "one summary of what was missed: {:?}", flow.reader.toasts);
    assert!(flow.reader.toasts[0].contains("missed"), "{:?}", flow.reader.toasts);
    assert!(!flow.reader.said.iter().any(|said| said.contains("missed")), "and once only: {:?}", flow.reader.said);
}

#[test]
fn the_words_to_compare_are_asked_as_they_come() {
    let mut flow = Flow::start();
    flow.enter("Settings");
    flow.enter("Devices");
    let asked = |view: &mut lumenna_app::ViewModel| {
        let devices = view.devices.as_mut().expect("the devices are shown");
        devices.pairing = Some(lumenna_app::network::PairingView {
            name: "reader".to_owned(),
            theirs: String::new(),
            mine: None,
            running: true,
            waiting: true,
            finding: false,
            number: 1,
            problem: None,
            going_on: None,
            mine_line: None,
            matching: None,
            status: String::new(),
            words: Some(vec!["apple".to_owned(), "river".to_owned(), "stone".to_owned()]),
            question: Some("Do the words match? apple, river, stone".to_owned()),
        });
    };
    flow.turn(asked);
    let form = flow.top();
    assert_eq!((form.kind, form.title.as_str()), (Kind::Form, "Do the words match? apple, river, stone"), "asked over the list");
    // The question is what it opens on, with the two answers under it.
    assert_eq!(form.controls.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Do the words match? apple, river, stone"]);
    let words = &flow.lumenna.view.devices.as_ref().expect("the devices").words;
    assert_eq!(flow.rows(), [words.match_yes.clone(), words.match_no.clone()]);
}

#[test]
fn a_device_can_be_paired_after_another_without_leaving_the_devices() {
    let mut flow = Flow::start();
    flow.enter("Settings");
    flow.enter("Devices");
    // One paired: the app's pairing is over.
    flow.lumenna.send(lumenna_ffi::ShellEvent::Devices(lumenna_app::DevicesEvent::Pair(lumenna_app::PairEvent::Cancel)));
    flow.settle();
    assert!(flow.lumenna.view.devices.as_ref().is_some_and(|d| d.pairing.is_none()));
    let label = flow.lumenna.view.devices.as_ref().expect("the devices").words.their_code.clone();
    assert!(flow.reader.uncontracted.iter().any(|line| line.starts_with(&label)), "a code is typed a letter at a time");
    let code = flow.top().controls.iter().map(|c| (c.id, c.label.clone())).chain(flow.top().rows.clone()).find(|(_, row)| row.starts_with(&label)).expect("the code's field");
    let screen = flow.top().id;
    flow.reader.texts.insert((screen.0, code.0), "ab12".to_owned());
    flow.event(Event::Activated { screen, id: code.0 });
    flow.settle();
    assert!(flow.lumenna.view.devices.as_ref().is_some_and(|d| d.pairing.is_some()), "the code is taken");
}

#[test]
fn a_file_saved_says_so() {
    let mut flow = Flow::start();
    flow.settings_page("Export");
    let export = flow.rows().into_iter().find(|row| row.starts_with("Export JSON")).expect("an export");
    flow.enter(&export);
    let to = flow._dir.path().join("tasks.json");
    flow.pick(&to);
    assert!(to.exists());
    assert!(flow.reader.said.iter().any(|said| said.starts_with("Saved") && said.contains("tasks.json")), "{:?}", flow.reader.said);
}

#[test]
fn a_filter_typed_says_how_it_was_read_and_what_it_found() {
    let mut flow = Flow::start();
    flow.seed("Buy milk p1");
    flow.seed("Call the bank");
    flow.enter("Tasks");
    flow.focus("Buy milk");
    flow.menu();
    flow.choose("Tasks");
    flow.choose("Filter");
    flow.type_line("p1");
    let said = flow.reader.said.last().cloned().unwrap_or_default();
    assert!(said.contains("1 task") && said.to_lowercase().contains("priority"), "{:?}", flow.reader.said);
}

#[test]
fn the_clock_is_the_settings_which_is_offered_and_starts_at_12_hours() {
    let mut flow = Flow::start();
    flow.lumenna.device.add_task("Call the bank tomorrow at 14:30".to_owned()).expect("the task is added");
    flow.lumenna.app.tick();
    flow.settle();
    flow.enter("Tasks");
    assert!(flow.rows().iter().any(|row| row.contains("2:30 PM")), "{:?}", flow.rows());
    flow.exit();
    flow.settings_page("General");
    let clock = flow.lumenna.app.settings_page_on(0, "general".to_owned()).expect("the page").controls.into_iter().find(|c| c.key.ends_with("clock")).expect("the clock");
    assert_eq!(clock.options[clock.selected.expect("one") as usize].title, "12-hour");
    flow.lumenna.send(lumenna_ffi::ShellEvent::Settings(lumenna_app::SettingsEvent::Set { key: "clock".to_owned(), value: "24-hour".to_owned() }));
    flow.settle();
    flow.exit();
    flow.exit();
    flow.enter("Tasks");
    assert!(flow.rows().iter().any(|row| row.contains("14:30")), "{:?}", flow.rows());
}

#[test]
fn a_key_on_a_row_gone_since_it_was_drawn_leaves_the_next_alone() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.seed("Call the bank");
    flow.enter("Tasks");
    flow.focus("Buy milk");
    let gone = flow.lumenna.view.list.as_ref().and_then(|l| l.items.iter().find(|i| i.row.title == "Buy milk")).map(|i| i.row.id.clone()).expect("the task");
    // Gone elsewhere, the reader still showing it: the app has the change, the screen not yet.
    flow.lumenna.device.trash_task(gone).expect("trashed");
    flow.lumenna.app.tick();
    while !flow.lumenna.app.is_still() {
        std::thread::sleep(Duration::from_millis(2));
    }
    flow.key(Key::space('d'));
    assert!(flow.rows().iter().any(|row| row.starts_with("Call the bank")), "{:?}", flow.rows());
}

#[test]
fn a_task_on_two_days_of_upcoming_is_two_rows_each_taken_in_hand() {
    let mut flow = Flow::start();
    flow.seed("Essay in 3 days");
    let essay = flow.lumenna.device.search_results("Essay".to_owned()).expect("found").remove(0).launch;
    let id = essay.strip_prefix("task:").expect("a task").to_owned();
    let starts = lumenna_records::TaskEdit { start: Some("tomorrow".to_owned()), ..Default::default() };
    flow.lumenna.device.edit_task(id.clone(), starts).expect("it starts tomorrow");
    flow.lumenna.app.tick();
    flow.settle();
    flow.enter("Upcoming");
    let rows: Vec<(usize, u32)> = flow.top().rows.iter().enumerate().filter(|(_, (_, text))| text.starts_with("Essay")).map(|(at, (id, _))| (at, *id)).collect();
    let [first, second] = <[(usize, u32); 2]>::try_from(rows).expect("a row under each day");
    assert_ne!(first.1, second.1, "each row is its own");
    flow.focus_at(second.0, second.1);
    let held = flow.lumenna.view.focus.clone().expect("a row in hand");
    assert_ne!(held, id, "the second, not the task's first");
    // What is done to it is done to the task, and lands on the row it was done from.
    flow.reader.cursor = None;
    flow.key(Key::enter('g'));
    flow.choose("High");
    let details = flow.lumenna.view.details.clone().expect("the task in hand's details");
    assert_eq!((details.task.id.as_str(), details.value("energy").as_str()), (id.as_str(), "high"));
    assert_eq!(flow.lumenna.view.focus.as_deref(), Some(held.as_str()));
    assert_eq!(flow.reader.cursor, Some(second.0), "the reader's cursor with it");
}

#[test]
fn space_with_d_dismisses_a_reminder_due() {
    let dir = tempfile::tempdir().expect("a profile of the test's own");
    let device = lumenna_ffi::Device::new(dir.path().display().to_string()).expect("the store opens");
    block_begun(&device, "Deep work", 60);
    drop(device);
    let mut flow = Flow::start_in(dir);
    flow.enter("Reminders due");
    let row = flow.rows().first().cloned().expect("the reminder");
    flow.focus(&row);
    flow.key(Key::space('d'));
    assert!(flow.lumenna.view.due.is_empty(), "{:?}", flow.lumenna.view.due);
}

#[test]
fn a_devices_and_a_reminders_row_take_their_letters() {
    let mut flow = Flow::start();
    flow.seed("Buy milk tomorrow at 9am");
    flow.enter("Tasks");
    flow.focus("Buy milk");
    let offered = flow.lumenna.view.list.as_ref().expect("the list").offered.clone();
    let reminders = offered.iter().find(|o| o.kind == lumenna_records::ActionKind::Reminders).expect("Reminders");
    flow.lumenna.send(lumenna_ffi::ShellEvent::ActOn(lumenna_app::ActingOn::Row(flow.lumenna.view.focus.clone().expect("a row")), reminders.clone()));
    flow.settle();
    let first = flow.rows().first().cloned().expect("a reminder or Add");
    flow.focus(&first);
    let said = flow.reader.said.len();
    flow.key(Key::space('c'));
    assert!(flow.reader.said.len() > said, "a letter that does nothing there says why");
}

#[test]
fn a_settings_page_and_its_button_open_by_their_letters() {
    let mut flow = Flow::start();
    flow.enter("Settings");
    let first = flow.rows().first().cloned().expect("a page");
    flow.focus(&first);
    // Backups' letter is b, and Import's i on its page.
    flow.key(Key::space('b'));
    assert!(flow.rows().iter().any(|row| row.starts_with("Restore")), "{:?}", flow.rows());
    let first = flow.rows().first().cloned().expect("a row");
    flow.focus(&first);
    flow.key(Key::space('r'));
    assert_eq!(flow.top().title, "file picker", "Restore from a Backup by its letter");
}

#[test]
fn a_blocks_filter_ending_in_a_name_begun_is_offered_what_would_finish_it() {
    let mut flow = Flow::start();
    for name in ["Work", "Workshop"] {
        flow.lumenna.device.add_project(name.to_owned(), None).expect("the project is made");
    }
    flow.enter("Today");
    flow.lumenna.send(lumenna_ffi::ShellEvent::Key("new-block".to_owned()));
    flow.settle();
    let label = flow.lumenna.described.dialog.as_ref().expect("the block form").controls.iter().find(|c| c.syntax.is_some()).expect("the task filter").label.clone();
    flow.fill(&label, "#Wo");
    assert_eq!(flow.top().kind, Kind::Pick, "what would finish #Wo is offered over the form");
    flow.choose("Workshop");
    assert_eq!(flow.top().kind, Kind::Form);
    let filter = flow.lumenna.described.dialog.as_ref().expect("the form").controls.iter().find(|c| c.syntax.is_some()).expect("the filter").value.clone();
    assert_eq!(filter, "#Workshop");
}

#[test]
fn a_fields_hint_is_on_the_menu_key_there() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.enter("Buy milk");
    let form = flow.top().clone();
    let (index, due) = form.controls.iter().enumerate().find(|(_, c)| c.label == "Due").expect("the due date");
    flow.focused = Some((form.id, due.id, index));
    let offered = flow.menu();
    assert!(offered.len() == 1 && offered[0].starts_with("A date, such as tomorrow"), "{offered:?}");
}

#[test]
fn an_automatic_backup_is_looked_for_at_the_first_look() {
    let mut flow = Flow::start();
    let kept = tempfile::tempdir().expect("a folder of the test's own");
    let set = |key: &str, value: String| flow.lumenna.device.set_setting(key.to_owned(), value).expect("set");
    set("backup-dir", kept.path().display().to_string());
    set("backup-every", "1d".to_owned());
    flow.seed("Buy milk");
    flow.timers();
    for _ in 0..200 {
        if std::fs::read_dir(kept.path()).is_ok_and(|mut made| made.next().is_some()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("no backup was made");
}

#[test]
fn projects_on_the_menu_opens_home_on_them_unfolded() {
    let mut flow = Flow::start();
    flow.lumenna.device.add_project("Work".to_owned(), None).expect("the project is made");
    flow.seed("Buy milk");
    flow.enter("Projects");
    assert!(!flow.rows().iter().any(|row| row.starts_with("Work")), "folded");
    flow.enter("Tasks");
    flow.focus("Buy milk");
    flow.menu();
    flow.choose("View");
    flow.choose("Projects");
    assert_eq!(flow.reader.stack.len(), 1, "Home, over nothing");
    let held = flow.lumenna.view.sidebar_held.focus.clone().expect("a row in hand");
    let entry = flow.lumenna.view.sidebar.iter().find(|entry| entry.key == held).expect("the row");
    assert_eq!((entry.title.as_str(), entry.expanded), ("Projects", Some(true)));
}

/// The row of the list in front the reader's cursor was last put on, by the words it starts with.
fn cursor_row(flow: &Flow) -> String {
    let at = flow.reader.cursor.expect("the cursor was put on a row");
    flow.rows()[at].split(',').next().unwrap_or_default().to_owned()
}

#[test]
fn a_menu_command_chosen_for_a_row_gone_since_leaves_the_next_alone() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.seed("Call the bank");
    flow.enter("Tasks");
    flow.focus("Buy milk");
    flow.menu();
    // Not Tasks, the screen's own.
    let task = flow.rows().iter().position(|menu| menu == "Task").expect("the Task menu");
    flow.answer(task);
    let gone = flow.lumenna.view.list.as_ref().and_then(|l| l.items.iter().find(|i| i.row.title == "Buy milk")).map(|i| i.row.id.clone()).expect("the task");
    flow.lumenna.device.trash_task(gone).expect("trashed");
    flow.lumenna.app.tick();
    flow.settle();
    flow.choose("Mark done");
    assert!(flow.lumenna.view.list.as_ref().is_some_and(|list| list.items.iter().any(|item| item.row.title == "Call the bank" && item.row.checked == Some(false))), "{:?}", flow.rows());
    assert!(flow.reader.said.iter().any(|said| said.contains("no longer here")), "{:?}", flow.reader.said);
}

#[test]
fn a_day_refused_is_asked_again_with_why_on_what_was_typed() {
    let mut flow = Flow::start();
    flow.enter("Today");
    flow.lumenna.send(lumenna_ffi::ShellEvent::Key("go-to-day".to_owned()));
    flow.settle();
    flow.type_line("the thirty-third of never");
    assert_eq!(flow.top().kind, Kind::Line, "asked again");
    assert!(flow.top().title.contains("could not read a date"), "{:?}", flow.top().title);
    assert_eq!(flow.reader.value, "the thirty-third of never");
    flow.type_line("tomorrow");
    assert_eq!(flow.top().kind, Kind::List);
    let tomorrow = jiff::ZonedDateTime::now().date().tomorrow().expect("a day").to_string();
    assert_eq!(flow.lumenna.view.day.as_ref().map(|day| day.date.clone()), Some(tomorrow));
}

#[test]
fn a_new_task_refused_is_asked_again_with_why_on_what_was_typed() {
    let mut flow = Flow::start();
    flow.enter("New task");
    flow.type_line("Call mum #Nowhere");
    assert_eq!(flow.top().kind, Kind::Line, "asked again");
    assert!(flow.top().title.contains("Nowhere"), "{:?}", flow.top().title);
    assert_eq!(flow.reader.value, "Call mum #Nowhere");
    // Refused again for the same reason, it is asked again as well.
    flow.type_line("Call mum #Nowhere");
    assert_eq!(flow.top().kind, Kind::Line, "and again");
    flow.type_line("Call mum");
    flow.enter("Tasks");
    assert!(flow.rows().iter().any(|row| row.starts_with("Call mum")), "{:?}", flow.rows());
}

#[test]
fn a_pick_refused_is_asked_again() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.seed("Call the bank");
    let id = |flow: &Flow, title: &str| flow.lumenna.view.list.as_ref().and_then(|l| l.items.iter().find(|i| i.row.title == title)).map(|i| i.row.id.clone()).expect("the task");
    flow.enter("Tasks");
    flow.focus("Buy milk");
    let (milk, bank) = (id(&flow, "Buy milk"), id(&flow, "Call the bank"));
    let under = flow.lumenna.view.list.as_ref().expect("the list").offered.iter().find(|o| o.kind == lumenna_records::ActionKind::MakeSubtaskOf).cloned().expect("Make Subtask Of");
    flow.lumenna.send(lumenna_ffi::ShellEvent::ActOn(lumenna_app::ActingOn::Row(milk.clone()), under));
    flow.settle();
    assert_eq!(flow.top().kind, Kind::Pick);
    // Under it already by the time it is picked, on another device: a loop.
    flow.lumenna.device.move_task(bank, lumenna_records::MoveTarget::Parent { id: milk }).expect("moved");
    flow.choose("Call the bank");
    assert_eq!(flow.top().kind, Kind::Pick, "asked again: {:?}", flow.reader.said);
}

#[test]
fn space_with_s_on_a_place_of_home_opens_settings_once() {
    let mut flow = Flow::start();
    flow.focus("Tasks");
    flow.key(Key::space('s'));
    assert_eq!(flow.reader.stack.len(), 2, "the settings, over Home");
    let page = flow.rows().into_iter().find(|row| row.starts_with("Planning")).expect("a page");
    flow.enter(page.split(',').next().unwrap_or_default());
    flow.exit();
    flow.exit();
    assert_eq!(flow.reader.stack.len(), 1, "Home again");
    assert!(flow.lumenna.view.settings.is_none());
    flow.focus("Tasks");
    flow.key(Key::space('s'));
    assert!(flow.rows().iter().any(|row| row.starts_with("Planning")), "and again: {:?}", flow.rows());
}

#[test]
fn a_project_made_on_home_is_put_in_hand_there() {
    let mut flow = Flow::start();
    flow.focus("Projects");
    flow.reader.cursor = None;
    let new = flow.lumenna.view.sidebar.iter().find(|entry| entry.title == "Projects").and_then(|entry| entry.offered.first()).cloned().expect("New Project");
    let on = lumenna_app::ActingOn::Held(lumenna_app::Side::Sidebar, flow.lumenna.view.sidebar_held.focus.clone().expect("a row"));
    flow.lumenna.send(lumenna_ffi::ShellEvent::ActOn(on, new));
    flow.settle();
    flow.type_line("Work");
    assert_eq!(cursor_row(&flow), "Work", "{:?}", flow.rows());
}

#[test]
fn undo_pressed_on_home_leaves_the_cursor_on_undo() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.focus("Tasks");
    flow.reader.cursor = None;
    flow.enter("Undo");
    assert_eq!(flow.reader.cursor, None);
    flow.enter("Redo");
    assert_eq!(flow.reader.cursor, None);
}

#[test]
fn a_new_task_in_a_place_is_put_in_hand_there() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.seed("Call the bank");
    flow.enter("Tasks");
    flow.reader.cursor = None;
    flow.lumenna.send(lumenna_ffi::ShellEvent::Key("new-task".to_owned()));
    flow.settle();
    flow.type_line("Dust");
    let held = flow.lumenna.view.focus.clone().expect("a row in hand");
    let at = flow.lumenna.view.list.as_ref().expect("the list").items.iter().position(|item| item.key == held);
    assert_eq!(flow.reader.cursor, at, "{:?}", flow.rows());
}

#[test]
fn a_place_opened_again_is_on_the_row_it_was_left_on() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.seed("Call the bank");
    flow.enter("Tasks");
    flow.focus("Call the bank");
    flow.exit();
    flow.reader.cursor = None;
    flow.enter("Tasks");
    assert_eq!(cursor_row(&flow), "Call the bank");
}

#[test]
fn a_reminder_added_and_the_one_after_one_removed_are_put_in_hand() {
    let mut flow = Flow::start();
    flow.seed("Buy milk tomorrow at 9am");
    flow.enter("Tasks");
    flow.focus("Buy milk");
    let reminders = flow.lumenna.view.list.as_ref().expect("the list").offered.iter().find(|o| o.kind == lumenna_records::ActionKind::Reminders).cloned().expect("Reminders");
    flow.lumenna.send(lumenna_ffi::ShellEvent::ActOn(lumenna_app::ActingOn::Row(flow.lumenna.view.focus.clone().expect("a row")), reminders));
    flow.settle();
    flow.reader.cursor = None;
    flow.enter("Add");
    flow.type_line("1h before");
    let held = |flow: &Flow| {
        let held = flow.lumenna.view.reminders_held.focus.clone().expect("a reminder in hand");
        flow.lumenna.view.reminders.as_ref().expect("the list").reminders.iter().position(|reminder| reminder.id == held)
    };
    assert!(flow.reader.cursor.is_some(), "{:?}", flow.rows());
    assert_eq!(flow.reader.cursor, held(&flow), "the one added: {:?}", flow.rows());
}

#[test]
fn a_reminder_due_opened_from_its_question_is_the_one_in_hand() {
    let mut flow = Flow::start();
    block_begun(&flow.lumenna.device, "Deep work", -3);
    block_begun(&flow.lumenna.device, "Email", -4);
    flow.lumenna.app.tick();
    flow.settle();
    flow.lumenna.looked = jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_mins(6)).expect("a moment ago");
    flow.timers();
    let last = flow.lumenna.view.due.last().expect("two due").text.clone();
    let question = flow.reader.system.iter().find(|(_, text, _)| *text == last).map(|(id, ..)| *id).expect("asked");
    flow.answer_system(question, true);
    flow.settle();
    assert_eq!(flow.rows().len(), 2);
    assert_eq!(flow.reader.cursor, Some(1), "{:?}", flow.rows());
    // Dismissed, what takes its place.
    let (index, id) = flow.row(&last);
    flow.focus_at(index, id);
    flow.reader.cursor = None;
    flow.key(Key::space('d'));
    assert_eq!(flow.reader.cursor, Some(0), "{:?}", flow.rows());
}

fn reader_words() -> lumenna_records::background::BackgroundWords {
    lumenna_records::background::background_words(lumenna_records::background::BackgroundKind::ReaderSync)
}

#[test]
fn syncing_goes_on_behind_other_apps_until_it_is_turned_off() {
    let mut flow = Flow::start();
    flow.settings_page("General");
    assert_eq!(flow.syncs_behind(), (true, true), "on where it was never set");
    flow.behind(true);
    assert!(flow.lumenna.app.may_sync(), "behind another app");
    flow.behind(false);

    flow.set_syncs_behind(false);
    assert_eq!(flow.reader.said, [reader_words().off]);
    assert_eq!(flow.syncs_behind(), (false, false));
    assert!(flow.lumenna.app.may_sync(), "in front it syncs all the same");
    flow.behind(true);
    assert!(!flow.lumenna.app.may_sync(), "and stops as the person leaves");
    flow.behind(false);
    assert!(flow.lumenna.app.may_sync());

    flow.set_syncs_behind(true);
    assert_eq!(flow.reader.said, [reader_words().on]);
    flow.behind(true);
    assert!(flow.lumenna.app.may_sync());
}

#[test]
fn a_reader_started_syncs_without_lumenna_being_opened_unless_that_was_turned_off() {
    let flow = Flow::start_behind(tempfile::tempdir().expect("a profile of the test's own"));
    assert!(flow.lumenna.app.may_sync());
    let Flow { _dir: dir, .. } = flow;

    let mut flow = Flow::start_in(dir);
    flow.settings_page("General");
    flow.set_syncs_behind(false);
    let Flow { _dir: dir, .. } = flow;

    let mut flow = Flow::start_behind(dir);
    assert!(!flow.lumenna.app.may_sync(), "kept across the restart");
    flow.behind(false);
    assert!(flow.lumenna.app.may_sync());
    flow.settings_page("General");
    assert_eq!(flow.syncs_behind(), (false, false));
}

#[test]
fn a_choice_that_cannot_be_kept_is_said_and_changes_nothing() {
    let mut flow = Flow::start();
    flow.settings_page("General");
    // Where the reader's own settings are kept can be neither read nor written.
    let kept = flow._dir.path().join("device-settings");
    std::fs::remove_file(&kept).expect("it was kept");
    std::fs::create_dir(&kept).expect("something else in its place");
    flow.set_syncs_behind(false);
    assert_eq!(flow.reader.said.len(), 1, "{:?}", flow.reader.said);
    assert!(flow.reader.said[0].starts_with(&reader_words().failed), "{:?}", flow.reader.said);
    assert_eq!(flow.syncs_behind(), (true, true), "as it was");
    flow.behind(true);
    assert!(flow.lumenna.app.may_sync());
}

#[test]
fn a_reminder_dealt_with_on_another_device_leaves_the_reader() {
    let mut flow = Flow::start();
    flow.behind(true);
    block_begun(&flow.lumenna.device, "Deep work", -3);
    block_begun(&flow.lumenna.device, "Email", -4);
    flow.look(6);
    let asked = |flow: &Flow, about: &str| flow.reader.system.iter().find(|(_, text, _)| text.contains(about)).map(|(id, ..)| *id).expect("asked");
    let (up, waiting) = (flow.reader.waiting[0], flow.reader.waiting[1]);
    let (first, second) = if up == asked(&flow, "Email") { ("Email", "Deep work") } else { ("Deep work", "Email") };

    // The one waiting behind the other cannot be taken away, so it goes as it comes to the display.
    flow.answered_elsewhere(second, "dismiss");
    assert_eq!(flow.reader.waiting, [up, waiting]);
    flow.answered_elsewhere(first, "dismiss");
    assert!(flow.reader.waiting.is_empty(), "{:?}", flow.reader.waiting);
    assert_eq!(flow.reader.system.len(), 2, "and neither is asked again: {:?}", flow.reader.system);
    assert!(flow.reader.said.is_empty(), "{:?}", flow.reader.said);
    assert_eq!((flow.reader.brought, flow.reader.stack.len()), (0, 1), "the app in front stays there");
}

#[test]
fn a_question_that_was_waiting_leaves_once_the_person_answers_the_one_ahead_of_it() {
    let mut flow = Flow::start();
    block_begun(&flow.lumenna.device, "Deep work", -3);
    block_begun(&flow.lumenna.device, "Email", -4);
    flow.look(6);
    let (up, waiting) = (flow.reader.waiting[0], flow.reader.waiting[1]);
    let behind = if flow.reader.system.iter().any(|(id, text, _)| *id == waiting && text.contains("Email")) { "Email" } else { "Deep work" };
    flow.answered_elsewhere(behind, "snooze");
    flow.answer_system(up, false);
    flow.settle();
    assert!(flow.reader.waiting.is_empty(), "{:?}", flow.reader.waiting);
    assert!(flow.lumenna.view.due.is_empty(), "{:?}", flow.lumenna.view.due);
}

#[test]
fn what_lumenna_says_behind_another_app_waits_until_it_is_in_front() {
    let mut flow = Flow::start();
    block_begun(&flow.lumenna.device, "Deep work", -3);
    flow.behind(true);
    flow.look(4);
    let question = flow.reader.waiting[0];
    flow.answer_system(question, false);
    flow.settle();
    assert!(flow.lumenna.view.due.is_empty(), "dismissed");
    flow.lumenna.send(lumenna_ffi::ShellEvent::Key("redo".to_owned()));
    flow.settle();
    assert!(flow.reader.said.is_empty(), "nothing over the app in front: {:?}", flow.reader.said);
    flow.behind(false);
    assert_eq!(flow.reader.said.len(), 1, "{:?}", flow.reader.said);
    assert!(flow.reader.said[0].contains("redo"), "what was not seen, but no dismissal: {:?}", flow.reader.said);
    flow.reader.said.clear();
    flow.behind(true);
    flow.behind(false);
    assert!(flow.reader.said.is_empty(), "once: {:?}", flow.reader.said);
}

/// Two projects called Work, as two devices each making one leave them: this reader's holds one
/// task, the other's two.
fn twins(flow: &mut Flow) {
    // Made first, so the name alone would mean it.
    flow.lumenna.device.add_project("Work".to_owned(), None).expect("a project");
    let mut elsewhere = Flow::start();
    let files = tempfile::tempdir().expect("a folder of the test's own");
    let theirs = files.path().join("theirs.json");
    elsewhere.lumenna.device.add_project("Work".to_owned(), None).expect("a project");
    elsewhere.seed("Theirs #Work");
    elsewhere.seed("Theirs too #Work");
    elsewhere.settings_page("Export");
    elsewhere.enter("Export JSON");
    elsewhere.pick(&theirs);
    flow.seed("Mine #Work");
    let bytes = std::fs::read(&theirs).expect("the export");
    let import = lumenna_app::SettingsEvent::Import { name: "theirs.json".to_owned(), bytes };
    flow.lumenna.send(lumenna_ffi::ShellEvent::Settings(lumenna_app::SettingsEvent::Open));
    flow.lumenna.send(lumenna_ffi::ShellEvent::Settings(import));
    flow.lumenna.send(lumenna_ffi::ShellEvent::Settings(lumenna_app::SettingsEvent::Close));
    flow.settle();
    if flow.reader.stack.len() > 1 {
        flow.exit();
    }
    assert_eq!(flow.rows().iter().filter(|row| row.starts_with("Work")).count(), 2, "{:?}", flow.rows());
}

#[test]
fn two_projects_of_one_name_each_show_and_act_on_their_own() {
    let mut flow = Flow::start();
    twins(&mut flow);
    let works: Vec<String> = flow.rows().into_iter().filter(|row| row.starts_with("Work")).collect();
    let two = works.iter().find(|row| row.contains('2')).expect("the other device's").clone();
    let one = works.iter().find(|row| **row != two).expect("this reader's").clone();
    flow.enter(&one);
    assert_eq!(flow.rows().len(), 1, "{:?}", flow.rows());
    assert!(flow.rows()[0].starts_with("Mine"), "{:?}", flow.rows());
    flow.exit();
    flow.enter(&two);
    assert_eq!(flow.rows().len(), 2, "{:?}", flow.rows());
    flow.lumenna.send(lumenna_ffi::ShellEvent::Key("new-task".to_owned()));
    flow.settle();
    let begun = flow.reader.value.clone();
    flow.type_line(&format!("{begun}A third"));
    assert_eq!(flow.rows().len(), 3, "a task added there lands there: {:?}", flow.rows());
}

#[test]
fn enter_with_m_on_a_project_that_can_be_merged_asks_whether_to_move_or_merge_it() {
    let mut flow = Flow::start();
    twins(&mut flow);
    let two = flow.rows().into_iter().find(|row| row.starts_with("Work") && row.contains('2')).expect("the other device's");
    flow.focus(&two);
    flow.key(Key::enter('m'));
    assert_eq!(flow.rows().len(), 2, "{:?}", flow.rows());
    flow.choose("Merge into");
    flow.choose("Work");
    assert_eq!(flow.rows().iter().filter(|row| row.starts_with("Work")).count(), 1, "{:?}", flow.rows());
    flow.enter("Work");
    assert_eq!(flow.rows().len(), 3, "{:?}", flow.rows());
}

#[test]
fn a_block_over_a_day_long_is_refused_on_its_form() {
    let mut flow = Flow::start();
    flow.enter("Today");
    flow.lumenna.send(lumenna_ffi::ShellEvent::Key("new-block".to_owned()));
    flow.settle();
    let labels: Vec<String> = flow.top().controls.iter().map(|c| c.label.clone()).collect();
    let label = |starting: &str| labels.iter().find(|l| l.starts_with(starting)).unwrap_or_else(|| panic!("no {starting} in {labels:?}")).clone();
    flow.fill(&label("Name"), "Retreat");
    flow.fill(&label("Lasts"), "2160");
    flow.confirm();
    assert_eq!(flow.top().kind, Kind::Form, "asked again");
    let refused: Vec<&String> = flow.top().controls.iter().map(|c| &c.label).filter(|l| l.contains("24 hours")).collect();
    assert_eq!(refused.len(), 1, "why, on the form: {:?}", flow.top().controls);
}

#[test]
fn last_nights_block_is_on_today_and_enter_edits_it() {
    // The longest block there is, begun in yesterday's last minute, is over in today's.
    while jiff::ZonedDateTime::now().datetime().time() >= jiff::civil::time(23, 58, 0, 0) {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    let mut flow = Flow::start();
    let yesterday = jiff::ZonedDateTime::now().date().yesterday().expect("a day before");
    let night = lumenna_records::NewBlock {
        title: "Night shift".to_owned(),
        at: "23:59".to_owned(),
        minutes: 24 * 60,
        date: Some(yesterday.to_string()),
        kind: "work".to_owned(),
        ..lumenna_records::NewBlock::default()
    };
    flow.lumenna.device.add_block(night).expect("the block is added");
    flow.lumenna.app.tick();
    flow.settle();
    flow.enter("Today");
    let row = flow.rows().into_iter().find(|row| row.contains("Night shift")).expect("on today");
    flow.enter(&row);
    flow.fill("Name", "Nights");
    flow.confirm();
    assert!(flow.rows().iter().any(|row| row.contains("Nights")), "{:?}", flow.rows());
}

#[test]
fn a_command_with_no_row_in_hand_does_nothing_to_a_task_shown_nowhere() {
    let mut flow = Flow::start();
    flow.lumenna.device.add_project("Garden".to_owned(), None).expect("a project");
    flow.lumenna.device.add_project("Office".to_owned(), None).expect("a project");
    flow.seed("Weed #Garden");
    flow.enter("Garden");
    flow.enter("Weed");
    // Moved to the other project on its form, which leaves this list with nothing in hand.
    let form = flow.top().clone();
    let field = form.controls.iter().find(|c| c.label.starts_with("Project")).expect("its project").id;
    let dialog = flow.lumenna.described.dialog.clone().expect("the task's form");
    let project = dialog.controls.iter().find(|c| c.label.starts_with("Project")).expect("its project");
    let office = project.options.iter().position(|o| o.title.contains("Office")).expect("the other project");
    flow.reader.choices.insert((form.id.0, field), office);
    flow.event(Event::Activated { screen: form.id, id: field });
    flow.settle();
    flow.confirm();
    assert!(!flow.rows().iter().any(|row| row.starts_with("Weed")), "{:?}", flow.rows());
    let empty = flow.top().rows[0].0;
    flow.focus_at(0, empty);
    let menus = flow.menu();
    if let Some(task) = menus.iter().position(|menu| menu == "Task") {
        flow.answer(task);
        assert!(!flow.rows().iter().any(|row| row.starts_with("Mark done")), "{:?}", flow.rows());
    }
}

#[test]
fn the_menu_on_one_of_homes_own_actions_offers_nothing_of_the_place_last_in_hand() {
    let mut flow = Flow::start();
    flow.lumenna.device.add_project("Work".to_owned(), None).expect("a project");
    flow.seed("Essay #Work");
    flow.enter("Tasks");
    flow.exit();
    for before in ["Work", "Tasks"] {
        flow.focus(before);
        flow.focus("New task");
        let menus = flow.menu();
        assert!(!menus.iter().any(|menu| menu == "Task" || menu.starts_with("Work")), "{menus:?}");
        let menu = flow.top().id;
        flow.reader.stack.pop();
        flow.event(Event::Closed { screen: menu, timed_out: false });
        flow.settle();
    }
}

#[test]
fn a_sittings_letter_and_menu_reach_its_task() {
    let mut flow = Flow::start();
    flow.seed("Draft");
    let now = jiff::ZonedDateTime::now();
    let block = lumenna_records::NewBlock {
        title: "Focus".to_owned(),
        at: "00:00".to_owned(),
        minutes: 24 * 60,
        date: Some(now.date().to_string()),
        kind: "work".to_owned(),
        accepts_tasks: Some(true),
        ..lumenna_records::NewBlock::default()
    };
    flow.lumenna.device.add_block(block).expect("the block is added");
    let listed = |rows: lumenna_records::Rows| rows.rows[0].id.clone();
    let block = listed(flow.lumenna.device.list_blocks().expect("the blocks"));
    let task = listed(flow.lumenna.device.list_tasks(String::new()).expect("the tasks"));
    flow.lumenna.device.assign(task, block, None, None).expect("assigned");
    flow.lumenna.app.tick();
    flow.settle();
    flow.enter("Today");
    flow.focus("Draft");
    let menus = flow.menu();
    let at = menus.iter().position(|menu| menu == "Task").unwrap_or_else(|| panic!("{menus:?}"));
    flow.answer(at);
    assert!(flow.rows().iter().any(|row| row.starts_with("Mark done")), "{:?}", flow.rows());
    flow.choose("Mark done");
    let open = |flow: &Flow| flow.lumenna.device.list_tasks(String::new()).expect("the tasks").rows.len();
    assert_eq!(open(&flow), 0, "the task itself, done");
    flow.focus("Draft");
    flow.key(Key::space('c'));
    assert_eq!(open(&flow), 1, "and not done, by its letter");
}

/// The devices screen, a pairing on it as `change` leaves it: no test looks on the network, where it
/// could meet a person's own.
fn pairing_as(flow: &mut Flow, change: impl Fn(&mut lumenna_app::network::PairingView)) {
    flow.turn(|view| {
        let devices = view.devices.as_mut().expect("the devices are shown");
        let pairing = devices.pairing.as_mut().expect("a pairing is open");
        (pairing.running, pairing.waiting) = (true, true);
        change(pairing);
        devices.pairing_status.clone_from(&pairing.status);
    });
}

#[test]
fn a_device_is_found_or_waited_for_and_one_way_goes_over_to_the_other() {
    let mut flow = Flow::start();
    flow.enter("Settings");
    flow.enter("Devices");
    let at = |flow: &Flow, row: &str| flow.rows().iter().position(|r| r.starts_with(row));
    let (find, wait) = ("Find a device on this network", "Wait with a code");
    assert!(at(&flow, find).expect("Find") < at(&flow, wait).expect("Wait"), "{:?}", flow.rows());
    pairing_as(&mut flow, |pairing| {
        pairing.finding = true;
        pairing.status = "Looking for a device on this network.".to_owned();
    });
    assert!(at(&flow, find).is_none() && at(&flow, wait).is_some() && at(&flow, "Looking for").is_some(), "{:?}", flow.rows());
    let code = "bcdf-gjkm-npqr-tvwx-yzbc-dfgj";
    pairing_as(&mut flow, |pairing| {
        pairing.mine = Some(code.to_owned());
        pairing.mine_line = Some(format!("This device's code: {code}"));
    });
    assert!(at(&flow, find).is_some() && at(&flow, wait).is_none(), "{:?}", flow.rows());
    // The code alone, to read a letter at a time.
    flow.enter("This device's code");
    assert_eq!((flow.top().kind, flow.top().title.as_str()), (Kind::Document, code));
}

/// The words `words`, asked about as question `number`.
fn asking(flow: &mut Flow, number: u32, words: &str) {
    pairing_as(flow, |pairing| {
        (pairing.number, pairing.waiting) = (number, false);
        pairing.words = Some(words.split(' ').map(str::to_owned).collect());
        pairing.question = Some(words.to_owned());
    });
}

/// The questions about words on the reader, the one in front last.
fn asked(flow: &Flow) -> Vec<String> {
    flow.reader.stack.iter().filter(|screen| matches!(screen.kind, Kind::Ask | Kind::Form)).map(|screen| screen.title.clone()).collect()
}

/// What was sent of the pairing since this was last asked.
fn sent_of_pairing(flow: &Flow) -> Vec<PairEvent> {
    let sent = flow.lumenna.sent.take();
    sent.into_iter().filter_map(|event| match event { ShellEvent::Devices(DevicesEvent::Pair(event)) => Some(event), _ => None }).collect()
}

#[test]
fn each_question_about_the_words_is_asked_once_and_answered_by_the_number_it_was_shown_with() {
    let mut flow = Flow::start();
    flow.enter("Settings");
    flow.enter("Devices");
    asking(&mut flow, 4, "apple river stone");
    asking(&mut flow, 4, "apple river stone");
    assert_eq!(asked(&flow), ["apple river stone"], "once, however often it is drawn");
    sent_of_pairing(&flow);
    flow.confirm();
    assert_eq!(sent_of_pairing(&flow), [PairEvent::Answer { number: 4, matched: true }]);
    // The same three words again, a new question.
    asking(&mut flow, 5, "apple river stone");
    assert_eq!(asked(&flow), ["apple river stone"], "asked again");
    // Other words before it is answered: only those are asked about now.
    asking(&mut flow, 6, "cloud lamp tiger");
    assert_eq!(asked(&flow), ["cloud lamp tiger"]);
    let screen = flow.top().id;
    flow.reader.stack.pop();
    flow.event(Event::Closed { screen, timed_out: false });
    flow.settle();
    assert_eq!(sent_of_pairing(&flow), [PairEvent::Answer { number: 6, matched: false }], "Exit is a no");
}

#[test]
fn words_taken_back_close_their_question_which_answers_nothing() {
    let mut flow = Flow::start();
    flow.enter("Settings");
    flow.enter("Devices");
    asking(&mut flow, 4, "apple river stone");
    assert_eq!(asked(&flow), ["apple river stone"]);
    sent_of_pairing(&flow);
    let why = "The other device said the words do not match. Still looking.";
    let looking = |view: &mut lumenna_app::ViewModel| {
        let pairing = view.devices.as_mut().and_then(|devices| devices.pairing.as_mut()).expect("a pairing is open");
        (pairing.running, pairing.waiting, pairing.finding, pairing.number) = (true, true, true, 4);
    };
    flow.turn_saying(looking, Some(why));
    assert!(asked(&flow).is_empty(), "{:?}", flow.reader.stack);
    assert_eq!(sent_of_pairing(&flow), [], "neither yes nor no");
    assert!(flow.reader.said.iter().any(|said| said == why), "{:?}", flow.reader.said);
    assert!(flow.reader.lost.is_empty(), "why stays on the display: {:?}", flow.reader.lost);
}

#[test]
fn leaving_the_devices_or_opening_them_again_leaves_no_pairing_running() {
    let mut flow = Flow::start();
    let looking = |flow: &mut Flow| {
        pairing_as(flow, |pairing| pairing.finding = true);
        sent_of_pairing(flow);
    };
    flow.enter("Settings");
    flow.enter("Devices");
    looking(&mut flow);
    flow.exit();
    assert_eq!(sent_of_pairing(&flow), [PairEvent::Cancel], "Exit");
    // Home from anywhere, with the words being asked about.
    flow.enter("Devices");
    asking(&mut flow, 1, "apple river stone");
    sent_of_pairing(&flow);
    flow.ui.sender().send(|lumenna: &mut Lumenna, ui| crate::home::go_home(lumenna, ui));
    flow.settle();
    assert_eq!(flow.reader.stack.len(), 1);
    assert_eq!(sent_of_pairing(&flow), [PairEvent::Cancel], "nor is the question answered");
    // Another screen over them, and the devices again from there.
    flow.enter("Settings");
    flow.enter("Devices");
    looking(&mut flow);
    let command = |flow: &mut Flow, id: &'static str| {
        flow.ui.sender().send(move |lumenna: &mut Lumenna, ui| crate::menus::run_command(lumenna, ui, id, None));
        flow.settle();
    };
    command(&mut flow, "settings");
    assert_eq!(sent_of_pairing(&flow), [PairEvent::Cancel], "covered by another screen");
    command(&mut flow, "devices");
    assert!(matches!(sent_of_pairing(&flow).last(), Some(PairEvent::Open(_))), "opened afresh");
    asking(&mut flow, 2, "cloud lamp tiger");
    sent_of_pairing(&flow);
    command(&mut flow, "settings");
    assert_eq!(sent_of_pairing(&flow), [PairEvent::Cancel], "covered, the question unanswered");
    assert!(asked(&flow).is_empty() && flow.rows().iter().any(|row| row.starts_with("Planning")), "{:?}", flow.rows());
}

#[test]
fn a_letter_of_the_devices_screens_buttons_presses_it_from_any_row() {
    let mut flow = Flow::start();
    flow.enter("Settings");
    flow.enter("Devices");
    // Sync Now's, with nothing paired: pairing's own would look on the network the test is on.
    flow.reader.said.clear();
    flow.focus("Pair a device");
    flow.key(Key::space('n'));
    flow.settle();
    assert!(flow.reader.said.iter().any(|said| said.starts_with("Syncing")), "{:?}", flow.reader.said);
}

#[test]
fn enter_on_a_reminder_due_first_offers_what_it_is_about_and_shows_it_over_home() {
    let dir = tempfile::tempdir().expect("a profile of the test's own");
    let device = lumenna_ffi::Device::new(dir.path().display().to_string()).expect("the store opens");
    block_begun(&device, "Deep work", -3);
    drop(device);
    let mut flow = Flow::start_in(dir);
    flow.look(4);
    flow.enter("Reminders due");
    let row = flow.rows().first().cloned().expect("the reminder");
    flow.enter(&row);
    flow.choose("Open what it is about");
    let rows = flow.rows();
    assert!(rows.iter().any(|row| row.contains("Deep work")), "today is shown: {rows:?}");
    assert!(flow.lumenna.view.day.is_some() && flow.lumenna.view.home.is_none(), "over Home");
    assert!(!flow.lumenna.view.due.is_empty(), "and it is still due");
}
