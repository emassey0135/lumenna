//! Records from somewhere else: what a fetch brings in, what it leaves to the person, and two
//! devices fetching the same thing apart.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{sync, sync_through};
use jiff::Timestamp;
use jiff::civil::{Date, date, time};
use lumenna_core::ProjectId;
use lumenna_core::calendars;
use lumenna_core::edit::{Change, Edit, Transition, purge_everything, purge_task, trash_task, update_series, update_task};
use lumenna_core::external::{self, Fetched, Source, Told};
use lumenna_core::model::{
    BlockException, BlockKind, BlockSeries, Calendar, DayChange, Due, ExceptionAction, ExternalProvider, Priority, Project, Task,
};
use lumenna_core::order::OrderKey;
use lumenna_store::{Documents, Store};
use proptest::prelude::*;

const SAYS_OF_TASKS: &[&str] = &["title", "due"];
const SAYS_OF_BLOCKS: &[&str] = &["title", "notes", "start_time", "duration_mins", "start_date", "end_date", "rrule", "location"];

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(1_900_000_000 + second).unwrap()
}

fn from(read_only: bool) -> Fetched {
    Fetched {
        source: Source { provider: ExternalProvider::IcsUrl, id: "canvas".to_owned(), read_only },
        projects: Vec::new(),
        sections: Vec::new(),
        tasks: Vec::new(),
        blocks: Vec::new(),
        whole: None,
    }
}

/// An assignment as a course's feed has it.
fn assignment(title: &str, due: Date) -> Told<Task> {
    let record = Task { notes: "Bring a calculator.".to_owned(), due: Some(Due::on(due)), ..Task::new(ProjectId::INBOX, title, OrderKey::middle()) };
    Told { external_id: "event-assignment-7".to_owned(), record, says: SAYS_OF_TASKS, days: BTreeMap::new() }
}

fn assigned(title: &str, due: Date) -> Fetched {
    Fetched { tasks: vec![assignment(title, due)], ..from(false) }
}

fn meeting(title: &str, day: Date, notes: &str) -> Told<BlockSeries> {
    let record = BlockSeries {
        notes: notes.to_owned(),
        location: Some("Room 4".to_owned()),
        ..BlockSeries::one_off(title, BlockKind::Event, day, time(9, 0, 0, 0), 60).unwrap()
    };
    Told { external_id: "standup@example.com".to_owned(), record, says: SAYS_OF_BLOCKS, days: BTreeMap::new() }
}

fn repeating(title: &str) -> Told<BlockSeries> {
    let mut told = meeting(title, date(2030, 4, 1), "");
    told.record.rrule = Some("FREQ=DAILY".to_owned());
    told.record.end_date = None;
    told
}

fn met(told: Told<BlockSeries>) -> Fetched {
    Fetched { blocks: vec![told], ..from(true) }
}

fn only_task(store: &mut Store) -> Task {
    let tasks = store.snapshot().0.tasks;
    assert_eq!(tasks.len(), 1, "{tasks:#?}");
    tasks.into_values().next().unwrap()
}

fn only_block(store: &mut Store) -> BlockSeries {
    store.load_all_years().unwrap();
    let series = store.snapshot().0.series;
    assert_eq!(series.len(), 1, "{series:#?}");
    series.into_values().next().unwrap()
}

fn edit(store: &mut Store, change: impl FnOnce(&mut Task)) {
    let before = only_task(store);
    let mut after = before.clone();
    change(&mut after);
    store.apply_recorded(&update_task(before, after)).unwrap();
}

#[test]
fn two_devices_fetching_one_thing_apart_have_one_and_what_is_done_to_it_on_each() {
    for _ in 0..12 {
        let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
        a.take_in(&assigned("Lab report", date(2030, 4, 9)), at(0)).unwrap();
        b.take_in(&assigned("Lab report", date(2030, 4, 9)), at(5)).unwrap();
        edit(&mut a, |task| {
            task.priority = Priority::P1;
            task.notes = "Bring a calculator. And goggles.".to_owned();
        });
        let label = lumenna_core::LabelId::new();
        edit(&mut b, |task| {
            task.estimate_mins = Some(90);
            task.notes = "Bring a good calculator.".to_owned();
            task.labels.insert(label);
        });
        sync(&mut a, &mut b);
        for store in [&mut a, &mut b] {
            let task = only_task(store);
            assert_eq!((task.priority, task.estimate_mins, task.labels.contains(&label)), (Priority::P1, Some(90), true));
            assert_eq!(task.notes, "Bring a good calculator. And goggles.");
        }
    }
}

#[test]
fn a_fetch_changes_only_what_the_source_says_otherwise_than_before() {
    let mut store = Store::open_in_memory().unwrap();
    let edited = store.take_in(&assigned("Lab report", date(2030, 4, 9)), at(0)).unwrap();
    assert_eq!(edited.changes.len(), 1);
    let version = store.version();
    assert!(store.take_in(&assigned("Lab report", date(2030, 4, 9)), at(60)).unwrap().is_empty());
    assert_eq!(store.version(), version, "nothing new is nothing written");

    edit(&mut store, |task| {
        task.title = "Lab 3 for Kim".to_owned();
        task.priority = Priority::P2;
    });
    store.take_in(&assigned("Lab report", date(2030, 4, 16)), at(120)).unwrap();
    let task = only_task(&mut store);
    assert_eq!((task.title.as_str(), task.priority), ("Lab 3 for Kim", Priority::P2), "the person's stands");
    assert_eq!(task.due.unwrap().date, date(2030, 4, 16), "what the course moved has moved");
    store.take_in(&assigned("Lab report 3", date(2030, 4, 16)), at(180)).unwrap();
    assert_eq!(only_task(&mut store).title, "Lab report 3", "until the source says something new of it");
}

#[test]
fn a_fetch_is_not_the_persons_to_undo() {
    let mut store = Store::open_in_memory().unwrap();
    store.take_in(&assigned("Lab report", date(2030, 4, 9)), at(0)).unwrap();
    assert!(!matches!(store.undo().unwrap(), lumenna_store::undo::Step::Done(_)));
    assert_eq!(only_task(&mut store).title, "Lab report");
}

#[test]
fn what_a_source_only_read_says_is_not_the_persons_to_change_and_the_rest_is() {
    let mut store = Store::open_in_memory().unwrap();
    store.take_in(&met(repeating("Standup")), at(0)).unwrap();
    let block = only_block(&mut store);
    let refused = |store: &mut Store, edit: &lumenna_core::edit::Edit| store.apply_recorded(edit).unwrap_err().to_string();
    let moved = update_series(block.clone(), BlockSeries { start_time: time(10, 0, 0, 0), ..block.clone() });
    assert_eq!(refused(&mut store, &moved), "Standup comes from a subscribed calendar: change its time there");
    store.apply_recorded(&update_series(block.clone(), BlockSeries { travel_mins: Some(15), ..block.clone() })).unwrap();
    assert!(only_block(&mut store).is_anchored(), "and nothing moves it to make room");

    let day = |store: &mut Store, on: Date, action: ExceptionAction| {
        let before = store.snapshot().0.exceptions.get(&(block.id, on)).cloned();
        let after = Some(BlockException { series_id: block.id, original_date: on, action });
        let change = lumenna_core::edit::Change::Exception(Box::new(lumenna_core::edit::Transition { before, after }));
        store.apply_recorded(&lumenna_core::edit::Edit { description: String::new(), changes: vec![change] })
    };
    let later = ExceptionAction::Modified(DayChange { start_time: Some(time(11, 0, 0, 0)), ..DayChange::default() });
    let refusal = day(&mut store, date(2030, 4, 2), later).unwrap_err().to_string();
    assert_eq!(refusal, "Standup comes from a subscribed calendar: change its time there");
    let short = ExceptionAction::Modified(DayChange { duration_mins: Some(20), ..DayChange::default() });
    day(&mut store, date(2030, 4, 2), short.clone()).unwrap();
    day(&mut store, date(2030, 4, 3), ExceptionAction::Cancelled).unwrap();
    // Neither is anything a fetch takes back.
    store.take_in(&met(repeating("Standup")), at(60)).unwrap();
    let days = store.snapshot().0.exceptions;
    assert_eq!(days[&(block.id, date(2030, 4, 2))].action, short);
    assert_eq!(days[&(block.id, date(2030, 4, 3))].action, ExceptionAction::Cancelled);
    assert_eq!(only_block(&mut store).travel_mins, Some(15));
}

