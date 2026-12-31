//! Hooks run over a real store: what sets one off, whoever did it, and what never does.
#![cfg(feature = "sync")]

use std::sync::{Arc, Mutex};

use jiff::{ToSpan, ZonedDateTime};
use lumenna_core::hooks::Event;
use lumenna_host::hooks::{Hands, HookLock, Looks};
use lumenna_host::{Lumenna, NewBlock};
use lumenna_records::automation::AutomationGiven;
use lumenna_records::hooks::{Hook, HookAbilities, HookAction, HookApp, HookPrograms};

/// Keeps what it is asked to do, and what is done meanwhile, once.
#[derive(Default)]
struct Asked(Mutex<Vec<String>>, Mutex<Option<Box<dyn FnOnce() + Send>>>);

impl Hands for Asked {
    fn abilities(&self) -> HookAbilities {
        HookAbilities { runs: true, programs: HookPrograms::Any, shortcuts: false, apps: true }
    }

    fn apps(&self) -> Vec<HookApp> {
        vec![HookApp { package: "com.example.auto".to_owned(), name: "Auto".to_owned(), automates: true }]
    }

    fn notify(&self, text: &str) -> Option<String> {
        self.0.lock().unwrap().push(text.to_owned());
        assert_ne!(text, "crash", "as a process that ends while it runs one");
        if let Some(meanwhile) = self.1.lock().unwrap().take() {
            meanwhile();
        }
        None
    }

    fn message(&self, package: String, message: String, told: Vec<(String, String)>) -> Option<String> {
        let title = told.iter().find(|(name, _)| name == "title").map(|(_, title)| title.clone()).unwrap_or_default();
        self.0.lock().unwrap().push(format!("{package} {message} {title}"));
        None
    }
}

struct Device {
    lumenna: Arc<Lumenna>,
    asked: Arc<Asked>,
    lock: HookLock,
    looks: Looks,
    dir: tempfile::TempDir,
}

impl Device {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
        lumenna.add_project("Work", None).unwrap();
        lumenna.add_project("Home", None).unwrap();
        let asked = Arc::new(Asked::default());
        lumenna.run_hooks_with(asked.clone());
        let lock = lumenna.take_hooks().unwrap().expect("nobody else runs them");
        Self { lumenna, asked, lock, looks: Looks::default(), dir }
    }

    /// Adds a hook, and gives its identifier.
    fn hook(&self, event: Event, only: &str, action: HookAction) -> String {
        let hook = Hook { id: String::new(), event, ahead_mins: 0, only: only.to_owned(), action, late_mins: 5, on: true };
        self.lumenna.save_hook(hook).unwrap();
        self.lumenna.hooks().unwrap().hooks.pop().unwrap().hook.id
    }

    fn says(&self, event: Event, only: &str, text: &str) -> String {
        self.hook(event, only, HookAction::Notify { text: text.to_owned() })
    }

    fn look(&mut self) -> Vec<String> {
        self.look_at(&ZonedDateTime::now())
    }

    fn look_at(&mut self, now: &ZonedDateTime) -> Vec<String> {
        self.lumenna.look_for_hooks(&self.lock, &mut self.looks, now).unwrap();
        std::mem::take(&mut *self.asked.0.lock().unwrap())
    }

    /// What came of the hook `id`, the newest first.
    fn log(&self, id: &str) -> Vec<(bool, String)> {
        let hooks = self.lumenna.hooks().unwrap().hooks;
        hooks.into_iter().find(|hook| hook.hook.id == id).unwrap().runs.into_iter().map(|run| (run.done, run.said)).collect()
    }

    fn add(&self, line: &str) -> String {
        self.lumenna.add_task(line).unwrap().task.unwrap().id
    }
}

fn operation(id: &str, given: &[(&str, &str)]) -> HookAction {
    HookAction::Operation { id: id.to_owned(), given: given.iter().map(|(name, text)| AutomationGiven { name: (*name).to_owned(), text: (*text).to_owned() }).collect() }
}

