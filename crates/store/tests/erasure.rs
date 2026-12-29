//! Real erasure: the store's history begun again without what was erased, which every device
//! takes in, keeping what it did that the rebuild never saw, and which nothing older can
//! bring back.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use lumenna_core::ProjectId;
use lumenna_core::edit::{create_task, purge_task, update_task};
use lumenna_core::model::Task;
use lumenna_core::order::OrderKey;
use lumenna_store::{Adoption, Documents, Store, SyncName, SyncState};
use common::{sync, sync_only, sync_through};
use proptest::prelude::*;

fn add(store: &mut Store, title: &str) -> Task {
    let task = Task::new(ProjectId::INBOX, title, OrderKey::middle());
    store.apply_recorded(&create_task(task.clone())).unwrap();
    task
}

fn rename(store: &mut Store, task: &Task, title: &str) {
    let before = store.snapshot().0.tasks[&task.id].clone();
    let after = Task { title: title.to_owned(), ..before.clone() };
    store.apply_recorded(&update_task(before, after)).unwrap();
}

fn erase(store: &mut Store, task: &Task) {
    let edit = purge_task(&store.snapshot().0, task.id).unwrap();
    store.erase(Documents::erased_by(&edit)).unwrap();
}

fn titles(store: &mut Store) -> Vec<String> {
    let mut titles: Vec<String> = store.snapshot().0.tasks.values().map(|t| t.title.clone()).collect();
    titles.sort();
    titles
}

/// Whether any change in any document of `store`'s backup, its whole history, writes `text`.
fn history_holds(store: &mut Store, text: &str) -> bool {
    let backup = lumenna_store::backup::decode(&store.backup().unwrap()).unwrap();
    backup.documents.iter().any(|(_, bytes)| {
        let mut doc = automerge::AutoCommit::load(bytes).unwrap();
        doc.get_changes(&[]).iter().any(|change| {
            change.decode().operations.iter().any(|op| {
                matches!(&op.action, automerge::legacy::OpType::Put(automerge::ScalarValue::Str(s)) if s.contains(text))
            })
        })
    })
}

#[test]
fn an_erased_task_is_in_no_change_the_store_keeps() {
    let mut store = Store::open_in_memory().unwrap();
    let secret = add(&mut store, "the secret");
    add(&mut store, "the groceries");
    rename(&mut store, &secret, "the secret, renamed");
    assert!(history_holds(&mut store, "the secret"), "before, the history holds it");

    erase(&mut store, &secret);
    assert_eq!(titles(&mut store), ["the groceries"]);
    assert!(!history_holds(&mut store, "the secret"));
    assert!(history_holds(&mut store, "the groceries"), "what stays keeps its place");
    assert!(store.generation().is_some());
}

#[test]
fn erasing_takes_the_undo_history_with_it() {
    let mut store = Store::open_in_memory().unwrap();
    let secret = add(&mut store, "the secret");
    add(&mut store, "the groceries");
    erase(&mut store, &secret);
    assert_eq!(store.undo_depths().unwrap(), (0, 0));
}

#[test]
fn another_device_takes_in_the_erasure_and_keeps_what_it_did_meanwhile() {
    let mut phone = Store::open_in_memory().unwrap();
    let mut laptop = Store::open_in_memory().unwrap();
    let secret = add(&mut phone, "the secret");
    let groceries = add(&mut phone, "the groceries");
    sync(&mut phone, &mut laptop);
    assert_eq!(titles(&mut laptop), ["the groceries", "the secret"]);

    // Apart: the phone erases; the laptop renames one task and adds another.
    erase(&mut phone, &secret);
    rename(&mut laptop, &groceries, "the groceries for Sunday");
    add(&mut laptop, "the laundry");

    sync(&mut phone, &mut laptop);
    assert_eq!(laptop.generation(), phone.generation());
    assert!(!history_holds(&mut laptop, "the secret"));
    // What the laptop did comes back to the phone on the next sync, in the new history.
    sync(&mut phone, &mut laptop);
    for store in [&mut phone, &mut laptop] {
        assert_eq!(titles(store), ["the groceries for Sunday", "the laundry"]);
    }
}

#[test]
fn an_edit_made_elsewhere_to_an_erased_task_does_not_bring_it_back() {
    let mut phone = Store::open_in_memory().unwrap();
    let mut laptop = Store::open_in_memory().unwrap();
    let secret = add(&mut phone, "the secret");
    sync(&mut phone, &mut laptop);

    erase(&mut phone, &secret);
    rename(&mut laptop, &secret, "the secret, changed meanwhile");

    sync(&mut phone, &mut laptop);
    sync(&mut phone, &mut laptop);
    for store in [&mut phone, &mut laptop] {
        assert!(titles(store).is_empty(), "{:?}", titles(store));
        assert!(!history_holds(store, "the secret"));
    }
}

#[test]
fn two_devices_erasing_at_once_both_keep_both_erasures() {
    let mut phone = Store::open_in_memory().unwrap();
    let mut laptop = Store::open_in_memory().unwrap();
    let first = add(&mut phone, "the first secret");
    let second = add(&mut phone, "the second secret");
    add(&mut phone, "the groceries");
    sync(&mut phone, &mut laptop);

    erase(&mut phone, &first);
    erase(&mut laptop, &second);
    sync(&mut phone, &mut laptop);
    sync(&mut phone, &mut laptop);

    assert_eq!(phone.generation(), laptop.generation());
    for store in [&mut phone, &mut laptop] {
        assert_eq!(titles(store), ["the groceries"]);
        assert!(!history_holds(store, "secret"));
    }
}

#[test]
fn a_backup_from_before_an_erasure_is_refused_with_why() {
    let mut store = Store::open_in_memory().unwrap();
    let secret = add(&mut store, "the secret");
    let before = store.backup().unwrap();
    erase(&mut store, &secret);
    let refused = store.restore(&before).unwrap_err();
    assert!(refused.to_string().contains("bring them back"), "{refused}");
    assert!(titles(&mut store).is_empty());
}

#[test]
fn an_older_generation_s_changes_are_left_alone() {
    let mut phone = Store::open_in_memory().unwrap();
    let mut laptop = Store::open_in_memory().unwrap();
    let secret = add(&mut phone, "the secret");
    sync(&mut phone, &mut laptop);
    // The laptop's changes from the first history, as a watch's parcel would carry them.
    rename(&mut laptop, &secret, "the secret, again");
    let old: Vec<(SyncName, Vec<Vec<u8>>)> = laptop
        .sync_heads()
        .unwrap()
        .into_iter()
        .map(|(name, _)| {
            let changes = laptop.changes_since(&name, &[]).unwrap();
            (name, changes)
        })
        .collect();

    erase(&mut phone, &secret);
    for (name, changes) in &old {
        assert!(!phone.take_changes(name, changes).unwrap());
    }
    assert!(titles(&mut phone).is_empty());
}

#[test]
fn another_process_holding_the_file_reads_the_new_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profile.sqlite");
    let mut app = Store::open(&path).unwrap();
    let mut daemon = Store::open(&path).unwrap();
    let secret = add(&mut app, "the secret");
    add(&mut app, "the groceries");
    daemon.refresh().unwrap();
    assert_eq!(titles(&mut daemon), ["the groceries", "the secret"]);

    erase(&mut app, &secret);
    assert!(daemon.refresh().unwrap());
    assert_eq!(daemon.generation(), app.generation());
    assert_eq!(titles(&mut daemon), ["the groceries"]);
    // And what it writes after lands in the new history.
    add(&mut daemon, "the laundry");
    app.refresh().unwrap();
    assert_eq!(titles(&mut app), ["the groceries", "the laundry"]);
}