#[test]
fn a_day_its_source_changes_follows_it_and_goes_back_when_it_says_so_no_more() {
    let mut store = Store::open_in_memory().unwrap();
    let later = ExceptionAction::Modified(DayChange { start_time: Some(time(11, 0, 0, 0)), ..DayChange::default() });
    let with = |days: &[(Date, ExceptionAction)]| met(Told { days: days.iter().cloned().collect(), ..repeating("Standup") });
    store.take_in(&with(&[(date(2030, 4, 2), later.clone()), (date(2030, 4, 3), ExceptionAction::Cancelled)]), at(0)).unwrap();
    let held = |store: &mut Store| store.snapshot().0.exceptions.into_values().map(|e| (e.original_date, e.action)).collect::<Vec<_>>();
    assert_eq!(held(&mut store), [(date(2030, 4, 2), later.clone()), (date(2030, 4, 3), ExceptionAction::Cancelled)]);
    store.take_in(&with(&[(date(2030, 4, 2), later.clone())]), at(60)).unwrap();
    assert_eq!(held(&mut store), [(date(2030, 4, 2), later)]);
}

/// The day `day` of the one block as it stands: what is otherwise that day.
fn the_day(store: &mut Store, day: Date) -> Option<ExceptionAction> {
    store.snapshot().0.exceptions.into_values().find(|held| held.original_date == day).map(|held| held.action)
}

fn change_day(store: &mut Store, day: Date, change: impl FnOnce(&mut DayChange)) -> lumenna_store::Result<()> {
    let id = only_block(store).id;
    let before = store.snapshot().0.exceptions.remove(&(id, day));
    let mut changed = before.as_ref().and_then(BlockException::change).cloned().unwrap_or_default();
    change(&mut changed);
    let after = BlockException { series_id: id, original_date: day, action: ExceptionAction::Modified(changed) };
    let change = Change::Exception(Box::new(Transition { before, after: Some(after) }));
    store.apply_recorded(&Edit { description: String::new(), changes: vec![change] })
}

#[test]
fn how_long_a_day_went_on_and_the_way_there_stay_the_persons_whatever_its_source_says_of_the_day() {
    let mut store = Store::open_in_memory().unwrap();
    let day = date(2030, 4, 3);
    let on = |start: Option<i8>| {
        let mut told = repeating("Standup");
        if let Some(hour) = start {
            told.days.insert(day, ExceptionAction::Modified(DayChange { start_time: Some(time(hour, 0, 0, 0)), ..DayChange::default() }));
        }
        met(told)
    };
    let is = |start: Option<i8>| {
        let start_time = start.map(|hour| time(hour, 0, 0, 0));
        Some(ExceptionAction::Modified(DayChange { start_time, duration_mins: Some(25), travel_mins: Some(10), ..DayChange::default() }))
    };
    store.take_in(&on(Some(11)), at(0)).unwrap();
    change_day(&mut store, day, |change| (change.duration_mins, change.travel_mins) = (Some(25), Some(10))).unwrap();
    // The same again, another time that day, no longer otherwise that day, and otherwise once more.
    for (n, start) in [Some(11), Some(14), None, Some(15)].into_iter().enumerate() {
        store.take_in(&on(start), at(60 * (n as i64 + 1))).unwrap();
        assert_eq!(the_day(&mut store, day), is(start), "{start:?}");
        assert!(store.take_in(&on(start), at(60 * (n as i64 + 1) + 1)).unwrap().is_empty());
    }
    // A length the source comes to say itself is its own.
    let mut longer = on(Some(15));
    let ExceptionAction::Modified(change) = longer.blocks[0].days.get_mut(&day).unwrap() else { unreachable!() };
    change.duration_mins = Some(45);
    store.take_in(&longer, at(600)).unwrap();
    let Some(ExceptionAction::Modified(held)) = the_day(&mut store, day) else { panic!() };
    assert_eq!((held.duration_mins, held.travel_mins), (Some(45), Some(10)));
}

#[test]
fn a_day_whose_source_says_only_how_long_it_is_goes_back_once_the_person_has_it_otherwise() {
    let mut store = Store::open_in_memory().unwrap();
    let day = date(2030, 4, 3);
    let mut told = repeating("Standup");
    told.days.insert(day, ExceptionAction::Modified(DayChange { duration_mins: Some(30), ..DayChange::default() }));
    store.take_in(&met(told), at(0)).unwrap();
    let restore = |store: &mut Store| {
        let id = only_block(store).id;
        let edit = lumenna_core::edit::restore_occurrence(&store.snapshot().0, id, day).unwrap();
        store.apply_recorded(&edit)
    };
    let refused = restore(&mut store).unwrap_err().to_string();
    assert!(refused.ends_with("change its day there"), "as its source has it, the next fetch would only bring it back: {refused}");
    change_day(&mut store, day, |change| change.duration_mins = Some(45)).unwrap();
    restore(&mut store).unwrap();
    assert_eq!(the_day(&mut store, day), None);
}

#[test]
fn what_a_source_only_read_says_of_a_block_is_not_the_persons_to_change_for_one_day() {
    let mut store = Store::open_in_memory().unwrap();
    let mut told = repeating("Standup");
    told.says = &["title", "kind", "flags", "start_time", "duration_mins", "start_date", "rrule"];
    store.take_in(&met(told), at(0)).unwrap();
    let day = date(2030, 4, 3);
    let flags = lumenna_core::model::BlockFlags { accepts_tasks: true, counts_capacity: true, anchored: false };
    let refused = [
        change_day(&mut store, day, |change| change.kind = Some(BlockKind::Work)),
        change_day(&mut store, day, |change| change.flags = Some(flags)),
        change_day(&mut store, day, |change| change.title = Some("Mine".to_owned())),
    ];
    let said: Vec<_> = refused.into_iter().map(|refused| refused.unwrap_err().to_string()).collect();
    for (said, field) in said.iter().zip(["kind", "settings", "title"]) {
        assert!(said.ends_with(&format!("change its {field} there")), "{said}");
    }
    change_day(&mut store, day, |change| change.location = Some("Room 9".to_owned())).unwrap();
}

#[test]
fn a_new_task_goes_to_the_inbox_when_its_project_was_erased_for_good() {
    let mut store = Store::open_in_memory().unwrap();
    let project = Project { id: external::project_id(ExternalProvider::IcsUrl, "BIOS 101"), ..Project::new("Biology", OrderKey::middle()) };
    let mut fetched = Fetched { projects: vec![project.clone()], ..from(true) };
    store.take_in(&fetched, at(0)).unwrap();
    let erased = Change::Project(Box::new(Transition { before: Some(project.clone()), after: None }));
    store.apply_recorded(&Edit { description: String::new(), changes: vec![erased] }).unwrap();
    let mut told = assignment("Lab report", date(2030, 4, 9));
    told.record.project_id = project.id;
    told.says = &["title", "due", "project_id"];
    fetched.tasks = vec![told];
    for second in [2, 3] {
        store.take_in(&fetched, at(second)).unwrap();
        assert!(!store.snapshot().0.projects.contains_key(&project.id));
        assert_eq!(only_task(&mut store).project_id, ProjectId::INBOX);
    }
}

/// Which of the two is kept as they meet is the merge's to choose, and not always the later.
#[test]
fn two_devices_that_fetched_it_at_different_times_have_it_as_it_now_is_once_either_fetches_again() {
    for _ in 0..12 {
        let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
        let version = |title: &str, hour: i8, held: bool| {
            let mut told = repeating(title);
            told.record.start_time = time(hour, 0, 0, 0);
            if held {
                told.days.insert(date(2030, 4, 3), ExceptionAction::Cancelled);
            }
            met(told)
        };
        a.take_in(&version("Standup", 9, true), at(0)).unwrap();
        sync(&mut a, &mut b);
        a.take_in(&version("Standup, moved", 10, true), at(60)).unwrap();
        b.take_in(&version("Standup, once more", 9, false), at(120)).unwrap();
        sync(&mut a, &mut b);
        let now = version("Standup, once more", 9, false);
        a.take_in(&now, at(180)).unwrap();
        sync(&mut a, &mut b);
        for store in [&mut a, &mut b] {
            let block = only_block(store);
            assert_eq!((block.title.as_str(), block.start_time), ("Standup, once more", time(9, 0, 0, 0)));
            assert_eq!(the_day(store, date(2030, 4, 3)), None);
            assert!(store.take_in(&now, at(240)).unwrap().is_empty());
        }
    }
}