#[test]
fn a_hook_runs_once_for_what_happens_after_it_was_added_and_only_what_its_filter_takes() {
    let mut device = Device::new();
    device.add("Before #Work");
    device.says(Event::TaskAdded, "#Work", "New in {project}: {title}");
    assert!(device.look().is_empty(), "nothing happened since");
    device.add("Report #Work");
    device.add("Milk #Home");
    assert_eq!(device.look(), ["New in Work: Report"]);
    assert!(device.look().is_empty(), "once");
}

#[test]
fn what_happened_while_nothing_ran_is_seen_once_something_does_and_never_twice() {
    let mut device = Device::new();
    device.says(Event::TaskCompleted, "", "Done: {title}");
    let task = device.add("Report");
    device.look();
    // Another process, `lum` or the daemon, with nothing running hooks.
    let other = Lumenna::open(device.dir.path().join("profile").to_str().unwrap()).unwrap();
    other.complete_task(&task).unwrap();
    device.looks = Looks::default();
    assert_eq!(device.look(), ["Done: Report"]);
    device.looks = Looks::default();
    assert!(device.look().is_empty(), "started again, it has seen it");
}

#[test]
fn an_operations_own_change_sets_off_the_others_and_never_itself() {
    let mut device = Device::new();
    let adds = device.hook(Event::TaskAdded, "", operation("add_task", &[("text", "Follow up on {title}")]));
    device.says(Event::TaskAdded, "", "{title}");
    device.add("Report");
    let mut said = device.look();
    said.sort();
    assert_eq!(said, ["Follow up on Report", "Report"]);
    assert_eq!(device.log(&adds), [(false, "it had set itself off, and was stopped there".to_owned()), (true, "Follow up on Report".to_owned())]);
    assert!(device.look().is_empty(), "what it added is old by the next look");
}

#[test]
fn a_task_is_given_to_an_operation_as_itself() {
    let mut device = Device::new();
    device.hook(Event::TaskAdded, "@errand", operation("complete_task", &[("id", "{task}")]));
    let task = device.add("Milk @errand");
    device.look();
    assert!(device.lumenna.show_task(&task).unwrap().task.state.contains(&"completed".to_owned()));
}

#[test]
fn a_block_is_told_of_as_it_starts_and_not_long_after() {
    let mut device = Device::new();
    let starts = device.says(Event::BlockStarted, "focus", "{block_title}, {start} to {end}");
    let now = ZonedDateTime::now();
    let at = |mins: i64| now.checked_add(mins.minutes()).unwrap();
    let day = (at(24 * 60)).date();
    let block = |title: &str, at: &str| NewBlock { title: title.to_owned(), date: Some(day.to_string()), at: at.to_owned(), minutes: 60, kind: "work".to_owned(), ..NewBlock::default() };
    device.lumenna.add_block(block("Focus time", "09:00")).unwrap();
    device.lumenna.add_block(block("Lunch", "09:00")).unwrap();
    device.lumenna.add_block(block("Focus again", "11:00")).unwrap();
    let on = |hour: i8, minute: i8| now.time_zone().to_ambiguous_zoned_datetime(day.at(hour, minute, 30, 0)).compatible().unwrap();
    assert!(device.look_at(&on(8, 59)).is_empty());
    assert_eq!(device.look_at(&on(9, 0)), ["Focus time, 09:00 to 10:00"]);
    assert!(device.look_at(&on(9, 1)).is_empty());
    // Asleep over the start of the next, by more than it may be late.
    assert!(device.look_at(&on(11, 40)).is_empty());
    assert_eq!(device.log(&starts)[0], (false, "it was 40 minutes late".to_owned()));
}