#[test]
fn a_write_from_the_history_before_is_refused_not_mixed_in() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profile.sqlite");
    let mut app = Store::open(&path).unwrap();
    let mut daemon = Store::open(&path).unwrap();
    let secret = add(&mut app, "the secret");
    daemon.refresh().unwrap();
    erase(&mut app, &secret);
    // The daemon writes before it has refreshed.
    let task = Task::new(ProjectId::INBOX, "the laundry", OrderKey::middle());
    let refused = daemon.apply(&create_task(task)).unwrap_err();
    assert!(matches!(refused, lumenna_store::StoreError::Rebuilt), "{refused}");
}

#[test]
fn erasing_keeps_how_often_a_task_was_put_off() {
    use jiff::civil::date;
    let mut store = Store::open_in_memory().unwrap();
    let secret = add(&mut store, "the secret");
    let essay = add(&mut store, "the essay");
    for day in [10, 12, 15] {
        let before = store.snapshot().0.tasks[&essay.id].clone();
        let after = Task { due: Some(lumenna_core::model::Due::on(date(2026, 5, day))), ..before.clone() };
        store.apply_recorded(&update_task(before, after)).unwrap();
    }
    let put_off = store.snapshot().0.postponed.get(&essay.id).copied();
    assert_eq!(put_off, Some(2));
    erase(&mut store, &secret);
    assert_eq!(store.snapshot().0.postponed.get(&essay.id).copied(), put_off);
}

#[test]
fn a_device_that_missed_the_rebuild_takes_it_in_from_one_that_has_it() {
    let mut phone = Store::open_in_memory().unwrap();
    let mut laptop = Store::open_in_memory().unwrap();
    let mut tablet = Store::open_in_memory().unwrap();
    let secret = add(&mut phone, "the secret");
    sync(&mut phone, &mut laptop);
    sync(&mut laptop, &mut tablet);
    // The phone renames before it erases; the tablet never hears of either from it.
    let groceries = add(&mut phone, "the groceries");
    sync(&mut phone, &mut laptop);
    erase(&mut phone, &secret);
    sync(&mut phone, &mut laptop);
    // The tablet, behind the rebuild, renames the secret and adds a task of its own.
    rename(&mut tablet, &secret, "the secret, from the tablet");
    add(&mut tablet, "the laundry");

    sync(&mut laptop, &mut tablet);
    sync(&mut laptop, &mut tablet);
    sync(&mut phone, &mut laptop);
    let _ = groceries;
    for store in [&mut phone, &mut laptop, &mut tablet] {
        assert_eq!(titles(store), ["the groceries", "the laundry"]);
        assert!(!history_holds(store, "the secret"));
    }
}

/// Three devices that share `the shared` and `the old secret`: what every scenario below starts from.
fn three_devices() -> (Store, Store, Store, Task) {
    let (mut a, mut b, mut c) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
    add(&mut a, "the shared");
    let secret = add(&mut a, "the old secret");
    sync(&mut a, &mut b);
    sync(&mut a, &mut c);
    (a, b, c, secret)
}

/// Every pair of the three synced, twice over, so each has what any had.
fn sync_all(a: &mut Store, b: &mut Store, c: &mut Store) {
    for _ in 0..2 {
        sync(a, b);
        sync(b, c);
        sync(a, c);
    }
}

#[test]
fn two_devices_taking_in_one_erasure_keep_a_rename_made_before_it_of_a_task_the_eraser_never_had() {
    // Each device's actor is random, and two copies of one record lost one of them about half
    // the time: tried often enough that a loss would show.
    for _ in 0..12 {
        let (mut a, mut b, mut c, secret) = three_devices();
        let task = add(&mut a, "the essay");
        sync(&mut a, &mut c);
        erase(&mut b, &secret);
        rename(&mut a, &task, "the essay, renamed");

        sync(&mut a, &mut b);
        sync(&mut c, &mut b);
        sync_all(&mut a, &mut b, &mut c);
        for store in [&mut a, &mut b, &mut c] {
            assert_eq!(titles(store), ["the essay, renamed", "the shared"]);
        }
    }
}

#[test]
fn two_devices_taking_in_one_erasure_keep_a_rename_made_after_it_of_a_task_the_eraser_never_had() {
    for _ in 0..12 {
        let (mut a, mut b, mut c, secret) = three_devices();
        let task = add(&mut a, "the essay");
        sync(&mut a, &mut c);
        erase(&mut b, &secret);

        sync(&mut a, &mut b);
        sync(&mut c, &mut b);
        rename(&mut a, &task, "the essay, renamed");
        add(&mut c, "the laundry");
        sync_all(&mut a, &mut b, &mut c);
        for store in [&mut a, &mut b, &mut c] {
            assert_eq!(titles(store), ["the essay, renamed", "the laundry", "the shared"]);
        }
    }
}

fn add_block(store: &mut Store, title: &str) -> lumenna_core::model::BlockSeries {
    let block = lumenna_core::model::BlockSeries::one_off(
        title,
        lumenna_core::model::BlockKind::Work,
        jiff::civil::date(2027, 4, 1),
        jiff::civil::time(9, 0, 0, 0),
        60,
    )
    .unwrap();
    store.write(|docs| docs.put_series(&block, None)).unwrap();
    block
}

fn block_titles(store: &mut Store) -> Vec<String> {
    store.load_all_years().unwrap();
    let mut titles: Vec<String> = store.snapshot().0.series.values().map(|s| s.title.clone()).collect();
    titles.sort();
    titles
}

#[test]
fn a_newer_generation_synced_only_in_part_is_not_taken_in_until_it_is_whole() {
    for _ in 0..12 {
        let mut phone = Store::open_in_memory().unwrap();
        let mut laptop = Store::open_in_memory().unwrap();
        let secret = add(&mut phone, "the secret");
        let block = add_block(&mut phone, "Retreat");
        sync(&mut phone, &mut laptop);
        erase(&mut phone, &secret);
        let before = laptop.snapshot().0.series[&block.id].clone();
        let after = lumenna_core::model::BlockSeries { title: "Retreat, moved".to_owned(), ..before.clone() };
        laptop.write(|docs| docs.put_series(&after, Some(&before))).unwrap();

        // Only the core and the devices of the newer generation arrive: the year never does.
        sync_only(&mut phone, &mut laptop, |name| !matches!(name.id, lumenna_store::DocId::Blocks(_)));
        assert_ne!(laptop.generation(), phone.generation(), "not whole, so not taken in");

        sync(&mut phone, &mut laptop);
        sync(&mut phone, &mut laptop);
        assert_eq!(laptop.generation(), phone.generation());
        for store in [&mut phone, &mut laptop] {
            assert_eq!(block_titles(store), ["Retreat, moved"]);
        }
    }
}