#[test]
fn what_leaves_its_source_goes_to_the_trash_and_comes_back_with_it_but_what_the_person_deleted_does_not() {
    let mut store = Store::open_in_memory().unwrap();
    let nothing = Fetched { whole: Some(date(2030, 4, 1)..=date(2030, 6, 1)), ..from(false) };
    store.take_in(&assigned("Lab report", date(2030, 4, 9)), at(0)).unwrap();
    let before = Fetched { whole: Some(date(2030, 5, 1)..=date(2030, 6, 1)), ..from(false) };
    assert!(store.take_in(&before, at(30)).unwrap().is_empty(), "it was not asked about those days");
    let other = Fetched { source: Source { id: "other".to_owned(), ..nothing.source.clone() }, ..nothing.clone() };
    assert!(store.take_in(&other, at(30)).unwrap().is_empty(), "nor is it another feed's to take away");
    store.take_in(&nothing, at(60)).unwrap();
    assert!(only_task(&mut store).is_deleted());
    store.take_in(&assigned("Lab report", date(2030, 4, 12)), at(90)).unwrap();
    let back = only_task(&mut store);
    assert!(!back.is_deleted() && back.due.unwrap().date == date(2030, 4, 12));

    let trashed = trash_task(&store.snapshot().0, back.id).unwrap();
    store.apply_recorded(&trashed).unwrap();
    store.take_in(&assigned("Lab report 2", date(2030, 4, 13)), at(120)).unwrap();
    assert!(only_task(&mut store).is_deleted());
    // Nor what was deleted from the trash, whether or not the history went with it.
    for for_good in [false, true] {
        let mut store = Store::open_in_memory().unwrap();
        store.take_in(&assigned("Lab report", date(2030, 4, 9)), at(0)).unwrap();
        let trashed = trash_task(&store.snapshot().0, back.id).unwrap();
        store.apply_recorded(&trashed).unwrap();
        let purge = purge_task(&store.snapshot().0, back.id).unwrap();
        if for_good {
            store.erase(Documents::erased_by(&purge)).unwrap();
        } else {
            store.apply_recorded(&purge).unwrap();
        }
        assert!(store.take_in(&assigned("Lab report", date(2030, 4, 9)), at(60)).unwrap().is_empty());
        assert!(store.snapshot().0.tasks.is_empty());
    }
}

/// Something of this device's own erased for good, so that the history begins again.
fn begin_again(store: &mut Store) {
    let own = Task::new(ProjectId::INBOX, "secret", OrderKey::middle());
    store.apply_recorded(&lumenna_core::edit::create_task(own.clone())).unwrap();
    let purge = purge_task(&store.snapshot().0, own.id).unwrap();
    store.erase(Documents::erased_by(&purge)).unwrap();
}

fn purge(store: &mut Store) {
    let snapshot = store.snapshot().0;
    let task = external::task_id(ExternalProvider::IcsUrl, "event-assignment-7");
    store.apply_recorded(&trash_task(&snapshot, task).unwrap()).unwrap();
    let purge = purge_task(&store.snapshot().0, task).unwrap();
    store.apply_recorded(&purge).unwrap();
}

#[test]
fn what_the_person_deleted_stays_deleted_whenever_the_history_begins_again() {
    let fetched = assigned("Lab report", date(2030, 4, 9));
    for before in [false, true] {
        let mut store = Store::open_in_memory().unwrap();
        store.take_in(&fetched, at(0)).unwrap();
        if before {
            begin_again(&mut store);
        }
        purge(&mut store);
        if !before {
            begin_again(&mut store);
        }
        assert!(store.take_in(&fetched, at(60)).unwrap().is_empty(), "the history begun again before it: {before}");
        begin_again(&mut store);
        assert!(store.take_in(&fetched, at(60)).unwrap().is_empty(), "and once more");
    }
    // By another device, which never had it.
    let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
    a.take_in(&fetched, at(0)).unwrap();
    purge(&mut a);
    begin_again(&mut b);
    sync_through(&mut a, &mut b);
    for store in [&mut a, &mut b] {
        assert!(store.take_in(&fetched, at(60)).unwrap().is_empty());
    }
}

#[test]
fn a_meeting_two_devices_each_follow_into_another_year_and_back_is_one() {
    let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
    let moves = [date(2030, 12, 30), date(2031, 1, 2), date(2030, 12, 31), date(2031, 1, 3)];
    for (n, day) in moves.into_iter().enumerate() {
        for store in [&mut a, &mut b] {
            store.take_in(&met(meeting("Review", day, "Agenda to follow.")), at(i64::try_from(n).unwrap())).unwrap();
        }
        // What the person sets on each goes with it.
        let mins = u32::try_from(n).unwrap() + 5;
        let block = only_block(&mut a);
        a.apply_recorded(&update_series(block.clone(), BlockSeries { travel_mins: Some(mins), ..block })).unwrap();
        let block = only_block(&mut b);
        b.apply_recorded(&update_series(block.clone(), BlockSeries { color: Some(format!("c{n}")), ..block })).unwrap();
        sync(&mut a, &mut b);
        for store in [&mut a, &mut b] {
            let block = only_block(store);
            assert_eq!((block.start_date, block.travel_mins, block.color), (day, Some(mins), Some(format!("c{n}"))));
        }
    }
}

#[test]
fn notes_a_source_changes_are_not_said_twice_by_two_devices_that_each_fetch_them() {
    let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
    let day = date(2030, 4, 2);
    a.take_in(&met(meeting("Review", day, "Agenda to follow.")), at(0)).unwrap();
    sync(&mut a, &mut b);
    for store in [&mut a, &mut b] {
        store.take_in(&met(meeting("Review", day, "Budget, then hiring.")), at(60)).unwrap();
    }
    sync(&mut a, &mut b);
    assert_eq!(only_block(&mut a).notes, "Budget, then hiring.");
    assert_eq!(only_block(&mut b).notes, "Budget, then hiring.");
}

#[test]
fn a_new_task_goes_to_its_project_made_with_it_and_to_the_inbox_once_that_is_gone() {
    let mut store = Store::open_in_memory().unwrap();
    let course = Project { id: external::project_id(ExternalProvider::IcsUrl, "BIOS 101"), ..Project::new("BIOS 101", OrderKey::middle()) };
    let with = |n: usize| {
        let mut told = assignment(&format!("Lab {n}"), date(2030, 4, 9));
        told.external_id = format!("event-assignment-{n}");
        told.record.project_id = course.id;
        Fetched { projects: vec![course.clone()], tasks: vec![told], ..from(false) }
    };
    store.take_in(&with(1), at(0)).unwrap();
    assert_eq!(only_task(&mut store).project_id, course.id);
    let gone = lumenna_core::edit::trash_project(&store.snapshot().0, course.id, lumenna_core::edit::ProjectDeletion::MoveTasksToInbox).unwrap();
    store.apply_recorded(&gone).unwrap();
    store.take_in(&with(2), at(60)).unwrap();
    assert!(store.snapshot().0.tasks.values().all(|task| task.project_id == ProjectId::INBOX));
}

#[test]
fn notes_the_person_cleared_stay_cleared_when_the_history_begins_again_elsewhere() {
    for fetched_there in [false, true] {
        let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
        sync(&mut a, &mut b);
        b.take_in(&assigned("Lab report", date(2030, 4, 9)), at(0)).unwrap();
        edit(&mut b, |task| task.notes.clear());
        begin_again(&mut a);
        if fetched_there {
            a.take_in(&assigned("Lab report", date(2030, 4, 9)), at(5)).unwrap();
        }
        sync_through(&mut a, &mut b);
        for store in [&mut a, &mut b] {
            assert_eq!(only_task(store).notes, "", "fetched there too: {fetched_there}");
        }
    }
}

#[test]
fn notes_added_to_one_that_came_with_none_are_kept_beside_another_devices_in_a_newer_history() {
    let bare = |title: &str| {
        let mut told = assignment(title, date(2030, 4, 9));
        told.record.notes.clear();
        Fetched { tasks: vec![told], ..from(false) }
    };
    let [mut a, mut b, mut c] = [(); 3].map(|()| Store::open_in_memory().unwrap());
    sync(&mut a, &mut b);
    sync(&mut a, &mut c);
    a.take_in(&bare("Lab report"), at(0)).unwrap();
    edit(&mut a, |task| task.notes = "x".to_owned());
    // Both go over to it before either has the other's.
    begin_again(&mut c);
    sync_through(&mut b, &mut c);
    b.take_in(&bare("Lab report"), at(5)).unwrap();
    edit(&mut b, |task| task.notes = "Call Kim".to_owned());
    sync(&mut a, &mut c);
    sync_through(&mut a, &mut b);
    for store in [&mut a, &mut b] {
        let notes = only_task(store).notes;
        assert!(notes.contains('x') && notes.contains("Call Kim"), "{notes:?}");
    }
}

/// [`only_block`]'s notes, with `more` after them.
fn note_block(store: &mut Store, more: &str) {
    let block = only_block(store);
    let notes = format!("{}{more}", block.notes);
    store.apply_recorded(&update_series(block.clone(), BlockSeries { notes, ..block })).unwrap();
}