#[test]
fn one_that_may_not_be_late_is_done_at_the_next_look() {
    let mut device = Device::new();
    let hook = Hook { id: String::new(), event: Event::BlockStarted, ahead_mins: 0, only: String::new(), action: HookAction::Notify { text: "{start} to {end}".to_owned() }, late_mins: 0, on: true };
    device.lumenna.save_hook(hook).unwrap();
    let day = ZonedDateTime::now().checked_add(2.days()).unwrap().date();
    let block = NewBlock { title: "Focus".to_owned(), date: Some(day.to_string()), at: "09:00".to_owned(), minutes: 60, kind: "work".to_owned(), ..NewBlock::default() };
    let id = device.lumenna.add_block(block).unwrap().affected.blocks[0].clone();
    let nine = |zone: &str| day.at(9, 0, 1, 0).in_tz(zone).unwrap();
    // Held to where it is the day after here as it starts, it has its times all the same.
    device.lumenna.set_block_zone(&id, Some("Pacific/Kiritimati".to_owned())).unwrap();
    let starts = nine("Pacific/Kiritimati").in_tz("America/New_York").unwrap();
    assert_ne!(starts.date(), day);
    assert!(device.look_at(&starts.checked_sub(1.minute()).unwrap()).is_empty());
    let here = |at: &ZonedDateTime| at.strftime("%H:%M").to_string();
    assert_eq!(device.look_at(&starts), [format!("{} to {}", here(&starts), here(&starts.checked_add(1.hour()).unwrap()))]);
}

#[test]
fn a_change_undone_or_a_calendar_hidden_deletes_nothing_that_was_not() {
    let mut device = Device::new();
    device.says(Event::TaskDeleted, "", "Gone: {title}");
    let task = device.add("Report");
    device.look();
    device.lumenna.trash_task(&task).unwrap();
    assert_eq!(device.look(), ["Gone: Report"]);
    device.lumenna.undo().unwrap();
    assert!(device.look().is_empty());
}

#[test]
fn an_erasure_sets_nothing_off_and_takes_what_was_said_of_a_task_with_it() {
    let mut device = Device::new();
    let id = device.says(Event::TaskAdded, "", "{title}");
    let task = device.add("Secret");
    assert_eq!(device.look(), ["Secret"]);
    device.lumenna.trash_task(&task).unwrap();
    device.lumenna.erase_task_permanently(&task).unwrap();
    assert!(device.look().is_empty());
    assert!(device.log(&id).is_empty());
    device.add("Next");
    assert_eq!(device.look(), ["Next"], "and goes on from there");
}

#[test]
fn what_a_hooks_change_led_to_is_not_run_again_where_the_process_ended_as_it_ran() {
    let mut device = Device::new();
    device.says(Event::TaskAdded, "#Work", "{title}");
    let led = device.hook(Event::TaskCompleted, "", operation("add_task", &[("text", "crash #Work")]));
    let task = device.add("Report");
    device.look();
    device.lumenna.complete_task(&task).unwrap();
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| device.look()));
    assert!(ended.is_err() && device.log(&led)[0].0);
    assert_eq!(std::mem::take(&mut *device.asked.0.lock().unwrap()), ["crash"]);
    // Another process takes over, knowing only what was written down.
    device.looks = Looks::default();
    assert!(device.look().is_empty());
}

#[test]
fn changing_what_a_hook_does_leaves_it_off_where_it_was_turned_off_meanwhile() {
    let device = Device::new();
    let id = device.says(Event::TaskAdded, "", "{title}");
    let opened = device.lumenna.hooks().unwrap().hooks.pop().unwrap().hook;
    device.lumenna.turn_hook(&id, false).unwrap();
    device.lumenna.save_hook(Hook { only: "#Work".to_owned(), ..opened }).unwrap();
    let hook = device.lumenna.hooks().unwrap().hooks.pop().unwrap().hook;
    assert_eq!((hook.only.as_str(), hook.on), ("#Work", false));
}