#[test]
fn two_sessions_taking_in_one_generation_each_keep_their_own_and_the_second_merges_into_the_first() {
    let mut phone = Store::open_in_memory().unwrap();
    let mut tablet = Store::open_in_memory().unwrap();
    let mut laptop = Store::open_in_memory().unwrap();
    let secret = add(&mut phone, "the secret");
    sync(&mut phone, &mut laptop);
    erase(&mut phone, &secret);
    sync(&mut phone, &mut tablet);
    add(&mut tablet, "written on the tablet since");

    // The laptop hears the newer generation from the phone and the tablet at once, a session
    // each; the phone's session is cut short after the core.
    let names: Vec<SyncName> = phone.sync_documents().unwrap();
    let (mut from_phone, mut from_tablet) = (Adoption::default(), Adoption::default());
    let carry = |laptop: &mut Store, other: &mut Store, adoption: &mut Adoption, name: &SyncName| {
        let (mut to_other, mut to_laptop) = (SyncState::new(), SyncState::new());
        let mut theirs = Adoption::default();
        for _ in 0..100 {
            let mine = laptop.sync_message(name, &mut to_other, adoption).unwrap();
            let back = other.sync_message(name, &mut to_laptop, &mut theirs).unwrap();
            if mine.is_none() && back.is_none() {
                break;
            }
            if let Some(message) = mine {
                other.receive_sync_message(name, &mut to_laptop, &mut theirs, &message).unwrap();
            }
            if let Some(message) = back {
                laptop.receive_sync_message(name, &mut to_other, adoption, &message).unwrap();
            }
        }
    };
    let core = names.iter().find(|n| n.id == lumenna_store::DocId::Core).unwrap();
    carry(&mut laptop, &mut phone, &mut from_phone, core);
    for name in &names {
        carry(&mut laptop, &mut tablet, &mut from_tablet, name);
    }
    assert!(laptop.finish_adoption(from_tablet, &names).unwrap().is_some(), "the whole one is taken in");
    assert!(laptop.finish_adoption(from_phone, &names).unwrap().is_none(), "the part is not, nor thrown into the other");
    assert_eq!(laptop.generation(), phone.generation());
    assert_eq!(titles(&mut laptop), ["written on the tablet since"]);
}

#[test]
fn a_process_holding_the_history_before_cannot_compact_it_back_over_the_erasure() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profile.sqlite");
    let mut app = Store::open(&path).unwrap();
    let mut daemon = Store::open(&path).unwrap();
    let secret = add(&mut app, "the secret");
    add(&mut app, "the groceries");
    daemon.refresh().unwrap();

    erase(&mut app, &secret);
    let refused = daemon.compact_document(lumenna_store::DocId::Core).unwrap_err();
    assert!(matches!(refused, lumenna_store::StoreError::Rebuilt), "{refused}");
    let mut reopened = Store::open(&path).unwrap();
    assert!(!history_holds(&mut reopened, "the secret"));
    // And the daemon has moved on to the new history, so its next write lands.
    add(&mut daemon, "the laundry");
    app.refresh().unwrap();
    assert_eq!(titles(&mut app), ["the groceries", "the laundry"]);
}

#[test]
fn a_write_refused_as_rebuilt_leaves_the_process_on_the_new_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profile.sqlite");
    let mut app = Store::open(&path).unwrap();
    let mut daemon = Store::open(&path).unwrap();
    let secret = add(&mut app, "the secret");
    add(&mut app, "the groceries");
    daemon.refresh().unwrap();
    erase(&mut app, &secret);

    let task = Task::new(ProjectId::INBOX, "the laundry", OrderKey::middle());
    let refused = daemon.apply(&create_task(task.clone())).unwrap_err();
    assert!(matches!(refused, lumenna_store::StoreError::Rebuilt), "{refused}");
    assert_eq!(daemon.generation(), app.generation());
    assert_eq!(titles(&mut daemon), ["the groceries"]);
    // Tried again, it lands, without a refresh in between.
    daemon.apply(&create_task(task)).unwrap();
    app.refresh().unwrap();
    assert_eq!(titles(&mut app), ["the groceries", "the laundry"]);
}

#[test]
fn a_rebuild_is_not_written_over_a_change_another_process_made_after_it_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profile.sqlite");
    let mut app = Store::open(&path).unwrap();
    add(&mut app, "the groceries");
    let sequence = app.db().sequence().unwrap();
    let mut daemon = Store::open(&path).unwrap();
    add(&mut daemon, "the laundry");

    let mut db = lumenna_store::Db::open(&path).unwrap();
    assert!(!db.replace_generation(None, sequence, "rebuilt", &[], "").unwrap(), "the file moved on since it was read");
    let mut reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.generation(), None);
    assert_eq!(titles(&mut reopened), ["the groceries", "the laundry"]);
}

#[test]
fn an_export_from_before_an_erasure_does_not_bring_back_what_was_erased() {
    let mut store = Store::open_in_memory().unwrap();
    let secret = add(&mut store, "the secret");
    add(&mut store, "the groceries");
    let completion = lumenna_core::model::TaskCompletion::new(secret.id, None);
    store.write(|docs| docs.put_completion(&completion, None)).unwrap();
    let json = lumenna_store::export::export_json(&store.snapshot().0, jiff::Timestamp::now());

    erase(&mut store, &secret);
    let report = store.import(&lumenna_store::export::parse_json(&json).unwrap(), "Imported").unwrap();
    assert_eq!(titles(&mut store), ["the groceries"]);
    assert!(store.snapshot().0.completions.is_empty(), "nor anything of the erased task's");
    assert_eq!(report.erased, 2, "{report:?}");
    assert_eq!(report.skipped, 2, "{report:?}");
    assert!(!history_holds(&mut store, "the secret"));
}

#[test]
fn importing_an_old_export_cannot_restore_a_reminder_of_an_erased_task() {
    use lumenna_core::model::{Reminder, ReminderTarget, Trigger};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profile.sqlite");
    let mut store = Store::open(&path).unwrap();
    let secret = add(&mut store, "the secret");
    let reminder = Reminder::new(ReminderTarget::Task(secret.id), Trigger::at(lumenna_core::model::ReminderAnchor::Due)).unwrap();
    store.write(|docs| docs.put_reminder(&reminder, None)).unwrap();
    let exported = lumenna_store::export::export_json(&store.snapshot().0, jiff::Timestamp::now());

    erase(&mut store, &secret);
    assert!(store.snapshot().0.reminders.is_empty());
    let report = store.import(&lumenna_store::export::parse_json(&exported).unwrap(), "Imported").unwrap();
    assert_eq!((report.created, report.erased), (0, 2), "the task and its reminder are both passed over");
    assert!(Store::open(&path).unwrap().snapshot().0.reminders.is_empty());
}

#[test]
fn a_store_opened_again_still_counts_how_often_a_task_was_put_off() {
    use jiff::civil::date;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profile.sqlite");
    let essay = {
        let mut store = Store::open(&path).unwrap();
        let essay = add(&mut store, "the essay");
        for day in [10, 12] {
            let before = store.snapshot().0.tasks[&essay.id].clone();
            let after = Task { due: Some(lumenna_core::model::Due::on(date(2026, 5, day))), ..before.clone() };
            store.apply_recorded(&update_task(before, after)).unwrap();
        }
        essay
    };
    let mut reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.snapshot().0.postponed.get(&essay.id).copied(), Some(1));
}