#[test]
fn notes_two_devices_add_to_a_block_each_followed_into_another_year_are_both_kept() {
    for _ in 0..8 {
        let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
        let told = |day| Fetched { blocks: vec![meeting("Review", day, "Agenda to follow.")], ..from(false) };
        a.take_in(&told(date(2030, 12, 30)), at(0)).unwrap();
        sync(&mut a, &mut b);
        for store in [&mut a, &mut b] {
            store.take_in(&told(date(2031, 1, 2)), at(60)).unwrap();
        }
        note_block(&mut a, " Bring slides.");
        note_block(&mut b, " Ask Sam.");
        sync(&mut a, &mut b);
        for store in [&mut a, &mut b] {
            let notes = only_block(store).notes;
            assert!(notes.contains("Bring slides.") && notes.contains("Ask Sam."), "{notes:?}");
            assert_eq!(notes.matches("Agenda").count(), 1, "{notes:?}");
        }
    }
}

#[test]
fn notes_the_person_gave_a_block_two_devices_each_follow_into_another_year_are_there_once() {
    for _ in 0..8 {
        let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
        let told = |day| Fetched { blocks: vec![meeting("Review", day, "")], ..from(false) };
        a.take_in(&told(date(2030, 12, 31)), at(0)).unwrap();
        note_block(&mut a, "Bring slides");
        sync(&mut a, &mut b);
        for store in [&mut a, &mut b] {
            store.take_in(&told(date(2031, 1, 2)), at(60)).unwrap();
        }
        sync(&mut a, &mut b);
        for store in [&mut a, &mut b] {
            assert_eq!(only_block(store).notes, "Bring slides");
        }
    }
}

/// Follows the calendar `name` and takes in its `blocks`, as the person adds one.
fn follow(store: &mut Store, name: &str, blocks: &[Told<BlockSeries>], second: i64) -> Source {
    let calendar = Calendar {
        id: external::calendar_id("ics", name),
        provider: ExternalProvider::IcsUrl,
        name: name.to_owned(),
        zone: None,
        color: None,
        hidden: false,
        sets: BTreeSet::new(),
        deleted_at: None,
    };
    let source = calendars::source(&calendar);
    let first = calendars::follow(&store.snapshot().0, calendar.clone());
    let fetched = Fetched { blocks: blocks.to_vec(), ..of(&source) };
    let next = [move |_: &lumenna_core::Snapshot| fetched];
    store.take_in_recorded(&first, next, at(second), |snapshot, _| calendars::added(snapshot, &[calendar.id].into(), &BTreeSet::new(), at(second))).unwrap();
    source
}

/// What `source` says, with nothing in it yet, and of every day there is.
fn of(source: &Source) -> Fetched {
    Fetched { source: source.clone(), whole: Some(date(2030, 1, 1)..=date(2032, 1, 1)), ..from(true) }
}

/// The blocks not in the trash.
fn there(store: &mut Store) -> Vec<String> {
    store.load_all_years().unwrap();
    let mut titles: Vec<String> = store.snapshot().0.series.into_values().filter(|b| b.deleted_at.is_none()).map(|b| b.title).collect();
    titles.sort();
    titles
}

fn followed(store: &mut Store) -> usize {
    calendars::followed(&store.snapshot().0).len()
}

#[test]
fn a_calendar_erased_for_good_and_followed_anew_stays_with_all_it_has_whenever_the_history_begins_again() {
    let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
    let party = Told { external_id: "party@example.com".to_owned(), ..meeting("Party", date(2030, 4, 5), "") };
    let blocks = [meeting("Review", date(2030, 4, 2), ""), party.clone()];
    let source = follow(&mut a, "Work", &blocks, 0);
    sync(&mut a, &mut b);
    let snapshot = a.snapshot().0;
    a.apply_recorded(&calendars::remove(&snapshot, source.id.parse().unwrap(), at(10)).unwrap()).unwrap();
    let everything = purge_everything(&a.snapshot().0).unwrap();
    a.erase_all(everything).unwrap();
    assert!(a.snapshot().0.series.is_empty() && a.snapshot().0.calendars.is_empty());

    follow(&mut a, "Work", &blocks, 20);
    assert_eq!((there(&mut a), followed(&mut a)), (vec!["Party".to_owned(), "Review".to_owned()], 1));
    begin_again(&mut a);
    assert_eq!((there(&mut a).len(), followed(&mut a)), (2, 1));
    // One of them the person erases stays erased, though its calendar has it.
    let review = a.snapshot().0.series.into_values().find(|block| block.title == "Review").unwrap();
    a.apply_recorded(&update_series(review.clone(), BlockSeries { deleted_at: Some(at(30)), ..review })).unwrap();
    let everything = purge_everything(&a.snapshot().0).unwrap();
    a.erase_all(everything).unwrap();
    a.take_in(&Fetched { blocks: blocks.to_vec(), ..of(&source) }, at(40)).unwrap();
    assert_eq!((there(&mut a), followed(&mut a)), (vec!["Party".to_owned()], 1));

    // Another device, which erased something of its own before it heard, has the calendar too.
    begin_again(&mut b);
    sync_through(&mut a, &mut b);
    for store in [&mut a, &mut b] {
        assert_eq!((there(store), followed(store)), (vec!["Party".to_owned()], 1));
    }
}

/// Erases the calendar `id` for good, with all else deleted.
fn erase_calendar(store: &mut Store, id: &str, second: i64) {
    let snapshot = store.snapshot().0;
    store.apply_recorded(&calendars::remove(&snapshot, id.parse().unwrap(), at(second)).unwrap()).unwrap();
    let everything = purge_everything(&store.snapshot().0).unwrap();
    store.erase_all(everything).unwrap();
}

#[test]
fn a_calendar_erased_a_second_time_stays_erased_whichever_devices_history_is_the_newer() {
    for erased_last in [false, true] {
        let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
        let blocks = [meeting("Review", date(2030, 4, 2), "")];
        let source = follow(&mut a, "Work", &blocks, 0);
        erase_calendar(&mut a, &source.id, 10);
        follow(&mut a, "Work", &blocks, 20);
        sync_through(&mut a, &mut b);
        assert_eq!((there(&mut b).len(), followed(&mut b)), (1, 1));
        // Erased again on one, while the other erases something of its own.
        if erased_last {
            begin_again(&mut b);
            erase_calendar(&mut a, &source.id, 30);
        } else {
            erase_calendar(&mut a, &source.id, 30);
            begin_again(&mut b);
        }
        sync_through(&mut a, &mut b);
        for store in [&mut a, &mut b] {
            assert_eq!((there(store).len(), followed(store)), (0, 0), "erased last: {erased_last}");
        }
    }
}

#[test]
fn a_calendar_followed_anew_or_erased_again_is_so_on_a_device_that_heard_of_neither() {
    for erased_again in [false, true] {
        let mut stores = [(); 4].map(|()| Store::open_in_memory().unwrap());
        let [a, b, c, d] = &mut stores;
        let off = BTreeMap::from([(date(2030, 4, 2), ExceptionAction::Cancelled)]);
        let blocks = [Told { days: off, ..meeting("Review", date(2030, 4, 2), "") }];
        let source = follow(a, "Work", &blocks, 0);
        erase_calendar(a, &source.id, 10);
        sync_through(a, b);
        follow(a, "Work", &blocks, 20);
        sync_through(a, c);
        sync_through(a, d);
        if erased_again {
            erase_calendar(a, &source.id, 30);
        }
        // Its history is the newest, and has the calendar erased once.
        begin_again(b);
        sync_through(a, b);
        sync_through(b, c);
        // Two that have it go over to the one history apart.
        sync_through(a, d);
        sync_through(c, d);
        sync_through(b, d);
        sync_through(a, d);
        let has = usize::from(!erased_again);
        for store in [a, b, c, d] {
            let days = store.snapshot().0.exceptions.len();
            assert_eq!((there(store).len(), followed(store), days), (has, has, has), "erased again: {erased_again}");
        }
    }
}

