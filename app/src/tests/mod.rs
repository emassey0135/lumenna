//! The shell over a real store, on a fake reader: events in as the firmware sends them, and what
//! the reader then shows, as a person would find it. As Lumenna's own flow tests, but through this
//! shell's screens; the firmware itself is bread-ui's and Cellshock's to test.

mod reader;

use std::time::Duration;

use bread_app::{Event, ScreenId};
use bread_ui::{Key, Ui};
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
    _dir: tempfile::TempDir,
}

impl Flow {
    fn start() -> Self {
        let dir = tempfile::tempdir().expect("a profile of the test's own");
        let mut lumenna = Lumenna::open(dir.path(), 2100).expect("the store opens");
        let mut reader = Reader::new();
        let mut ui = Ui::new();
        ui.start(&mut reader, &mut lumenna, HomeScreen::default()).expect("the screens start");
        let mut flow = Self { reader, ui, lumenna, focused: None, _dir: dir };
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
        assert_eq!(self.top().kind, Kind::Choice);
        let (index, id) = self.row(starting);
        let screen = self.top().id;
        self.reader.stack.pop();
        self.event(Event::Answered { screen, id, value: i32::try_from(index).unwrap_or(0) });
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
    assert_eq!(flow.top().kind, Kind::Choice, "what would finish #wo is offered");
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
    assert_ne!(flow.top().kind, Kind::Choice, "nothing to finish, nothing offered");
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
fn the_task_forms_notes_are_read_on_it_and_written_in_the_editor_from_the_menu_key() {
    let mut flow = Flow::start();
    flow.seed("Buy milk");
    flow.enter("Tasks");
    flow.enter("Buy milk");
    let form = flow.top().clone();
    let (index, notes) = form.controls.iter().enumerate().find(|(_, c)| c.label.starts_with("Notes")).expect("a notes row");
    assert_eq!((notes.kind, notes.label.as_str()), ("text", "Notes"), "read on the form, not a one-line field");
    flow.focused = Some((form.id, notes.id, index));
    assert_eq!(flow.menu(), ["Edit notes"]);
    flow.choose("Edit notes");
    assert_eq!(flow.top().kind, Kind::Editor, "the firmware's editor, which keeps line breaks");
    flow.reader.value = "oat, not cow\nfrom the corner shop".to_owned();
    let editor = flow.top().id;
    flow.reader.stack.pop();
    flow.event(Event::Closed { screen: editor, timed_out: false });
    flow.settle();
    assert_eq!(flow.top().kind, Kind::Form, "back on the form");
    assert_eq!(described(&flow, "field:notes"), "oat, not cow\nfrom the corner shop", "the app has it before Save");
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
fn the_time_report_and_the_review_open_from_home_as_any_place() {
    let mut flow = Flow::start();
    flow.enter("Time report");
    assert_eq!(flow.lumenna.view.place, Some(Place::Report));
    flow.exit();
    flow.enter("Review");
    assert_eq!(flow.lumenna.view.place, Some(Place::Review));
}