#[test]
fn an_erased_task_s_dismissed_default_reminder_goes_with_it_after_the_defaults_change() {
    use lumenna_core::model::{ReminderAck, ReminderAction, ReminderAnchor, ReminderTarget, Trigger};
    let mut store = Store::open_in_memory().unwrap();
    let ten_before = Trigger::before(ReminderAnchor::Due, 10);
    let settings = store.snapshot().0.settings;
    let with_default = lumenna_core::model::Settings { default_task_reminders: vec![ten_before.clone()], ..settings.clone() };
    store.write(|docs| docs.put_settings(&with_default, Some(&settings))).unwrap();
    let secret = add(&mut store, "the secret");
    let groceries = add(&mut store, "the groceries");
    for task in [&secret, &groceries] {
        let key = lumenna_core::remind::default_key(&ReminderTarget::Task(task.id), &ten_before);
        let ack = ReminderAck {
            reminder_id: key,
            occurrence_date: jiff::civil::date(2026, 5, 1),
            action: ReminderAction::Dismissed,
            acked_at: jiff::Timestamp::now(),
            acked_by: lumenna_core::id::NodeId::from_bytes([1; 32]),
            target: None,
            set_for: None,
        };
        let edit = lumenna_core::edit::acknowledge(&store.snapshot().0, ack, "Dismissed".to_owned());
        store.apply_recorded(&edit).unwrap();
    }
    assert!(store.snapshot().0.acks.values().all(|ack| ack.target.is_some()), "each says what it was for");

    // The default changes, so the old key is no longer one any task's default fires under.
    let thirty_before = lumenna_core::model::Settings {
        default_task_reminders: vec![Trigger::before(ReminderAnchor::Due, 30)],
        ..with_default.clone()
    };
    store.write(|docs| docs.put_settings(&thirty_before, Some(&with_default))).unwrap();
    erase(&mut store, &secret);

    let acks = store.snapshot().0.acks;
    assert_eq!(acks.len(), 1, "{acks:?}");
    assert!(acks.values().all(|ack| ack.target == Some(ReminderTarget::Task(groceries.id))));
}

fn note(store: &mut Store, task: &Task, notes: &str) {
    let before = store.snapshot().0.tasks[&task.id].clone();
    let after = Task { notes: notes.to_owned(), ..before.clone() };
    store.apply_recorded(&update_task(before, after)).unwrap();
}

fn notes_of(store: &mut Store, task: &Task) -> String {
    store.snapshot().0.tasks[&task.id].notes.clone()
}

#[test]
fn two_devices_taking_in_one_erasure_with_notes_edited_apart_keep_both_edits() {
    for _ in 0..12 {
        let (mut a, mut b, mut c, secret) = three_devices();
        let task = add(&mut a, "the essay");
        note(&mut a, &task, "Read the sources.");
        sync(&mut a, &mut c);
        erase(&mut b, &secret);
        // Apart, before either has taken the erasure in: each adds to the notes.
        note(&mut a, &task, "Read the sources. Draft the outline.");
        note(&mut c, &task, "Read the sources twice.");

        sync(&mut a, &mut b);
        sync(&mut c, &mut b);
        sync_all(&mut a, &mut b, &mut c);
        let notes = notes_of(&mut a, &task);
        for store in [&mut b, &mut c] {
            assert_eq!(notes_of(store, &task), notes, "all three agree");
        }
        assert!(notes.contains("Draft the outline.") && notes.contains("twice"), "neither edit lost: {notes:?}");
        assert_eq!(notes.matches("Read the sources").count(), 1, "the shared text once: {notes:?}");
    }
}

#[test]
fn notes_taken_through_two_erasures_made_apart_are_not_emptied() {
    let mut stores: Vec<Store> = (0..3).map(|_| Store::open_in_memory().unwrap()).collect();
    let [a, b, c] = stores.as_mut_slice() else { unreachable!() };
    let task = add(a, "the essay");
    note(a, &task, "Read the sources.");
    sync(a, b);
    note(b, &task, "Read the sources. Draft the outline.");
    let secret = add(a, "secret");
    erase(a, &secret);
    // One that has never met the other two, erasing after.
    let secret = add(c, "secret");
    erase(c, &secret);
    sync(a, b);
    // Nothing was done to the notes here since that erasure, so only what they said is there to take.
    sync(c, b);
    sync_all(a, b, c);
    for store in [a, b, c] {
        assert_eq!(notes_of(store, &task), "Read the sources. Draft the outline.");
    }
}

#[test]
fn notes_one_device_went_further_with_are_taken_whole_not_doubled() {
    for _ in 0..12 {
        let (mut a, mut b, mut c, secret) = three_devices();
        let task = add(&mut a, "the essay");
        note(&mut a, &task, "Read the sources.");
        sync(&mut a, &mut c);
        erase(&mut b, &secret);
        note(&mut a, &task, "Read the sources. Draft the outline.");

        sync(&mut a, &mut b);
        sync(&mut c, &mut b);
        sync_all(&mut a, &mut b, &mut c);
        for store in [&mut a, &mut b, &mut c] {
            assert_eq!(notes_of(store, &task), "Read the sources. Draft the outline.");
        }
    }
}

#[test]
fn notes_without_spaces_one_device_added_words_to_are_taken_whole_not_doubled() {
    let (mut a, mut b, mut c, secret) = three_devices();
    sync_all(&mut a, &mut b, &mut c);
    erase(&mut b, &secret);
    // Neither has heard of the erasure, and one goes on from what the other wrote.
    let task = add(&mut a, "shopping");
    note(&mut a, &task, "牛乳を買う。");
    sync(&mut a, &mut c);
    note(&mut c, &task, "牛乳を買う。 before noon");

    sync(&mut a, &mut b);
    sync(&mut c, &mut b);
    sync_all(&mut a, &mut b, &mut c);
    for store in [&mut a, &mut b, &mut c] {
        assert_eq!(notes_of(store, &task), "牛乳を買う。 before noon");
    }
}

#[test]
fn notes_edited_on_one_device_and_not_another_go_whole_into_a_history_made_apart() {
    let mut stores: Vec<Store> = (0..3).map(|_| Store::open_in_memory().unwrap()).collect();
    let [a, b, c] = stores.as_mut_slice() else { unreachable!() };
    let task = add(a, "the essay");
    note(a, &task, "Read the sources.");
    let secret = add(a, "secret");
    erase(a, &secret);
    sync(a, b);
    note(b, &task, "Read the sources. Draft the outline.");
    // One that has never met the other two, erasing after.
    let secret = add(c, "secret");
    erase(c, &secret);
    let mut also = Store::open_in_memory().unwrap();
    sync(c, &mut also);
    sync(a, c);
    sync(b, &mut also);
    sync(c, &mut also);
    sync_all(a, b, c);
    for store in [a, b, c] {
        assert_eq!(notes_of(store, &task), "Read the sources. Draft the outline.");
    }
}

#[test]
fn two_devices_erasing_at_once_keep_what_each_made_before_erasing() {
    for phone_first in [true, false] {
        let mut phone = Store::open_in_memory().unwrap();
        let mut laptop = Store::open_in_memory().unwrap();
        let first = add(&mut phone, "the first secret");
        let second = add(&mut phone, "the second secret");
        sync(&mut phone, &mut laptop);

        add(&mut phone, "from the phone");
        add(&mut laptop, "from the laptop");
        if phone_first {
            erase(&mut phone, &first);
            erase(&mut laptop, &second);
        } else {
            erase(&mut laptop, &second);
            erase(&mut phone, &first);
        }
        sync(&mut phone, &mut laptop);
        sync(&mut phone, &mut laptop);
        for store in [&mut phone, &mut laptop] {
            assert_eq!(titles(store), ["from the laptop", "from the phone"], "phone first: {phone_first}");
            assert!(!history_holds(store, "secret"));
        }
    }
}