#[test]
fn a_calendar_erased_twice_and_followed_a_third_time_stays_though_another_device_heard_of_one_erasure() {
    let mut stores = [(); 3].map(|()| Store::open_in_memory().unwrap());
    let [a, b, c] = &mut stores;
    let blocks = [meeting("Review", date(2030, 4, 2), "")];
    let source = follow(a, "Work", &blocks, 0);
    erase_calendar(a, &source.id, 10);
    sync_through(a, b);
    follow(a, "Work", &blocks, 20);
    erase_calendar(a, &source.id, 30);
    sync_through(a, c);
    follow(a, "Work", &blocks, 40);
    // Its history is the newest, and has the calendar erased once.
    begin_again(b);
    sync_through(a, b);
    sync_through(a, c);
    sync_through(b, c);
    for store in [a, b, c] {
        assert_eq!((there(store).len(), followed(store)), (1, 1));
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: ProptestConfig::default().cases.min(4096) / 16, ..ProptestConfig::default() })]

    /// Each step is a device's: following the calendar or erasing it, whichever it can, once it has heard
    /// of the last time either was done; erasing something else; or syncing with another.
    #[test]
    fn a_calendar_is_followed_or_erased_everywhere_as_was_done_last(steps in prop::collection::vec((0..4_usize, 0..4_usize, 0..6_u8), 1..24)) {
        let mut stores = [(); 4].map(|()| Store::open_in_memory().unwrap());
        let blocks = [meeting("Review", date(2030, 4, 2), "")];
        let id = external::calendar_id("ics", "Work").to_string();
        // How many of the times each has heard of.
        let (mut heard, mut done) = ([0; 4], 0);
        for (second, (of, with, what)) in (0..).zip(steps) {
            match what {
                0 | 1 if heard[of] == done => {
                    if done % 2 == 0 { drop(follow(&mut stores[of], "Work", &blocks, second)) } else { erase_calendar(&mut stores[of], &id, second) }
                    done += 1;
                    heard[of] = done;
                }
                2 => begin_again(&mut stores[of]),
                _ if of != with => {
                    let [a, b] = stores.get_disjoint_mut([of, with]).unwrap();
                    sync_through(a, b);
                    let both = heard[of].max(heard[with]);
                    (heard[of], heard[with]) = (both, both);
                }
                _ => {}
            }
            let has = heard[of] % 2;
            prop_assert_eq!((there(&mut stores[of]).len(), followed(&mut stores[of])), (has, has), "step {}, device {}", second, of);
        }
    }
}

#[test]
fn undoing_the_adding_of_a_calendar_takes_what_it_has_said_of_a_meeting_since_and_leaves_one_another_has() {
    // Another calendar says it has it too, or its own says something new of it, before the undo.
    for another in [false, true] {
        let mut store = Store::open_in_memory().unwrap();
        let theirs = follow(&mut store, "Colleague", &[], 0);
        let work = follow(&mut store, "Work", &[meeting("Review", date(2030, 4, 2), "")], 10);
        let title = if another { "Review" } else { "Review of the year" };
        let fetched = Fetched { blocks: vec![meeting(title, date(2030, 4, 2), "")], ..of(if another { &theirs } else { &work }) };
        assert!(!store.take_in(&fetched, at(20)).unwrap().is_empty());
        let undone = store.undo().unwrap();
        assert_eq!(there(&mut store).len(), usize::from(another), "{undone:?}");
        assert!(!format!("{undone:?}").contains("external,"), "{undone:?}");
        // Followed again, it is there whichever it was.
        follow(&mut store, "Work", &[meeting(title, date(2030, 4, 2), "")], 30);
        assert_eq!(there(&mut store), [title]);
    }
}

#[test]
fn a_meeting_opened_from_a_file_is_the_persons_once_its_calendar_goes() {
    let mut store = Store::open_in_memory().unwrap();
    let work = follow(&mut store, "Work", &[meeting("Review", date(2030, 4, 2), "")], 0);
    let file = Source { id: "file".to_owned(), read_only: false, ..work.clone() };
    store.take_in(&Fetched { source: file, blocks: vec![meeting("Review", date(2030, 4, 2), "")], ..from(false) }, at(10)).unwrap();
    let snapshot = store.snapshot().0;
    store.apply_recorded(&calendars::remove(&snapshot, work.id.parse().unwrap(), at(20)).unwrap()).unwrap();
    let block = only_block(&mut store);
    store.apply_recorded(&update_series(block.clone(), BlockSeries { title: "Review, moved".to_owned(), ..block })).unwrap();
    assert_eq!(there(&mut store), ["Review, moved"]);
}

#[test]
fn notes_a_source_only_read_gave_are_edited_apart_once_they_are_the_persons() {
    let told = |read_only| Fetched { blocks: vec![meeting("Review", date(2030, 4, 2), "Agenda to follow.")], ..from(read_only) };
    // With the history begun again elsewhere meanwhile, or not; and once more after its source had
    // them back.
    for (again, twice) in [(false, false), (false, true), (true, false), (true, true)] {
        for _ in 0..6 {
            let [mut a, mut b, mut c, mut d] = [(); 4].map(|()| Store::open_in_memory().unwrap());
            a.take_in(&told(!twice), at(0)).unwrap();
            a.take_in(&told(true), at(30)).unwrap();
            for other in [&mut b, &mut c, &mut d] {
                sync(&mut a, other);
            }
            if again {
                begin_again(&mut c);
                sync_through(&mut c, &mut d);
            }
            a.take_in(&told(false), at(60)).unwrap();
            sync(&mut a, &mut b);
            note_block(&mut a, " Bring slides.");
            note_block(&mut b, " Ask Sam.");
            // Each goes over to it before either has the other's.
            sync(&mut a, &mut c);
            sync(&mut b, &mut d);
            sync_through(&mut a, &mut b);
            for store in [&mut a, &mut b] {
                let notes = only_block(store).notes;
                assert!(notes.contains("Bring slides.") && notes.contains("Ask Sam."), "{notes:?} {again} {twice}");
                assert_eq!(notes.matches("Agenda").count(), 1, "{notes:?} {again} {twice}");
            }
        }
    }
}

#[test]
fn another_profiles_backups_are_its_own_though_both_follow_one_calendar() {
    let folder = tempfile::tempdir().unwrap();
    let policy = lumenna_store::backup::Policy { directory: folder.path().to_path_buf(), shared: true, keep: 5, every: None };
    let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
    for (n, store) in [&mut a, &mut b].into_iter().enumerate() {
        store.take_in(&assigned("Lab report", date(2030, 4, 9)), at(0)).unwrap();
        store.back_up_to(&policy, at(100 * i64::try_from(n).unwrap())).unwrap();
    }
    assert_eq!(a.backups(&policy).unwrap().len(), 1);
    assert_eq!(b.backups(&policy).unwrap().len(), 1);
    a.remove_backups(&policy).unwrap();
    assert_eq!(b.backups(&policy).unwrap().len(), 1);
}

#[test]
fn a_fetch_is_compared_with_what_another_process_has_done_meanwhile() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("lumenna.db");
    let (mut app, mut fetching) = (Store::open(&file).unwrap(), Store::open(&file).unwrap());
    app.take_in(&assigned("Lab report", date(2030, 4, 9)), at(0)).unwrap();
    purge(&mut app);
    assert!(fetching.take_in(&assigned("Lab report", date(2030, 4, 9)), at(60)).unwrap().is_empty());
}

#[derive(Debug, Clone)]
enum Act {
    Fetch(usize, usize),
    Priority(usize, u8),
    Note(usize, char),
    Trash(usize),
    Erase(usize),
    Sync(usize, usize),
}

fn act() -> impl Strategy<Value = Act> {
    let device = 0..3_usize;
    prop_oneof![
        4 => (device.clone(), 0..4_usize).prop_map(|(d, v)| Act::Fetch(d, v)),
        2 => (device.clone(), 1..5_u8).prop_map(|(d, p)| Act::Priority(d, p)),
        3 => (device.clone(), proptest::char::range('a', 'z')).prop_map(|(d, c)| Act::Note(d, c)),
        1 => device.clone().prop_map(Act::Trash),
        1 => device.clone().prop_map(Act::Erase),
        4 => (device.clone(), device).prop_map(|(a, b)| Act::Sync(a, b)),
    ]
}