#[test]
fn a_great_many_at_once_are_not_all_told() {
    let mut device = Device::new();
    let id = device.says(Event::TaskAdded, "", "{title}");
    for n in 0..60 {
        device.add(&format!("Task number {n}x"));
    }
    assert_eq!(device.look().len(), 50);
    assert_eq!(device.log(&id)[0], (false, "there were 10 more at once".to_owned()));
}

#[test]
fn a_hook_set_off_look_after_look_is_turned_off() {
    let mut device = Device::new();
    device.hook(Event::TaskAdded, "", HookAction::App { package: "com.example.auto".to_owned(), name: "Auto".to_owned(), message: "MINE".to_owned() });
    let showing = device.says(Event::TaskCompleted, "", "{title}");
    let mut said = Vec::new();
    for n in 0..40 {
        device.add(&format!("Task {n}x"));
        // As a platform that wakes the app for each does, which remembers no look before.
        device.looks = Looks::default();
        said.extend(device.look());
    }
    assert!(said.last().unwrap().starts_with("Turned off a hook: it ran again and again"), "{said:?}");
    assert_eq!(said.len(), 31);
    assert!(!device.lumenna.hooks().unwrap().hooks[0].hook.on);

    for task in device.lumenna.list_tasks("").unwrap().rows {
        device.lumenna.complete_task(&task.id).unwrap();
        assert_eq!(device.look().len(), 1);
    }
    assert!(device.lumenna.hooks().unwrap().hooks.iter().any(|hook| hook.hook.id == showing && hook.hook.on), "a notification sets nothing off");
}

#[test]
fn a_hook_turned_off_while_it_runs_does_nothing_for_the_rest_of_what_happened() {
    let mut device = Device::new();
    let id = device.says(Event::TaskAdded, "", "{title}");
    device.add("Report");
    device.add("Letter");
    let lumenna = Arc::clone(&device.lumenna);
    *device.asked.1.lock().unwrap() = Some(Box::new(move || {
        lumenna.turn_hook(&id, false).unwrap();
    }));
    assert_eq!(device.look().len(), 1);
}

#[test]
fn an_app_is_told_by_the_message_its_person_chose() {
    let mut device = Device::new();
    device.hook(Event::TaskAdded, "", HookAction::App { package: "com.example.auto".to_owned(), name: "Auto".to_owned(), message: "MINE".to_owned() });
    device.add("Report");
    assert_eq!(device.look(), ["com.example.auto MINE Report"]);
}

#[test]
fn a_hook_deleted_or_off_does_nothing_and_one_turned_on_waits_from_then() {
    let mut device = Device::new();
    let off = device.says(Event::TaskAdded, "", "First {title}");
    let gone = device.says(Event::TaskAdded, "", "Second {title}");
    device.lumenna.turn_hook(&off, false).unwrap();
    device.lumenna.delete_hook(&gone).unwrap();
    device.add("Report");
    assert!(device.look().is_empty());
    device.lumenna.turn_hook(&off, true).unwrap();
    assert!(device.look().is_empty(), "what came while it was off is not its business");
    device.add("Next");
    assert_eq!(device.look(), ["First Next"]);
}

#[test]
fn one_that_could_run_somebody_elses_words_is_refused() {
    let device = Device::new();
    let refuse = |line: &[&str]| {
        let action = HookAction::Program { line: line.iter().map(|word| (*word).to_owned()).collect() };
        let hook = Hook { id: String::new(), event: Event::TaskAdded, ahead_mins: 0, only: String::new(), action, late_mins: 5, on: true };
        device.lumenna.save_hook(hook).is_err()
    };
    assert!(refuse(&["sh", "-c", "echo {title}"]) && refuse(&["say", "{title}"]) && !refuse(&["say", "done"]));
    let web = |address: &str| {
        let hook = Hook { id: String::new(), event: Event::TaskAdded, ahead_mins: 0, only: String::new(), action: HookAction::Web { address: address.to_owned() }, late_mins: 5, on: true };
        device.lumenna.save_hook(hook).is_ok()
    };
    assert!(web("https://example.com/a") && web("http://192.168.1.4:8123/api/webhook/a") && !web("http://example.com/a") && !web("ftp://example.com"));
}

