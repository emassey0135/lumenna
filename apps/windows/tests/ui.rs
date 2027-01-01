//! The app, driven as a person with a screen reader drives it, and read back as one hears it.
//!
//! Each test starts the real `lumenna.exe` on a store of its own, seeded through the surface,
//! drives it through its own message queue (`automation`), and asserts on what native UI
//! Automation reports — what NVDA and Narrator are given — as the Apple apps' UI tests do with
//! XCUITest. They open windows and take the foreground, so they are ignored by default:
//!
//! ```text
//! cargo test -p lumenna-windows --test ui -- --ignored
//! ```
//!
//! They take turns (`ONE_WINDOW_AT_A_TIME`): a posted key needs its window active, and two at
//! once would take the foreground from each other.

#![cfg(windows)]

#[path = "automation/mod.rs"]
mod automation;

use std::process::{Child, Command};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use automation::Automation;
use lumenna_host::{Lumenna, NewBlock};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP};
use windows::core::w;


static ONE_WINDOW_AT_A_TIME: Mutex<()> = Mutex::new(());

// The menu commands a test gives for a Ctrl shortcut (`src/win/menu.rs`).
const NEW_TASK: &str = "cmd:100";
const SETTINGS: &str = "cmd:111";
const GO_TASKS: &str = "cmd:141";
const GO_TRASH: &str = "cmd:143";
const GO_HISTORY: &str = "cmd:146";
const GO_UPCOMING: &str = "cmd:149";
const PUT_IN_BLOCK: &str = "cmd:169";
const ERASE_PERMANENTLY: &str = "cmd:171";
const MOVE_TO_SECTION: &str = "cmd:175";

/// A running app on a store of its own.
struct App {
    child: Child,
    window: HWND,
    automation: Automation,
    profile: tempfile::TempDir,
    /// The size of screen it is told it has, at 100%, if one is given.
    area: Option<(i32, i32)>,
    backups: tempfile::TempDir,
    _turn: MutexGuard<'static, ()>,
}

impl App {
    /// Starts the app on a fresh store, filled in by `seed` first.
    fn launch(seed: impl FnOnce(&Lumenna)) -> Self {
        Self::launch_with(&[], seed)
    }

    /// Starts the app as `launch` does, with `env` set as well.
    fn launch_with(env: &[(&str, &str)], seed: impl FnOnce(&Lumenna)) -> Self {
        let turn = ONE_WINDOW_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        let profile = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(profile.path().to_str().unwrap()).unwrap();
        // A test's blocks and tasks would otherwise come due as real toasts on the screen of
        // whoever runs it. A test of reminders turns them back on.
        lumenna.set_setting("reminders", "false").unwrap();
        seed(&lumenna);
        drop(lumenna);
        let child = Command::new(env!("CARGO_BIN_EXE_lumenna"))
            .arg("--profile")
            .arg(profile.path())
            // The shortcuts from anywhere are the person's, held by their own copy; a test's
            // must not take them, nor say another program has.
            .arg("--no-shortcuts")
            .env("LUMENNA_BACKUP_DIR", backups.path())
            .envs(env.iter().copied())
            .spawn()
            .expect("the app starts");
        let automation = Automation::new();
        let window = automation.window_of(child.id(), Duration::from_secs(30)).expect("the app shows its window");
        // Settled on Today, with the store read: the day drawn, and focus in it. A cold start
        // — the first test — takes longer than the rest, and a key posted before then is lost.
        automation::wait(Duration::from_secs(30), || automation.named(window, "The Day")).expect("the day is drawn");
        automation.activate(window);
        automation::wait(Duration::from_secs(10), || automation.focus(window).contains("TreeItem").then_some(()))
            .expect("focus is on the day");
        let area = env.iter().find(|(name, _)| *name == "LUMENNA_WORK_AREA").and_then(|(_, area)| area.split_once('x'));
        let area = area.map(|(width, height)| (width.parse().unwrap(), height.parse().unwrap()));
        Self { child, window, automation, profile, area, backups, _turn: turn }
    }

    /// Takes these steps, in order.
    fn post(&self, steps: &[&str]) {
        for step in steps {
            self.automation.post(self.window, step).unwrap_or_else(|why| panic!("{why}"));
        }
    }

    /// Where focus is, as a screen reader would say it.
    fn focus(&self) -> String {
        self.automation.focus(self.window)
    }

    /// What the status line last said.
    fn status(&self) -> String {
        self.automation.status(self.window).unwrap_or_default()
    }

    /// Whether the status line comes to say what `holds` looks for: what follows a write is
    /// said with its answer, which a slow machine takes a while to give.
    fn says(&self, holds: impl Fn(&str) -> bool) -> bool {
        automation::wait(Duration::from_secs(5), || holds(&self.status()).then_some(())).is_some()
    }

    /// Whether focus comes to where `holds` looks for it: the app lands it with a write's answer.
    fn lands(&self, holds: impl Fn(&str) -> bool) -> bool {
        automation::wait(Duration::from_secs(5), || holds(&self.focus()).then_some(())).is_some()
    }

    /// Goes to `place` in the places, by the arrows: whatever others there are before it.
    fn reach(&self, place: &str) {
        self.post(&["f6", "home"]);
        let named = format!("TreeItem '{place}");
        for _ in 0..30 {
            if self.focus().contains(&named) {
                return;
            }
            self.post(&["down"]);
        }
        panic!("no {place} among the places: {}", self.focus());
    }

    /// The window in front — a dialog or sheet when one is open — one element a line.
    fn front(&self) -> Vec<String> {
        self.automation.dump(self.automation.front(self.window), 10)
    }

    /// The step that puts the row whose line says `title` in hand, once it is there.
    fn row(&self, title: &str) -> String {
        let found = automation::wait(Duration::from_secs(5), || {
            let line = self.front().into_iter().find(|line| line.contains("TreeItem '") && line.contains(title))?;
            line.split('\'').nth(1).map(|name| format!("select:{name}"))
        });
        found.unwrap_or_else(|| panic!("no row says {title}: {:#?}", self.front()))
    }