/// The feed at each of its versions: an assignment, renamed, moved, and beside a meeting.
fn version(n: usize) -> Fetched {
    let title = ["Lab report", "Lab report 3", "Lab report 3", "Lab 3"][n];
    let day = [date(2030, 12, 30), date(2030, 12, 30), date(2031, 1, 2), date(2031, 1, 2)][n];
    Fetched { tasks: vec![assignment(title, day)], blocks: vec![meeting(title, day, title)], ..from(true) }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    /// Whatever order devices fetch, edit, erase something else and sync in, they end alike, with one
    /// of each thing, and no note a person put in it is lost.
    #[test]
    fn devices_fetching_editing_and_syncing_apart_agree_and_have_one_of_each(acts in proptest::collection::vec(act(), 1..24)) {
        let mut stores: Vec<Store> = (0..3).map(|_| Store::open_in_memory().unwrap()).collect();
        let task = external::task_id(ExternalProvider::IcsUrl, "event-assignment-7");
        let mut noted: Vec<String> = Vec::new();
        // The erasures each device has heard of, and whether any was made without hearing of another:
        // which change to a record both had then stands is not promised (`tests/erasure.rs`).
        let mut heard = vec![BTreeSet::new(); 3];
        let (mut erased, mut apart) = (0, false);
        for (step, act) in acts.into_iter().enumerate() {
            let now = at(i64::try_from(step).unwrap());
            match act {
                Act::Fetch(d, v) => { stores[d].take_in(&version(v), now).unwrap(); }
                Act::Priority(d, p) => {
                    if let Some(held) = stores[d].snapshot().0.tasks.get(&task).cloned() {
                        let after = Task { priority: Priority::from_u8(p), ..held.clone() };
                        stores[d].apply_recorded(&update_task(held, after)).unwrap();
                    }
                }
                Act::Note(d, c) => {
                    if let Some(held) = stores[d].snapshot().0.tasks.get(&task).cloned() {
                        let word = format!("{c}{step}");
                        let after = Task { notes: format!("{} {word}", held.notes), ..held.clone() };
                        stores[d].apply_recorded(&update_task(held, after)).unwrap();
                        noted.push(word);
                    }
                }
                Act::Trash(d) => {
                    let snapshot = stores[d].snapshot().0;
                    if snapshot.tasks.contains_key(&task) {
                        stores[d].apply_recorded(&trash_task(&snapshot, task).unwrap()).unwrap();
                    }
                }
                Act::Erase(d) => {
                    begin_again(&mut stores[d]);
                    apart |= heard[d].len() < erased;
                    heard[d].insert(erased);
                    erased += 1;
                }
                Act::Sync(a, b) if a != b => {
                    let [first, second] = stores.get_disjoint_mut([a, b]).unwrap();
                    sync_through(first, second);
                    let both: BTreeSet<usize> = heard[a].union(&heard[b]).copied().collect();
                    heard[a].clone_from(&both);
                    heard[b] = both;
                }
                Act::Sync(..) => {}
            }
        }
        for _ in 0..3 {
            for (a, b) in [(0, 1), (1, 2), (0, 2)] {
                let [first, second] = stores.get_disjoint_mut([a, b]).unwrap();
                sync(first, second);
            }
        }
        // Then each hears the same last word from the feed.
        for store in &mut stores {
            store.take_in(&version(3), at(1000)).unwrap();
        }
        for _ in 0..2 {
            for (a, b) in [(0, 1), (1, 2), (0, 2)] {
                let [first, second] = stores.get_disjoint_mut([a, b]).unwrap();
                sync(first, second);
            }
        }
        let shown: Vec<_> = stores.iter_mut().map(|store| {
            store.load_all_years().unwrap();
            let snapshot = store.snapshot().0;
            (snapshot.tasks.get(&task).cloned(), snapshot.series.clone())
        }).collect();
        prop_assert_eq!(&shown[0], &shown[1]);
        prop_assert_eq!(&shown[0], &shown[2]);
        let (held, blocks) = &shown[0];
        prop_assert_eq!(blocks.len(), 1);
        let block = blocks.values().next().unwrap();
        prop_assert_eq!((block.title.as_str(), block.notes.as_str(), block.start_date), ("Lab 3", "Lab 3", date(2031, 1, 2)));
        let held = held.as_ref().unwrap();
        if !held.is_deleted() {
            prop_assert_eq!((held.title.as_str(), held.due.as_ref().unwrap().date), ("Lab 3", date(2031, 1, 2)));
        }
        for word in &noted {
            prop_assert!(apart || held.notes.contains(word.as_str()), "{} is not in {:?}", word, held.notes);
        }
        prop_assert!(erased > 0 || held.notes.matches("calculator").count() == 1, "{:?}", held.notes);
    }
}

/// What an import of a file makes of a label, a task under it and its completion, each named from
/// what the file calls it.
fn imported() -> lumenna_store::export::Imported {
    use lumenna_core::model::{Label, TaskCompletion};
    let mut label = Label::new("errand", OrderKey::middle());
    label.id = lumenna_core::LabelId::from_uuid(external::file_id("label", "names", "errand"));
    let mut task = Task { notes: "Two pints.".to_owned(), ..Task::new(ProjectId::INBOX, "Buy milk", OrderKey::middle()) };
    task.id = lumenna_core::TaskId::from_uuid(external::file_id("task", "todotxt", "Buy milk"));
    task.labels.insert(label.id);
    task.created_at = at(0);
    let mut done = TaskCompletion::new(task.id, None);
    done.id = lumenna_core::CompletionId::from_uuid(external::file_id("completion", "todotxt", "Buy milk"));
    done.completed_at = at(1);
    let mut imported = lumenna_store::export::Imported::default();
    imported.labels.push(label);
    imported.tasks.push(task);
    imported.completions.push(done);
    imported
}

#[test]
fn a_file_imported_on_two_devices_apart_is_one_of_everything_and_what_each_did_since_stands() {
    let (mut one, mut two) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
    one.import(&imported(), "Imported a file").unwrap();
    two.import(&imported(), "Imported a file").unwrap();
    let label = one.snapshot().0.labels.into_values().next().unwrap();
    let renamed = lumenna_core::model::Label { name: "shops".to_owned(), ..label.clone() };
    one.apply_recorded(&Edit { description: "Renamed".to_owned(), changes: vec![Change::Label(Box::new(Transition { before: Some(label), after: Some(renamed) }))] }).unwrap();
    let task = only_task(&mut two);
    two.apply_recorded(&update_task(task.clone(), Task { notes: "Two pints. Oat.".to_owned(), ..task })).unwrap();
    sync(&mut one, &mut two);
    for store in [&mut one, &mut two] {
        assert_eq!(only_task(store).notes, "Two pints. Oat.");
        let (snapshot, _) = store.snapshot();
        assert_eq!(snapshot.labels.into_values().map(|label| label.name).collect::<Vec<_>>(), ["shops"]);
        assert_eq!(snapshot.completions.len(), 1);
    }
}

#[test]
fn an_import_undone_can_be_made_again() {
    let mut store = Store::open_in_memory().unwrap();
    store.import(&imported(), "Imported a file").unwrap();
    store.undo().unwrap();
    assert!(store.snapshot().0.tasks.is_empty());
    store.import(&imported(), "Imported a file").unwrap();
    assert_eq!(only_task(&mut store).notes, "Two pints.");
    store.undo().unwrap();
    store.redo().unwrap();
    assert_eq!(only_task(&mut store).notes, "Two pints.");
}

/// Every change of `stores`, each by the start of its hash.
fn changes_of(stores: impl IntoIterator<Item = Store>) -> BTreeSet<String> {
    let mut hashes = BTreeSet::new();
    for mut store in stores {
        store.load_all_years().unwrap();
        for name in store.sync_documents().unwrap() {
            for bytes in store.changes_since(&name, &[]).unwrap() {
                hashes.insert(automerge::Change::from_bytes(bytes).unwrap().hash().to_string()[..16].to_owned());
            }
        }
    }
    hashes
}

/// A device that is told of things from elsewhere, again after they moved and after another
/// device was told otherwise.
fn told_things() -> BTreeSet<String> {
    let mut moved = Store::open_in_memory().unwrap();
    moved.take_in(&assigned("Lab report", date(2030, 4, 9)), at(0)).unwrap();
    moved.take_in(&assigned("Lab report, moved", date(2030, 4, 16)), at(10)).unwrap();
    moved.take_in(&met(meeting("Standup", date(2030, 4, 1), "Bring slides")), at(20)).unwrap();
    moved.take_in(&met(meeting("Standup now", date(2031, 4, 1), "Bring slides and notes")), at(30)).unwrap();
    let mut daily = Store::open_in_memory().unwrap();
    daily.take_in(&met(repeating("Daily")), at(0)).unwrap();
    daily.take_in(&met(repeating("Daily, renamed")), at(5)).unwrap();
    let (mut one, mut other) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
    one.take_in(&assigned("One", date(2030, 4, 9)), at(0)).unwrap();
    other.take_in(&assigned("One", date(2030, 4, 9)), at(0)).unwrap();
    one.take_in(&assigned("Two", date(2030, 4, 10)), at(1)).unwrap();
    other.take_in(&assigned("Three", date(2030, 4, 11)), at(2)).unwrap();
    sync_through(&mut one, &mut other);
    one.take_in(&assigned("Four", date(2030, 4, 12)), at(3)).unwrap();
    sync_through(&mut one, &mut other);
    changes_of([moved, daily, one])
}