#[test]
fn a_task_deleted_from_the_trash_while_another_device_erased_comes_back_to_the_trash_at_most() {
    let (mut phone, mut laptop) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
    let (first, second, trashed) = (add(&mut phone, "the first secret"), add(&mut phone, "the second secret"), add(&mut phone, "the draft"));
    let edit = lumenna_core::edit::trash_task(&phone.snapshot().0, trashed.id).unwrap();
    phone.apply(&edit).unwrap();
    sync(&mut phone, &mut laptop);
    // Deleted from the trash without being erased, which no generation names.
    let edit = purge_task(&laptop.snapshot().0, trashed.id).unwrap();
    laptop.apply(&edit).unwrap();
    erase(&mut phone, &first);
    erase(&mut laptop, &second);
    for _ in 0..2 {
        sync(&mut phone, &mut laptop);
    }
    assert_eq!(phone.snapshot().0, laptop.snapshot().0);
    for task in phone.snapshot().0.tasks.values() {
        assert!(task.id == trashed.id && task.is_deleted(), "{}", task.title);
    }
}

#[test]
fn an_erasure_is_taken_in_after_two_devices_gave_a_task_the_same_title_apart() {
    let mut stores = [Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap()];
    let [phone, laptop, tablet] = &mut stores;
    let (secret, groceries) = (add(phone, "the secret"), add(phone, "the groceries"));
    sync(phone, laptop);
    sync(phone, tablet);
    rename(phone, &groceries, "Sunday");
    rename(laptop, &groceries, "Sunday");
    sync(phone, laptop);
    erase(tablet, &secret);
    for _ in 0..2 {
        sync_all(phone, laptop, tablet);
    }
    for store in stores.iter_mut() {
        assert_eq!(titles(store), ["Sunday"]);
    }
}

#[test]
fn a_day_cancelled_before_two_devices_erase_at_once_stays_cancelled() {
    use lumenna_core::model::{BlockException, ExceptionAction};
    for phone_first in [true, false] {
        let (mut phone, mut laptop) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
        let (first, second) = (add(&mut phone, "the first secret"), add(&mut phone, "the second secret"));
        let block = add_block(&mut phone, "Deep work");
        sync(&mut phone, &mut laptop);
        let day = BlockException { series_id: block.id, original_date: block.start_date, action: ExceptionAction::Cancelled };
        phone.write(|docs| docs.put_exception(&day, None)).unwrap();
        if phone_first {
            erase(&mut phone, &first);
            erase(&mut laptop, &second);
        } else {
            erase(&mut laptop, &second);
            erase(&mut phone, &first);
        }
        for _ in 0..2 {
            sync(&mut phone, &mut laptop);
        }
        for store in [&mut phone, &mut laptop] {
            store.load_all_years().unwrap();
            assert_eq!(store.snapshot().0.exceptions.values().collect::<Vec<_>>(), [&day], "phone first: {phone_first}");
        }
    }
}

#[test]
fn an_erasure_is_taken_in_after_another_device_gave_and_took_back_a_due_date_this_one_had_too() {
    let mut stores = [Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap()];
    let [phone, laptop, tablet] = &mut stores;
    let (secret, groceries) = (add(phone, "the secret"), add(phone, "the groceries"));
    sync(phone, laptop);
    sync(phone, tablet);
    let due = |store: &mut Store, due: Option<lumenna_core::model::Due>| {
        let before = store.snapshot().0.tasks[&groceries.id].clone();
        let after = Task { due, ..before.clone() };
        store.write(|docs| docs.put_task(&after, Some(&before))).unwrap();
    };
    due(phone, Some(lumenna_core::model::Due::on(jiff::civil::date(2027, 4, 1))));
    sync(phone, laptop);
    erase(tablet, &secret);
    // The phone takes it in and takes the date away again, and only then does the laptop.
    sync(phone, tablet);
    due(phone, None);
    for _ in 0..2 {
        sync_all(phone, laptop, tablet);
    }
    for store in stores.iter_mut() {
        assert_eq!(store.snapshot().0.tasks[&groceries.id].due, None);
        assert_eq!(titles(store), ["the groceries"]);
    }
}

#[test]
fn erasing_after_an_edit_no_other_device_has_keeps_what_they_changed_offline() {
    let mut phone = Store::open_in_memory().unwrap();
    let mut laptop = Store::open_in_memory().unwrap();
    let secret = add(&mut phone, "the secret");
    let groceries = add(&mut phone, "the groceries");
    sync(&mut phone, &mut laptop);

    // The phone's own change, which the laptop has not seen, comes before the erasure.
    add(&mut phone, "the post");
    erase(&mut phone, &secret);
    rename(&mut laptop, &groceries, "the groceries for Sunday");

    sync(&mut phone, &mut laptop);
    sync(&mut phone, &mut laptop);
    for store in [&mut phone, &mut laptop] {
        assert_eq!(titles(store), ["the groceries for Sunday", "the post"]);
    }
}

#[test]
fn a_device_two_erasures_behind_keeps_what_it_changed_and_what_was_removed_stays_so() {
    let mut phone = Store::open_in_memory().unwrap();
    let mut laptop = Store::open_in_memory().unwrap();
    let first = add(&mut phone, "the first secret");
    let second = add(&mut phone, "the second secret");
    let removed = add(&mut phone, "removed outright");
    let essay = add(&mut phone, "the essay");
    sync(&mut phone, &mut laptop);

    rename(&mut laptop, &essay, "the essay, renamed offline");
    erase(&mut phone, &first);
    let edit = purge_task(&phone.snapshot().0, removed.id).unwrap();
    phone.apply(&edit).unwrap();
    add(&mut phone, "the post");
    erase(&mut phone, &second);
    sync(&mut phone, &mut laptop);
    sync(&mut phone, &mut laptop);
    for store in [&mut phone, &mut laptop] {
        assert_eq!(titles(store), ["the essay, renamed offline", "the post"]);
    }
}

#[test]
fn a_task_renamed_after_another_device_wrote_in_its_first_name_keeps_the_last() {
    let mut stores = [Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap()];
    let [phone, laptop, tablet] = &mut stores;
    let (first, second) = (add(phone, "the first secret"), add(phone, "the second secret"));
    sync_all(phone, laptop, tablet);
    let essay = add(phone, "the essay");
    sync(phone, laptop);
    erase(tablet, &first);
    // The phone writes its name in the first history begun again, the laptop the one before in
    // the second.
    rename(phone, &essay, "the essay, renamed");
    sync(phone, tablet);
    erase(tablet, &second);
    sync(laptop, tablet);
    for _ in 0..2 {
        sync_all(phone, laptop, tablet);
    }
    for store in stores.iter_mut() {
        assert_eq!(titles(store), ["the essay, renamed"]);
    }
}

#[test]
fn notes_edited_on_both_sides_of_an_erasure_hold_both_edits() {
    let (mut phone, mut laptop) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
    let (secret, essay) = (add(&mut phone, "the secret"), add(&mut phone, "the essay"));
    note(&mut phone, &essay, "Outline.");
    sync(&mut phone, &mut laptop);
    note(&mut laptop, &essay, "Outline. Sources.");
    note(&mut phone, &essay, "Draft. Outline.");
    erase(&mut phone, &secret);
    for _ in 0..2 {
        sync(&mut phone, &mut laptop);
    }
    for store in [&mut phone, &mut laptop] {
        assert_eq!(notes_of(store, &essay), "Draft. Outline. Sources.");
    }
}