    /// The store, as another process sees it.
    fn store(&self) -> std::sync::Arc<Lumenna> {
        Lumenna::open(self.profile.path().to_str().unwrap()).unwrap()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The lines naming a control a screen reader would reach and hear nothing for.
fn unnamed(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| {
            let line = line.trim_start();
            ["Edit ''", "ComboBox ''", "List ''", "Button ''", "CheckBox ''", "Tree ''", "Tab ''"]
                .iter()
                .any(|kind| line.starts_with(kind))
                // A tab strip is named by the tab selected in it.
                && !line.starts_with("Tab ''")
        })
        .cloned()
        .collect()
}

fn add(lumenna: &Lumenna, text: &str) {
    lumenna.add_task(text).unwrap();
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn the_day_opens_with_its_summary_first_and_focus_on_a_row() {
    let app = App::launch(|_| {});
    let lines = app.automation.dump(app.window, 6);
    let day = lines.iter().position(|l| l.trim_start().starts_with("Tree 'The Day'")).expect("the day is a tree");
    let first = lines[day + 1..].iter().find(|l| l.contains("TreeItem")).expect("the day has rows");
    assert!(first.contains("TreeItem 'Today."), "the summary comes first: {first}");
    assert!(app.focus().contains("TreeItem"), "focus lands on a row: {}", app.focus());
    // A copy started with --no-shortcuts leaves them to the person's own, and says nothing
    // about another program having them.
    assert!(!app.status().contains("already uses"), "{}", app.status());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn the_window_and_the_taskbar_show_the_apps_own_icon_not_windows_default() {
    use windows::Win32::UI::WindowsAndMessaging::{GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, HICON};
    let app = App::launch(|_| {});
    // Its amber disc, above the check: Windows' own application icon has no amber.
    const AMBER: [u8; 3] = [0xFF, 0xC8, 0x3D];
    for (which, index) in [("small", GCLP_HICONSM), ("large", GCLP_HICON)] {
        let icon = HICON(unsafe { GetClassLongPtrW(app.window, index) } as _);
        assert!(!icon.is_invalid(), "the window has a {which} icon");
        let colour = colour_in(icon, (0.5, 0.28)).unwrap_or_else(|| panic!("the {which} icon is read"));
        let near = colour.iter().zip(AMBER).all(|(got, want)| got.abs_diff(want) <= 8);
        assert!(near, "the {which} icon is the app's: {colour:02X?}");
    }
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn space_checks_a_task_off_and_focus_moves_to_the_one_that_took_its_place() {
    let app = App::launch(|lumenna| {
        add(lumenna, "Buy milk");
        add(lumenna, "Call Sam");
    });
    app.post(&[GO_TASKS, "home", "space"]);
    assert!(app.lands(|f| f.contains("TreeItem 'Call Sam'")), "{}", app.focus());
    assert!(app.says(|s| s.starts_with("Completed Buy milk")), "{}", app.status());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_list_gone_back_to_opens_on_its_row_and_folding_and_another_processs_write_leaves_focus_alone() {
    let app = App::launch(|lumenna| {
        add(lumenna, "Write report");
        add(lumenna, "Outline");
        add(lumenna, "Call Sam");
        let rows = lumenna.list_tasks("").unwrap().rows;
        let report = rows.iter().find(|r| r.title == "Write report").unwrap().id.clone();
        let outline = rows.iter().find(|r| r.title == "Outline").unwrap().id.clone();
        lumenna.move_task(&outline, lumenna_host::MoveTarget::Parent { id: report }).unwrap();
    });
    let outline_listed = || app.automation.dump(app.window, 10).iter().any(|l| l.contains("TreeItem 'Outline"));
    app.post(&[GO_TASKS]);
    assert!(outline_listed(), "Outline is listed under Write report");
    // The tree's own Left folds the row, as the app's Collapse.
    app.post(&["select:Write report, 0 of 1 subtask done", "left"]);
    assert!(!outline_listed(), "Outline is folded away under Write report");
    app.post(&["select:Call Sam", "cmd:140", GO_TASKS]);
    assert!(app.focus().contains("TreeItem 'Call Sam'"), "back on the row left in hand: {}", app.focus());
    assert!(!outline_listed(), "still folded on coming back");
    // A write from elsewhere redraws the list and moves nothing.
    app.store().add_task("Water plants").unwrap();
    let listed = automation::wait(Duration::from_secs(5), || {
        app.automation.dump(app.window, 10).iter().any(|l| l.contains("TreeItem 'Water plants'")).then_some(())
    });
    assert!(listed.is_some(), "Water plants never appeared");
    assert!(app.focus().contains("TreeItem 'Call Sam'"), "focus stays where it was: {}", app.focus());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn typing_in_the_details_is_kept_through_a_change_elsewhere_and_saving_sends_only_what_changed() {
    let app = App::launch(|lumenna| add(lumenna, "Buy milk"));
    app.post(&[GO_TASKS, "home", "f6", "cmd:125", "text:Buy oat milk"]);
    // Another device moves its due date meanwhile.
    let store = app.store();
    let id = store.list_tasks("").unwrap().rows[0].id.clone();
    store.edit_task(&id, lumenna_host::TaskEdit { priority: Some(1), ..Default::default() }).unwrap();
    std::thread::sleep(Duration::from_secs(2));
    assert!(app.focus().contains("Buy oat milk"), "the typing is kept: {}", app.focus());
    app.post(&["cmd:162"]);
    let saved = automation::wait(Duration::from_secs(5), || {
        store.show_task(&id).ok().filter(|shown| shown.task.title == "Buy oat milk")
    });
    let saved = saved.unwrap_or_else(|| {
        panic!("the title was saved: {:?}, said {}, focus {}", store.show_task(&id).map(|s| s.task.title), app.status(), app.focus())
    });
    assert_eq!(saved.task.priority, 1, "the priority set elsewhere holds: only the title was sent");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_field_of_ones_own_is_a_line_of_the_details_and_of_the_block_form() {
    let app = App::launch(|lumenna| add(lumenna, "Send the bill"));
    app.post(&[GO_TASKS, "home", "f6"]);
    assert!(app.lands(|focus| focus.starts_with("Edit 'Title:'")), "the details: {}", app.focus());
    app.post(&["focus:Another field:", "text:Client=Acme", "cmd:162"]);
    assert!(app.says(|s| s == "Set Client to Acme on Send the bill"), "{}", app.status());
    assert!(app.focus().starts_with("Edit 'Another field:'"), "focus stays: {}", app.focus());
    app.post(&["focus:Client:"]);
    assert!(app.focus().starts_with("Edit 'Client:'") && app.focus().contains("value='Acme'"), "{}", app.focus());
    app.post(&["tab"]);
    assert!(app.focus().starts_with("Edit 'Another field:'"), "in the form's order: {}", app.focus());
    app.post(&["focus:Client:", "text:Beta", "cmd:162"]);
    assert!(app.says(|s| s == "Set Client to Beta on Send the bill"), "{}", app.status());

    app.post(&["cmd:101", "text:Gym", "focus:Another field:", "text:Trainer=Sam", "enter"]);
    assert!(app.says(|s| s.starts_with("Added")), "{}", app.status());
    app.post(&["cmd:142"]);
    app.post(&[&app.row("Gym"), "enter"]);
    let form = app.front();
    assert!(form.iter().any(|l| l.contains("Edit 'Trainer:'") && l.contains("Sam")), "{form:#?}");
    assert!(unnamed(&form).is_empty(), "{:#?}", unnamed(&form));
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_field_with_focus_keeps_it_as_another_is_added_elsewhere() {
    let app = App::launch(|lumenna| add(lumenna, "Send the bill \"Client\"=Acme"));
    app.post(&[GO_TASKS, "home", "f6", "focus:Client:"]);
    let store = app.store();
    let id = store.list_tasks("").unwrap().rows[0].id.clone();
    let give = |fields: &[&str]| {
        let fields = fields.iter().map(|&field| field.to_owned()).collect();
        store.edit_task(&id, lumenna_host::TaskEdit { fields: Some(fields), ..Default::default() }).unwrap();
    };
    give(&["Budget=500", "Dose=2"]);
    let form = automation::wait(Duration::from_secs(5), || app.front().iter().any(|l| l.contains("Edit 'Budget:'")).then_some(()));
    assert!(form.is_some(), "{:#?}", app.front());
    assert!(app.focus().starts_with("Edit 'Client:'") && app.focus().contains("value='Acme'"), "{}", app.focus());
    app.post(&["tab"]);
    assert!(app.focus().starts_with("Edit 'Dose:'"), "in the form's order: {}", app.focus());
    // The one it is in taken off elsewhere leaves focus on the line that adds one.
    give(&["Dose="]);
    assert!(app.lands(|focus| focus.starts_with("Edit 'Another field:'")), "{}", app.focus());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_details_field_with_focus_takes_a_change_made_elsewhere_once_nothing_is_typed() {
    let app = App::launch(|lumenna| add(lumenna, "Buy milk"));
    app.post(&[GO_TASKS, "home", "f6"]);
    assert!(app.focus().starts_with("Edit 'Title:'"), "{}", app.focus());
    let store = app.store();
    let id = store.list_tasks("").unwrap().rows[0].id.clone();
    store.edit_task(&id, lumenna_host::TaskEdit { title: Some("Buy oat milk".to_owned()), ..Default::default() }).unwrap();
    let taken = automation::wait(Duration::from_secs(5), || app.focus().contains("value='Buy oat milk'").then_some(()));
    assert!(taken.is_some(), "the field shows the change: {}", app.focus());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn f6_goes_round_the_panes() {
    let app = App::launch(|lumenna| add(lumenna, "Buy milk"));
    app.post(&[GO_TASKS, "f6"]);
    assert!(app.focus().starts_with("Edit 'Title:'"), "the details: {}", app.focus());
    app.post(&["f6"]);
    assert!(app.focus().starts_with("Tree 'Places'"), "the places: {}", app.focus());
    app.post(&["f6"]);
    assert!(app.focus().starts_with("Tree 'Tasks'"), "back to the list: {}", app.focus());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_task_another_process_adds_appears_without_a_key_pressed() {
    let app = App::launch(|lumenna| add(lumenna, "Buy milk"));
    app.post(&[GO_TASKS]);
    // As `lum` would, from a process of its own. Noticing by `refresh` alone could miss this
    // when the app's sync loop refreshed first (the GTK app's tests caught it); this has not
    // reproduced that race here, but holds the app to noticing at all.
    for title in ["Call Sam", "Water plants", "Pay rent"] {
        app.store().add_task(title).unwrap();
        let listed = automation::wait(Duration::from_secs(5), || {
            app.automation.dump(app.window, 8).iter().any(|l| l.contains(&format!("TreeItem '{title}'"))).then_some(())
        });
        assert!(listed.is_some(), "{title} never appeared");
    }
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn every_control_in_the_main_window_is_named() {
    let app = App::launch(|lumenna| add(lumenna, "Buy milk"));
    app.post(&[GO_TASKS, "home"]);
    let missing = unnamed(&app.automation.dump(app.window, 10));
    assert!(missing.is_empty(), "unnamed: {missing:#?}");
}

/// The settings pages the app shows, as the core lists them for it (`SettingsView::pages`): this
/// PC keeps Lumenna running at sign-in and follows its own clock, and has an About of its own in
/// the Help menu, so General is there and About is not. Never the whole table, which ends in a
/// page a desktop leaves out.
fn shown_settings_pages() -> Vec<String> {
    let background = Some((lumenna_records::background::BackgroundKind::WindowsSignIn, false));
    let now = jiff::ZonedDateTime::now();
    lumenna_app::settings::view(&lumenna_app::settings::Settings::default(), background, lumenna_app::Abilities::default(), &now, true, false)
        .pages
        .into_iter()
        .map(|page| page.title)
        .collect()
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn every_settings_page_names_its_controls() {
    let app = App::launch(|_| {});
    app.post(&[SETTINGS]);
    for page in shown_settings_pages() {
        app.post(&[&format!("select:{page}")]);
        let lines = app.front();
        assert!(lines.iter().any(|l| l.contains(&format!("TabItem '{page}' selected"))), "{page} is shown");
        let missing = unnamed(&lines);
        assert!(missing.is_empty(), "unnamed on {page}: {missing:#?}");
    }
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_setting_changed_in_settings_is_said_and_kept() {
    let app = App::launch(|_| {});
    app.post(&[SETTINGS, "select:Planning", "focus:Day ends:", "text:7:30", "tab"]);
    // Said once the store has taken it, which is a write's answer away.
    let said = automation::wait(Duration::from_secs(5), || {
        app.front().iter().any(|l| l.contains("Day ends: 7:30") && l.contains("live=polite")).then_some(())
    });
    assert!(said.is_some(), "{:#?}", app.front());
    app.post(&["esc"]);
    assert_eq!(app.store().settings(Some("day-end".to_owned())).unwrap().announcement, "07:30");
}

/// Where Claude Desktop is not installed, as on a test machine.
#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn adding_to_claude_desktop_says_where_it_is_had_when_it_is_not_here() {
    let here = std::process::Command::new("reg").args(["query", "HKCR\\claude"]).output().unwrap().status.success();
    if here {
        eprintln!("skipped: Claude Desktop is here, and would open");
        return;
    }
    let app = App::launch(|_| {});
    app.post(&[SETTINGS, "select:General", "invoke:Add to Claude Desktop"]);
    let said = automation::wait(Duration::from_secs(10), || {
        app.front().iter().any(|l| l.contains("claude.ai/download")).then_some(())
    });
    assert!(said.is_some(), "{:#?}", app.front());
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

/// A Run key value of a test's own (`LUMENNA_RUN_NAME`), gone again however the test ends.
struct RunValue(String);

impl Drop for RunValue {
    fn drop(&mut self) {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyValueW};
        use windows::core::HSTRING;
        unsafe {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN_KEY), &HSTRING::from(&self.0));
        }
    }
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn opening_at_sign_in_is_the_cores_setting_and_toggling_it_writes_the_run_key_and_says_the_cores_sentence() {
    let run = RunValue(format!("Lumenna UI test {}", std::process::id()));
    let app = App::launch_with(&[("LUMENNA_RUN_NAME", &run.0)], |_| {});
    let words = lumenna_records::background::background_words(lumenna_records::background::BackgroundKind::WindowsSignIn);
    app.post(&[SETTINGS, "select:General"]);
    let named = automation::wait(Duration::from_secs(5), || {
        app.front()
            .into_iter()
            .find(|l| l.trim_start().starts_with(&format!("CheckBox '{}'", words.title)) && l.contains(&words.hint))
    });
    let named = named.unwrap_or_else(|| panic!("the box is the core's, its hint described: {:#?}", app.front()));
    assert!(named.contains(" unchecked"), "{named}");
    let said = |sentence: &str| {
        automation::wait(Duration::from_secs(5), || {
            app.front().iter().any(|l| l.contains(sentence) && l.contains("live=polite")).then_some(())
        })
        .is_some()
    };
    app.post(&[&format!("focus:{}", words.title), "space"]);
    assert!(said(&words.on), "{:#?}", app.front());
    let command = registry_string(RUN_KEY, &run.0).expect("the Run key is written");
    assert!(command.contains("--background") && command.contains("--profile"), "{command}");
    app.post(&["space"]);
    assert!(said(&words.off), "{:#?}", app.front());
    assert_eq!(registry_string(RUN_KEY, &run.0), None, "the Run key is removed");
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn going_back_to_a_place_or_a_row_at_once_shows_it_again() {
    let app = App::launch(|lumenna| {
        add(lumenna, "Buy milk");
        add(lumenna, "Call Sam");
    });
    app.reach("Tasks");
    app.automation.post_together(app.window, &["up", "down"]);
    assert!(app.lands(|focus| focus.contains("TreeItem 'Tasks")), "{}", app.focus());
    let listed = automation::wait(Duration::from_secs(5), || {
        app.automation.dump(app.window, 10).iter().any(|line| line.trim_start().starts_with("Tree 'Tasks'")).then_some(())
    });
    assert!(listed.is_some(), "its list is shown: {:#?}", app.automation.dump(app.window, 10));
    // And the row a command is for is the one with focus.
    app.post(&["f6", "home"]);
    app.automation.post_together(app.window, &["down", "up"]);
    app.post(&["cmd:160"]);
    assert!(app.says(|said| said.starts_with("Completed Buy milk")), "{}", app.status());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn weeks_and_months_move_by_the_days_commands_and_enter_goes_down_to_a_day() {
    let first_of_january = |text: &str| text.contains("1 January") || text.contains("January 1,");
    let app = App::launch(|_| {});
    app.post(&["cmd:150"]);
    let title = |begins: &str| automation::wait(Duration::from_secs(5), || app.status().starts_with(begins).then_some(())).is_some();
    assert!(app.lands(|focus| focus.contains("TreeItem 'Today")), "a week, on today: {}", app.focus());
    // View, Year.
    app.post(&["cmd:154"]);
    let year = jiff::ZonedDateTime::now().year();
    assert!(title(&format!("{year}, ")), "{}", app.status());
    // Day, Next: the day's own commands are the year's here.
    // Two on, whose first day is never near enough to be "tomorrow".
    app.post(&["cmd:181"]);
    assert!(title(&format!("{}, ", year + 1)), "{}", app.status());
    app.post(&["cmd:181"]);
    assert!(title(&format!("{}, ", year + 2)), "{}", app.status());
    assert!(app.lands(|focus| focus.contains("TreeItem 'January")), "{}", app.focus());
    app.post(&["enter"]);
    assert!(title(&format!("January {}, ", year + 2)), "{}", app.status());
    assert!(app.lands(|focus| first_of_january(focus)), "{}", app.focus());
    app.post(&["enter"]);
    assert!(automation::wait(Duration::from_secs(5), || app.front().iter().any(|line| first_of_january(line)).then_some(())).is_some(), "{:#?}", app.front());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_block_is_put_in_hand_dragged_and_opened_where_the_day_is_drawn_which_a_screen_reader_is_not_told_of() {
    let app = App::launch(|lumenna| {
        let tomorrow = jiff::ZonedDateTime::now().date().tomorrow().unwrap().to_string();
        let block = NewBlock { title: "Deep work".to_owned(), date: Some(tomorrow), kind: "work".to_owned(), at: "9am".to_owned(), minutes: 60, ..NewBlock::default() };
        lumenna.add_block(block).unwrap();
    });
    app.post(&["cmd:181"]);
    let on = |what: &str| app.lands(|focus| focus.contains("Deep work") && focus.contains(what));
    let drawn = automation::wait(Duration::from_secs(5), || automation::Drawn::of(app.window)).expect("the day is drawn");
    let press = |hour| {
        drawn.mouse(WM_LBUTTONDOWN, hour);
        drawn.mouse(WM_LBUTTONUP, hour);
    };
    press(9.5);
    assert!(on("9:00"), "{}", app.focus());
    // Escape puts back what is dragged.
    drawn.drag(9.3, 10.3);
    app.post(&["esc"]);
    drawn.mouse(WM_LBUTTONUP, 10.3);
    // Its end alone, then the whole of it.
    drawn.drag(9.97, 10.47);
    drawn.mouse(WM_LBUTTONUP, 10.47);
    assert!(on("10:30"), "{}", app.focus());
    drawn.drag(9.3, 10.3);
    drawn.mouse(WM_LBUTTONUP, 10.3);
    assert!(on("11:30"), "{}", app.focus());
    assert!(!app.front().iter().any(|line| line.contains("LumennaTimeline") || line.starts_with("Pane ''")), "{:#?}", app.front());
    press(10.5);
    drawn.mouse(WM_LBUTTONDBLCLK, 10.5);
    drawn.mouse(WM_LBUTTONUP, 10.5);
    assert!(app.lands(|focus| focus.contains("Edit")), "its form: {}", app.focus());
    assert!(app.front().iter().any(|line| line.contains("Deep work")), "{:#?}", app.front());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn delete_in_the_sidebar_asks_before_deleting_a_project() {
    let app = App::launch(|lumenna| {
        lumenna.add_project("Garden", None).unwrap();
    });
    app.reach("Garden");
    app.post(&["delete"]);
    // Windows shows the dialog a moment before it gives a button focus, which the window itself is
    // asked for: UI Automation calls none focused while something else on the desktop is in front.
    let default = automation::wait(Duration::from_secs(5), || Some(app.focus()).filter(|focus| focus.contains("Button 'Cancel'")));
    assert!(default.is_some(), "Cancel is the default: {}", app.focus());
    let dialog = app.front();
    // The question once, as the main instruction, under a title bar naming the app.
    assert!(dialog.iter().any(|l| l.contains("Window 'Lumenna'")), "{dialog:#?}");
    assert_eq!(dialog.iter().filter(|l| l.contains("Delete Garden?")).count(), 1, "{dialog:#?}");
    app.post(&["esc"]);
    let projects = app.store().list_projects().unwrap();
    assert!(projects.rows.iter().any(|p| p.title == "Garden"), "nothing was deleted");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_project_renamed_from_the_sidebar_is_shown_under_its_new_name_its_row_still_in_hand() {
    let app = App::launch(|lumenna| {
        lumenna.add_project("Garden", None).unwrap();
    });
    app.reach("Garden");
    app.post(&["f2"]);
    let asked = automation::wait(Duration::from_secs(5), || app.front().iter().any(|l| l.contains("Edit") && l.contains("FOCUSED")).then_some(()));
    assert!(asked.is_some(), "F2 asks for the name: {:#?}", app.front());
    app.post(&["text:Allotment", "enter"]);
    let renamed = automation::wait(Duration::from_secs(5), || app.focus().contains("TreeItem 'Allotment").then_some(()));
    assert!(renamed.is_some(), "the sidebar's row in hand follows the rename: {}", app.focus());
    let lines = app.automation.dump(app.window, 6);
    assert!(lines.iter().any(|l| l.trim_start().starts_with("Tree 'Allotment'")), "the list shown is the project's: {lines:#?}");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_projects_colour_is_picked_from_the_palette_and_drawn_beside_its_name_never_in_it() {
    // Places and pixels both in physical pixels, whatever the display's scale.
    unsafe {
        windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    // Light, so the mark is the palette's light teal.
    let app = App::launch_with(&[("LUMENNA_DARK", "0")], |lumenna| {
        lumenna.add_project("Garden", None).unwrap();
    });
    app.reach("Garden");
    app.post(&["context"]);
    choose_from_menu(&app, "Colour...");
    let pick = automation::wait(Duration::from_secs(5), || {
        let front = app.front();
        front.iter().any(|l| l.contains("ListItem")).then_some(front)
    })
    .expect("the Colour pick opens");
    let choices: Vec<&String> = pick.iter().filter(|l| l.contains("ListItem")).collect();
    assert_eq!(choices.len(), 12, "No colour and the palette's eleven: {choices:#?}");
    assert!(choices[0].contains("No colour"), "No colour comes first: {choices:#?}");
    // Red, orange, yellow, green, teal: each choice's mark beside its name.
    app.post(&["down", "down", "down", "down", "down"]);
    let dialog = app.automation.front(app.window);
    let teal = app.automation.place_of(dialog, "ListItem 'teal").expect("teal is offered");
    assert!(marked(teal, 0, TEAL), "teal's choice has its mark");
    let red = app.automation.place_of(dialog, "ListItem 'red").expect("red is offered");
    assert!(!marked(red, 0, TEAL), "red's choice has no teal mark");
    app.post(&["enter"]);
    let coloured = automation::wait(Duration::from_secs(5), || {
        let projects = app.store().list_projects().unwrap();
        projects.rows.iter().find(|p| p.title == "Garden").and_then(|p| p.swatch.clone())
    });
    assert_eq!(coloured.map(|swatch| swatch.name).as_deref(), Some("teal"));
    // The mark is before the sidebar's row, and its name is the words alone.
    let garden = automation::wait(Duration::from_secs(5), || {
        let lines = app.automation.dump(app.window, 10);
        lines.iter().find(|l| l.contains("TreeItem 'Garden")).filter(|l| l.contains("teal")).cloned()
    })
    .expect("the sidebar says Garden's colour");
    assert!(garden.contains("TreeItem 'Garden, "), "{garden}");
    let row = app.automation.place_of(app.window, "TreeItem 'Garden").expect("Garden is in the sidebar");
    assert!(automation::wait(Duration::from_secs(5), || marked(row, 40, TEAL).then_some(())).is_some(), "Garden's row has its mark");
    let inbox = app.automation.place_of(app.window, "TreeItem 'Inbox").expect("the Inbox is in the sidebar");
    assert!(!marked(inbox, 40, TEAL), "the Inbox has no colour, and no mark");
}

/// The palette's teal on a light background.
const TEAL: [u8; 3] = [0x00, 0x79, 0x6B];

/// Whether `colour` is on the screen along the middle of `place`, or as far as `before` to its
/// left, where a tree draws an item's image beside the text it reports.
fn marked(place: RECT, before: i32, colour: [u8; 3]) -> bool {
    // A strip five pixels high.
    let middle = (place.top + place.bottom) / 2;
    let strip = RECT { left: place.left - before, top: middle - 2, right: place.right, bottom: middle + 3 };
    on_screen(strip).iter().any(|pixel| pixel.iter().zip(colour).all(|(got, want)| got.abs_diff(want) <= 12))
}

/// What is drawn at `place` on the screen, a colour a pixel, copied off it at once.
fn on_screen(place: RECT) -> Vec<[u8; 3]> {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
    };
    automation::uncovered(place);
    let (left, top, width, height) = (place.left, place.top, place.right - place.left, place.bottom - place.top);
    let mut pixels = vec![0u8; (width * height * 4).max(0) as usize];
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let strip = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, strip.into());
        let _ = BitBlt(memory, 0, 0, width, height, Some(screen), left, top, SRCCOPY);
        SelectObject(memory, old);
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        GetDIBits(memory, strip, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS);
        let _ = DeleteObject(strip.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
    }
    pixels.chunks(4).map(|pixel| [pixel[2], pixel[1], pixel[0]]).collect()
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn the_keyboard_opens_a_rows_context_menu() {
    let app = App::launch(|lumenna| add(lumenna, "Buy milk"));
    app.post(&[GO_TASKS, "home", "context"]);
    assert!(app.automation.menu_open(), "a menu is open");
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn quick_add_reads_back_what_it_will_add_before_adding_it() {
    let app = App::launch(|_| {});
    app.post(&[NEW_TASK, "text:Call Sam tomorrow p1", "tab"]);
    let will_add = format!("Edit '{}:'", lumenna_records::fields::quick_add_words(false).will_add);
    let read_back = |focus: &str| focus.starts_with(&will_add) && focus.contains("Call Sam") && focus.contains("priority 1");
    assert!(app.lands(read_back), "{}", app.focus());
    app.post(&["enter"]);
    assert!(app.says(|s| s.contains("Call Sam")), "{}", app.status());
    let tasks = app.store().list_tasks("").unwrap();
    assert!(tasks.rows.iter().any(|t| t.title == "Call Sam"));
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_jump_lists_new_task_started_again_opens_quick_add_in_the_copy_already_running() {
    let app = App::launch(|_| {});
    // What a Jump List's task runs: the app again, which hands the way in to the copy running.
    let status = Command::new(env!("CARGO_BIN_EXE_lumenna"))
        .arg("--profile")
        .arg(app.profile.path())
        .arg("--no-shortcuts")
        .args(["--launch", "new-task"])
        .status()
        .expect("the second copy starts");
    assert!(status.success(), "the second copy hands over and leaves");
    assert!(app.lands(|focus| focus.starts_with("Edit 'Task:'")), "{}", app.focus());
    app.post(&["text:Call Sam", "enter"]);
    assert!(app.says(|s| s.contains("Call Sam")), "{}", app.status());
    assert!(app.store().list_tasks("").unwrap().rows.iter().any(|t| t.title == "Call Sam"));
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_link_opened_while_the_app_runs_opens_quick_add_on_its_line() {
    let app = App::launch(|_| {});
    // What the registry's command runs, the profile's arguments before the link.
    let status = Command::new(env!("CARGO_BIN_EXE_lumenna"))
        .arg("--profile")
        .arg(app.profile.path())
        .args(["--no-shortcuts", "lumenna://open/new-task?text=Call%20Sam"])
        .status()
        .expect("the second copy starts");
    assert!(status.success(), "the second copy hands over and leaves");
    assert!(app.lands(|focus| focus.starts_with("Edit 'Task:'") && focus.contains("value='Call Sam'")), "{}", app.focus());
    app.post(&["enter"]);
    assert!(app.says(|s| s.contains("Call Sam")), "{}", app.status());
    assert!(app.store().list_tasks("").unwrap().rows.iter().any(|t| t.title == "Call Sam"));
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn cancelling_an_old_question_does_not_cancel_a_question_opened_by_a_launch() {
    let app = App::launch(|lumenna| {
        lumenna.add_project("Garden", None).unwrap();
    });
    app.reach("Garden");
    app.post(&["delete"]);
    let asks = |question: &str| app.front().iter().any(|line| line.contains(question));
    assert!(asks("Delete Garden?"), "{:#?}", app.front());
    // Energy Today, chosen from the Jump List meanwhile.
    let status = Command::new(env!("CARGO_BIN_EXE_lumenna"))
        .arg("--profile")
        .arg(app.profile.path())
        .arg("--no-shortcuts")
        .args(["--launch", "energy-today"])
        .status()
        .expect("the second copy starts");
    assert!(status.success(), "the second copy hands over and leaves");
    std::thread::sleep(Duration::from_secs(1));
    assert!(asks("Delete Garden?"), "the question asked is answered first: {:#?}", app.front());
    app.post(&["esc"]);
    let asked = automation::wait(Duration::from_secs(5), || asks("How Is Your Energy Today?").then_some(()));
    assert!(asked.is_some(), "the new question is then asked: {:#?}", app.front());
    assert!(app.store().list_projects().unwrap().rows.iter().any(|p| p.title == "Garden"), "nothing was deleted");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn completion_offers_only_what_fits_name_first_with_the_first_highlighted() {
    let app = App::launch(|lumenna| {
        lumenna.add_project("Work", None).unwrap();
        lumenna.add_project("Errands", None).unwrap();
    });
    app.post(&[NEW_TASK, "text:Call #Wo", "down"]);
    // What was typed narrowed it already; the name comes first, so its letter — W, not the
    // P of "project" — finds it; and it has focus as the menu opens, so it is read at once.
    // (UI Automation's system-wide focused element names the menu bar while a popup is open;
    // a screen reader follows the item's own focus, which is what this reads.)
    assert_eq!(app.automation.menu_items(), ["MenuItem 'Work, project' key=w FOCUSED"]);
    app.post(&["enter"]);
    assert!(app.focus().contains("value='Call #Work'"), "{}", app.focus());
    assert!(!app.automation.menu_open());
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_saved_filters_query_and_a_blocks_tasks_from_complete_as_the_filter_does() {
    let app = App::launch(|lumenna| {
        lumenna.add_project("Work", None).unwrap();
        lumenna.add_filter("Urgent", "p1").unwrap();
    });
    app.reach("Urgent");
    app.post(&["context"]);
    choose_from_menu(&app, "Change Query...");
    let asked = automation::wait(Duration::from_secs(5), || {
        app.front().iter().any(|l| l.contains("Edit 'Query:'") && l.contains("FOCUSED")).then_some(())
    });
    assert!(asked.is_some(), "Change Query asks for the query: {:#?}", app.front());
    // Nothing opens by itself; Down offers what fits.
    app.post(&["end", "text: #Wo"]);
    assert!(!app.automation.menu_open());
    app.post(&["down"]);
    assert_eq!(app.automation.menu_items(), ["MenuItem 'Work, project' key=w FOCUSED"]);
    app.post(&["enter"]);
    assert!(app.focus().contains("value='p1 #Work'"), "{}", app.focus());
    app.post(&["esc"]);

    app.post(&["cmd:101", "focus:Tasks from:", "text:#Wo", "down"]);
    assert_eq!(app.automation.menu_items(), ["MenuItem 'Work, project' key=w FOCUSED"]);
    app.post(&["enter"]);
    assert!(app.focus().contains("value='#Work'"), "{}", app.focus());
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_task_is_put_in_a_block_from_this_weeks_work_blocks_or_another_days() {
    let app = App::launch(|lumenna| {
        add(lumenna, "Write report");
        // Ending at midnight, so today's is never over yet, whenever the test runs: a block
        // already over is not offered to put a task in.
        let every_day = NewBlock {
            title: "Deep work".to_owned(),
            at: "11pm".to_owned(),
            minutes: 60,
            date: None,
            kind: "work".to_owned(),
            repeat: Some("every day".to_owned()),
            ..NewBlock::default()
        };
        lumenna.add_block(every_day).unwrap();
        let lunch = NewBlock { title: "Lunch".to_owned(), kind: "break".to_owned(), at: "12pm".to_owned(), minutes: 45, date: None, repeat: Some("every day".to_owned()), ..NewBlock::default() };
        lumenna.add_block(lunch).unwrap();
    });
    app.post(&[GO_TASKS, "home", PUT_IN_BLOCK]);
    let picker = app.front();
    let choices: Vec<&String> = picker.iter().filter(|l| l.trim_start().starts_with("ListItem")).collect();
    assert_eq!(choices.len(), 8, "a work block a day for a week, no breaks, then another day: {choices:#?}");
    assert!(choices[0].contains("Today") && choices[0].contains("Deep work"), "{}", choices[0]);
    assert!(choices[7].contains("Another Day"), "{}", choices[7]);
    app.post(&["enter", "text:30", "enter"]);
    assert!(app.says(|s| s.starts_with("Scheduled Write report into Deep work")), "{}", app.status());

    // A block further off: Another Day asks which, then offers that day's.
    let later = jiff::ZonedDateTime::now().date().checked_add(jiff::Span::new().days(10)).unwrap();
    app.post(&[PUT_IN_BLOCK, "end", "enter"]);
    let asked = automation::wait(Duration::from_secs(5), || app.focus().starts_with("Edit").then_some(()));
    assert!(asked.is_some(), "Another Day asks which day: {}", app.focus());
    app.post(&[&format!("text:{later}"), "enter"]);
    let offered = automation::wait(Duration::from_secs(5), || {
        let picker = app.front();
        let choices: Vec<String> = picker.into_iter().filter(|l| l.trim_start().starts_with("ListItem")).collect();
        (choices.len() == 2).then_some(choices)
    });
    let offered = offered.unwrap_or_else(|| panic!("that day's one work block, then another day: {:#?}", app.front()));
    assert!(offered[0].contains("Deep work") && !offered[0].contains("Today"), "{}", offered[0]);
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn space_starts_and_pauses_a_sittings_timer_and_the_menu_offers_resume_and_stop() {
    let app = App::launch(|lumenna| {
        add(lumenna, "Write report");
        let block = NewBlock {
            title: "Deep work".to_owned(),
            at: "11:30pm".to_owned(),
            minutes: 25,
            kind: "work".to_owned(),
            ..NewBlock::default()
        };
        lumenna.add_block(block).unwrap();
        let task = lumenna.list_tasks("").unwrap().rows[0].id.clone();
        let block = lumenna.plan(None).unwrap().blocks[0].series.clone();
        lumenna.assign(&task, &block, None, Some(20)).unwrap();
    });
    // The sitting's row, by the name the app gives it.
    let row = |lumenna: &Lumenna| {
        let plan = lumenna.plan(None).unwrap();
        lumenna_app::speech::sitting(&plan.blocks[0].assignments[0])
    };
    app.post(&[&format!("select:{}", row(&app.store())), "space"]);
    assert!(app.says(|s| s.starts_with("Started timer")), "{}", app.status());
    app.post(&["space"]);
    assert!(app.says(|s| s.to_lowercase().contains("paused")), "{}", app.status());
    assert!(app.focus().contains("paused"), "the row says so: {}", app.focus());
    app.post(&["context"]);
    let items = app.automation.menu_items();
    assert!(items.iter().any(|i| i.contains("Resume Timer")), "{items:#?}");
    assert!(items.iter().any(|i| i.contains("Stop Timer")), "{items:#?}");
    assert!(!items.iter().any(|i| i.contains("Pause Timer")), "{items:#?}");
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn the_block_form_has_every_setting_and_its_flags_follow_the_kind() {
    let app = App::launch(|_| {});
    // New Block, called Commute, at 8am, then Break as its kind — through the form in its tab
    // order, as a keyboard reaches it, past the clock beside the start.
    app.post(&["cmd:101", "text:Commute", "focus:Starts at:", "text:8am", "tab", "tab", "tab", "down"]);
    let form = app.front();
    assert!(unnamed(&form).is_empty(), "{:#?}", unnamed(&form));
    let flag = |name: &str| form.iter().find(|l| l.contains(&format!("CheckBox '{name}'"))).cloned().unwrap_or_default();
    assert!(flag("Takes tasks").contains(" unchecked"), "a break takes no tasks: {form:#?}");
    assert!(flag("Counts toward hours for work").contains(" unchecked"), "{}", flag("Counts toward hours for work"));
    assert!(form.iter().any(|l| l.contains("ComboBox 'Colour")), "the colour is one of the palette's: {form:#?}");
    assert!(form.iter().any(|l| l.contains("Edit 'Emoji:'")), "the emoji is a line Win+. fills: {form:#?}");
    // Set apart from its kind — someone who works on the train — then the flags, where it is, the
    // time to get there and its link, and the right-hand column: repeats, last day, shortest length,
    // filter, and the colour, a drop-down of the palette's names that its letters choose from.
    app.post(&[
        "tab",
        "space",
        "tab",
        "tab",
        "tab",
        "tab",
        "tab",
        "tab",
        "text:every weekday",
        "tab",
        "tab",
        "tab",
        "text:#Inbox",
        "tab",
        "text:teal",
        "enter",
    ]);
    assert!(app.says(|s| s.starts_with("Added")), "{}", app.status());
    let store = app.store();
    let id = store.list_blocks().unwrap().rows[0].id.clone();
    let shown = store.show_block(&id).unwrap();
    assert_eq!((shown.kind.as_str(), shown.accepts_tasks, shown.counts_capacity), ("break", true, false));
    assert_eq!(shown.task_filter.as_deref(), Some("#Inbox"));
    assert_eq!(shown.colour.as_deref(), Some("teal"));
    assert!(shown.repeats, "{shown:?}");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_new_block_with_no_time_of_day_asks_how_many_days() {
    let app = App::launch(|_| {});
    app.post(&["cmd:101", "text:Conference", "focus:All day, at no set time", "space", "tab"]);
    assert!(app.focus().starts_with("Edit 'Lasts, in days:'"), "in place of its start: {}", app.focus());
    let form = app.front();
    assert!(!form.iter().any(|l| l.contains("'Starts at:'") || l.contains("'Lasts, in minutes:'")), "{form:#?}");
    app.post(&["text:3", "focus:Place:", "text:Smith Hall", "enter"]);
    assert!(app.says(|s| s.starts_with("Added")), "{}", app.status());
    let day = app.store().plan(None).unwrap();
    assert_eq!((day.blocks[0].days, day.blocks[0].location.as_deref()), (Some(3), Some("Smith Hall")));
    app.post(&["cmd:142", "home"]);
    assert!(app.focus().contains("Conference, today, 3 days, at Smith Hall"), "{}", app.focus());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn one_day_of_a_block_with_no_time_of_day_has_no_time_to_change() {
    let app = App::launch(|lumenna| {
        let block = NewBlock { title: "On call".to_owned(), days: Some(1), kind: "event".to_owned(), repeat: Some("every day".to_owned()), ..NewBlock::default() };
        lumenna.add_block(block).unwrap();
    });
    app.post(&["cmd:140"]);
    app.post(&[&app.row("On call"), "enter"]);
    let asked = automation::wait(Duration::from_secs(5), || app.front().iter().any(|l| l.contains("Button 'Today Only'")).then_some(()));
    assert!(asked.is_some(), "which days it is for: {:#?}", app.front());
    app.post(&["invoke:Today Only"]);
    let opened = automation::wait(Duration::from_secs(5), || app.front().iter().any(|l| l.contains("Change On call, This Day Only")).then_some(()));
    let form = app.front();
    assert!(opened.is_some(), "{form:#?}");
    assert!(form.iter().any(|l| l.contains("'Place:'")), "{form:#?}");
    assert!(!form.iter().any(|l| l.contains("'Starts at:'") || l.contains("'Lasts, in minutes:'") || l.contains("'Time to get there")), "{form:#?}");
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_block_form_refused_stays_open_as_typed_with_why() {
    let app = App::launch(|lumenna| {
        let block = NewBlock { title: "Deep work".to_owned(), at: "11pm".to_owned(), minutes: 60, kind: "work".to_owned(), ..NewBlock::default() };
        lumenna.add_block(block).unwrap();
    });
    app.post(&["cmd:142", "home", "enter"]);
    let opened = automation::wait(Duration::from_secs(5), || app.front().iter().any(|l| l.contains("Change Deep work")).then_some(()));
    assert!(opened.is_some(), "Enter changes the block: {:#?}", app.front());
    app.post(&["focus:Starts at:", "text:blorp", "enter"]);
    let refused = automation::wait(Duration::from_secs(5), || app.front().iter().any(|l| l.contains("Window 'Lumenna'")).then_some(()));
    assert!(refused.is_some(), "why is said: {:#?}", app.front());
    app.post(&["enter"]);
    let kept = automation::wait(Duration::from_secs(5), || {
        app.front().iter().any(|l| l.contains("Change Deep work")).then_some(()).filter(|_| app.focus().contains("blorp"))
    });
    assert!(kept.is_some(), "the form stays, as typed: {} {:#?}", app.focus(), app.front());
    app.post(&["esc"]);
    let store = app.store();
    let id = store.list_blocks().unwrap().rows[0].id.clone();
    assert_eq!(store.show_block(&id).unwrap().start, "23:00", "nothing was saved");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_new_blocks_start_is_the_cores_and_follows_its_day_until_the_start_is_changed() {
    // The day starts at midnight, so another day's start (00:00) is never today's, which is
    // the next whole hour, whatever time the test runs.
    let app = App::launch(|store| {
        store.set_setting("day-start", "00:00").unwrap();
    });
    let store = app.store();
    let before = store.new_block_start(None).unwrap();
    app.post(&["cmd:101", "focus:Starts at:"]);
    let after = store.new_block_start(None).unwrap();
    let today = app.focus();
    assert!(today.contains(&format!("value='{before}'")) || today.contains(&format!("value='{after}'")), "{today}");
    assert!(!today.contains("value='00:00'"), "{today}");
    // Another day asks the core again.
    app.post(&["focus:Day:", "text:tomorrow", "focus:Starts at:"]);
    assert!(app.focus().contains("value='00:00'"), "{}", app.focus());
    // A start the person typed stays, whatever day follows.
    app.post(&["text:7pm", "focus:Day:", "text:today", "focus:Starts at:"]);
    assert!(app.focus().contains("value='7pm'"), "{}", app.focus());
    app.post(&["esc"]);
    assert!(store.list_blocks().unwrap().rows.is_empty());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_new_blocks_start_and_day_have_the_systems_pickers_beside_them_which_fill_their_fields() {
    let app = App::launch(|_| {});
    app.post(&["cmd:101", "focus:Starts at:"]);
    let before = value_of(&app.focus());
    // The clock after the start, named for it and what it does, saying its own time.
    app.post(&["tab"]);
    let clock = app.focus();
    assert!(clock.starts_with("Pane 'Starts at, Choose a Time' msaa-value='"), "{clock}");
    // The calendar after the day, its button named too.
    let form = app.front();
    assert!(form.iter().any(|l| l.trim_start().starts_with("Pane 'Day, Choose a Day' msaa-value='")), "{form:#?}");
    assert!(form.iter().any(|l| l.trim_start().starts_with("Button 'Choose a Day'")), "{form:#?}");
    // Its hour turned on by one: the start is that time, as if typed.
    app.post(&["up"]);
    let wanted = an_hour_on(&before);
    let filled = automation::wait(Duration::from_secs(5), || {
        app.front().iter().any(|l| l.contains("Edit 'Starts at:'") && l.contains(&format!("value='{wanted}'"))).then_some(())
    });
    assert!(filled.is_some(), "{before} to {wanted}: {:#?}", app.front());
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_time_setting_has_a_clock_beside_it_applied_when_it_is_left() {
    let app = App::launch(|_| {});
    app.post(&[SETTINGS, "select:Planning", "focus:Day ends:"]);
    let before = value_of(&app.focus());
    app.post(&["tab"]);
    assert!(app.focus().starts_with("Pane 'Day ends, Choose a Time' msaa-value='"), "{}", app.focus());
    // Typed into the field as the arrows turn it, and applied, and said, once it is left.
    app.post(&["up", "tab"]);
    let wanted = an_hour_on(&before);
    let said = automation::wait(Duration::from_secs(5), || {
        app.front().iter().any(|l| l.contains("Day ends: ") && l.contains("live=polite")).then_some(())
    });
    assert!(said.is_some(), "{before} to {wanted}: {:#?}", app.front());
    app.post(&["esc"]);
    assert_eq!(app.store().settings(Some("day-end".to_owned())).unwrap().announcement, wanted);
}

/// A field's value, as UI Automation reads it.
fn value_of(element: &str) -> String {
    element.split("value='").nth(1).and_then(|v| v.split('\'').next()).unwrap_or_default().to_owned()
}

/// `HH:MM` an hour later, as a clock's arrow turns it.
fn an_hour_on(time: &str) -> String {
    let hour: u32 = time.get(..2).and_then(|h| h.parse().ok()).unwrap_or(0);
    format!("{:02}{}", (hour + 1) % 24, time.get(2..).unwrap_or(":00"))
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn an_event_is_given_to_the_share_sheet_as_a_file() {
    let app = App::launch(|lumenna| {
        let block = NewBlock { title: "Dinner".to_owned(), at: "11pm".to_owned(), minutes: 60, kind: "event".to_owned(), ..NewBlock::default() };
        lumenna.add_block(block).unwrap();
    });
    let made = || -> Vec<std::path::PathBuf> {
        let folders = std::fs::read_dir(std::env::temp_dir().join("Lumenna")).into_iter().flatten().flatten();
        folders.map(|folder| folder.path().join("Dinner.ics")).filter(|file| file.exists()).collect()
    };
    let before = made();
    app.post(&["cmd:142", "home", "context"]);
    choose_from_menu(&app, "Share Event");
    let shared = automation::wait(Duration::from_secs(10), || made().into_iter().find(|file| !before.contains(file)));
    let file = shared.unwrap_or_else(|| panic!("no file was made to share: {:#?}", app.front()));
    assert!(std::fs::read_to_string(&file).unwrap().contains("SUMMARY:Dinner"));
    // The sheet is Windows' own window. Where it could not be shown, the app would have asked where to
    // save the file instead.
    std::thread::sleep(Duration::from_secs(2));
    assert!(!app.front().iter().any(|line| line.contains("File name:")), "{:#?}", app.front());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn print_asks_what_and_opens_windows_own_print_dialog_on_it() {
    let app = App::launch(|lumenna| {
        let block = NewBlock { title: "Dinner".to_owned(), at: "11pm".to_owned(), minutes: 60, kind: "event".to_owned(), ..NewBlock::default() };
        lumenna.add_block(block).unwrap();
    });
    app.post(&["cmd:140"]);
    app.post(&["cmd:191"]);
    let asked = app.front();
    assert!(asked.iter().any(|line| line.contains("Window 'Print'")), "{asked:#?}");
    app.post(&["enter"]);
    // The web view starts, lays the page out, and has Windows open its dialog, which is a window of
    // neither the app's nor the test's: "Microsoft Edge WebView2 - Print", or on Server the older one,
    // only "Print" as the app's own question was, but with printers in it.
    let dialog = automation::wait(Duration::from_secs(60), || {
        let older = || app.front().iter().any(|line| line.contains("Select Printer")).then(|| app.automation.window_named("Print")).flatten();
        app.automation.window_titled(" - Print").or_else(older)
    });
    let dialog = dialog.unwrap_or_else(|| panic!("no print dialog: {:#?} {:#?}", app.automation.titles(), app.front()));
    assert!(automation::holds_web_view(app.window));
    // Closed, the web view is let go of, whose processes would stay as long as the app.
    automation::wait(Duration::from_secs(10), || app.automation.invoke(dialog, "Cancel").is_ok().then_some(())).expect("Cancel is pressed");
    let gone = automation::wait(Duration::from_secs(10), || (!automation::holds_web_view(app.window)).then_some(()));
    assert!(gone.is_some(), "the web view stayed: {:#?}", app.front());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_blocks_reminders_are_listed_added_and_removed_as_the_core_offers_them() {
    let app = App::launch(|lumenna| {
        let block = NewBlock { title: "Deep work".to_owned(), at: "11pm".to_owned(), minutes: 60, kind: "work".to_owned(), ..NewBlock::default() };
        lumenna.add_block(block).unwrap();
    });
    let store = app.store();
    let series = store.list_blocks().unwrap().rows[0].id.clone();
    let defaults = store.reminders_of(series.clone()).unwrap();
    app.post(&["cmd:142", "home", "context"]);
    let menu = choose_from_menu(&app, "Reminders...");
    let at = |name: &str| menu.iter().position(|m| m == name);
    assert!(at("Reminders...") < at("Delete Block..."), "{menu:?}");
    let dialog = app.front();
    // Named as the core names a block's list.
    let title = lumenna_records::words::reminders_for("Deep work");
    assert!(dialog.iter().any(|l| l.contains(&format!("Window '{title}'"))), "{dialog:#?}");
    assert!(dialog.iter().any(|l| l.contains(&defaults.reminders[0].words)), "the default is listed: {dialog:#?}");
    assert!(dialog.iter().any(|l| l.contains(&defaults.announcement)), "{dialog:#?}");
    assert!(unnamed(&dialog).is_empty(), "{:#?}", unnamed(&dialog));

    // Add Reminder asks for a phrase, and the block's own replaces the default.
    app.post(&["invoke:Add Reminder...", "text:at end", "enter"]);
    // Written with the answer, which a slow machine takes a while to give.
    let added = automation::wait(Duration::from_secs(5), || {
        let own = store.reminders_of(series.clone()).unwrap();
        (own.reminders.len() == 1 && own.reminders[0].own).then_some(own)
    });
    let own = added.unwrap_or_else(|| panic!("{:?}", store.reminders_of(series.clone()).unwrap()));
    let dialog = app.front();
    assert!(dialog.iter().any(|l| l.contains(&own.reminders[0].words)), "{dialog:#?}");
    // A phrase the core cannot read is refused, and asked again.
    app.post(&["invoke:Add Reminder...", "text:whenever", "enter"]);
    assert!(app.front().iter().any(|l| l.contains("Window 'Lumenna'")), "the refusal: {:#?}", app.front());
    app.post(&["enter", "esc"]);
    assert_eq!(store.reminders_of(series.clone()).unwrap().reminders.len(), 1);

    // Enter in the list changes when it goes off, from what it is set for, and it stays the same one.
    app.post(&["focus:Reminders:", "enter", "text:5m after end", "enter"]);
    let changed = automation::wait(Duration::from_secs(5), || {
        let own = store.reminders_of(series.clone()).unwrap().reminders.remove(0);
        (own.words == "5 minutes after it ends").then_some(own.id)
    });
    assert_eq!(changed, Some(own.reminders[0].id.clone()), "{:?}", store.reminders_of(series.clone()).unwrap());

    // A double-click too, as in every other list.
    app.post(&["focus:Reminders:", "doubleclick", "text:10m after end", "enter"]);
    let changed = automation::wait(Duration::from_secs(5), || {
        (store.reminders_of(series.clone()).unwrap().reminders[0].words == "10 minutes after it ends").then_some(())
    });
    assert!(changed.is_some(), "{:?} {:#?}", store.reminders_of(series.clone()).unwrap(), app.front());

    // Delete in the list removes it, and the default is back.
    app.post(&["focus:Reminders:", "delete"]);
    let after = store.reminders_of(series).unwrap();
    assert!(after.reminders.iter().all(|r| !r.own), "{after:?}");
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_reminder_that_comes_due_is_a_windows_notification_with_the_cores_buttons() {
    use windows::UI::Notifications::ToastNotificationManager;
    use windows::core::HSTRING;

    // An identity of the test's own, so it shows and clears nothing of the person's.
    const ID: &str = "dev.emassey0135.Lumenna.UiTest";
    let due = jiff::ZonedDateTime::now().checked_sub(jiff::Span::new().minutes(1)).unwrap();
    let app = App::launch_with(&[("LUMENNA_APP_ID", ID)], |lumenna| {
        lumenna.set_setting("reminders", "true").unwrap();
        lumenna.add_task(&format!("Call the bank {} at {}", due.date(), due.strftime("%H:%M"))).unwrap();
        let task = lumenna.list_tasks("").unwrap().rows[0].id.clone();
        lumenna.add_reminder(task, "due".to_owned(), 0).unwrap();
        // As if this device last gave reminders a few minutes ago, so the minute just gone is
        // owed now rather than after the next one.
        let since = jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_mins(3)).unwrap();
        let settings = lumenna.path().join("device-settings");
        let mut text = std::fs::read_to_string(&settings).unwrap_or_default();
        text.push_str(&format!("reminders-delivered\t{since}\n"));
        std::fs::write(&settings, text).unwrap();
    });
    let history = ToastNotificationManager::History().unwrap();
    let shown = automation::wait(Duration::from_secs(15), || {
        let toasts = history.GetHistoryWithId(&HSTRING::from(ID)).ok()?;
        (0..toasts.Size().ok()?).find_map(|i| toasts.GetAt(i).ok()?.Content().ok()?.GetXml().ok().map(|x| x.to_string_lossy()))
    });
    let _ = history.ClearWithId(&HSTRING::from(ID));
    // It shows the app's icon, which the identity names as a file.
    let icon = registry_string(&format!("Software\\Classes\\AppUserModelId\\{ID}"), "IconUri");
    windows_registry_forget(ID);
    let xml = shown.expect("a toast was shown");
    assert!(xml.contains("Call the bank"), "{xml}");
    let icon = icon.expect("the identity names an icon");
    let image = std::fs::read(&icon).unwrap_or_else(|why| panic!("{icon}: {why}"));
    assert!(image.starts_with(b"\x89PNG"), "{icon} is a PNG");
    let store = app.store();
    let task = store.list_tasks("").unwrap().rows[0].id.clone();
    // Its buttons are the core's.
    let words = store.reminders_due(jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_mins(3)).unwrap().to_string(), None).unwrap();
    let reminder = words.due.iter().find(|r| r.target == task).expect("the core has it due");
    assert!(xml.contains(&reminder.dismiss) && xml.contains(&reminder.snooze), "{xml}");
}

/// Chooses `name` from the context menu that is open, by the arrow keys as the keyboard
/// reaches it, and returns every item it had.
fn choose_from_menu(app: &App, name: &str) -> Vec<String> {
    let items = app.automation.menu_items();
    let names: Vec<String> = items.iter().map(|i| i.split('\'').nth(1).unwrap_or_default().to_owned()).collect();
    let at = names.iter().position(|n| n == name).unwrap_or_else(|| panic!("no {name} in {names:?}"));
    // Down skips separators, so it counts the items before it: from the one highlighted, which a
    // menu opened from the keyboard may start on, else from before the first.
    let from = items.iter().position(|i| i.ends_with(" FOCUSED") || i.contains(" FOCUSED "));
    let between = |start: usize| items[start..at].iter().filter(|i| !i.starts_with("Separator")).count();
    let downs = from.map_or_else(|| between(0) + 1, between);
    for _ in 0..downs {
        app.post(&["down"]);
    }
    app.post(&["enter"]);
    names
}

/// A text value of this user's registry.
fn registry_string(key: &str, name: &str) -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::HSTRING;
    let mut buffer = [0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size)) }
        .ok()
        .ok()?;
    let length = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buffer[..length]))
}

/// The colour at a point of an icon, drawn at its own size, `at` its share of the width and
/// height from the top left.
fn colour_in(icon: windows::Win32::UI::WindowsAndMessaging::HICON, at: (f64, f64)) -> Option<[u8; 3]> {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};
    let mut info = ICONINFO::default();
    unsafe { GetIconInfo(icon, &mut info) }.ok()?;
    let mut bitmap = BITMAP::default();
    unsafe { GetObjectW(info.hbmColor.into(), size_of::<BITMAP>() as i32, Some((&raw mut bitmap).cast())) };
    let (width, height) = (bitmap.bmWidth, bitmap.bmHeight);
    let mut header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; (width * height * 4).max(0) as usize];
    let screen = unsafe { GetDC(None) };
    let rows = unsafe {
        GetDIBits(screen, info.hbmColor, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS)
    };
    unsafe {
        ReleaseDC(None, screen);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
    }
    if rows == 0 {
        return None;
    }
    let (x, y) = ((f64::from(width) * at.0) as usize, (f64::from(height) * at.1) as usize);
    let pixel = &pixels[(y * width as usize + x) * 4..][..3];
    Some([pixel[2], pixel[1], pixel[0]])
}

/// Removes the identity a test gave Windows for its toasts.
fn windows_registry_forget(id: &str) {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &windows::core::HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{id}")));
    }
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn the_pairing_dialog_asks_for_a_code_when_the_field_is_empty() {
    let app = App::launch(|_| {});
    app.post(&[SETTINGS, "select:Devices and Sync", "invoke:Pair a Device..."]);
    let dialog = app.front();
    assert!(dialog.iter().any(|l| l.contains("Window 'Pair a Device'")), "{dialog:#?}");
    assert!(unnamed(&dialog).is_empty(), "{:#?}", unnamed(&dialog));
    app.post(&["invoke:Pair Using This Code"]);
    let asked = app.front();
    assert!(asked.iter().any(|l| l.contains("Type or paste the code the other device shows.")), "{asked:#?}");
    app.post(&["enter"]);
    let dialog = app.front();
    assert!(dialog.iter().any(|l| l.contains("Window 'Pair a Device'")), "{dialog:#?}");
    assert!(dialog.iter().all(|l| !l.contains("Connecting")), "{dialog:#?}");
    app.post(&["esc"]);
}

/// Another device, with a store of its own, pairing by the code the app shows: `lum pair` at a pipe,
/// which takes its answer as a line. Only by code, on which it meets no other device: nothing here
/// may look on the network, where it would meet another test's or a person's.
struct AnotherDevice {
    pairing: std::process::Child,
    _profile: tempfile::TempDir,
}

impl AnotherDevice {
    fn pairing(code: &str) -> Self {
        let profile = tempfile::tempdir().unwrap();
        let pairing = Command::new(lum())
            .args(["pair", "--local-only", code])
            .env("LUMENNA_PROFILE", profile.path().join("profile"))
            .env("LUMENNA_BACKUP_DIR", profile.path().join("backups"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("lum runs");
        Self { pairing, _profile: profile }
    }

    fn answers(&mut self, answer: &str) {
        use std::io::Write;
        writeln!(self.pairing.stdin.as_mut().unwrap(), "{answer}").unwrap();
    }

    /// Whether it ends having paired.
    fn paired(&mut self) -> bool {
        automation::wait(Duration::from_secs(30), || self.pairing.try_wait().unwrap()).expect("it ends").success()
    }
}

impl Drop for AnotherDevice {
    fn drop(&mut self) {
        let _ = self.pairing.kill();
        let _ = self.pairing.wait();
    }
}

/// Whether the window in front comes to hold a line that has `words`, on this device or another's
/// word: a pairing goes by the network.
fn front_comes(app: &App, words: &str) -> bool {
    automation::wait(Duration::from_secs(45), || app.front().iter().any(|line| line.contains(words)).then_some(())).is_some()
}

/// Opens pairing and has it wait, focus left in the field for another device's code: this one's.
fn wait_with_a_code(app: &App) -> String {
    app.post(&[SETTINGS, "select:Devices and Sync", "invoke:Pair a Device...", "invoke:Wait with a Code"]);
    let code = automation::wait(Duration::from_secs(20), || {
        let focus = app.focus();
        focus.contains("This device's code").then(|| focus.split("value='").nth(1)?.split('\'').next().map(ToOwned::to_owned)).flatten()
    });
    let code = code.unwrap_or_else(|| panic!("no code: {} in {:#?}", app.focus(), app.front()));
    app.post(&["focus:Code from the other device:"]);
    code
}

const QUESTION: &str = "Do These Words Match?";

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn pairing_opens_on_finding_a_device_then_waiting_with_a_code() {
    // Find is not pressed: it would look on the network itself, and meet whoever looks there.
    let app = App::launch(|_| {});
    app.post(&[SETTINGS, "select:Devices and Sync", "invoke:Pair a Device..."]);
    assert!(app.focus().contains("'Find a Device on This Network'"), "{}", app.focus());
    app.post(&["tab"]);
    assert!(app.focus().contains("'Wait with a Code'"), "{}", app.focus());
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn words_the_other_device_takes_back_close_their_question_and_answer_nothing() {
    let app = App::launch(|_| {});
    let code = wait_with_a_code(&app);
    let field = app.focus();
    let mut first = AnotherDevice::pairing(&code);
    assert!(front_comes(&app, QUESTION), "{:#?}", app.front());
    first.answers("no");
    assert!(front_comes(&app, "The other device said the words did not match"), "{:#?}", app.front());
    assert!(app.lands(|focus| focus == field), "focus is back where it was: {}", app.focus());
    let dialog = app.front();
    assert!(dialog.iter().any(|line| line.contains("Still waiting, with the same code.")), "{dialog:#?}");

    // The next device's words are asked about, and answered.
    let mut second = AnotherDevice::pairing(&code);
    assert!(front_comes(&app, QUESTION), "{:#?}", app.front());
    app.post(&["invoke:Yes, They Match"]);
    assert!(front_comes(&app, "The words match. Waiting for the same answer on the other device."), "{:#?}", app.front());
    assert!(app.lands(|focus| focus.contains("'Cancel'")), "nothing else to do but wait or give up: {}", app.focus());
    second.answers("yes");
    assert!(second.paired());
    let paired = || app.front().iter().any(|line| line.contains("Window 'Settings'")).then_some(());
    assert!(automation::wait(Duration::from_secs(20), paired).is_some(), "{:#?}", app.front());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn the_words_are_asked_about_on_the_no_which_enter_gives_and_goes_on_waiting_with_the_same_code() {
    let app = App::launch(|_| {});
    let code = wait_with_a_code(&app);
    let mut other = AnotherDevice::pairing(&code);
    assert!(front_comes(&app, QUESTION), "{:#?}", app.front());
    assert!(app.lands(|focus| focus.contains("'No, They Differ'")), "never on the yes: {}", app.focus());
    app.post(&["enter"]);
    // Said after that the words differ, as soon as the pairing has gone back to waiting.
    assert!(front_comes(&app, "Still waiting, with the same code."), "{:#?}", app.front());
    assert!(!other.paired());
    app.post(&["focus:This device's code:"]);
    assert!(app.focus().contains(&code), "{}", app.focus());
    app.post(&["esc"]);
}

/// `lum`, built beside the app: `cargo build -p lumenna-cli` with the same target directory.
fn lum() -> std::path::PathBuf {
    let lum = std::path::Path::new(env!("CARGO_BIN_EXE_lumenna")).with_file_name("lum.exe");
    assert!(lum.exists(), "build lum first, into the same target directory: cargo build -p lumenna-cli");
    lum
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn unpaired_the_app_holds_no_endpoint_so_lum_rpc_answers_itself_and_the_app_shows_what_it_added() {
    use std::io::{BufRead, BufReader, Write};

    // Nothing paired: the app keeps nothing in sync, so it neither holds the endpoint nor
    // serves the pipe, and the firewall asks nothing until the first pairing.
    let app = App::launch(|_| {});
    std::thread::sleep(Duration::from_secs(2));
    assert!(lumenna_host::endpoint::connect(app.profile.path()).is_none(), "an unpaired app serves no pipe");
    let mut rpc = Command::new(lum())
        .arg("rpc")
        .env("LUMENNA_PROFILE", app.profile.path())
        .env("LUMENNA_BACKUP_DIR", app.profile.path().with_extension("backups"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("lum runs");
    let mut replies = BufReader::new(rpc.stdout.take().unwrap());
    writeln!(rpc.stdin.as_mut().unwrap(), r#"{{"jsonrpc":"2.0","id":1,"method":"initialize"}}"#).unwrap();
    let mut answer = String::new();
    replies.read_line(&mut answer).unwrap();
    assert!(answer.contains(r#""process":"lum rpc""#), "lum answers itself: {answer}");
    writeln!(rpc.stdin.as_mut().unwrap(), r#"{{"jsonrpc":"2.0","id":2,"method":"task.add","params":{{"text":"Sent through lum"}}}}"#).unwrap();
    let mut added = String::new();
    replies.read_line(&mut added).unwrap();
    assert!(added.contains("Sent through lum"), "{added}");
    drop(rpc.stdin.take());
    let _ = rpc.wait();
    // Another process's write, which the app takes in within a second or so.
    app.post(&[GO_TASKS]);
    automation::wait(Duration::from_secs(5), || {
        app.automation.dump(app.window, 6).iter().any(|l| l.contains("TreeItem 'Sent through lum")).then_some(())
    })
    .expect("the app lists the task lum added");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn unpaired_lum_sync_says_it_is_not_paired_without_finding_the_app() {
    let app = App::launch(|_| {});
    std::thread::sleep(Duration::from_secs(2));
    let output = Command::new(lum())
        .arg("sync")
        .env("LUMENNA_PROFILE", app.profile.path())
        .env("LUMENNA_BACKUP_DIR", app.profile.path().with_extension("backups"))
        .output()
        .expect("lum runs");
    let said = String::from_utf8_lossy(&output.stdout).to_string() + &String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("not paired"), "{said}");
    assert!(lumenna_host::endpoint::connect(app.profile.path()).is_none(), "the app holds no endpoint");
}

/// The work area of the screen `window` is on.
fn work_area(window: windows::Win32::Foundation::HWND) -> windows::Win32::Foundation::RECT {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};

    let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut monitor);
    }
    monitor.rcWork
}

/// Checks the window in front fits its screen's work area, and that nothing directly in it, or in
/// the page it shows, is seen outside it or over anything else: what Text size at its largest
/// would break. What is scrolled out of view is seen nowhere.
fn fits_and_nothing_overlaps(app: &App, what: &str) {
    let front = app.automation.front(app.window);
    // Otherwise what is measured is the main window, and a dialog that never opened reads as
    // one that does not fit.
    assert!(front != app.window, "{what} did not open: {:#?}", app.front());
    let (window, mut items) = app.automation.boxes(front);
    let page = automation::dialog_of(app.automation.focused(app.window));
    if page != front {
        items.extend(app.automation.boxes(page).1);
    }
    let work = work_area(front);
    assert!(
        window.left >= work.left && window.top >= work.top && window.right <= work.right && window.bottom <= work.bottom,
        "{what} is off the screen: {window:?} in {work:?}"
    );
    if let Some((width, height)) = app.area {
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(front) } as i32;
        let size = (window.right - window.left, window.bottom - window.top);
        assert!(size.0 <= width * dpi / 96 && size.1 <= height * dpi / 96, "{what} is {size:?}, larger than {width} by {height} at {dpi} DPI");
    }
    let inside = |r: &RECT| r.left >= window.left && r.top >= window.top && r.right <= window.right && r.bottom <= window.bottom;
    let over = |a: &RECT, b: &RECT| a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
    // A property sheet's tab strip spans its page, and the title bar is the frame's.
    let laid: Vec<&(String, RECT)> = items
        .iter()
        .filter(|(line, r)| {
            r.right > r.left && r.bottom > r.top && !["Tab ", "TitleBar ", "Pane ", "Window "].iter().any(|k| line.starts_with(k))
        })
        .collect();
    for (line, r) in &laid {
        assert!(inside(r), "{what}: {line} lies outside it: {r:?} in {window:?}");
    }
    // A group box frames the controls inside it.
    let laid: Vec<&&(String, RECT)> = laid.iter().filter(|(line, _)| !line.starts_with("Group ")).collect();
    for (i, (a, ra)) in laid.iter().enumerate() {
        for (b, rb) in &laid[i + 1..] {
            assert!(!over(ra, rb), "{what}: {a} {ra:?} overlaps {b} {rb:?}");
        }
    }
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn every_dialog_fits_the_screen_at_the_largest_text_size_with_nothing_overlapping() {
    // Windows' largest Text size, 225%, without changing the person's own setting, on a small
    // screen, whatever this one is.
    let app = App::launch_with(&[("LUMENNA_TEXT_SCALE", "2.25"), ("LUMENNA_WORK_AREA", "1024x720")], |lumenna| {
        add(lumenna, "Write report");
        // Ending at midnight, so it is never over and Put in a Block always has it to offer.
        let block = NewBlock { title: "Deep work".to_owned(), at: "11pm".to_owned(), minutes: 60, kind: "work".to_owned(), ..NewBlock::default() };
        lumenna.add_block(block).unwrap();
        // A reminder of its own, so its list has every button.
        lumenna.add_reminder(lumenna.list_blocks().unwrap().rows[0].id.clone(), "end".to_owned(), 0).unwrap();
    });
    // The main window fits too, whatever the screen.
    let (window, _) = app.automation.boxes(app.window);
    let work = work_area(app.window);
    assert!(
        window.left >= work.left && window.top >= work.top && window.right <= work.right && window.bottom <= work.bottom,
        "the main window is off the screen: {window:?} in {work:?}"
    );
    app.post(&[NEW_TASK]);
    fits_and_nothing_overlaps(&app, "New Task");
    app.post(&["esc", "cmd:101"]);
    fits_and_nothing_overlaps(&app, "New Block");
    app.post(&["esc", GO_TASKS, "home", PUT_IN_BLOCK]);
    fits_and_nothing_overlaps(&app, "Put in a Block");
    app.post(&["esc", "cmd:142", "home", "context"]);
    choose_from_menu(&app, "Reminders...");
    fits_and_nothing_overlaps(&app, "Reminders");
    app.post(&["esc", "cmd:140", "cmd:184"]);
    fits_and_nothing_overlaps(&app, "Plan the Day");
    app.post(&["esc", "cmd:185"]);
    fits_and_nothing_overlaps(&app, "Replan from Now");
    app.post(&["esc", SETTINGS]);
    for page in shown_settings_pages() {
        app.post(&[&format!("select:{page}")]);
        fits_and_nothing_overlaps(&app, &format!("Settings, {page}"));
    }
    app.post(&["select:Devices and Sync", "invoke:Pair a Device..."]);
    fits_and_nothing_overlaps(&app, "Pair a Device");
    app.post(&["esc", "esc", "f1"]);
    fits_and_nothing_overlaps(&app, "Keyboard Shortcuts");
    app.post(&["esc"]);
}

/// How light a colour is, as WCAG reckons it: 0 for black to 1 for white.
fn luminance(colour: [u8; 3]) -> f64 {
    let [red, green, blue] = colour.map(|part| {
        let part = f64::from(part) / 255.0;
        if part <= 0.040_45 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

/// What of a window is not drawn dark: a control white could not be read on, or words less than 3:1
/// on what is behind them (4.5:1 is the least that is asked for, and a thin letter's strokes are
/// drawn fainter than their colour).
fn not_dark(app: &App, window: HWND, what: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    for (line, place) in app.automation.everything(window) {
        // The title bar is Windows'.
        let kind = line.split(' ').next().unwrap_or_default();
        if place.right - place.left < 8 || place.bottom - place.top < 8 || ["TitleBar", "Window", "Image", "Thumb"].contains(&kind) {
            continue;
        }
        let pixels = on_screen(place);
        let mut counted = std::collections::HashMap::new();
        for pixel in &pixels {
            *counted.entry(*pixel).or_insert(0usize) += 1;
        }
        let behind = *counted.iter().max_by_key(|(_, count)| **count).expect("it has pixels").0;
        if 1.05 / (luminance(behind) + 0.05) < 4.5 {
            wrong.push(format!("{what}: {line} is {behind:?} behind"));
            continue;
        }
        let named = line.split('\'').nth(1).is_some_and(|name| name.chars().any(char::is_alphanumeric));
        let words = ["MenuItem", "TabItem", "Text", "Button", "CheckBox", "TreeItem", "ComboBox"].contains(&kind) && named;
        // The fields a new block leaves empty show an example, and a picker its day or time.
        let example = ["Edit 'Repeats:'", "Edit 'Shortest length, in minutes:'", "Edit 'Tasks from:'", "Edit 'Place:'", "Edit 'Link to join:'"].iter().any(|field| line.starts_with(field));
        let picker = line.contains("Choose a ") && kind == "Pane";
        if words || example || picker {
            // Inside its border, and past a check box's box, which are light whatever the words are.
            let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(window) } as i32;
            let edge = if ["Button", "ComboBox", "Edit", "Pane", "TabItem"].contains(&kind) { 4 * dpi / 96 } else { 0 };
            let past = if kind == "CheckBox" { 18 * dpi / 96 } else { edge };
            let inside = RECT { left: place.left + past, top: place.top + edge, right: place.right - edge, bottom: place.bottom - edge };
            let ahead = on_screen(inside).into_iter().map(luminance).fold(0.0, f64::max);
            let contrast = (ahead + 0.05) / (luminance(behind) + 0.05);
            if contrast < 3.0 {
                wrong.push(format!("{what}: {line} is {contrast:.1}:1 on {behind:?}"));
            }
        }
    }
    wrong
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn in_dark_mode_every_control_is_dark_and_its_words_can_be_read() {
    let app = App::launch_with(&[("LUMENNA_DARK", "1")], |lumenna| add(lumenna, "Write report"));
    let mut wrong = not_dark(&app, app.window, "The main window");
    app.post(&["cmd:101"]);
    wrong.extend(not_dark(&app, app.automation.front(app.window), "New Block"));
    // Reached with Tab, a check box shows it has focus.
    app.post(&["focus:Lasts, in minutes:", "tab", "tab"]);
    let takes_tasks = app.automation.focused(app.window);
    assert!(app.focus().starts_with("CheckBox 'Takes tasks'"), "{}", app.focus());
    let place = automation::place(takes_tasks);
    let with_focus = on_screen(place);
    app.post(&["tab"]);
    assert!(with_focus != on_screen(place), "a check box looks the same with focus as without");
    // A check box draws itself again as it takes focus and as it is checked.
    app.post(&["focus:Anchored, never moved when the day slips", "space"]);
    wrong.extend(not_dark(&app, app.automation.front(app.window), "New Block, anchored"));
    // The calendar a day's picker opens is a window of its own.
    app.post(&["focus:Day:", "tab", "f4"]);
    let calendar = unsafe { FindWindowW(w!("DropDown"), None) }.expect("the calendar opened");
    std::thread::sleep(Duration::from_secs(1));
    wrong.extend(not_dark(&app, calendar, "The calendar"));
    app.post(&["esc"]);
    app.post(&["esc", SETTINGS]);
    for page in shown_settings_pages() {
        app.post(&[&format!("select:{page}")]);
        wrong.extend(not_dark(&app, app.automation.front(app.window), &format!("Settings, {page}")));
    }
    app.post(&["esc"]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A block at 11 at night, and a screen `LUMENNA_WORK_AREA` says is this size at 100%.
fn on_a_screen_of(area: Option<&str>) -> App {
    let env: Vec<(&str, &str)> = area.map(|area| ("LUMENNA_WORK_AREA", area)).into_iter().collect();
    App::launch_with(&env, |lumenna| add(lumenna, "Write report"))
}

/// Checks the dialog, or page, focus is in while each control is reached with Tab: the one with
/// focus is seen whole, and so is the button called `button`. Returns whether it scrolled, the
/// height of its first single-line field, and what a screen reader finds in it, in order.
fn tabbed_through(app: &App, what: &str, button: &str) -> (bool, i32, Vec<String>) {
    let front = app.automation.front(app.window);
    let first = app.automation.focused(app.window);
    let mut dialog = automation::dialog_of(first);
    let (mut scrolled, mut height, mut seen) = (false, 0, Vec::new());
    for _ in 0..60 {
        let control = app.automation.focused(app.window);
        // A sheet's tabs and Close are the sheet's own, the page beside them.
        let at = automation::dialog_of(control);
        if at != front || dialog == front {
            dialog = at;
        }
        let line = app.focus();
        assert_eq!(automation::seen(control), automation::place(control), "{what}: {line} has focus and is not all in view");
        let (_, items) = app.automation.boxes(front);
        let shown = items.iter().find(|(line, _)| line.starts_with(&format!("Button '{button}'")));
        assert!(shown.is_some_and(|(_, r)| r.bottom > r.top && r.right > r.left), "{what}: {button} is in view at {line}: {items:#?}");
        scrolled |= automation::scrolled(at).is_some_and(|(down, _)| down > 0);
        if height == 0 && line.starts_with("Edit ") && !automation::of_several_lines(control) {
            let place = automation::place(control);
            height = place.bottom - place.top;
        }
        seen.push(line);
        app.post(&["tab"]);
        if app.automation.focused(app.window) == first {
            return (scrolled, height, seen);
        }
    }
    panic!("{what}: Tab never came back to where it began: {seen:#?}");
}

/// The page or dialog focus is in as a screen reader finds it, but its scroll bar.
fn without_scroll_bar(lines: Vec<String>) -> Vec<String> {
    let mut found = Vec::new();
    let mut inside = None;
    let level = |line: &str| line.len() - line.trim_start().len();
    for line in lines {
        if inside.is_some_and(|at| level(&line) > at) {
            continue;
        }
        inside = line.trim_start().starts_with("ScrollBar ").then(|| level(&line));
        if inside.is_none() {
            found.push(line);
        }
    }
    found
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn on_a_short_screen_a_dialog_scrolls_to_what_has_focus_at_the_same_text_size_with_its_buttons_in_view() {
    // Everything each dialog holds, and how tall a field is, on the whole screen; then on one 420
    // pixels high, which the block form and most of Settings are taller than.
    let walk = |area: Option<&str>| {
        let app = on_a_screen_of(area);
        // Each start's folder of backups is its own.
        let folder = app.backups.path().display().to_string();
        let same = |lines: Vec<String>| lines.into_iter().map(|line| line.replace(&folder, "backups")).collect::<Vec<_>>();
        let tabbed = |what: &str, button: &str| {
            let (scrolled, height, stops) = tabbed_through(&app, what, button);
            (scrolled, height, same(stops))
        };
        let mut walked = Vec::new();
        app.post(&["cmd:101"]);
        fits_and_nothing_overlaps(&app, "New Block");
        let tree = same(without_scroll_bar(app.front()));
        walked.push(("New Block".to_owned(), tabbed("New Block", "Cancel"), tree));
        app.post(&["esc", SETTINGS]);
        for page in shown_settings_pages() {
            app.post(&[&format!("select:{page}")]);
            let what = format!("Settings, {page}");
            fits_and_nothing_overlaps(&app, &what);
            let tree = same(without_scroll_bar(app.front()));
            walked.push((page, tabbed(&what, "Close"), tree));
        }
        app.post(&["esc"]);
        walked
    };
    let whole = walk(None);
    let short = walk(Some("1200x420"));
    for ((name, (_, height, stops), tree), (_, (_, short_height, short_stops), short_tree)) in whole.iter().zip(&short) {
        assert_eq!(height, short_height, "{name}: the text is as large");
        assert_eq!(stops, short_stops, "{name}: Tab stops at the same controls");
        assert_eq!(tree, short_tree, "{name}: a screen reader finds the same");
    }
    for name in ["New Block", "General"] {
        assert!(short.iter().any(|(n, (scrolled, ..), _)| n == name && *scrolled), "{name} scrolled");
    }
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_dialog_too_tall_for_the_screen_scrolls_with_the_wheel_and_comes_back_to_the_field_in_hand() {
    let app = on_a_screen_of(Some("1200x420"));
    app.post(&["cmd:101"]);
    let form = app.automation.front(app.window);
    let title = app.automation.focused(app.window);
    let (down, most) = automation::scrolled(form).expect("the form scrolls");
    assert!(down == 0 && most > 0, "{down} of {most}");
    // Beside the buttons is nothing, wherever it is scrolled: what is clipped is not drawn there.
    let beside_the_buttons_is_clear = || {
        let (window, items) = app.automation.boxes(form);
        let add = items.iter().find(|(line, _)| line.starts_with("Button 'Add'")).expect("Add is there").1;
        let bar = on_screen(RECT { left: window.left + 40, top: add.top, right: add.left - 8, bottom: add.bottom });
        assert!(!bar.is_empty() && bar.iter().all(|pixel| *pixel == bar[0]), "something is drawn beside the buttons at {:?}", automation::scrolled(form));
    };
    beside_the_buttons_is_clear();
    for _ in 0..4 {
        automation::wheel(form, 1);
        beside_the_buttons_is_clear();
    }
    automation::wheel(form, 50);
    assert_eq!(automation::scrolled(form), Some((most, most)), "the wheel reaches the end, and stops there");
    let seen = automation::seen(title);
    assert!(seen.bottom <= seen.top, "the title is out of view: {seen:?}");
    // Page Up and Page Down scroll from a line of text, for reading what takes no focus.
    app.post(&["pageup"]);
    let (up, _) = automation::scrolled(form).unwrap();
    assert!(up < most, "Page Up scrolls back: {up} of {most}");
    app.post(&["pagedown"]);
    assert_eq!(automation::scrolled(form), Some((most, most)));
    // Scrolling leaves focus alone; Tab brings what it comes to into view.
    assert_eq!(app.automation.focused(app.window), title);
    app.post(&["tab"]);
    let next = app.automation.focused(app.window);
    assert_eq!(automation::seen(next), automation::place(next), "{} is in view", app.focus());
    app.post(&["esc"]);
}

/// Windows' own Text size, as the Settings app sets it: its slider and its Apply button, so
/// what Windows does when a person changes it is what the app is given. What this found set
/// is put back when it is dropped, whatever happened in between.
struct TextSize<'a> {
    automation: &'a Automation,
    was: u32,
    opened_settings: bool,
}

impl<'a> TextSize<'a> {
    fn new(automation: &'a Automation) -> Self {
        let opened_settings = automation.window_named("Settings").is_none();
        Self { automation, was: Self::now(), opened_settings }
    }

    /// The setting, in percent: no value is 100.
    fn now() -> u32 {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        let mut value = 0u32;
        let mut size = 4u32;
        let read = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                windows::core::w!(r"Software\Microsoft\Accessibility"),
                windows::core::w!("TextScaleFactor"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&mut size),
            )
        };
        if read.is_ok() { value } else { 100 }
    }

    /// Moves the slider to `percent` and applies it, waiting until Windows has.
    fn set(&self, percent: u32) -> Result<(), String> {
        Command::new("explorer.exe").arg("ms-settings:easeofaccess-display").status().map_err(|e| e.to_string())?;
        let settings = automation::wait(Duration::from_secs(20), || {
            self.automation.window_named("Settings").filter(|w| self.automation.named(*w, "Apply").is_some())
        })
        .ok_or("the Settings app did not show Text size")?;
        self.automation.set_range(settings, "Text size", f64::from(percent))?;
        std::thread::sleep(automation::SETTLE);
        self.automation.invoke(settings, "Apply")?;
        automation::wait(Duration::from_secs(20), || (Self::now() == percent).then_some(()))
            .ok_or_else(|| format!("Text size did not become {percent}%"))
    }
}

impl Drop for TextSize<'_> {
    fn drop(&mut self) {
        if Self::now() != self.was
            && let Err(why) = self.set(self.was)
        {
            eprintln!("COULD NOT PUT TEXT SIZE BACK to {}%: {why}. Set it in Settings, Accessibility, Text size.", self.was);
        }
        if self.opened_settings
            && let Some(settings) = self.automation.window_named("Settings")
        {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(settings),
                    windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
                    windows::Win32::Foundation::WPARAM(0),
                    windows::Win32::Foundation::LPARAM(0),
                );
            }
        }
    }
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn text_grows_without_a_restart_when_windows_text_size_is_raised() {
    // It changes Text size for the whole PC while it runs, so only when asked.
    if std::env::var_os("LUMENNA_CHANGE_TEXT_SIZE").is_none() {
        eprintln!("skipped: set LUMENNA_CHANGE_TEXT_SIZE=1 to let it raise Windows' Text size, and put it back");
        return;
    }
    let app = App::launch(|lumenna| {
        add(lumenna, "Write report");
        add(lumenna, "Call Sam");
    });
    app.post(&[GO_TASKS, "home"]);
    // The heights things are drawn at: Win32's fields offer no text pattern, so UI
    // Automation has no font size to give for them.
    let measure = || {
        let height = |element: Option<windows::Win32::UI::Accessibility::IUIAutomationElement>, what: &str| {
            let place = unsafe { element.unwrap_or_else(|| panic!("no {what}")).CurrentBoundingRectangle() }.unwrap();
            place.bottom - place.top
        };
        [
            height(app.automation.named(app.window, "Write report"), "row for the task"),
            height(app.automation.focusable(app.window, "Title:"), "Title field"),
            // The first thing named Title is its label.
            height(app.automation.named(app.window, "Title:"), "Title label"),
        ]
    };
    let before = measure();

    let text_size = TextSize::new(&app.automation);
    let was = text_size.was;
    let raised = if was >= 200 { was - 50 } else { was + 50 };
    text_size.set(raised).unwrap_or_else(|why| panic!("{why}"));
    // Half the change at least: a row and a field add padding that does not grow with text.
    let enough = f64::from(raised - was) / f64::from(was) / 2.0;
    let grew = |now: &[i32; 3]| now.iter().zip(&before).all(|(n, b)| f64::from(*n) >= f64::from(*b) * (1.0 + enough));
    let after = automation::wait(Duration::from_secs(10), || Some(measure()).filter(grew));
    drop(text_size);

    let names = ["the task's row", "the Title field", "the Title label"];
    eprintln!("Text size {was}% -> {raised}%: {}", names.iter().zip(before).zip(after.unwrap_or_else(measure)).map(|((n, b), a)| format!("{n} {b}px -> {a}px")).collect::<Vec<_>>().join(", "));
    assert!(after.is_some(), "the app did not grow its text without a restart when Text size went from {was}% to {raised}%");
}
#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn history_lists_what_was_done_with_no_filter_and_its_rows_are_tasks() {
    let app = App::launch(|lumenna| {
        add(lumenna, "Call the bank");
        add(lumenna, "Water plants");
        let rows = lumenna.list_tasks("").unwrap().rows;
        let bank = rows.iter().find(|r| r.title == "Call the bank").unwrap().id.clone();
        lumenna.complete_task(&bank).unwrap();
    });
    app.post(&[GO_HISTORY]);
    let lines = automation::wait(Duration::from_secs(5), || {
        let lines = app.automation.dump(app.window, 10);
        lines.iter().any(|l| l.trim_start().starts_with("Tree 'History'")).then_some(lines)
    })
    .expect("History is shown");
    let rows: Vec<&String> = lines
        .iter()
        .skip_while(|l| !l.trim_start().starts_with("Tree 'History'"))
        .skip(1)
        .take_while(|l| l.contains("TreeItem"))
        .collect();
    assert_eq!(rows.len(), 1, "only what was done: {rows:#?}");
    assert!(rows[0].contains("Call the bank") && rows[0].contains("completed today"), "{}", rows[0]);
    assert!(!lines.iter().any(|l| l.contains("Edit 'Filter")), "History has no filter: {lines:#?}");
    // Its row is a task's, with a task's actions.
    app.post(&["focus:History", "home", "context"]);
    let menu: Vec<String> = app.automation.menu_items().iter().map(|i| i.split('\'').nth(1).unwrap_or_default().to_owned()).collect();
    app.post(&["esc"]);
    assert!(menu.iter().any(|item| item == "Mark Not Done"), "{menu:?}");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_rows_menu_is_the_cores_and_never_offers_a_task_as_its_own_parent() {
    let app = App::launch(|lumenna| {
        add(lumenna, "Write report");
        add(lumenna, "Outline");
        let rows = lumenna.list_tasks("").unwrap().rows;
        let report = rows.iter().find(|r| r.title == "Write report").unwrap().id.clone();
        let outline = rows.iter().find(|r| r.title == "Outline").unwrap().id.clone();
        lumenna.move_task(&outline, lumenna_host::MoveTarget::Parent { id: report }).unwrap();
    });
    let names = |items: Vec<String>| -> Vec<String> {
        items.iter().map(|item| item.split('\'').nth(1).unwrap_or_default().to_owned()).collect()
    };
    app.post(&[GO_TASKS, "home", "context"]);
    let menu = names(app.automation.menu_items());
    app.post(&["esc"]);
    assert_eq!(
        menu,
        [
            "Mark Done",
            "Edit Details",
            "Put in a Block...",
            "Move to Project...",
            "Make Subtask Of...",
            "Wait For...",
            "Energy...",
            "Reminders...",
            "Duplicate",
            "Save as Template...",
            "Move to Trash",
            "Collapse"
        ],
        "the task's actions, as the core gives them, and the app's folding of what is under it"
    );
    // Its own subtask is not somewhere it can go.
    app.post(&["cmd:164"]);
    assert!(app.says(|s| s.contains("no task it could go under")), "{}", app.status());
    // No pick opens at all: the main window stays in front, whose own lists (what the task waits
    // for) are not a pick's.
    let front = app.front();
    assert!(!front.iter().any(|l| l.contains("Window 'Make Subtask Of")), "Write report was offered somewhere to go under: {front:#?}");

    // The Inbox keeps its name and place: only reordered, weighed and given sections.
    app.post(&["cmd:145", "select:Inbox, 2 open tasks", "context"]);
    let menu = names(app.automation.menu_items());
    app.post(&["esc"]);
    assert_eq!(menu, ["Weight...", "New Section...", "Open in New Window"], "the Inbox's menu");
    // Delete there says why not, in the core's words.
    app.post(&["delete"]);
    let why = lumenna_host::not_offered(lumenna_host::ActionKind::Delete, lumenna_host::Subject::Project, false);
    assert_eq!(app.status(), lumenna_app::speech::sentence(&why));
    // F2 is Rename, as in Explorer; the Inbox keeps its name.
    app.post(&["f2"]);
    let why = lumenna_host::not_offered(lumenna_host::ActionKind::Rename, lumenna_host::Subject::Project, false);
    assert_eq!(app.status(), lumenna_app::speech::sentence(&why));
}


/// Trashes the task called `title`.
fn trash(lumenna: &Lumenna, title: &str) {
    add(lumenna, title);
    let rows = lumenna.list_tasks("").unwrap().rows;
    let id = rows.iter().find(|r| r.title == title).unwrap().id.clone();
    lumenna.trash_task(&id).unwrap();
}

/// The titles of what is in the trash, as another process sees it.
fn in_the_trash(app: &App) -> Vec<String> {
    app.store().list_tasks("deleted").unwrap().rows.into_iter().map(|r| r.title).collect()
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_trashed_tasks_menu_offers_erase_permanently_after_delete_from_trash_and_its_confirmation_erases_it() {
    let app = App::launch(|lumenna| trash(lumenna, "Old secret"));
    app.post(&[GO_TRASH, "home", "context"]);
    let menu: Vec<String> = app
        .automation
        .menu_items()
        .iter()
        .filter(|item| !item.starts_with("Separator"))
        .map(|item| item.split('\'').nth(1).unwrap_or_default().to_owned())
        .collect();
    app.post(&["esc"]);
    assert_eq!(menu, ["Restore", "Delete from Trash...", "Erase Permanently..."], "the core's, in its order");

    // Delete is still Delete from Trash, never Erase Permanently.
    app.post(&["delete"]);
    let asked = app.front();
    assert!(asked.iter().any(|l| l.contains("Delete Old secret from the trash?")), "{asked:#?}");
    assert!(!asked.iter().any(|l| l.contains("rebuilds your database")), "{asked:#?}");
    app.post(&["esc"]);

    // Chosen from the row's menu, it asks first, Cancel the default, and cancelling erases nothing.
    app.post(&["context"]);
    choose_from_menu(&app, "Erase Permanently...");
    let asked = automation::wait(Duration::from_secs(5), || {
        let front = app.front();
        front.iter().any(|l| l.contains("Erase Old secret permanently?")).then_some(front)
    })
    .unwrap_or_else(|| panic!("it asks: {:#?}", app.front()));
    assert!(asked.iter().any(|l| l.contains("rebuilds your database")), "{asked:#?}");
    assert!(asked.iter().any(|l| l.contains("Button 'Cancel'") && l.contains("FOCUSED")), "Cancel is the default: {asked:#?}");
    app.post(&["esc"]);
    assert_eq!(in_the_trash(&app), ["Old secret"], "nothing was erased");

    // The Task menu's, answered, erases it.
    app.post(&[ERASE_PERMANENTLY]);
    automation::wait(Duration::from_secs(5), || app.front().iter().any(|l| l.contains("Erase Old secret permanently?")).then_some(()))
        .unwrap_or_else(|| panic!("the Task menu's asks too: {:#?}", app.front()));
    app.post(&["invoke:Erase Permanently"]);
    assert!(app.says(|s| s.contains("Erased Old secret permanently")), "{}", app.status());
    assert!(in_the_trash(&app).is_empty(), "{:?}", in_the_trash(&app));
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn space_on_a_trashed_task_restores_it() {
    let app = App::launch(|lumenna| trash(lumenna, "Old receipt"));
    app.post(&[GO_TRASH, "home", "space"]);
    let restored = automation::wait(Duration::from_secs(5), || in_the_trash(&app).is_empty().then_some(()));
    assert!(restored.is_some(), "{:?}", in_the_trash(&app));
    let open: Vec<String> = app.store().list_tasks("").unwrap().rows.into_iter().map(|r| r.title).collect();
    assert_eq!(open, ["Old receipt"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_hook_added_in_settings_shows_a_notification_when_what_it_waits_for_happens() {
    use windows::UI::Notifications::ToastNotificationManager;
    use windows::core::HSTRING;

    const ID: &str = "dev.emassey0135.Lumenna.UiTest";
    let app = App::launch_with(&[("LUMENNA_APP_ID", ID)], |_| {});
    app.post(&[SETTINGS, "select:Hooks"]);
    let asks = |what: &str| {
        automation::wait(Duration::from_secs(5), || app.front().iter().any(|l| l.contains(what)).then_some(())).unwrap_or_else(|| panic!("no {what}: {:#?}", app.front()));
    };
    asks("Button 'Add a Hook...'");
    app.post(&["invoke:Add a Hook..."]);
    // A question at a time, the first choice of each: a task added, any task, a notification.
    asks("What should the hook wait for?");
    assert!(app.focus().contains("A task is added"), "{}", app.focus());
    app.post(&["enter"]);
    asks("Only for some tasks?");
    app.post(&["enter"]);
    asks("What should the hook do?");
    assert!(app.focus().contains("Show a notification"), "{}", app.focus());
    app.post(&["enter"]);
    asks("What should the notification say?");
    app.post(&["typed:there is more to do", "enter"]);
    asks("Button 'Try, Change or Delete a Hook...'");
    app.post(&["focus:Hooks:"]);
    assert!(app.focus().contains("there is more to do"), "the page says it: {}", app.focus());
    app.post(&["esc"]);
    app.store().add_task("Call the bank").unwrap();
    let history = ToastNotificationManager::History().unwrap();
    let shown = automation::wait(Duration::from_secs(15), || {
        let toasts = history.GetHistoryWithId(&HSTRING::from(ID)).ok()?;
        (0..toasts.Size().ok()?).find_map(|i| toasts.GetAt(i).ok()?.Content().ok()?.GetXml().ok().map(|x| x.to_string_lossy()))
    });
    let _ = history.ClearWithId(&HSTRING::from(ID));
    windows_registry_forget(ID);
    let xml = shown.expect("a toast was shown");
    assert!(xml.contains("there is more to do"), "{xml}");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn accounts_says_what_this_pc_signs_in_with_and_importing_asks_for_a_token_over_it() {
    let app = App::launch(|_| {});
    app.post(&[SETTINGS, "select:Accounts"]);
    automation::wait(Duration::from_secs(5), || app.front().iter().any(|l| l.contains("Button 'Import from Todoist...'")).then_some(()))
        .unwrap_or_else(|| panic!("a button of its own: {:#?}", app.front()));
    app.post(&["focus:Accounts:"]);
    assert!(app.focus().contains("This device signs in with nothing."), "{}", app.focus());
    app.post(&["tab"]);
    assert!(app.focus().starts_with("Button 'Import from Todoist...'"), "{}", app.focus());
    app.post(&["space"]);
    automation::wait(Duration::from_secs(5), || app.focus().contains("API token").then_some(())).unwrap_or_else(|| panic!("it asks: {}", app.focus()));
    app.post(&["esc"]);
    assert!(app.focus().starts_with("Button 'Import from Todoist...'"), "back where it was: {}", app.focus());
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn settings_offers_erase_everything_deleted_and_its_confirmation_empties_the_trash() {
    let app = App::launch(|lumenna| {
        trash(lumenna, "Old secret");
        trash(lumenna, "Old draft");
        add(lumenna, "Water plants");
    });
    app.post(&[SETTINGS, "select:Export and Import"]);
    let page = app.front();
    let at = |name: &str| page.iter().position(|l| l.trim_start().starts_with(&format!("Button '{name}")));
    let erase = at("Erase Everything Deleted...").unwrap_or_else(|| panic!("a button of its own: {page:#?}"));
    assert!(at("Import or Restore...").is_some_and(|import| import < erase), "after the rest: {page:#?}");
    // The core's caption, under the button and said with it.
    let caption = lumenna_records::actions::STORE_ACTIONS;
    assert!(page[erase].contains(&format!("msaa-description='{caption}'")), "{}", page[erase]);
    assert!(page[erase + 1].trim_start().starts_with(&format!("Text '{caption}'")), "under it: {page:#?}");

    app.post(&["invoke:Erase Everything Deleted..."]);
    automation::wait(Duration::from_secs(5), || {
        app.front().iter().any(|l| l.contains("Erase everything deleted permanently?")).then_some(())
    })
    .unwrap_or_else(|| panic!("it asks: {:#?}", app.front()));
    app.post(&["invoke:Erase Everything Deleted"]);
    // Said on the page's own status line, the sheet being in front.
    let said = automation::wait(Duration::from_secs(10), || {
        app.front()
            .iter()
            .any(|l| l.contains("Erased 2 tasks and the history of everything deleted") && l.contains("live=polite"))
            .then_some(())
    });
    assert!(said.is_some(), "{:#?}", app.front());
    app.post(&["esc"]);
    assert!(in_the_trash(&app).is_empty(), "{:?}", in_the_trash(&app));
    let left: Vec<String> = app.store().list_tasks("").unwrap().rows.into_iter().map(|r| r.title).collect();
    assert_eq!(left, ["Water plants"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn f1_lists_every_key_and_alt_enter_opens_the_tasks_details() {
    let app = App::launch(|lumenna| add(lumenna, "Write report"));
    app.post(&["f1"]);
    let help = app.front();
    let text = help.iter().find(|l| l.trim_start().starts_with("Edit 'Shortcuts:'")).cloned().unwrap_or_default();
    assert!(text.contains("New Task: Ctrl+N") && text.contains("Exit: Ctrl+Q") && text.contains("Rename: F2"), "{help:#?}");
    assert!(app.focus().starts_with("Edit 'Shortcuts:'"), "focus starts in the list: {}", app.focus());
    app.post(&["esc"]);
    // Alt+Enter, as the menu command it stands for: the selected task's details, the form the
    // app hands back once it has run the row's Edit.
    app.post(&[GO_TASKS, "home", "cmd:113"]);
    assert!(app.lands(|focus| focus.starts_with("Edit 'Title:'")), "{}", app.focus());
}

// ---------------------------------------------------------------------------------------
// The planner: the day's own actions, its proposals, a choice's reason, a task's history
// ---------------------------------------------------------------------------------------

const NEXT_DAY: &str = "cmd:181";
const PLAN_DAY: &str = "cmd:184";
const REPLAN: &str = "cmd:185";
const WHAT_NOW: &str = "cmd:186";
const END_DAY: &str = "cmd:187";

/// Today, once the last few minutes of the day are over: a test that seeds today's blocks
/// and the app it starts must agree on which day that is.
fn today_clear_of_midnight() -> jiff::civil::Date {
    let now = jiff::ZonedDateTime::now();
    let left = 24 * 60 - (i32::from(now.hour()) * 60 + i32::from(now.minute()));
    if left <= 3 {
        std::thread::sleep(Duration::from_secs(u64::try_from(left * 60 + 5).unwrap_or(0)));
    }
    jiff::ZonedDateTime::now().date()
}

/// A work block on `date` from `at` for `minutes`, happening once; its identifier.
fn work_block(lumenna: &Lumenna, title: &str, date: jiff::civil::Date, at: &str, minutes: u32) -> String {
    let block = NewBlock {
        title: title.to_owned(),
        at: at.to_owned(),
        minutes,
        date: Some(date.to_string()),
        kind: "work".to_owned(),
        ..NewBlock::default()
    };
    lumenna.add_block(block).unwrap();
    lumenna.plan(Some(date.to_string())).unwrap().blocks.into_iter().find(|b| b.title == title).unwrap().id
}

/// The whole of today, so it is under way whenever the test runs: 1440 minutes, since one
/// short of that is over in the day's last minute.
fn all_day(lumenna: &Lumenna, today: jiff::civil::Date) -> String {
    work_block(lumenna, "Deep work", today, "00:00", 1440)
}

/// The rows of the window in front that are tree items, as described.
fn tree_items(app: &App) -> Vec<String> {
    app.front().into_iter().map(|l| l.trim_start().to_owned()).filter(|l| l.starts_with("TreeItem")).collect()
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn the_next_day_says_itself_and_go_to_day_asks_again_with_a_phrase_it_cannot_read() {
    let app = App::launch(|_| {});
    app.post(&[NEXT_DAY]);
    let said = automation::wait(Duration::from_secs(5), || Some(app.status()).filter(|s| s.starts_with("Tomorrow.")));
    assert!(said.is_some(), "the new day's heading is said: {}", app.status());
    assert!(app.focus().contains("TreeItem 'Tomorrow."), "on its summary: {}", app.focus());
    // Go to Day is the app's question; what it cannot read is said, and asked again as typed.
    app.post(&["cmd:183"]);
    let asked = automation::wait(Duration::from_secs(5), || app.focus().starts_with("Edit").then_some(()));
    assert!(asked.is_some(), "Go to Day asks for a day: {}", app.focus());
    app.post(&["text:blorp", "enter"]);
    let refused = automation::wait(Duration::from_secs(5), || {
        app.front().iter().any(|l| l.contains("Window 'Lumenna'")).then_some(())
    });
    assert!(refused.is_some(), "the refusal is said: {:#?}", app.front());
    app.post(&["enter"]);
    let again = automation::wait(Duration::from_secs(5), || app.focus().contains("blorp").then_some(()));
    assert!(again.is_some(), "asked again with what was typed: {}", app.focus());
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn go_to_day_has_a_calendar_beside_its_line_open_on_the_day_shown_which_fills_the_line() {
    let app = App::launch(|_| {});
    let tomorrow = jiff::ZonedDateTime::now().date().tomorrow().unwrap();
    app.post(&[NEXT_DAY]);
    let shown = automation::wait(Duration::from_secs(5), || Some(app.status()).filter(|s| s.starts_with("Tomorrow.")));
    assert!(shown.is_some(), "{}", app.status());
    app.post(&["cmd:183"]);
    let asked = automation::wait(Duration::from_secs(5), || app.focus().starts_with("Edit 'Day:'").then_some(()));
    assert!(asked.is_some(), "the line comes first: {}", app.focus());
    // The calendar after it, named for the line and what it does, on the day shown.
    app.post(&["tab"]);
    let calendar = app.focus();
    assert!(calendar.starts_with("Pane 'Day, Choose a Day' msaa-value='"), "{calendar}");
    assert!(app.front().iter().any(|l| l.trim_start().starts_with("Button 'Choose a Day'")), "{:#?}", app.front());
    // Turned on, it puts its day in the line as the core reads one, and Go goes there.
    app.post(&["up"]);
    let line = app.front().into_iter().find(|l| l.contains("Edit 'Day:'")).unwrap_or_default();
    let day: jiff::civil::Date = value_of(&line).parse().unwrap_or_else(|_| panic!("an ISO day: {line}"));
    // Another day, not necessarily a later one: Up moves the field in hand, the month first in
    // some locales, and December goes on to January of the same year.
    assert_ne!(day, tomorrow, "the picker changed the day");
    app.post(&["enter"]);
    let gone = automation::wait(Duration::from_secs(5), || {
        (!app.status().starts_with("Tomorrow.") && app.focus().contains("TreeItem")).then_some(())
    });
    assert!(gone.is_some(), "{} {}", app.status(), app.focus());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn the_days_own_actions_are_its_summary_rows_and_the_day_menus() {
    let today = today_clear_of_midnight();
    let app = App::launch(|lumenna| {
        all_day(lumenna, today);
    });
    app.post(&["home", "context"]);
    let names = choose_from_menu(&app, "End the Day...");
    let at = |name: &str| names.iter().position(|n| n == name).unwrap_or_else(|| panic!("no {name} in {names:?}"));
    assert!(
        at("Plan the Day...") < at("Replan from Now...")
            && at("Replan from Now...") < at("What Should I Work On?...")
            && at("What Should I Work On?...") < at("End the Day..."),
        "in the core's order: {names:?}"
    );
    // Asked before it is done, in the core's words.
    let asked = app.front();
    assert!(asked.iter().any(|l| l.contains("End the day?")), "{asked:#?}");
    app.post(&["esc"]);
    // A day with nothing to do to it says so, rather than nothing.
    app.post(&[NEXT_DAY, END_DAY]);
    assert!(app.says(|s| s == "That does not apply here."), "{}", app.status());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn what_should_i_work_on_says_why_each_is_offered_and_starts_the_one_chosen() {
    let today = today_clear_of_midnight();
    let app = App::launch(|lumenna| {
        all_day(lumenna, today);
        add(lumenna, "Write report p1");
    });
    app.post(&[WHAT_NOW]);
    let picker = app.front();
    let offered = picker.iter().find(|l| l.trim_start().starts_with("ListItem 'Write report")).unwrap_or_else(|| panic!("{picker:#?}"));
    // Why, as its description; never in its name.
    let name = offered.split('\'').nth(1).unwrap_or_default();
    assert!(!name.contains("Suggested"), "{offered}");
    assert!(offered.contains("help='Suggested because") && offered.contains("msaa-description='Suggested because"), "{offered}");
    app.post(&["enter"]);
    let plan = app.store().plan(None).unwrap();
    let started: Vec<&str> = plan.blocks.iter().flat_map(|b| &b.assignments).map(|a| a.title.as_str()).collect();
    assert_eq!(started, ["Write report"], "{}", app.status());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn replan_from_now_says_its_proposal_and_makes_only_the_changes_left_checked() {
    let today = today_clear_of_midnight();
    let app = App::launch(|lumenna| {
        let deep = all_day(lumenna, today);
        // A whole day each: neither fits in what is left of today, whenever the test runs.
        for title in ["Essay", "Email"] {
            let task = lumenna.add_task(title).unwrap().task.unwrap().id;
            lumenna.assign(&task, &deep, Some(today.to_string()), Some(1440)).unwrap();
        }
    });
    app.post(&[REPLAN]);
    let screen = app.front();
    assert!(screen.iter().any(|l| l.contains("Window 'Replan from Now'")), "{screen:#?}");
    assert!(unnamed(&screen).is_empty(), "{:#?}", unnamed(&screen));
    let rows = tree_items(&app);
    assert_eq!(rows.len(), 2, "{screen:#?}");
    assert!(rows.iter().all(|r| r.contains(" checked")), "every change checked to begin with: {rows:#?}");
    // The whole proposal is said as it opens.
    let front = app.automation.front(app.window);
    let said = automation::wait(Duration::from_secs(5), || app.automation.status(front).filter(|s| !s.is_empty()));
    assert!(said.as_deref().is_some_and(|s| s.contains("Essay") && s.contains("Email")), "{said:?}");
    // The first left unchecked: only the second is made.
    let kept = if rows[0].contains("Essay") { "Essay" } else { "Email" };
    app.post(&["space"]);
    assert!(tree_items(&app)[0].contains(" unchecked"), "{:#?}", tree_items(&app));
    app.post(&["enter"]);
    // Said where the app speaks: the proposal's own status line while it stays open with the
    // next proposal (the kept sitting still overfills the day), else the window's.
    let said = automation::wait(Duration::from_secs(5), || {
        let front = app.automation.front(app.window);
        [front, app.window].into_iter().filter_map(|w| app.automation.status(w)).find(|s| s.starts_with("Replanned"))
    });
    assert!(said.is_some(), "{}", app.status());
    // The one left unchecked is untouched; the other moved away, or kept only the part of the
    // day it fits (a sitting with room for some of it is split, not moved whole).
    let plan = app.store().plan(None).unwrap();
    let whole: Vec<(&str, Option<u32>)> =
        plan.blocks[0].assignments.iter().map(|a| (a.title.as_str(), a.planned_mins)).collect();
    assert!(whole.contains(&(kept, Some(1440))), "{whole:?}");
    assert!(!whole.iter().any(|(title, minutes)| *title != kept && *minutes == Some(1440)), "{whole:?}");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn plan_the_day_says_why_each_sitting_and_proposes_again_around_one_turned_down() {
    let tomorrow = today_clear_of_midnight().tomorrow().unwrap();
    let app = App::launch(|lumenna| {
        work_block(lumenna, "Morning", tomorrow, "09:00", 30);
        work_block(lumenna, "Afternoon", tomorrow, "14:00", 30);
        for task in ["Report p1", "Email p2", "Filing p3"] {
            add(lumenna, task);
        }
    });
    app.post(&[NEXT_DAY, PLAN_DAY]);
    let rows = tree_items(&app);
    assert_eq!(rows.len(), 2, "{:#?}", app.front());
    assert!(rows[0].starts_with("TreeItem 'Report goes in Morning"), "{rows:#?}");
    assert!(
        rows[0].contains("help='Suggested because priority 1.'") && rows[0].contains("msaa-description='Suggested because priority 1.'"),
        "its reason, as its description: {rows:#?}"
    );
    // Report turned down: Email is planned, and Morning is offered to Filing instead.
    app.post(&["space", "enter"]);
    let front = app.automation.front(app.window);
    assert!(front != app.window, "the screen stays while there is more to plan");
    // Said with the write's answer, which a slow machine takes a while to give.
    let planned = "Planned 1 task. Now: Plans 1 task: Filing in Morning.";
    let said = automation::wait(Duration::from_secs(5), || (app.automation.status(front).as_deref() == Some(planned)).then_some(()));
    assert!(said.is_some(), "{:?}", app.automation.status(front));
    let rows = tree_items(&app);
    assert!(rows.len() == 1 && rows[0].starts_with("TreeItem 'Filing goes in Morning") && rows[0].contains(" checked"), "{rows:#?}");
    app.post(&["esc"]);
    let plan = app.store().plan(Some(tomorrow.to_string())).unwrap();
    let planned: Vec<(&str, &str)> =
        plan.blocks.iter().flat_map(|b| b.assignments.iter().map(move |a| (b.title.as_str(), a.title.as_str()))).collect();
    assert_eq!(planned, [("Afternoon", "Email")]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_tasks_history_is_on_its_own_screen_and_never_in_the_list() {
    let today = today_clear_of_midnight();
    let app = App::launch(|lumenna| {
        let deep = all_day(lumenna, today);
        let task = lumenna.add_task("Write report").unwrap().task.unwrap().id;
        lumenna.assign(&task, &deep, Some(today.to_string()), Some(30)).unwrap();
    });
    app.post(&[GO_TASKS, "home"]);
    let window = app.front();
    // What the details list besides the form, under the core's heading, its history among them.
    let about = format!("Edit '{}:'", lumenna_records::fields::details_words(false).about);
    let history = window.iter().find(|l| l.trim_start().starts_with(&about)).unwrap_or_else(|| panic!("{window:#?}"));
    assert!(history.contains("1 sitting"), "{history}");
    assert!(app.focus().contains("Write report") && !app.focus().contains("sitting"), "{}", app.focus());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_block_that_ended_with_work_short_offers_carry_forward_on_its_notification() {
    use windows::UI::Notifications::ToastNotificationManager;
    use windows::core::HSTRING;

    const ID: &str = "dev.emassey0135.Lumenna.UiTest";
    // A block of a minute that ended a minute ago, so its end is owed now, and one tomorrow
    // with room for what it left short, in this week whatever day it is.
    let now = jiff::ZonedDateTime::now();
    if now.hour() == 0 && now.minute() < 3 {
        std::thread::sleep(Duration::from_secs(180));
    }
    let start = jiff::ZonedDateTime::now().checked_sub(jiff::Span::new().minutes(2)).unwrap();
    let today = start.date();
    let app = App::launch_with(&[("LUMENNA_APP_ID", ID)], |lumenna| {
        lumenna.set_setting("reminders", "true").unwrap();
        lumenna.set_setting("week-start", &format!("{:?}", today.weekday()).to_lowercase()).unwrap();
        let deep = work_block(lumenna, "Deep work", today, &start.strftime("%H:%M").to_string(), 1);
        work_block(lumenna, "Admin", today.tomorrow().unwrap(), "09:00", 60);
        let task = lumenna.add_task("Essay").unwrap().task.unwrap().id;
        lumenna.assign(&task, &deep, Some(today.to_string()), Some(30)).unwrap();
        let since = jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_mins(3)).unwrap();
        let settings = lumenna.path().join("device-settings");
        let mut text = std::fs::read_to_string(&settings).unwrap_or_default();
        text.push_str(&format!("reminders-delivered\t{since}\n"));
        std::fs::write(&settings, text).unwrap();
    });
    let history = ToastNotificationManager::History().unwrap();
    let shown = automation::wait(Duration::from_secs(15), || {
        let toasts = history.GetHistoryWithId(&HSTRING::from(ID)).ok()?;
        (0..toasts.Size().ok()?)
            .filter_map(|i| toasts.GetAt(i).ok()?.Content().ok()?.GetXml().ok().map(|x| x.to_string_lossy()))
            .find(|xml| xml.contains("Essay"))
    });
    let _ = history.ClearWithId(&HSTRING::from(ID));
    windows_registry_forget(ID);
    let xml = shown.expect("the block's end was shown");
    let since = jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_mins(5)).unwrap();
    let due = app.store().reminders_due(since.to_string(), None).unwrap();
    let texts: Vec<(&str, &str)> = due.due.iter().map(|r| (r.text.as_str(), r.carry.as_str())).collect();
    let end = due.due.iter().find(|r| !r.carry.is_empty()).unwrap_or_else(|| panic!("the core offers to carry it: {texts:#?}
{xml}"));
    assert!(xml.contains(&format!(r#"content="{}" arguments="carry""#, end.carry)), "{xml}");
}

/// Now, as minutes into today, once there are `room` minutes of the day left after it: a
/// test laying blocks out from now waits out the end of the day rather than run past it.
fn minutes_with_room(room: i32) -> (jiff::civil::Date, i32) {
    loop {
        let now = jiff::ZonedDateTime::now();
        let minutes = i32::from(now.hour()) * 60 + i32::from(now.minute());
        if minutes + room < 24 * 60 {
            return (now.date(), minutes);
        }
        std::thread::sleep(Duration::from_secs(30));
    }
}

/// A clock time `minutes` into the day.
fn clock(minutes: i32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn replan_offers_other_options_and_taking_one_shows_its_proposal_in_place() {
    // Under way until three minutes from now, a break due to start inside it, and work after:
    // the break has to move, unless it is skipped.
    let (today, now) = minutes_with_room(12);
    let app = App::launch(|lumenna| {
        work_block(lumenna, "Deep work", today, "00:00", u32::try_from(now + 3).unwrap());
        let lunch = NewBlock {
            title: "Lunch".to_owned(),
            at: clock(now + 2),
            minutes: 2,
            date: Some(today.to_string()),
            kind: "break".to_owned(),
            ..NewBlock::default()
        };
        lumenna.add_block(lunch).unwrap();
        work_block(lumenna, "Review", today, &clock(now + 4), 4);
    });
    app.post(&[REPLAN]);
    let screen = app.front();
    assert!(screen.iter().any(|l| l.trim_start().starts_with("Text 'Other options:'")), "{screen:#?}");
    let option = screen
        .iter()
        .map(|l| l.trim_start())
        .find(|l| l.starts_with("Button 'Skip Lunch today, your only break left today."))
        .unwrap_or_else(|| panic!("{screen:#?}"));
    let name = option.split('\'').nth(1).unwrap().to_owned();
    app.post(&[&format!("invoke:{name}")]);
    let front = app.automation.front(app.window);
    assert_eq!(app.automation.status(front).as_deref(), Some("Lunch is skipped today."));
    let rows = tree_items(&app);
    assert!(rows.len() == 1 && rows[0].starts_with("TreeItem 'Lunch is skipped today") && rows[0].contains(" checked"), "{rows:#?}");
    // Nothing does better than nothing moving: no other options, and no heading for them.
    let screen = app.front();
    assert!(!screen.iter().any(|l| l.contains("Other options") || l.contains("'Skip ")), "{screen:#?}");
    assert!(app.focus().contains("Lunch is skipped today"), "on what is proposed now: {}", app.focus());
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_blocks_work_outrunning_it_is_a_notification_with_the_cores_replan_button() {
    use windows::UI::Notifications::ToastNotificationManager;
    use windows::core::HSTRING;

    const ID: &str = "dev.emassey0135.Lumenna.UiTest";
    // A block of two minutes that started a minute ago, ten minutes of work planned in it (an
    // overrun of a few minutes is not said),
    // and another block straight after it to run into.
    let (today, mut now) = minutes_with_room(6);
    while now < 2 {
        std::thread::sleep(Duration::from_secs(30));
        now = minutes_with_room(6).1;
    }
    let app = App::launch_with(&[("LUMENNA_APP_ID", ID)], |lumenna| {
        lumenna.set_setting("reminders", "true").unwrap();
        let deep = work_block(lumenna, "Deep work", today, &clock(now - 1), 2);
        work_block(lumenna, "Meeting", today, &clock(now + 1), 1);
        let task = lumenna.add_task("Essay").unwrap().task.unwrap().id;
        lumenna.assign(&task, &deep, Some(today.to_string()), Some(10)).unwrap();
        let since = jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_mins(3)).unwrap();
        let settings = lumenna.path().join("device-settings");
        let mut text = std::fs::read_to_string(&settings).unwrap_or_default();
        text.push_str(&format!("reminders-delivered\t{since}\n"));
        std::fs::write(&settings, text).unwrap();
    });
    let history = ToastNotificationManager::History().unwrap();
    let shown = automation::wait(Duration::from_secs(15), || {
        let toasts = history.GetHistoryWithId(&HSTRING::from(ID)).ok()?;
        (0..toasts.Size().ok()?)
            .filter_map(|i| toasts.GetAt(i).ok()?.Content().ok()?.GetXml().ok().map(|x| x.to_string_lossy()))
            .find(|xml| xml.contains("more than it holds"))
    });
    let _ = history.ClearWithId(&HSTRING::from(ID));
    windows_registry_forget(ID);
    let since = jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_mins(5)).unwrap();
    let due = app.store().reminders_due(since.to_string(), None).unwrap();
    let texts: Vec<(&str, &str)> = due.due.iter().map(|r| (r.text.as_str(), r.replan.as_str())).collect();
    let xml = shown.unwrap_or_else(|| panic!("the overrun was shown: {texts:#?}"));
    let overrun = due.due.iter().find(|r| !r.replan.is_empty()).unwrap_or_else(|| panic!("the core offers to replan: {texts:#?}"));
    assert!(xml.contains(&format!(r#"content="{}" arguments="replan""#, overrun.replan)), "{xml}");
}

// ---------------------------------------------------------------------------------------
// The toolbar of the screen's own actions
// ---------------------------------------------------------------------------------------

/// The toolbar's buttons, by name, in order: what a screen reader lists in it.
fn toolbar(app: &App) -> Vec<String> {
    let lines = app.automation.dump(app.window, 6);
    let Some(at) = lines.iter().position(|line| line.trim_start().starts_with("ToolBar 'Commands'")) else { return Vec::new() };
    let indent = lines[at].len() - lines[at].trim_start().len();
    lines[at + 1..]
        .iter()
        .take_while(|line| line.len() - line.trim_start().len() > indent)
        .filter_map(|line| line.trim_start().strip_prefix("Button '").and_then(|rest| rest.split('\'').next()).map(str::to_owned))
        .collect()
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn the_toolbar_holds_the_screens_own_actions_in_the_cores_order_and_runs_them() {
    let app = App::launch(|lumenna| add(lumenna, "Buy milk"));
    let today = ["New Block...", "Previous Day", "Next Day", "Go to Day...", "Go to Now", "Time Left", "Print...", "Undo", "Redo"];
    let shown = automation::wait(Duration::from_secs(5), || (toolbar(&app) == today).then_some(()));
    assert!(shown.is_some(), "Today's own actions: {:?} in {:#?}", toolbar(&app), app.automation.dump(app.window, 8));
    app.post(&[GO_TASKS]);
    let tasks = ["New Task...", "Filter Tasks", "Undo", "Redo"];
    let shown = automation::wait(Duration::from_secs(5), || (toolbar(&app) == tasks).then_some(()));
    assert!(shown.is_some(), "the tasks' own actions: {:?}", toolbar(&app));
    // Filter Tasks pressed is the window's own: the filter field above the list.
    app.post(&["invoke:Filter Tasks"]);
    assert!(app.lands(|focus| focus.starts_with("Edit 'Filter")), "{}", app.focus());
    // From the keyboard: one Tab stop after the places, the arrows moving through it, Enter
    // pressing the button in hand.
    app.post(&["f6", "f6"]);
    assert!(app.focus().starts_with("Tree 'Places'"), "{}", app.focus());
    app.post(&["tab"]);
    assert!(app.focus().starts_with("ToolBar 'Commands'"), "the toolbar is the next Tab stop: {}", app.focus());
    app.post(&["right", "enter"]);
    assert!(app.lands(|focus| focus.starts_with("Edit 'Filter")), "Right, then Enter, presses Filter Tasks: {}", app.focus());
    // The trash has nothing to add or filter.
    app.post(&[GO_TRASH]);
    let shown = automation::wait(Duration::from_secs(5), || (toolbar(&app) == ["Undo", "Redo"]).then_some(()));
    assert!(shown.is_some(), "the trash's own actions: {:?}", toolbar(&app));
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn upcoming_lists_the_tasks_due_and_starting_each_day_with_no_filter() {
    let app = App::launch(|lumenna| {
        add(lumenna, "Pay rent tomorrow");
        add(lumenna, "Draft the essay from tomorrow");
    });
    app.post(&[GO_UPCOMING]);
    let lines = automation::wait(Duration::from_secs(5), || {
        let lines = app.automation.dump(app.window, 10);
        lines.iter().any(|l| l.trim_start().starts_with("Tree 'Upcoming'")).then_some(lines)
    })
    .expect("Upcoming is shown");
    let rows: Vec<&String> = lines
        .iter()
        .skip_while(|l| !l.trim_start().starts_with("Tree 'Upcoming'"))
        .skip(1)
        .take_while(|l| l.contains("TreeItem"))
        .collect();
    assert!(rows.iter().any(|row| row.contains("Pay rent")), "the task due tomorrow: {rows:#?}");
    assert!(rows.iter().any(|row| row.contains("Draft the essay")), "the task starting tomorrow: {rows:#?}");
    assert!(!lines.iter().any(|l| l.contains("Edit 'Filter")), "Upcoming has no filter: {lines:#?}");
    // Each day heads its tasks, as the app marks it; a task is no heading.
    assert!(rows.iter().any(|row| row.contains(" heading ")), "a day is a heading: {rows:#?}");
    assert!(rows.iter().filter(|row| row.contains("Pay rent") || row.contains("Draft the essay")).all(|row| !row.contains(" heading ")), "{rows:#?}");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_task_on_two_days_of_upcoming_is_two_rows_and_each_can_be_in_hand() {
    let app = App::launch(|lumenna| {
        for title in ["Essay in 3 days", "Call Sam", "Email in 3 days", "Water plants in 3 days"] {
            add(lumenna, title);
        }
        for row in lumenna.list_tasks("").unwrap().rows.iter().filter(|row| ["Essay", "Call Sam"].contains(&row.title.as_str())) {
            let starting = lumenna_host::TaskEdit { start: Some("tomorrow".to_owned()), ..Default::default() };
            lumenna.edit_task(&row.id, starting).unwrap();
        }
    });
    app.post(&[GO_UPCOMING]);
    let rows = rows_of(&app, "Upcoming");
    let essays: Vec<usize> = (0..rows.len()).filter(|at| rows[*at].contains("TreeItem 'Essay")).collect();
    let [first, second] = essays[..] else { panic!("both its days list it: {rows:#?}") };
    let selected = |at: usize| automation::wait(Duration::from_secs(5), || rows_of(&app, "Upcoming").get(at).is_some_and(|row| row.contains("selected")).then_some(()));
    app.post(&["home"]);
    app.post(&vec!["down"; second]);
    assert!(selected(second).is_some(), "{:#?}", rows_of(&app, "Upcoming"));
    // Changed elsewhere, the list drawn again leaves it in hand.
    app.store().add_task("Buy milk in 3 days").unwrap();
    let listed = automation::wait(Duration::from_secs(5), || rows_of(&app, "Upcoming").iter().any(|row| row.contains("Buy milk")).then_some(()));
    assert!(listed.is_some(), "Buy milk is listed");
    let essays: Vec<String> = rows_of(&app, "Upcoming").into_iter().filter(|row| row.contains("TreeItem 'Essay")).collect();
    assert!(essays.len() == 2 && !essays[0].contains("selected") && essays[1].contains("selected"), "the second, not row {first}: {essays:#?}");
    // Done, it leaves both days, and focus lands where the row acted on was, not where the
    // task's first row was.
    app.post(&["space"]);
    assert!(app.says(|said| said.starts_with("Completed Essay")), "{}", app.status());
    let later = |focus: &str| ["Email", "Water plants", "Buy milk"].iter().any(|title| focus.contains(&format!("TreeItem '{title}")));
    assert!(app.lands(later), "{}", app.focus());
}

/// The rows of the tree called `name` in the main window, once it is shown.
fn rows_of(app: &App, name: &str) -> Vec<String> {
    let tree = format!("Tree '{name}'");
    let lines = automation::wait(Duration::from_secs(5), || {
        let lines = app.automation.dump(app.window, 10);
        lines.iter().any(|l| l.trim_start().starts_with(&tree)).then_some(lines)
    })
    .unwrap_or_else(|| panic!("{name} is shown"));
    lines.into_iter().skip_while(|l| !l.trim_start().starts_with(&tree)).skip(1).take_while(|l| l.contains("TreeItem")).collect()
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_section_is_a_heading_its_tasks_details_offer_the_projects_sections_and_the_task_menu_moves_to_one() {
    let app = App::launch(|lumenna| {
        lumenna.add_project("Garden", None).unwrap();
        add(lumenna, "Buy milk");
        add(lumenna, "Prune roses #Garden");
        lumenna.add_section("Garden", "Spring").unwrap();
        lumenna.add_section("Garden", "Autumn").unwrap();
        let rows = lumenna.list_tasks("").unwrap().rows;
        let roses = rows.iter().find(|r| r.title == "Prune roses").unwrap().id.clone();
        lumenna.move_task_to_section(&roses, Some("Spring")).unwrap();
    });
    let section = |lines: &[String]| lines.iter().find(|l| l.trim_start().starts_with("ComboBox 'Section:'")).cloned();

    // The Inbox has no sections, so its task's details have no Section.
    app.reach("Inbox");
    app.post(&["f6", "home", "f6"]);
    assert!(app.focus().starts_with("Edit 'Title:'") && app.focus().contains("Buy milk"), "{}", app.focus());
    let lines = app.automation.dump(app.window, 10);
    assert_eq!(section(&lines), None, "{lines:#?}");

    // Garden's section heads its task, and is a heading.
    app.reach("Garden");
    let rows = rows_of(&app, "Garden");
    let spring = rows.iter().find(|row| row.contains("TreeItem 'Spring")).unwrap_or_else(|| panic!("{rows:#?}"));
    assert!(spring.contains(" heading "), "the section is a heading: {spring}");
    let roses = rows.iter().find(|row| row.contains("TreeItem 'Prune roses")).unwrap_or_else(|| panic!("{rows:#?}"));
    assert!(!roses.contains(" heading "), "its task is not: {roses}");

    // Enter on it folds what is under it, and again shows it; only an empty one is renamed.
    app.post(&["f6", "home", "enter"]);
    let listed = |there: bool| {
        let shown = || rows_of(&app, "Garden").iter().any(|row| row.contains("TreeItem 'Prune roses")) == there;
        automation::wait(Duration::from_secs(5), || shown().then_some(())).is_some()
    };
    assert!(listed(false), "folded: {:#?}", app.front());
    app.post(&["enter"]);
    assert!(listed(true), "shown again: {:#?}", app.front());
    app.post(&["end", "enter"]);
    assert!(app.focus().starts_with("Edit ") && app.focus().contains("Autumn"), "its new name is asked: {}", app.focus());
    app.post(&["esc"]);

    // Its task's details offer the project's sections, its own chosen.
    app.post(&["home", "down"]);
    assert!(app.focus().contains("TreeItem 'Prune roses"), "{}", app.focus());
    app.post(&["f6"]);
    let shown = automation::wait(Duration::from_secs(5), || section(&app.automation.dump(app.window, 10)));
    let shown = shown.unwrap_or_else(|| panic!("a Section field: {:#?}", app.automation.dump(app.window, 10)));
    assert!(shown.contains("Spring"), "its own section chosen: {shown}");

    // Move to Section, the Task menu's, offers the project's other sections.
    app.post(&["f6", "f6", MOVE_TO_SECTION]);
    let offered = automation::wait(Duration::from_secs(5), || {
        let picker = app.front();
        picker.iter().any(|l| l.trim_start().starts_with("ListItem") && l.contains("Autumn")).then_some(picker)
    });
    assert!(offered.is_some(), "Autumn is offered: {:#?}", app.front());
    app.post(&["esc"]);
}

// ---------------------------------------------------------------------------------------
// Dialogs and the window met from outside
// ---------------------------------------------------------------------------------------

/// Sent as the shortcuts from anywhere are, with their numbers (`HotKind::number`), and as the
/// notification area sends a menu asked for (`src/win/tray.rs`).
const HOTKEY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_HOTKEY;
const SHOW: usize = 1;
const QUICK_ADD: usize = 2;
const TRAY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 4;

fn send_window(app: &App, message: u32, wparam: usize, lparam: isize) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(app.window), message, WPARAM(wparam), LPARAM(lparam));
    }
    std::thread::sleep(automation::SETTLE);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn quick_add_asked_for_again_is_the_one_already_open_as_typed() {
    let app = App::launch(|_| {});
    let title = lumenna_records::fields::quick_add_words(false).title;
    send_window(&app, HOTKEY, QUICK_ADD, 0);
    app.post(&["text:Call Sam"]);
    send_window(&app, HOTKEY, QUICK_ADD, 0);
    assert_eq!(app.automation.count_titled(&title), 1, "one dialog");
    assert!(app.focus().contains("Call Sam"), "with what was typed: {}", app.focus());
    app.post(&["enter"]);
    assert!(app.says(|s| s.contains("Call Sam")), "{}", app.status());
    assert_eq!(app.automation.count_titled(&title), 0, "and it closes");
    assert_eq!(app.store().list_tasks("").unwrap().rows.len(), 1);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn showing_lumenna_with_a_dialog_open_puts_focus_back_in_the_dialog() {
    let app = App::launch(|_| {});
    app.post(&["cmd:101"]);
    let dialog = app.automation.front(app.window);
    assert!(dialog != app.window, "New Block opened");
    // Gone to another program, which here is the desktop's own window.
    let desktop = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.expect("the taskbar");
    app.automation.activate(desktop);
    send_window(&app, HOTKEY, SHOW, 0);
    let back = automation::wait(Duration::from_secs(5), || {
        let focus = app.automation.focused(app.window);
        (!focus.is_invalid() && app.automation.front(app.window) == dialog).then_some(())
    });
    assert!(back.is_some(), "focus is in New Block: {}", app.focus());
    app.post(&["esc"]);
}

/// Whether Windows' apps are light, as Settings keeps it, put back as it was when dropped.
struct AppsLight(Option<u32>);

impl AppsLight {
    const KEY: windows::core::PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    const NAME: windows::core::PCWSTR = w!("AppsUseLightTheme");

    fn now() -> Option<u32> {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        let (mut value, mut size) = (0u32, 4u32);
        let read = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, Self::KEY, Self::NAME, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size))
        };
        read.is_ok().then_some(value)
    }

    fn set(light: Option<u32>) {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RegDeleteKeyValueW, RegSetKeyValueW};
        unsafe {
            let _ = match light {
                Some(value) => RegSetKeyValueW(HKEY_CURRENT_USER, Self::KEY, Self::NAME, REG_DWORD.0, Some((&raw const value).cast()), 4),
                None => RegDeleteKeyValueW(HKEY_CURRENT_USER, Self::KEY, Self::NAME),
            };
        }
    }
}

impl Drop for AppsLight {
    fn drop(&mut self) {
        Self::set(self.0);
    }
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_dialog_open_as_windows_turns_dark_turns_dark_too() {
    let _theme = AppsLight(AppsLight::now());
    AppsLight::set(Some(1));
    let app = App::launch(|_| {});
    app.post(&["cmd:101"]);
    AppsLight::set(Some(0));
    // Sent, as Windows sends it: it cannot be posted.
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_SETTINGCHANGE};
        SendMessageW(app.window, WM_SETTINGCHANGE, None, None);
    }
    std::thread::sleep(Duration::from_secs(1));
    let wrong = not_dark(&app, app.automation.front(app.window), "New Block");
    app.post(&["esc"]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Makes the main window as small as it goes.
fn smallest(app: &App) {
    use windows::Win32::UI::WindowsAndMessaging::{SWP_NOMOVE, SWP_NOZORDER, SetWindowPos};
    unsafe { SetWindowPos(app.window, None, 0, 0, 1, 1, SWP_NOMOVE | SWP_NOZORDER) }.unwrap();
    std::thread::sleep(automation::SETTLE);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn every_field_and_button_of_the_details_is_in_view_with_focus_however_small_the_window() {
    let app = App::launch(|lumenna| add(lumenna, "Write report"));
    for size in ["the size it opens at", "its smallest"] {
        if size == "its smallest" {
            smallest(&app);
        }
        app.post(&[GO_TASKS, "home", "f6"]);
        let first = app.automation.focused(app.window);
        let pane = automation::dialog_of(first);
        let mut seen = Vec::new();
        while automation::dialog_of(app.automation.focused(app.window)) == pane && seen.len() < 60 {
            let control = app.automation.focused(app.window);
            let line = app.focus();
            assert_eq!(automation::seen(control), automation::place(control), "at {size}: {line} has focus and is not all in view");
            seen.push(line);
            app.post(&["tab"]);
        }
        assert!(seen.iter().any(|line| line.starts_with("Button 'Save'")) && seen.iter().any(|line| line.starts_with("Button 'Actions...'")), "{seen:#?}");
        // Back at the title, the top of the pane is in view again.
        app.post(&[GO_TASKS, "home", "f6"]);
        assert!(app.focus().starts_with("Edit 'Title:'"), "{}", app.focus());
        assert_eq!(automation::seen(first), automation::place(first), "at {size}: the title is in view");
    }
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn every_button_of_the_toolbar_is_in_view_however_narrow_the_window() {
    let app = App::launch(|_| {});
    for size in ["the size it opens at", "its smallest"] {
        if size == "its smallest" {
            smallest(&app);
        }
        let bar = app.automation.place_of(app.window, "ToolBar 'Commands'").expect("the toolbar");
        for name in toolbar(&app) {
            let button = app.automation.place_after(app.window, "ToolBar 'Commands'", &format!("Button '{name}'")).unwrap();
            assert!(
                button.left >= bar.left && button.right <= bar.right && button.top >= bar.top && button.bottom <= bar.bottom,
                "at {size}: {name} is at {button:?}, outside {bar:?}"
            );
        }
        let list = app.automation.place_of(app.window, "Tree 'The Day'").expect("the day");
        assert!(bar.bottom <= list.top, "at {size}: the list is under the toolbar: {bar:?} {list:?}");
    }
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_blocks_energy_then_is_a_choice_that_is_kept() {
    let app = App::launch(|lumenna| {
        let block = NewBlock { title: "Deep work".to_owned(), at: "11pm".to_owned(), minutes: 60, kind: "work".to_owned(), hours: Some("best".to_owned()), ..NewBlock::default() };
        lumenna.add_block(block).unwrap();
    });
    let choices = lumenna_records::block_form().into_iter().find(|f| f.key == "hours").unwrap().options;
    let title = |id: &str| choices.iter().find(|c| c.id == id).unwrap().title.clone();
    app.post(&["cmd:142", "home", "enter"]);
    automation::wait(Duration::from_secs(5), || app.front().iter().any(|l| l.contains("Change Deep work")).then_some(())).expect("the form opens");
    app.post(&["focus:Energy then:"]);
    assert!(app.focus().starts_with("ComboBox 'Energy then:'") && app.focus().contains(&title("best")), "{}", app.focus());
    app.post(&["end", "enter"]);
    let store = app.store();
    let id = store.list_blocks().unwrap().rows[0].id.clone();
    let last = choices.last().unwrap().id.clone();
    let kept = automation::wait(Duration::from_secs(5), || {
        let hours = store.show_block(&id).unwrap().hours.unwrap_or_default();
        (hours == last).then_some(())
    });
    assert!(kept.is_some(), "{last}: {:?}", store.show_block(&id).unwrap().hours);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_reminder_is_removed_by_its_button_with_another_device_paired_too() {
    let app = App::launch(|lumenna| {
        let now = lumenna_core::time::now();
        for (byte, name) in [(3, "Phone"), (4, "Tablet")] {
            let device = lumenna_core::model::Device {
                node_id: lumenna_core::id::NodeId::from_bytes([byte; 32]),
                name: name.to_owned(),
                platform: "android".to_owned(),
                paired_at: now,
                last_seen: now,
                schema: lumenna_core::model::SCHEMA_VERSION,
                accounts: Vec::new(),
            };
            lumenna.store().write(|docs| docs.put_device(&device, None)).unwrap();
        }
        let block = NewBlock { title: "Deep work".to_owned(), at: "11pm".to_owned(), minutes: 60, kind: "work".to_owned(), ..NewBlock::default() };
        lumenna.add_block(block).unwrap();
        let series = lumenna.list_blocks().unwrap().rows[0].id.clone();
        lumenna.add_reminder(series, "end".to_owned(), 0).unwrap();
    });
    app.post(&["cmd:142", "home", "context"]);
    choose_from_menu(&app, "Reminders...");
    let dialog = app.front();
    for button in ["Add Reminder...", "Change Time...", "Deliver On...", "Remove Reminder"] {
        assert!(dialog.iter().any(|l| l.contains(&format!("Button '{button}'"))), "{button}: {dialog:#?}");
    }
    assert!(unnamed(&dialog).is_empty(), "{:#?}", unnamed(&dialog));
    fits_and_nothing_overlaps(&app, "Reminders");
    let store = app.store();
    let series = store.list_blocks().unwrap().rows[0].id.clone();
    app.post(&["invoke:Remove Reminder"]);
    let removed = automation::wait(Duration::from_secs(5), || {
        store.reminders_of(series.clone()).unwrap().reminders.iter().all(|r| !r.own).then_some(())
    });
    assert!(removed.is_some(), "{:?}", store.reminders_of(series).unwrap());
    app.post(&["esc"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_reminder_dealt_with_elsewhere_takes_its_notification_away() {
    use windows::UI::Notifications::ToastNotificationManager;
    use windows::core::HSTRING;

    const ID: &str = "dev.emassey0135.Lumenna.UiTest";
    let due = jiff::ZonedDateTime::now().checked_sub(jiff::Span::new().minutes(1)).unwrap();
    let app = App::launch_with(&[("LUMENNA_APP_ID", ID)], |lumenna| {
        lumenna.set_setting("reminders", "true").unwrap();
        lumenna.add_task(&format!("Call the bank {} at {}", due.date(), due.strftime("%H:%M"))).unwrap();
        let task = lumenna.list_tasks("").unwrap().rows[0].id.clone();
        lumenna.add_reminder(task, "due".to_owned(), 0).unwrap();
        let since = jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_mins(3)).unwrap();
        let settings = lumenna.path().join("device-settings");
        let mut text = std::fs::read_to_string(&settings).unwrap_or_default();
        text.push_str(&format!("reminders-delivered\t{since}\n"));
        std::fs::write(&settings, text).unwrap();
    });
    let history = ToastNotificationManager::History().unwrap();
    let showing = || history.GetHistoryWithId(&HSTRING::from(ID)).and_then(|toasts| toasts.Size()).unwrap_or(0);
    let shown = automation::wait(Duration::from_secs(15), || (showing() > 0).then_some(()));
    // As the phone does, its change synced here.
    let store = app.store();
    let since = jiff::Timestamp::now().checked_sub(jiff::SignedDuration::from_mins(5)).unwrap();
    for reminder in store.reminders_due(since.to_string(), None).unwrap().due {
        store.dismiss_reminder(reminder.key, reminder.occurrence).unwrap();
    }
    let gone = automation::wait(Duration::from_secs(30), || (showing() == 0).then_some(()));
    let _ = history.ClearWithId(&HSTRING::from(ID));
    windows_registry_forget(ID);
    assert!(shown.is_some(), "a toast was shown");
    assert!(gone.is_some(), "and taken away once dismissed");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_running_timer_can_be_paused_or_stopped_from_the_notification_area() {
    let today = today_clear_of_midnight();
    let app = App::launch(|lumenna| {
        let deep = all_day(lumenna, today);
        let task = lumenna.add_task("Write report").unwrap().task.unwrap().id;
        lumenna.assign(&task, &deep, Some(today.to_string()), Some(30)).unwrap();
        lumenna.toggle_timer(None).unwrap();
    });
    let store = app.store();
    assert!(store.timer_control(None).unwrap().timer.is_some(), "one runs");
    let words = lumenna_app::words::shell_words(lumenna_app::Capitals::Title, lumenna_app::words::ThisDevice::Computer);
    send_window(&app, TRAY, 0, windows::Win32::UI::WindowsAndMessaging::WM_CONTEXTMENU as isize);
    let items = app.automation.menu_items();
    let at = |name: &str| items.iter().position(|item| item.contains(&format!("'{name}")));
    assert_eq!(at(&words.pause_timer).map(|pause| pause + 1), at("Stop Timer"), "{items:#?}");
    choose_from_menu(&app, &words.pause_timer);
    let paused = automation::wait(Duration::from_secs(5), || store.timer_control(None).unwrap().timer.is_none().then_some(()));
    assert!(paused.is_some(), "it is paused");
    assert!(app.says(|said| said.starts_with("Paused timer")), "{}", app.status());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_place_renamed_elsewhere_keeps_focus_in_its_list() {
    let app = App::launch(|lumenna| {
        lumenna.add_project("Garden", None).unwrap();
        add(lumenna, "Prune roses #Garden");
    });
    app.reach("Garden");
    app.post(&["f6"]);
    assert!(app.focus().starts_with("Tree 'Garden'"), "{}", app.focus());
    app.store().rename_project("Garden", "Allotment").unwrap();
    assert!(app.lands(|focus| focus.starts_with("Tree 'Allotment'") && focus.contains("Prune roses")), "{}", app.focus());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_place_renamed_elsewhere_keeps_the_filter_being_typed_in_it() {
    let app = App::launch(|lumenna| {
        lumenna.add_project("Garden", None).unwrap();
        add(lumenna, "Prune roses #Garden");
    });
    app.reach("Garden");
    app.post(&["invoke:Filter Tasks"]);
    assert!(app.lands(|focus| focus.starts_with("Edit 'Filter")), "{}", app.focus());
    app.post(&["end", "text: roses"]);
    let typed = app.focus();
    assert!(typed.contains("roses"), "{typed}");
    app.store().rename_project("Garden", "Allotment").unwrap();
    let renamed = automation::wait(Duration::from_secs(5), || {
        app.automation.dump(app.window, 6).iter().any(|l| l.trim_start().starts_with("Tree 'Allotment'")).then_some(())
    });
    assert!(renamed.is_some(), "the list goes by its new name: {:#?}", app.automation.dump(app.window, 6));
    assert_eq!(app.focus(), typed, "focus and the filter are as they were");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn typing_fast_in_the_details_loses_and_reorders_nothing() {
    let app = App::launch(|lumenna| add(lumenna, "Buy milk"));
    app.post(&[GO_TASKS, "home", "f6"]);
    let title = "Buy oat milk, bread, eggs, flour and a jar of honey from the shop on the corner";
    for _ in 0..3 {
        app.post(&["cmd:125", &format!("typed:{title}")]);
        assert!(app.lands(|focus| focus.contains(&format!("value='{title}'"))), "{}", app.focus());
    }
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn mark_done_from_the_details_keeps_the_task_and_toggles_it() {
    let app = App::launch(|lumenna| {
        add(lumenna, "Buy milk");
        add(lumenna, "Call Sam");
    });
    app.post(&[GO_TASKS, "home", "f6"]);
    assert!(app.focus().contains("Buy milk"), "{}", app.focus());
    app.post(&["cmd:160"]);
    assert!(app.says(|said| said.starts_with("Completed Buy milk")), "{}", app.status());
    assert!(app.focus().contains("Buy milk"), "the details keep the task: {}", app.focus());
    app.post(&["cmd:160"]);
    assert!(app.says(|said| said.starts_with("Uncompleted Buy milk")), "{}", app.status());
    let open = app.store().list_tasks("").unwrap().rows;
    assert_eq!(open.len(), 2, "the task nobody chose is as it was");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_menus_command_acts_on_the_place_in_hand_while_focus_is_in_the_places() {
    let app = App::launch(|lumenna| {
        lumenna.add_project("Garden", None).unwrap();
        add(lumenna, "Prune roses #Garden");
    });
    let asks = |why: &str| {
        app.post(&["cmd:166"]);
        let asked = automation::wait(Duration::from_secs(5), || app.front().iter().any(|l| l.contains("Delete Garden?")).then_some(()));
        assert!(asked.is_some(), "{why}: {} {:#?}", app.status(), app.front());
        app.post(&["esc"]);
    };
    app.reach("Garden");
    asks("a place arrowed to");
    // Come back to from its list, with no move made.
    app.post(&["f6", "home"]);
    assert!(app.focus().contains("Prune roses"), "{}", app.focus());
    app.post(&["f6", "f6"]);
    assert!(app.focus().contains("TreeItem 'Garden"), "{}", app.focus());
    asks("a place come back to");
    // And in the list, its row again.
    app.post(&["f6", "cmd:160"]);
    assert!(app.says(|said| said.starts_with("Completed Prune roses")), "{}", app.status());
}

/// Work with Mine in it, and another device's Work, made before the two met, with Theirs.
fn two_works(lumenna: &Lumenna) {
    lumenna.add_project("Work", None).unwrap();
    add(lumenna, "Mine #Work");
    let elsewhere = tempfile::tempdir().unwrap();
    let other = Lumenna::open(elsewhere.path().join("other").to_str().unwrap()).unwrap();
    other.add_project("Work", None).unwrap();
    add(&other, "Theirs #Work");
    let file = elsewhere.path().join("other.json").to_str().unwrap().to_owned();
    other.export(lumenna_host::ExportFormat::Json, Some(file.clone()), false).unwrap();
    lumenna.import(&file, &[]).unwrap();
}

/// Which of Mine and Theirs the list of a project called `name` shows.
fn works_tasks(app: &App, name: &str) -> Vec<&'static str> {
    let rows = rows_of(app, name);
    ["Mine", "Theirs"].into_iter().filter(|task| rows.iter().any(|row| row.contains(&format!("TreeItem '{task}")))).collect()
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn two_projects_of_one_name_each_show_and_act_on_their_own() {
    let app = App::launch(two_works);
    app.reach("Work");
    let first = works_tasks(&app, "Work");
    assert_eq!(first.len(), 1, "{first:?}");
    app.post(&["down"]);
    assert!(app.focus().contains("TreeItem 'Work"), "{}", app.focus());
    let second = works_tasks(&app, "Work");
    assert!(second.len() == 1 && second != first, "{first:?}, then {second:?}");
    app.post(&["up"]);
    assert_eq!(works_tasks(&app, "Work"), first, "and back");
    // What is done to the second is done to it alone.
    app.post(&["down", "f2", "text:Job", "enter"]);
    assert!(app.lands(|focus| focus.contains("TreeItem 'Job")), "{}", app.focus());
    assert_eq!(works_tasks(&app, "Job"), second);
    let names: Vec<String> = app.store().list_projects().unwrap().rows.into_iter().map(|p| p.title).collect();
    assert_eq!(names, ["Inbox", "Work", "Job"]);
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_project_is_merged_into_the_other_of_its_name() {
    let app = App::launch(two_works);
    app.reach("Work");
    app.post(&["down", "context"]);
    choose_from_menu(&app, "Merge Into...");
    let offered: Vec<String> = app.front().into_iter().filter(|l| l.trim_start().starts_with("ListItem")).collect();
    assert!(offered.len() == 1 && offered[0].contains("'Work"), "the other Work alone: {offered:#?}");
    app.post(&["enter"]);
    let merged = automation::wait(Duration::from_secs(5), || (app.store().list_projects().unwrap().rows.len() == 2).then_some(()));
    assert!(merged.is_some(), "{}", app.status());
    // The one kept is the older, whichever was picked, and is what is shown.
    assert!(app.lands(|focus| focus.contains("TreeItem 'Work")), "{}", app.focus());
    let both = automation::wait(Duration::from_secs(5), || (works_tasks(&app, "Work") == ["Mine", "Theirs"]).then_some(()));
    assert!(both.is_some(), "{:#?}", app.automation.dump(app.window, 8));
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_block_longer_than_a_day_is_refused_in_the_form_which_stays_as_typed() {
    let app = App::launch(|_| {});
    app.post(&["cmd:101", "text:Long haul", "focus:Lasts, in minutes:", "text:1441", "enter"]);
    let said = automation::wait(Duration::from_secs(5), || app.front().into_iter().find(|l| l.contains("24 hours")));
    assert!(said.is_some_and(|line| line.contains("A block can last at most 24 hours")), "{:#?}", app.front());
    app.post(&["enter"]);
    assert!(app.lands(|focus| focus.contains("1441")), "the form stays, as typed: {}", app.focus());
    app.post(&["esc"]);
    assert!(app.store().list_blocks().unwrap().rows.is_empty(), "nothing was made");
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn the_days_and_the_blocks_views_have_no_buttons_the_toolbar_has() {
    let app = App::launch(|lumenna| {
        work_block(lumenna, "Deep work", today_clear_of_midnight(), "23:00", 30);
    });
    let buttons = |name: &str| -> usize {
        app.automation.dump(app.window, 10).iter().filter(|l| l.trim_start().starts_with(&format!("Button '{name}'"))).count()
    };
    let shown = automation::wait(Duration::from_secs(5), || (!toolbar(&app).is_empty()).then_some(()));
    assert!(shown.is_some(), "the toolbar is there");
    for name in ["New Block...", "Previous Day", "Next Day", "Go to Day...", "Go to Now"] {
        assert_eq!(buttons(name), 1, "{name}: {:#?}", app.automation.dump(app.window, 10));
    }
    assert_eq!(buttons("Today") + buttons("Add Block..."), 0, "{:#?}", app.automation.dump(app.window, 10));
    // Each by the keyboard: Tab from the places, the arrows, Enter. New Block, Previous Day.
    app.post(&["f6"]);
    assert!(app.focus().starts_with("Tree 'Places'"), "{}", app.focus());
    app.post(&["tab", "right", "enter"]);
    let went = automation::wait(Duration::from_secs(5), || {
        rows_of(&app, "The Day").first().is_some_and(|row| row.contains("TreeItem 'Yesterday")).then_some(())
    });
    assert!(went.is_some(), "Previous Day goes to yesterday: {:#?}", rows_of(&app, "The Day"));
    app.post(&["cmd:142"]);
    let shown = automation::wait(Duration::from_secs(5), || (toolbar(&app) == ["New Block...", "Undo", "Redo"]).then_some(()));
    assert!(shown.is_some(), "the blocks' own actions: {:?}", toolbar(&app));
    assert_eq!(buttons("New Block...") + buttons("Add Block..."), 1, "{:#?}", app.automation.dump(app.window, 10));
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn last_nights_block_is_todays_until_it_ends_and_its_form_changes_the_day_it_started() {
    let today = today_clear_of_midnight();
    let yesterday = today.yesterday().unwrap();
    let app = App::launch(|lumenna| {
        // A day long from late yesterday, so under way whenever the test runs.
        let block = NewBlock {
            title: "Night shift".to_owned(),
            at: "23:58".to_owned(),
            minutes: 1440,
            date: Some(yesterday.to_string()),
            repeat: Some("every day".to_owned()),
            until: Some(yesterday.to_string()),
            kind: "work".to_owned(),
            ..NewBlock::default()
        };
        lumenna.add_block(block).unwrap();
    });
    app.post(&["home", "down"]);
    assert!(app.focus().contains("Night shift"), "{}", app.focus());
    app.post(&["enter"]);
    let asked = automation::wait(Duration::from_secs(5), || {
        app.front().iter().any(|l| l.contains("Button 'Yesterday Only'")).then_some(())
    });
    assert!(asked.is_some(), "which day is named: {:#?}", app.front());
    app.post(&["invoke:Yesterday Only", "focus:Starts at:", "text:23:59", "enter"]);
    let changed = automation::wait(Duration::from_secs(5), || {
        let plan = app.store().plan(Some(yesterday.to_string())).unwrap();
        plan.blocks.into_iter().find(|b| b.title == "Night shift" && b.start.as_deref() == Some("23:59"))
    });
    let changed = changed.unwrap_or_else(|| panic!("{} {:#?}", app.status(), app.front()));
    assert_eq!((changed.date, changed.changed_for_this_day), (yesterday.to_string(), true));
}

/// The window opened beside the first, once it is there with focus in it.
fn beside(app: &App) -> HWND {
    let window = automation::wait(Duration::from_secs(10), || {
        let found = unsafe { FindWindowW(w!("LumennaBeside"), None) }.ok()?;
        app.automation.focus(found).contains("TreeItem").then_some(found)
    });
    window.expect("a window opens beside the first, with focus in its list")
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_place_opened_in_a_window_of_its_own_goes_on_by_itself_while_a_dialog_is_open_in_the_first() {
    let mut app = App::launch(|lumenna| {
        lumenna.add_project("Garden", None).unwrap();
        add(lumenna, "Weed the beds #Garden");
        add(lumenna, "Water the roses #Garden");
    });
    let first = app.window;
    app.reach("Garden");
    app.post(&["context"]);
    choose_from_menu(&app, "Open in New Window");
    let second = beside(&app);
    // The first goes elsewhere and asks something, and the second stays and is worked in.
    app.automation.activate(first);
    app.post(&[GO_TASKS, NEW_TASK, "text:Call Sam"]);
    app.window = second;
    app.automation.activate(second);
    assert!(app.automation.dump(second, 6).iter().any(|line| line.contains("Tree 'Garden'")), "{:#?}", app.automation.dump(second, 6));
    app.post(&["home", "space"]);
    assert!(app.says(|said| said.contains("Weed the beds")), "{}", app.status());
    // Tab and F6 are the window's still.
    app.post(&["f6"]);
    assert!(app.focus().starts_with("Edit 'Title:'"), "{}", app.focus());
    app.window = first;
    assert!(!app.automation.status(first).unwrap_or_default().contains("Weed the beds"), "said in its own window alone");
    app.automation.activate(app.automation.window_titled(&lumenna_records::fields::quick_add_words(false).title).expect("quick add is still open"));
    assert!(app.focus().contains("Call Sam"), "as it was typed: {}", app.focus());
    app.post(&["enter"]);
    assert!(app.says(|said| said.contains("Call Sam")), "{}", app.status());
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_new_window_keeps_the_day_and_the_row_in_hand() {
    let mut app = App::launch(|lumenna| {
        add(lumenna, "Weed the beds");
        add(lumenna, "Water the roses");
    });
    app.post(&[GO_TASKS, "end"]);
    let row = app.focus();
    assert!(row.contains("Water the roses"), "{row}");
    app.post(&["cmd:116"]);
    let first = app.window;
    app.window = beside(&app);
    assert_eq!(app.focus(), row);
    app.post(&["f6"]);
    assert!(app.focus().starts_with("Edit 'Title:'"), "{}", app.focus());
    app.post(&["cmd:107"]);
    app.window = first;
    app.automation.activate(first);
    app.post(&[NEXT_DAY]);
    let title = |app: &App| app.automation.dump(app.window, 1).first().cloned().unwrap_or_default();
    let day = automation::wait(Duration::from_secs(5), || Some(title(&app)).filter(|title| title.contains("Tomorrow"))).expect("the next day is shown");
    app.post(&["cmd:116"]);
    app.window = beside(&app);
    let same = automation::wait(Duration::from_secs(5), || (title(&app) == day).then_some(()));
    assert!(same.is_some(), "{} is not {day}", title(&app));
}

#[test]
#[ignore = "opens a window: cargo test -p lumenna-windows --test ui -- --ignored"]
fn a_new_window_closes_for_good_and_exit_in_one_ends_lumenna() {
    let mut app = App::launch(|_| {});
    app.post(&["cmd:116"]);
    let second = beside(&app);
    app.window = second;
    app.post(&["cmd:107"]);
    let gone = automation::wait(Duration::from_secs(5), || unsafe { FindWindowW(w!("LumennaBeside"), None) }.is_err().then_some(()));
    assert!(gone.is_some(), "closed, not hidden");
    assert!(app.child.try_wait().unwrap().is_none(), "Lumenna still runs");
    app.window = automation::wait(Duration::from_secs(5), || app.automation.window_titled("Today - Lumenna")).expect("the first is there");
    app.post(&["cmd:116"]);
    app.window = beside(&app);
    // With a dialog open over it, which goes with it.
    app.post(&["cmd:101", "cmd:108"]);
    let ended = automation::wait(Duration::from_secs(10), || app.child.try_wait().unwrap());
    // Whatever its code: a system library's own end gives one of its own (2170), with one window or two.
    assert!(ended.is_some(), "Lumenna ended");
}