#[test]
fn the_changes_two_devices_make_the_same_are_the_bytes_they_always_were() {
    // Devices of different builds sync for good: one that wrote any of these otherwise would make a
    // second record of what the other has. A newer Automerge must change none.
    let alike: Vec<String> = told_things().intersection(&told_things()).cloned().collect();
    assert_eq!(
        alike,
        [
            "2844e65a0f6dcac4",
            "2dc4fa70ef6d3a32",
            "795f6fcf544da422",
            "822d22ab40659a77",
            "a232c6d899835d9b",
            "a5e5d145acd72bd3",
            "be4c7eea6d7274d3",
            "be895c882150152d",
            "d577619238bfd0bd",
            "f4b89238f1a12da8",
            "f9f75e8c3578d449",
        ]
    );
}

/// A block a file told of, which the person may change, with what the file says of it.
fn from_file(notes: &str, day: Date) -> Fetched {
    Fetched { blocks: vec![meeting("Review", day, notes)], ..from(false) }
}

#[test]
fn notes_a_file_changes_are_there_once_on_two_devices_that_each_opened_it_beside_what_each_had_added() {
    let first = "Room 4.\nBudget, then hiring.\nBring your laptop.";
    let then = "Room 7, upstairs.\nBudget, then hiring.\nDial in if you are away.";
    // In its year or moved to the next, where its notes begin again.
    for day in [date(2030, 4, 2), date(2031, 1, 7)] {
        for _ in 0..8 {
            let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
            a.take_in(&from_file(first, date(2030, 4, 2)), at(0)).unwrap();
            sync(&mut a, &mut b);
            note_block(&mut a, " Mine: slides.");
            note_block(&mut b, " Yours: tea.");
            for store in [&mut a, &mut b] {
                store.take_in(&from_file(then, day), at(60)).unwrap();
            }
            assert!(only_block(&mut a).notes.contains("Mine: slides."), "an update takes nothing of the person's: {:?}", only_block(&mut a).notes);
            sync(&mut a, &mut b);
            for store in [&mut a, &mut b] {
                let notes = only_block(store).notes;
                let mut said: Vec<&str> = notes.split_whitespace().collect();
                let mut all: Vec<&str> = then.split_whitespace().chain("Mine: slides. Yours: tea.".split_whitespace()).collect();
                said.sort_unstable();
                all.sort_unstable();
                assert_eq!(said, all, "{notes:?}");
            }
        }
    }
}

/// What a file says of its event's notes, at each of its versions.
const VERSIONS: [&str; 5] =
    ["Room 4. Budget, then hiring.", "Room 7. Budget, then hiring. Dial in.", "Budget only. Room 7.", "", "Hiring, then budget. Room 4. Dial in."];

fn words(notes: &str) -> Vec<&str> {
    let mut words: Vec<&str> = notes.split_whitespace().collect();
    words.sort_unstable();
    words
}

#[derive(Debug, Clone)]
enum Filed {
    /// A device opens the file as it now is.
    Open(usize),
    /// The file changes, whether each device has opened it since it last did or not.
    Change,
    Note(usize),
    /// The person takes out one of the words there, whoever's it is.
    Cut(usize, prop::sample::Index),
    Undo(usize),
    Sync(usize, usize),
}