/// What a device does, or two of them, in [`devices_erasing_editing_and_syncing_apart_agree_and_lose_nothing`].
/// `on` picks one of what the device holds.
#[derive(Debug, Clone, Copy)]
enum Act {
    Add,
    Rename { on: usize },
    Finish { on: usize },
    Trash { on: usize },
    Restore { on: usize },
    /// Gives it a due date, or takes away the one it has.
    Due { on: usize },
    /// Adds a word to its notes.
    Note { on: usize },
    /// Puts one of the labels on it, or takes it off.
    Label { on: usize, label: usize },
    /// Changes one day of the repeating block, a record kept a key per field.
    Day { day: i8 },
    Setting { hour: i8 },
    Undo,
    Redo,
    /// Really erases one task, deleted first when it is not.
    Erase { on: usize },
    /// Really erases everything deleted.
    EraseDeleted,
    /// Closes the store and opens it again.
    Reopen,
    /// Syncs with the device this many on until neither has anything for the other.
    Sync { with: usize },
    /// One session, which may leave each with something the other lacks.
    SyncOnce { with: usize },
}

fn act() -> impl Strategy<Value = Act> {
    let on = || 0..8usize;
    prop_oneof![
        4 => Just(Act::Add),
        4 => on().prop_map(|on| Act::Rename { on }),
        1 => on().prop_map(|on| Act::Finish { on }),
        2 => on().prop_map(|on| Act::Trash { on }),
        1 => on().prop_map(|on| Act::Restore { on }),
        3 => on().prop_map(|on| Act::Due { on }),
        3 => on().prop_map(|on| Act::Note { on }),
        2 => (on(), 0..2usize).prop_map(|(on, label)| Act::Label { on, label }),
        2 => (0..2i8).prop_map(|day| Act::Day { day }),
        1 => (1..20i8).prop_map(|hour| Act::Setting { hour }),
        2 => Just(Act::Undo),
        1 => Just(Act::Redo),
        4 => on().prop_map(|on| Act::Erase { on }),
        2 => Just(Act::EraseDeleted),
        1 => Just(Act::Reopen),
        5 => (0..2usize).prop_map(|with| Act::Sync { with }),
        3 => (0..2usize).prop_map(|with| Act::SyncOnce { with }),
    ]
}

/// Every value a store holds, by record and field, as one device's edit is told from another's:
/// a set's members and the words of a task's notes each apart, since those merge one by one.
type Values = BTreeMap<(String, String), serde_json::Value>;

/// The words of notes the random test wrote, each one letter over: two put in at one place by two
/// devices may stand with no space between them.
fn words_of(notes: &str) -> Vec<String> {
    let letters: Vec<char> = notes.chars().collect();
    letters.chunk_by(|a, b| a == b).map(|word| word.iter().collect::<String>()).filter(|word| !word.trim().is_empty()).collect()
}

fn values(store: &mut Store) -> Values {
    fn put(values: &mut Values, record: String, fields: serde_json::Value) {
        values.insert((record.clone(), "here".into()), true.into());
        for (field, value) in fields.as_object().unwrap() {
            let parts: Vec<String> = match (field.as_str(), value) {
                ("labels" | "depends", value) => value.as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_owned()).collect(),
                ("notes", value) => words_of(value.as_str().unwrap()),
                _ => {
                    values.insert((record.clone(), field.clone()), value.clone());
                    continue;
                }
            };
            for part in parts {
                values.insert((record.clone(), format!("{field}: {part}")), true.into());
            }
        }
    }
    store.load_all_years().unwrap();
    let now = store.snapshot().0;
    let mut values = Values::new();
    let json = |record: serde_json::Result<serde_json::Value>| record.unwrap();
    now.tasks.iter().for_each(|(id, t)| put(&mut values, format!("tasks/{id}"), json(serde_json::to_value(t))));
    now.completions.iter().for_each(|(id, c)| put(&mut values, format!("completions/{id}"), json(serde_json::to_value(c))));
    now.labels.iter().for_each(|(id, l)| put(&mut values, format!("labels/{id}"), json(serde_json::to_value(l))));
    now.series.iter().for_each(|(id, s)| put(&mut values, format!("series/{id}"), json(serde_json::to_value(s))));
    now.exceptions.iter().for_each(|((id, day), e)| put(&mut values, format!("exceptions/{id}@{day}"), json(serde_json::to_value(e))));
    put(&mut values, "settings/".into(), json(serde_json::to_value(&now.settings)));
    values
}

/// The writes a device knows of, each by its field and its place in that field's.
type Heard = BTreeMap<(String, String), BTreeSet<usize>>;

/// Every write any device made, and which each device has certainly heard of: what says which
/// values may stand in the end.
#[derive(Default)]
struct Writes {
    /// Of each field, what each write gave it, and what its maker knew of the record then, which
    /// it is after. A record taken away is one write, to `here`.
    made: BTreeMap<(String, String), Vec<(serde_json::Value, Heard)>>,
    /// By device.
    known: Vec<Heard>,
    /// What each device held when last looked at.
    held: Vec<Values>,
}

impl Writes {
    /// Notes whatever `device`'s store holds now that it did not before its last act.
    fn note(&mut self, device: usize, now: Values) {
        let before = std::mem::replace(&mut self.held[device], now);
        let now = &self.held[device];
        let absent = serde_json::Value::Null;
        for field in before.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
            let (was, is) = (before.get(field).unwrap_or(&absent), now.get(field).unwrap_or(&absent));
            let here = (field.0.clone(), "here".to_owned());
            if was == is || (*field != here && !now.contains_key(&here)) {
                continue;
            }
            let after = self.known[device].iter().filter(|((record, _), _)| *record == field.0);
            let after = after.map(|(field, writes)| (field.clone(), writes.clone())).collect();
            let made = self.made.entry(field.clone()).or_default();
            made.push((is.clone(), after));
            self.known[device].entry(field.clone()).or_default().insert(made.len() - 1);
        }
    }

    /// Notes that `a` and `b` each know all the other did.
    fn share(&mut self, a: usize, b: usize) {
        let mut both = self.known[a].clone();
        for (field, writes) in &self.known[b] {
            both.entry(field.clone()).or_default().extend(writes);
        }
        self.known[a].clone_from(&both);
        self.known[b] = both;
    }

    /// What may stand in `field`: each write no other was made after, knowing of it. A record
    /// one device took away while another changed it may stand too.
    fn may_stand(&self, field: &(String, String)) -> Vec<serde_json::Value> {
        let made = &self.made[field];
        let over: BTreeSet<usize> = made.iter().filter_map(|(_, after)| after.get(field)).flatten().copied().collect();
        let last = made.iter().enumerate().filter(|(place, _)| !over.contains(place)).map(|(_, write)| write);
        let unheard = |after: &Heard| {
            let of_it = self.made.iter().filter(|((record, _), _)| *record == field.0);
            of_it.into_iter().any(|(field, made)| after.get(field).map_or(0, BTreeSet::len) < made.len())
        };
        last.flat_map(|(value, after)| {
            let changed = field.1 == "here" && value.is_null() && unheard(after);
            std::iter::once(value.clone()).chain(changed.then_some(true.into()))
        })
        .collect()
    }
}

impl Writes {
    /// Notes that `device` really erased something.
    fn erase(&mut self, device: usize) {
        let field = ("erasures".to_owned(), "here".to_owned());
        let made = self.made.entry(field.clone()).or_default();
        made.push((made.len().into(), self.known[device].clone()));
        self.known[device].entry(field).or_default().insert(made.len() - 1);
    }