#[cfg(unix)]
#[test]
fn a_program_has_what_happened_on_its_standard_input_and_in_its_environment() {
    let mut device = Device::new();
    let told = device.dir.path().join("told");
    let script = device.dir.path().join("script.sh");
    std::fs::write(&script, format!("#!/bin/sh\necho \"$LUMENNA_EVENT $LUMENNA_TITLE $1\" > '{0}'\ncat >> '{0}'\n", told.display())).unwrap();
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let id = device.hook(Event::TaskAdded, "", HookAction::Program { line: vec![script.display().to_string(), "given".to_owned()] });
    device.add("Report $(date) p1");
    device.look();
    let text = std::fs::read_to_string(&told).unwrap();
    let (first, json) = text.split_once('\n').unwrap();
    assert_eq!(first, "task-added Report $(date) given");
    let json: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!((json["event"].as_str(), json["task"]["priority"].as_u64()), (Some("task-added"), Some(1)));
    assert!(device.log(&id)[0].0);

    let failing = device.hook(Event::TaskCompleted, "", HookAction::Program { line: ["sh", "-c", "echo no such light >&2; exit 3"].map(str::to_owned).to_vec() });
    let task = device.add("Lamp");
    device.lumenna.complete_task(&task).unwrap();
    device.look();
    let log = device.log(&failing);
    assert!(!log[0].0 && log[0].1.ends_with(": no such light"), "{log:?}");
}

#[test]
fn a_hook_is_tried_with_the_last_task_it_takes() {
    let device = Device::new();
    let id = device.says(Event::TaskCompleted, "#Work", "Done: {title}");
    assert!(device.lumenna.try_hook(&id).is_err(), "there is no such task");
    device.add("Report #Work");
    device.add("Milk");
    assert_eq!(device.lumenna.try_hook(&id).unwrap().announcement, "Showed “Done: Report”");
}

#[test]
fn hooks_run_by_themselves_while_the_service_is_kept_and_one_process_at_a_time() {
    let Device { lumenna, asked, lock, dir, .. } = Device::new();
    drop(lock);
    let hook = Hook { id: String::new(), event: Event::TaskAdded, ahead_mins: 0, only: String::new(), action: HookAction::Notify { text: "{title}".to_owned() }, late_mins: 5, on: true };
    lumenna.save_hook(hook).unwrap();
    let service = lumenna.start_hooks();
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        for _ in 0..200 {
            if done() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("{what}");
    };
    wait("it takes the lock", &|| lumenna.take_hooks().unwrap().is_none());
    let other = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
    other.add_task("Report").unwrap();
    wait("it runs", &|| asked.0.lock().unwrap().as_slice() == ["Report"]);
    assert!(lumenna.hooks().unwrap().notices.is_empty());
    service.stop();
    assert!(lumenna.take_hooks().unwrap().is_some(), "free again once stopped");
}

#[test]
fn a_client_with_hooks_of_its_own_hears_everything_that_happened_since_it_asked() {
    let device = Device::new();
    let mut looks = Looks::default();
    let now = ZonedDateTime::now();
    device.add("Before");
    let mut heard = |now: &ZonedDateTime| {
        let told = device.lumenna.what_happened(&mut looks, 10, now).unwrap();
        told.into_iter().map(|one| (one.event, one.facts["title"].clone())).collect::<Vec<_>>()
    };
    assert!(heard(&now).is_empty());
    let task = device.add("Report");
    assert_eq!(heard(&now), [("task-added".to_owned(), "Report".to_owned())]);
    device.lumenna.complete_task(&task).unwrap();
    assert_eq!(heard(&now), [("task-completed".to_owned(), "Report".to_owned())]);
    assert!(heard(&now).is_empty());
}