fn filed() -> impl Strategy<Value = Filed> {
    let device = 0..3_usize;
    prop_oneof![
        4 => device.clone().prop_map(Filed::Open),
        2 => Just(Filed::Change),
        3 => device.clone().prop_map(Filed::Note),
        1 => (device.clone(), any::<prop::sample::Index>()).prop_map(|(d, word)| Filed::Cut(d, word)),
        1 => device.clone().prop_map(Filed::Undo),
        3 => (device.clone(), device).prop_map(|(a, b)| Filed::Sync(a, b)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    /// Whichever versions of a file each device opens, whether it missed some or not, once all have the newest
    /// its notes are said once, with every note a person added to them; and with words taken out, none is there
    /// twice.
    #[test]
    fn a_files_notes_are_said_once_whichever_of_its_versions_each_device_opened(acts in proptest::collection::vec(filed(), 1..20)) {
        let mut stores: Vec<Store> = (0..3).map(|_| Store::open_in_memory().unwrap()).collect();
        let day = |version: usize| date(2030, 4, 2 + i8::try_from(version).unwrap());
        stores[0].take_in(&from_file(VERSIONS[0], day(0)), at(0)).unwrap();
        for n in [1, 2] {
            let [first, other] = stores.get_disjoint_mut([0, n]).unwrap();
            sync(first, other);
        }
        let mut newest = 0;
        let mut noted: Vec<Option<String>> = Vec::new();
        // What each device did last, where that is a note of its own to take back.
        let mut last: [Option<usize>; 3] = [None; 3];
        let mut cut = false;
        for (step, act) in acts.into_iter().enumerate() {
            let now = at(i64::try_from(step).unwrap() + 1);
            match act {
                Filed::Open(d) => {
                    stores[d].take_in(&from_file(VERSIONS[newest], day(newest)), now).unwrap();
                }
                Filed::Change => newest = (newest + 1).min(VERSIONS.len() - 1),
                Filed::Note(d) => {
                    let word = format!("n{step}");
                    note_block(&mut stores[d], &format!(" {word}"));
                    last[d] = Some(noted.len());
                    noted.push(Some(word));
                }
                Filed::Cut(d, word) => {
                    let notes = only_block(&mut stores[d]).notes;
                    // With the space before it, as each is kept.
                    let ends = |at: &usize| notes[*at..].chars().next().is_none_or(char::is_whitespace);
                    let cuts: Vec<usize> = (1..=notes.len()).filter(|at| notes.is_char_boundary(*at) && ends(at)).collect();
                    if !notes.trim().is_empty() {
                        let n = word.index(cuts.len());
                        let from = if n == 0 { 0 } else { cuts[n - 1] };
                        without(&mut stores[d], &notes[from..cuts[n]]);
                        (last[d], cut) = (None, true);
                    }
                }
                Filed::Undo(d) => if let Some(n) = last[d].take() {
                    let before = only_block(&mut stores[d]).notes;
                    stores[d].undo().unwrap();
                    if before != only_block(&mut stores[d]).notes {
                        noted[n] = None;
                    }
                }
                Filed::Sync(a, b) if a != b => {
                    let [first, second] = stores.get_disjoint_mut([a, b]).unwrap();
                    sync(first, second);
                }
                Filed::Sync(..) => {}
            }
        }
        let everywhere = |stores: &mut Vec<Store>| for _ in 0..2 {
            for (a, b) in [(0, 1), (1, 2), (0, 2)] {
                let [first, second] = stores.get_disjoint_mut([a, b]).unwrap();
                sync(first, second);
            }
        };
        // Each opens the newest before it hears from the others.
        for store in &mut stores {
            store.take_in(&from_file(VERSIONS[newest], day(newest)), at(1000)).unwrap();
        }
        everywhere(&mut stores);
        let notes: Vec<String> = stores.iter_mut().map(|store| only_block(store).notes).collect();
        prop_assert_eq!(&notes[0], &notes[1]);
        prop_assert_eq!(&notes[0], &notes[2]);
        let all = [VERSIONS[newest]].into_iter().chain(noted.iter().flatten().map(String::as_str)).collect::<Vec<_>>().join(" ");
        // By the letter, since a note put in where there were none has no space before what the file says next.
        let letters = |notes: &str| { let mut all: Vec<char> = notes.chars().filter(|c| !c.is_whitespace()).collect(); all.sort_unstable(); all };
        if cut {
            let mut left = letters(&all);
            for letter in letters(&notes[0]) {
                let at = left.iter().position(|one| *one == letter);
                prop_assert!(at.is_some(), "{:?} has a {:?} too many at version {}", notes[0], letter, newest);
                left.remove(at.unwrap());
            }
        } else {
            prop_assert_eq!(letters(&notes[0]), letters(&all), "{:?} at version {}", notes[0], newest);
        }
    }
}

#[test]
fn notes_a_file_changes_are_there_once_though_the_history_has_begun_again_since() {
    // Begun again by the one or the other, before or after what each added.
    for (again, added_first) in [(0, true), (0, false), (1, true), (1, false)] {
        for _ in 0..8 {
            let mut stores = [(); 2].map(|()| Store::open_in_memory().unwrap());
            stores[0].take_in(&from_file(VERSIONS[0], date(2030, 4, 2)), at(0)).unwrap();
            stores[0].take_in(&from_file(VERSIONS[1], date(2030, 4, 2)), at(1)).unwrap();
            let [a, b] = &mut stores;
            sync(a, b);
            if added_first {
                note_block(a, " mine");
                note_block(b, " yours");
            }
            begin_again(&mut stores[again]);
            let [a, b] = &mut stores;
            sync_through(a, b);
            if !added_first {
                note_block(a, " mine");
                note_block(b, " yours");
            }
            for store in [&mut *a, &mut *b] {
                store.take_in(&from_file(VERSIONS[2], date(2030, 4, 2)), at(60)).unwrap();
            }
            sync(a, b);
            for store in [a, b] {
                let notes = only_block(store).notes;
                assert_eq!(words(&notes), words(&format!("{} mine yours", VERSIONS[2])), "{notes:?} {again} {added_first}");
            }
        }
    }
}

#[test]
fn undoing_a_files_change_gives_back_the_notes_as_they_were_and_redoing_puts_it_in_again() {
    let mut store = Store::open_in_memory().unwrap();
    store.take_in(&from_file(VERSIONS[0], date(2030, 4, 2)), at(0)).unwrap();
    note_block(&mut store, " mine");
    let before = only_block(&mut store).notes;
    let edit = store.taking_in(&from_file(VERSIONS[1], date(2030, 4, 2)), at(5)).unwrap();
    store.apply_recorded(&edit).unwrap();
    let after = only_block(&mut store).notes;
    assert_eq!(words(&after), words(&format!("{} mine", VERSIONS[1])));
    for _ in 0..2 {
        store.undo().unwrap();
        assert_eq!(only_block(&mut store).notes, before);
        store.redo().unwrap();
        assert_eq!(only_block(&mut store).notes, after);
    }
    store.take_in(&from_file(VERSIONS[2], date(2030, 4, 2)), at(9)).unwrap();
    assert_eq!(words(&only_block(&mut store).notes), words(&format!("{} mine", VERSIONS[2])));
}

#[test]
fn the_changes_two_devices_opening_a_file_make_the_same_are_the_bytes_they_always_were() {
    // As for the rest made alike: a build that wrote one otherwise would have a file's notes twice.
    let told = |store: &mut Store, versions: &[usize]| for version in versions {
        store.take_in(&from_file(VERSIONS[*version], date(2030, 4, 2)), at(i64::try_from(*version).unwrap())).unwrap();
    };
    let opened = || {
        let [mut every, mut one, mut other] = [(); 3].map(|()| Store::open_in_memory().unwrap());
        told(&mut every, &[0, 1, 2, 3, 4]);
        // And what two of which one missed a version leave.
        told(&mut one, &[0, 1, 2]);
        told(&mut other, &[0, 2]);
        sync(&mut one, &mut other);
        changes_of([every, one])
    };
    let others = told_things();
    let alike: Vec<String> = opened().intersection(&opened()).filter(|change| !others.contains(*change)).cloned().collect();
    assert_eq!(
        alike,
        [
            "0432505ab4123ba0",
            "08329c3babf351b3",
            "3ab1a42b9f4669c5",
            "9772fe9b7e11e3e2",
            "a182ef6ce517552e",
            "b198dad3286adcb9",
            "dbf10dde6287b179",
        ]
    );
}

#[test]
fn a_word_of_a_files_notes_the_person_took_out_stays_out_and_theirs_stays_where_it_was() {
    let mut store = Store::open_in_memory().unwrap();
    let rewrite = |store: &mut Store, notes: &str| {
        let block = only_block(store);
        store.apply_recorded(&update_series(block.clone(), BlockSeries { notes: notes.to_owned(), ..block })).unwrap();
    };
    let open = |store: &mut Store, notes: &str, second: i64| {
        store.take_in(&from_file(notes, date(2030, 4, 2)), at(second)).unwrap();
        only_block(store).notes
    };
    open(&mut store, "Alpha", 0);
    open(&mut store, "Beta\nDelta", 1);
    rewrite(&mut store, "Mine\nDelta\nLast");
    assert_eq!(open(&mut store, "Beta\nGamma\nDelta", 2), "Mine\nGamma\nDelta\nLast");
}

#[test]
fn two_devices_that_opened_different_versions_of_a_file_have_one_of_them_and_all_they_added_once_they_sync() {
    for _ in 0..8 {
        let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
        a.take_in(&from_file(VERSIONS[0], date(2030, 4, 2)), at(0)).unwrap();
        sync(&mut a, &mut b);
        note_block(&mut a, " mine");
        note_block(&mut b, " yours");
        a.take_in(&from_file(VERSIONS[1], date(2030, 4, 2)), at(5)).unwrap();
        b.take_in(&from_file(VERSIONS[2], date(2030, 4, 2)), at(9)).unwrap();
        sync(&mut a, &mut b);
        let block = only_block(&mut a);
        let said = external::notes_of(block.external.as_ref()).unwrap();
        assert!(VERSIONS[1..3].contains(&said));
        assert_eq!(words(&block.notes), words(&format!("{said} mine yours")), "{:?}", block.notes);
        assert_eq!(only_block(&mut b), block);
    }
}

/// The block as a build before its source's notes were kept whole left it: told of by a hash of them alone.
fn as_an_older_build_left_it(store: &mut Store, notes: impl FnOnce(&str) -> String) {
    let block = only_block(store);
    let mut old = BlockSeries { notes: notes(&block.notes), ..block.clone() };
    assert!(old.external.as_mut().unwrap().said.remove(external::NOTES_SAID).is_some());
    store.write(|docs| docs.put_series(&old, Some(&block))).unwrap();
}

#[test]
fn notes_added_to_an_event_an_older_build_opened_stay_when_its_file_is_opened_again() {
    for day in [date(2030, 4, 2), date(2031, 1, 7)] {
        let mut store = Store::open_in_memory().unwrap();
        store.take_in(&from_file("Room 4. Budget.", date(2030, 4, 2)), at(0)).unwrap();
        as_an_older_build_left_it(&mut store, |notes| format!("{notes} Mine."));
        store.take_in(&from_file("Room 7. Budget.", day), at(1)).unwrap();
        assert_eq!(only_block(&mut store).notes, "Room 7. Budget. Mine.");

        // And once that build had taken in a change to the file, in place of all that was there.
        as_an_older_build_left_it(&mut store, |_| "Room 7. Budget.".to_owned());
        note_block(&mut store, " Later.");
        store.take_in(&from_file("Room 9. Budget.", day), at(2)).unwrap();
        assert_eq!(only_block(&mut store).notes, "Room 9. Budget. Later.");
    }
}

#[test]
fn where_nothing_says_what_an_older_builds_file_gave_all_the_notes_stay_beside_the_new() {
    let mut store = Store::open_in_memory().unwrap();
    store.take_in(&from_file("Room 4.", date(2030, 4, 2)), at(0)).unwrap();
    let block = only_block(&mut store);
    let mut old = BlockSeries { notes: "Room 4. Mine.".to_owned(), ..block.clone() };
    let said = &mut old.external.as_mut().unwrap().said;
    said.remove(external::NOTES_SAID);
    said.insert("notes".to_owned(), "0123456789abcdef".to_owned());
    store.write(|docs| docs.put_series(&old, Some(&block))).unwrap();
    store.take_in(&from_file("Room 7.", date(2030, 4, 2)), at(1)).unwrap();
    assert_eq!(only_block(&mut store).notes, "Room 4. Mine.\nRoom 7.");
}

fn without(store: &mut Store, word: &str) {
    let block = only_block(store);
    let notes = block.notes.replacen(word, "", 1);
    store.apply_recorded(&update_series(block.clone(), BlockSeries { notes, ..block })).unwrap();
}

#[test]
fn a_version_of_a_files_notes_the_person_had_made_already_is_still_one_the_next_follows_on_from() {
    for _ in 0..8 {
        let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
        a.take_in(&from_file("Laptop.\nRoom 4.", date(2030, 4, 2)), at(0)).unwrap();
        without(&mut a, "Laptop.\n");
        a.take_in(&from_file("Room 4.", date(2030, 4, 2)), at(1)).unwrap();
        sync(&mut a, &mut b);
        for store in [&mut a, &mut b] {
            store.take_in(&from_file("Room 4.\nDial in.", date(2030, 4, 2)), at(2)).unwrap();
        }
        sync(&mut a, &mut b);
        assert_eq!(only_block(&mut a).notes, "Room 4.\nDial in.");
    }
}

#[test]
fn notes_that_say_already_what_their_file_now_says_stay_as_they_are() {
    let mut store = Store::open_in_memory().unwrap();
    store.take_in(&from_file("Room 4. Budget.", date(2030, 4, 2)), at(0)).unwrap();
    let block = only_block(&mut store);
    store.apply_recorded(&update_series(block.clone(), BlockSeries { notes: "Room 7. Budget.".to_owned(), ..block })).unwrap();
    store.take_in(&from_file("Room 7. Budget.", date(2030, 4, 2)), at(1)).unwrap();
    assert_eq!(only_block(&mut store).notes, "Room 7. Budget.");
    store.take_in(&from_file("Room 7. Budget. Dial in.", date(2030, 4, 2)), at(2)).unwrap();
    assert_eq!(only_block(&mut store).notes, "Room 7. Budget. Dial in.");
}