    /// Whether `stands` is a change to `field` that an erasure had not heard of, and that was then
    /// taken back: the last word on the field is what it was before that change, or nothing. A due
    /// date is written whole, with nothing to say it follows another, so one changed again counts.
    fn taken_back(&self, field: &(String, String), stands: &serde_json::Value) -> bool {
        let made = &self.made[field];
        let over = |after: &Heard, place: usize| after.get(field).is_some_and(|known| known.contains(&place));
        let erasures = self.made.get(&("erasures".to_owned(), "here".to_owned())).map_or(&[][..], Vec::as_slice);
        made.iter().enumerate().filter(|(_, (value, _))| value == stands).any(|(change, _)| {
            let unheard = erasures.iter().any(|(_, heard)| !over(heard, change));
            let was = |value: &serde_json::Value| made[..change].iter().any(|(had, _)| had == value);
            unheard
                && made.iter().enumerate().any(|(back, (value, after))| {
                    let last = !made.iter().any(|(_, after)| over(after, back));
                    last && over(after, change) && (value.is_null() || value.is_object() || was(value))
                })
        })
    }

    /// Whether two devices each really erased something without knowing of the other's.
    fn erased_apart(&self) -> bool {
        let field = ("erasures".to_owned(), "here".to_owned());
        let made = self.made.get(&field).map_or(&[][..], Vec::as_slice);
        let knows = |after: &Heard, place: usize| after.get(&field).is_some_and(|known| known.contains(&place));
        made.iter().enumerate().any(|(b, (_, after_b))| {
            made[..b].iter().enumerate().any(|(a, (_, after_a))| !knows(after_a, b) && !knows(after_b, a))
        })
    }

    /// Whether one device took `record` away while another changed it, so that the removal, that
    /// change or the record without it may stand.
    fn removed_apart(&self, record: &str) -> bool {
        let here = (record.to_owned(), "here".to_owned());
        self.made[&here].iter().enumerate().filter(|(_, (value, _))| value.is_null()).any(|(removal, (_, after))| {
            self.made.iter().filter(|((of, _), _)| of == record).any(|(field, made)| {
                made.iter().enumerate().any(|(write, (_, after_write))| {
                    (field, write) != (&here, removal)
                        && after.get(field).is_none_or(|known| !known.contains(&write))
                        && after_write.get(&here).is_none_or(|known| !known.contains(&removal))
                })
            })
        })
    }
}

/// Every text the store's file holds outside its documents, and every one its documents' history
/// does.
fn kept_text(store: &mut Store, path: &std::path::Path) -> (String, String) {
    let file = rusqlite::Connection::open(path).unwrap();
    let mut beside = String::new();
    for (table, column) in [("local_state", "value"), ("undo", "edit"), ("hydrated", "part")] {
        let mut rows = file.prepare(&format!("SELECT {column} FROM {table}")).unwrap();
        let cells = rows.query_map([], |row| Ok(String::from_utf8_lossy(row.get_ref(0)?.as_bytes()?).into_owned())).unwrap();
        cells.for_each(|cell| beside += &cell.unwrap());
    }
    let mut history = String::new();
    for (_, bytes) in lumenna_store::backup::decode(&store.backup().unwrap()).unwrap().documents {
        for change in automerge::AutoCommit::load(&bytes).unwrap().get_changes(&[]) {
            history += &format!("{:?}", change.decode().operations);
        }
    }
    (beside, history)
}

proptest! {
    // Stores on disk are slow, so few by default; PROPTEST_CASES asks for more.
    #![proptest_config(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES").ok().and_then(|n| n.parse().ok()).unwrap_or(40),
        ..ProptestConfig::default()
    })]

    /// Whatever two or three devices edit, erase and undo apart, and in whatever order they sync:
    /// in the end they hold the same; nothing erased is anywhere, in the documents, their history
    /// or beside them; and every value is one some device gave it that no device wrote over
    /// knowing of it, so nothing made is lost and what one device alone changed is as it left it.
    #[test]
    fn devices_erasing_editing_and_syncing_apart_agree_and_lose_nothing(
        devices in 2..4usize,
        acts in prop::collection::vec((0..3usize, act()), 1..28),
    ) {
        run_apart(devices, &acts)?;
    }
}

fn run_apart(devices: usize, acts: &[(usize, Act)]) -> Result<(), TestCaseError> {
    use lumenna_core::edit::{complete_task, restore_task, trash_task, update_settings};
    let now = jiff::civil::date(2027, 4, 1).at(9, 0, 0, 0).in_tz("Europe/London").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = |device: usize| dir.path().join(format!("{device}.sqlite"));
    let mut stores: Vec<Store> = (0..devices).map(|device| Store::open(&path(device)).unwrap()).collect();

    // What they share before they part: two tasks, two labels, a block, a day of it changed.
    let labels: Vec<_> = ["home", "work"].map(|name| lumenna_core::model::Label::new(name, OrderKey::middle())).into();
    stores[0].write(|docs| labels.iter().try_for_each(|label| docs.put_label(label, None))).unwrap();
    let block = add_block(&mut stores[0], "Deep work");
    let mut words = 0;
    let mut word = |what: &str| {
        words += 1;
        format!("{what}-{words}-")
    };
    for _ in 0..2 {
        add(&mut stores[0], &word("task"));
    }
    let (first, others) = stores.split_first_mut().unwrap();
    others.iter_mut().for_each(|other| sync_through(first, other));
    let start = values(&mut stores[0]);
    let mut writes = Writes { known: vec![BTreeMap::new(); devices], held: vec![Values::new(); devices], ..Writes::default() };
    writes.note(0, start.clone());
    for device in 1..devices {
        writes.held[device].clone_from(&start);
        writes.share(0, device);
    }
    let mut erased = BTreeSet::new();
    // Every word ever given to a task, by task: what must be nowhere once it is erased.
    let mut said: Vec<(lumenna_core::id::TaskId, String)> = Vec::new();

    for &(at, act) in acts {
        let at = at % devices;
        let snapshot = stores[at].snapshot().0;
        let tasks: Vec<&Task> = snapshot.tasks.values().collect();
        let picked = |on: usize| (!tasks.is_empty()).then(|| tasks[on % tasks.len()].clone());
        let changed = |on: usize, change: &dyn Fn(&mut Task)| {
            picked(on).map(|before| {
                let mut after = before.clone();
                change(&mut after);
                update_task(before, after)
            })
        };
        let edit = match act {
            Act::Add => Some(create_task(Task::new(ProjectId::INBOX, word("task"), OrderKey::middle()))),
            Act::Rename { on } => {
                let title = word("task");
                changed(on, &|task| task.title.clone_from(&title))
            }
            Act::Finish { on } => picked(on).and_then(|task| complete_task(&snapshot, task.id, &now).ok()),
            Act::Trash { on } => picked(on).and_then(|task| trash_task(&snapshot, task.id).ok()),
            Act::Restore { on } => picked(on).and_then(|task| restore_task(&snapshot, task.id).ok()),
            Act::Due { on } => {
                let day = i8::try_from(on).unwrap() + 1;
                changed(on, &|task| {
                    task.due = match &task.due {
                        Some(_) => None,
                        None => Some(lumenna_core::model::Due::on(jiff::civil::date(2027, 5, day))),
                    };
                })
            }
            Act::Note { on } => {
                // Sharing no letter with another, so that where one goes in among others no
                // edit is told as part of one and part of the next.
                let number: u32 = word("note").trim_matches(|c: char| !c.is_ascii_digit()).parse().unwrap();
                let note = char::from_u32(0x4e00 + number).unwrap().to_string().repeat(3);
                changed(on, &|task| task.notes = format!("{} {note}", task.notes))
            }
            Act::Label { on, label } => {
                let label = labels[label].id;
                changed(on, &|task| {
                    if !task.labels.remove(&label) {
                        task.labels.insert(label);
                    }
                })
            }
            Act::Day { day } => {
                let key = (block.id, jiff::civil::date(2027, 4, day + 1));
                let after = lumenna_core::model::BlockException {
                    series_id: key.0,
                    original_date: key.1,
                    action: lumenna_core::model::ExceptionAction::Modified(lumenna_core::model::DayChange {
                        title: Some(word("day")),
                        ..Default::default()
                    }),
                };
                let before = snapshot.exceptions.get(&key).cloned();
                let change = lumenna_core::edit::Change::Exception(Box::new(lumenna_core::edit::Transition { before, after: Some(after) }));
                Some(lumenna_core::edit::Edit { description: "Changed a day".into(), changes: vec![change] })
            }
            Act::Setting { hour } => {
                let mut after = snapshot.settings.clone();
                after.all_day_reminder_hour = jiff::civil::time(hour, 0, 0, 0);
                Some(update_settings(snapshot.settings.clone(), after))
            }
            Act::Undo => {
                stores[at].undo().unwrap();
                None
            }
            Act::Redo => {
                stores[at].redo().unwrap();
                None
            }
            Act::Erase { on } => picked(on).and_then(|task| {
                if !task.is_deleted() {
                    stores[at].apply_recorded(&trash_task(&snapshot, task.id).unwrap()).unwrap();
                }
                erased.insert(task.id);
                erase(&mut stores[at], &task);
                writes.erase(at);
                None
            }),
            Act::EraseDeleted => {
                let deleted: Vec<_> = tasks.iter().filter(|task| task.is_deleted()).map(|task| task.id).collect();
                if !deleted.is_empty() {
                    let gone: Vec<String> = deleted.iter().flat_map(|id| Documents::erased_by(&purge_task(&snapshot, *id).unwrap())).collect();
                    stores[at].erase(gone).unwrap();
                    writes.erase(at);
                    erased.extend(deleted);
                }
                None
            }
            Act::Reopen => {
                stores[at] = Store::open(&path(at)).unwrap();
                None
            }
            Act::Sync { with } | Act::SyncOnce { with } => {
                let other = (at + 1 + with % (devices - 1)) % devices;
                let [a, b] = stores.get_disjoint_mut([at, other]).unwrap();
                if matches!(act, Act::Sync { .. }) {
                    sync_through(a, b);
                    writes.share(at, other);
                    prop_assert_eq!(values(a), values(b));
                } else {
                    sync(a, b);
                }
                for device in [at, other] {
                    writes.held[device] = values(&mut stores[device]);
                }
                None
            }
        };
        if let Some(edit) = edit {
            stores[at].apply_recorded(&edit).unwrap();
        }
        let now = values(&mut stores[at]);
        said.extend(stores[at].snapshot().0.tasks.values().flat_map(|task| {
            words_of(&task.notes).into_iter().chain([task.title.clone()]).map(|word| (task.id, word))
        }));
        writes.note(at, now);
    }

    // Until a whole round brings nobody anything.
    let state = |stores: &mut Vec<Store>| -> Vec<_> {
        stores.iter_mut().map(|store| (store.generation().map(str::to_owned), store.sync_heads().unwrap())).collect()
    };
    let mut quiet = false;
    for _ in 0..10 {
        let before = state(&mut stores);
        for (a, b) in (0..devices).flat_map(|b| (0..b).map(move |a| (a, b))) {
            let [a, b] = stores.get_disjoint_mut([a, b]).unwrap();
            sync(a, b);
        }
        if state(&mut stores) == before {
            quiet = true;
            break;
        }
    }
    prop_assert!(quiet, "they never have done");

    let held = values(&mut stores[0]);
    let gone = |record: &str| erased.iter().any(|id| record == format!("tasks/{id}"));
    for (device, store) in stores.iter_mut().enumerate() {
        prop_assert_eq!(&values(store), &held);
        let (beside, history) = kept_text(store, &path(device));
        for (task, word) in said.iter().filter(|(task, _)| erased.contains(task)) {
            prop_assert!(!beside.contains(word), "{word} of {task} is beside the documents");
            prop_assert!(!history.contains(word), "{word} of {task} is in the documents' history");
        }
    }
    for id in &erased {
        prop_assert!(!held.contains_key(&(format!("tasks/{id}"), "here".into())), "{id} is back");
    }
    let absent = serde_json::Value::Null;
    let apart = writes.erased_apart();
    let erasures = writes.made.get(&("erasures".to_owned(), "here".to_owned())).map_or(0, Vec::len);
    // Notes edited on two devices may hold a word twice, but only once one history was begun
    // again on top of another: written into the first, an edit is no longer known for itself.
    for task in stores[0].snapshot().0.tasks.values() {
        let words = words_of(&task.notes);
        let twice = words.iter().collect::<BTreeSet<_>>().len() < words.len();
        prop_assert!(!twice || erasures > 1, "{}'s notes: {}", task.id, task.notes);
    }
    for field in writes.made.keys() {
        let (record, name) = field;
        let here = (record.clone(), "here".to_owned());
        // An erased task takes its completions with it.
        let task = held.get(&(record.clone(), "task_id".into())).or_else(|| Some(&writes.made.get(&(record.clone(), "task_id".into()))?[0].0));
        if record == "erasures" || gone(record) || task.and_then(|id| id.as_str()).is_some_and(|id| gone(&format!("tasks/{id}"))) {
            continue;
        }
        if name != "here" && (!held.contains_key(&here) || writes.removed_apart(record)) {
            continue;
        }
        let stands = held.get(field).unwrap_or(&absent);
        // Which change to what both had stands is not promised here, only that nothing is lost whole;
        // and what one took away without erasing it may be back.
        if apart && (name != "here" || !stands.is_null()) {
            continue;
        }
        let may = writes.may_stand(field);
        // A change taken back again, both apart from an erasure, may stand where a third device
        // had heard of it and not of that: taken back, there was nothing left to write in. So may
        // the removal of a record brought back, and a due date changed again.
        if !may.contains(stands) && devices > 2 && writes.taken_back(field, stands) {
            continue;
        }
        prop_assert!(may.contains(stands), "{record}'s {name} is {stands}, not one of {may:?}");
    }
    Ok(())
}

/// Found by the test above.
#[test]
fn a_day_changed_twice_since_an_erasure_ends_as_the_last_change_left_it() {
    let acts = [
        (2, Act::Day { day: 1 }),
        (1, Act::SyncOnce { with: 0 }),
        (1, Act::Day { day: 1 }),
        (1, Act::SyncOnce { with: 1 }),
        (1, Act::Undo),
        (0, Act::Erase { on: 0 }),
        (1, Act::Sync { with: 0 }),
        (1, Act::Day { day: 1 }),
    ];
    // Between two values given apart the higher actor's may stand, and actors are random.
    for _ in 0..8 {
        run_apart(3, &acts).unwrap();
    }
}
