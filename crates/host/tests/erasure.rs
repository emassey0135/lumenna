//! Erasing permanently: never what deleting does, asked first, waiting for every device, and
//! taking the automatic backups with it.

mod shared;

use lumenna_core::id::NodeId;
use lumenna_core::model::Device;
use lumenna_host::{Action, ActionKind, Answer, Lumenna, Question};
use shared::sync;

struct Opened {
    directory: tempfile::TempDir,
    lumenna: std::sync::Arc<Lumenna>,
}

/// A profile whose backups go to a folder of its own.
fn open() -> Opened {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().join("profile").to_str().unwrap()).unwrap();
    let backups = directory.path().join("backups");
    lumenna.set_setting("backup-dir", backups.to_str().unwrap()).unwrap();
    Opened { directory, lumenna }
}

impl Opened {
    fn backups(&self) -> Vec<std::path::PathBuf> {
        lumenna_store::backup::list(&self.directory.path().join("backups")).unwrap().into_iter().map(|b| b.path).collect()
    }
}

fn add(lumenna: &Lumenna, text: &str) -> String {
    lumenna.add_task(text).unwrap().affected.tasks[0].clone()
}

fn trashed_actions(lumenna: &Lumenna) -> Vec<Action> {
    lumenna.list_tasks("deleted").unwrap().rows.remove(0).actions
}

fn titles(lumenna: &Lumenna, query: &str) -> Vec<String> {
    lumenna.list_tasks(query).unwrap().rows.into_iter().map(|r| r.title).collect()
}

#[test]
fn a_trashed_task_offers_erasing_permanently_after_deleting_from_the_trash_and_never_first() {
    let opened = open();
    let id = add(&opened.lumenna, "the secret");
    opened.lumenna.trash_task(&id).unwrap();
    let actions = trashed_actions(&opened.lumenna);
    let erase = actions.iter().find(|a| a.kind == ActionKind::ErasePermanently).unwrap();
    assert_eq!(actions.last().map(|a| a.kind), Some(ActionKind::ErasePermanently));
    assert!(!erase.primary, "a menu away, never a row's own");
    assert!(erase.destructive);
    let Question::Confirm { title, message, yes } = &erase.question else { panic!("{:?}", erase.question) };
    assert_eq!(title, "Erase the secret permanently?");
    assert!(message.starts_with("Permanently erase — rebuilds your database and re-syncs all devices."), "{message}");
    assert_eq!(yes, "Erase Permanently");
    // A task not in the trash offers nothing of the kind.
    add(&opened.lumenna, "the groceries");
    let open_actions = &opened.lumenna.list_tasks("").unwrap().rows[0].actions;
    assert!(open_actions.iter().all(|a| a.kind != ActionKind::ErasePermanently));
}

#[test]
fn erasing_permanently_is_done_only_on_a_yes_and_takes_the_task_from_the_history() {
    let opened = open();
    let id = add(&opened.lumenna, "the secret");
    opened.lumenna.trash_task(&id).unwrap();
    let erase = trashed_actions(&opened.lumenna).into_iter().find(|a| a.kind == ActionKind::ErasePermanently).unwrap();
    assert!(!opened.lumenna.act(erase.clone(), Answer::Text { text: String::new() }).unwrap().changed);
    let done = opened.lumenna.act(erase, Answer::Yes).unwrap();
    assert_eq!(done.announcement, "Erased the secret permanently");
    assert!(titles(&opened.lumenna, "deleted").is_empty());
    let backup = opened.lumenna.backup_file().unwrap();
    assert!(!String::from_utf8_lossy(&backup.bytes).contains("the secret"));
}

#[test]
fn erasing_permanently_needs_the_task_in_the_trash() {
    let opened = open();
    let id = add(&opened.lumenna, "the groceries");
    let refused = opened.lumenna.erase_task_permanently(&id).unwrap_err();
    assert!(refused.to_string().contains("not in the trash"), "{refused}");
}

#[test]
fn erasing_waits_for_every_paired_device_to_be_updated_and_says_which_is_not() {
    let opened = open();
    let id = add(&opened.lumenna, "the secret");
    opened.lumenna.trash_task(&id).unwrap();
    let old = Device {
        node_id: NodeId::from_bytes([3; 32]),
        name: "Old Laptop".to_owned(),
        platform: "linux".to_owned(),
        paired_at: lumenna_core::time::now(),
        last_seen: lumenna_core::time::now(),
        schema: 1,
        accounts: Vec::new(),
    };
    opened.lumenna.store().write(|docs| docs.put_device(&old, None)).unwrap();
    let refused = opened.lumenna.erase_task_permanently(&id).unwrap_err();
    assert!(refused.to_string().contains("Old Laptop runs an older version"), "{refused}");
    assert_eq!(titles(&opened.lumenna, "deleted"), ["the secret"], "nothing was erased");
}

#[test]
fn erasing_deletes_the_automatic_backups_and_takes_a_new_one() {
    let opened = open();
    let id = add(&opened.lumenna, "the secret");
    opened.lumenna.backup(None).unwrap();
    // A backup is named to the millisecond, so two in the same one are one file.
    std::thread::sleep(std::time::Duration::from_millis(5));
    opened.lumenna.backup(None).unwrap();
    let before = opened.backups();
    assert_eq!(before.len(), 2);
    opened.lumenna.trash_task(&id).unwrap();
    opened.lumenna.erase_task_permanently(&id).unwrap();
    let after = opened.backups();
    assert_eq!(after.len(), 1, "{after:?}");
    assert!(!before.contains(&after[0]), "a new one");
    let bytes = std::fs::read(&after[0]).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("the secret"));
}

#[test]
fn erasing_everything_deleted_empties_the_trash_for_good() {
    let opened = open();
    for title in ["the first secret", "the second secret"] {
        let id = add(&opened.lumenna, title);
        opened.lumenna.trash_task(&id).unwrap();
    }
    add(&opened.lumenna, "the groceries");
    let done = opened.lumenna.erase_everything_deleted().unwrap();
    assert_eq!(done.announcement, "Erased 2 tasks and the history of everything deleted");
    assert!(titles(&opened.lumenna, "deleted").is_empty());
    assert_eq!(titles(&opened.lumenna, ""), ["the groceries"]);
}

#[test]
fn erasing_everything_deleted_keeps_a_subtask_restored_from_under_its_trashed_parent() {
    let opened = open();
    let parent = add(&opened.lumenna, "the release");
    let child = add(&opened.lumenna, "the notes");
    opened.lumenna.move_task(&child, lumenna_host::MoveTarget::Parent { id: parent.clone() }).unwrap();
    opened.lumenna.trash_task(&parent).unwrap();
    opened.lumenna.restore_task(&child).unwrap();
    let done = opened.lumenna.erase_everything_deleted().unwrap();
    assert_eq!(done.announcement, "Erased 1 task and the history of everything deleted");
    assert_eq!(titles(&opened.lumenna, ""), ["the notes"]);
}

#[test]
fn the_trash_lists_every_deleted_task_that_erasing_everything_deleted_will_erase() {
    let opened = open();
    let done = add(&opened.lumenna, "a done task");
    let later = add(&opened.lumenna, "a later task from tomorrow");
    let someday = add(&opened.lumenna, "an idle task someday");
    opened.lumenna.complete_task(&done).unwrap();
    for id in [&done, &later, &someday] {
        opened.lumenna.trash_task(id).unwrap();
    }
    let mut listed = titles(&opened.lumenna, "deleted");
    listed.sort();
    assert_eq!(listed, ["a done task", "a later task", "an idle task"]);
    assert_eq!(opened.lumenna.list_tasks("deleted & someday").unwrap().rows.len(), 1);
    assert!(titles(&opened.lumenna, "!deleted").is_empty());
    let erased = opened.lumenna.erase_everything_deleted().unwrap();
    assert_eq!(erased.announcement, "Erased 3 tasks and the history of everything deleted");
}

#[test]
fn a_process_sharing_the_profile_deletes_nothing_twice() {
    let opened = open();
    let other = Lumenna::open(opened.lumenna.path().to_str().unwrap()).unwrap();
    let id = add(&opened.lumenna, "the secret");
    opened.lumenna.trash_task(&id).unwrap();
    opened.lumenna.erase_task_permanently(&id).unwrap();
    let after = opened.backups();
    // The other process learns of the erasure, and leaves the new backup alone.
    other.list_tasks("").unwrap();
    assert_eq!(opened.backups(), after);
}

#[test]
fn an_erasure_whose_backups_cannot_be_cleared_is_done_and_said_and_tried_again_by_the_next_process() {
    let opened = open();
    let id = add(&opened.lumenna, "the secret");
    opened.lumenna.trash_task(&id).unwrap();
    let held = opened.lumenna.backup_file().unwrap().bytes;
    // The backup folder is a file now, so nothing there can be listed or removed.
    let backups = opened.directory.path().join("backups");
    let _ = std::fs::remove_dir_all(&backups);
    std::fs::write(&backups, "not a folder").unwrap();

    let done = opened.lumenna.erase_everything_deleted().unwrap();
    assert!(done.changed, "the erasure is done, and said to be");
    assert!(done.notices.iter().any(|n| n.contains("could not be cleared")), "{:?}", done.notices);
    // Nothing after it fails for the folder, and this process does not try again.
    let listed = opened.lumenna.list_tasks("").unwrap();
    assert!(listed.notices.iter().all(|n| !n.contains("could not be cleared")), "{:?}", listed.notices);

    // The next process to open the store clears them, once the folder can be.
    std::fs::remove_file(&backups).unwrap();
    std::fs::create_dir(&backups).unwrap();
    let stale = backups.join("lumenna-20260101T000000.000Z.lumbak");
    std::fs::write(&stale, held).unwrap();
    let next = Lumenna::open(opened.lumenna.path().to_str().unwrap()).unwrap();
    next.list_tasks("").unwrap();
    assert!(!stale.exists(), "the backup from before the erasure is gone");
}

#[test]
fn erasing_in_one_profile_leaves_another_profiles_backups_in_the_same_folder() {
    let here = open();
    let there = Lumenna::open(here.directory.path().join("other").to_str().unwrap()).unwrap();
    there.set_setting("backup-dir", here.directory.path().join("backups").to_str().unwrap()).unwrap();
    add(&there, "the other person's work");
    let id = add(&here.lumenna, "the secret");
    let mine = here.lumenna.backup(None).unwrap().path;
    std::thread::sleep(std::time::Duration::from_millis(5));
    let theirs = there.backup(None).unwrap().path;
    // Neither ours nor readable, so no one's to delete, and said to be there still.
    let unread = here.directory.path().join("backups/lumenna-20200101T000000.000Z.lumbak");
    std::fs::write(&unread, "from a version yet to come").unwrap();

    here.lumenna.trash_task(&id).unwrap();
    let done = here.lumenna.erase_task_permanently(&id).unwrap();
    assert!(!std::path::Path::new(&mine).exists(), "it held what was erased");
    assert!(std::path::Path::new(&theirs).exists(), "another profile's is not this one's to delete");
    assert!(unread.exists());
    assert!(done.notices.iter().any(|n| n.starts_with("1 backup in ")), "{:?}", done.notices);
}

#[test]
fn profiles_sharing_a_folder_each_back_up_when_due_and_keep_their_own() {
    let here = open();
    let there = Lumenna::open(here.directory.path().join("other").to_str().unwrap()).unwrap();
    there.set_setting("backup-dir", here.directory.path().join("backups").to_str().unwrap()).unwrap();
    there.set_setting("backup-keep", "1").unwrap();
    let pause = || std::thread::sleep(std::time::Duration::from_millis(5));
    let mine = here.lumenna.backup(None).unwrap();
    assert_eq!(mine.kept, 1);
    pause();
    assert!(there.back_up_if_due().unwrap().is_some(), "the one there is another profile's");
    pause();
    assert_eq!(there.backup(None).unwrap().kept, 1);
    assert_eq!(here.backups().len(), 2, "one each");
    assert!(std::path::Path::new(&mine.path).exists(), "never pruned for another profile's");
    assert!(here.lumenna.back_up_if_due().unwrap().is_none(), "its own is fresh, whatever is newer");
}

#[test]
fn permanent_erasure_removes_an_interrupted_automatic_backup_without_removing_unrelated_files() {
    for chosen in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(directory.path().join("profile").to_str().unwrap()).unwrap();
        if chosen {
            lumenna.set_setting("backup-dir", directory.path().join("backups").to_str().unwrap()).unwrap();
        }
        let id = add(&lumenna, "the secret");
        lumenna.trash_task(&id).unwrap();
        // Stopped after it was written and before it had its name, and one stopped part way.
        let mut begun = Vec::new();
        for kept in [usize::MAX, 40] {
            let whole = std::path::PathBuf::from(lumenna.backup(None).unwrap().path);
            let bytes = std::fs::read(&whole).unwrap();
            let partial = whole.with_extension("partial");
            std::fs::write(&partial, &bytes[..kept.min(bytes.len())]).unwrap();
            std::fs::remove_file(&whole).unwrap();
            begun.push(partial);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let unrelated = ["film.partial", "lumenna-notes.partial"].map(|name| begun[0].with_file_name(name));
        for path in &unrelated {
            std::fs::write(path, "mine").unwrap();
        }
        let done = lumenna.erase_task_permanently(&id).unwrap();
        assert_eq!(done.notices, Vec::<String>::new());
        assert!(begun.iter().all(|path| !path.exists()), "chosen by the person: {chosen}");
        assert!(unrelated.iter().all(|path| path.exists()));
    }
}

#[test]
fn erasing_one_task_through_the_host_keeps_an_offline_rename_of_another() {
    for everything in [false, true] {
        let (phone, laptop) = (open(), open());
        let secret = add(&phone.lumenna, "the secret");
        let groceries = add(&phone.lumenna, "Groceries");
        phone.lumenna.trash_task(&secret).unwrap();
        sync(&phone.lumenna, &laptop.lumenna);

        let renamed = lumenna_host::TaskEdit { title: Some("Sunday groceries".to_owned()), ..Default::default() };
        laptop.lumenna.edit_task(&groceries, renamed).unwrap();
        if everything {
            phone.lumenna.erase_everything_deleted().unwrap();
        } else {
            phone.lumenna.erase_task_permanently(&secret).unwrap();
        }
        assert!(titles(&phone.lumenna, "deleted").is_empty(), "gone here at once");

        for _ in 0..2 {
            sync(&phone.lumenna, &laptop.lumenna);
        }
        for side in [&phone, &laptop] {
            let mut open = titles(&side.lumenna, "");
            open.sort();
            assert_eq!(open, ["Sunday groceries"], "everything: {everything}");
            assert!(titles(&side.lumenna, "deleted").is_empty());
        }
    }
}

#[test]
fn erasing_everything_deleted_leaves_no_name_of_anything_deleted_but_of_what_was_worked_in() {
    let opened = open();
    let lumenna = &opened.lumenna;
    let task = add(lumenna, "the groceries");
    lumenna.save_template(lumenna_host::Subject::Task, &task, None, Some("a template"), false).unwrap();
    lumenna.delete_template("a template").unwrap();
    lumenna.add_project("a project", None).unwrap();
    lumenna.add_section("a project", "a section").unwrap();
    lumenna.delete_project("a project", false).unwrap();
    lumenna.add_label("a label").unwrap();
    lumenna.delete_label("a label").unwrap();
    lumenna.add_filter("a filter", "today").unwrap();
    lumenna.delete_filter("a filter").unwrap();
    let block = |title: &str| {
        let new = lumenna_host::NewBlock { title: title.to_owned(), kind: "work".to_owned(), date: Some("2099-01-08".to_owned()), at: "9:00".to_owned(), minutes: 45, ..Default::default() };
        lumenna.add_block(new).unwrap();
        let id = lumenna.list_blocks().unwrap().rows.into_iter().find(|row| row.title == title).unwrap().id;
        id.split('@').next().unwrap().to_owned()
    };
    let (idle, worked) = (block("an idle block"), block("a block worked in"));
    let repeats = lumenna_host::BlockEdit { repeat: Some("every day".to_owned()), ..Default::default() };
    lumenna.edit_block(&idle, repeats, lumenna_host::BlockScope::Series).unwrap();
    let otherwise = lumenna_host::BlockEdit { title: Some("a day of it".to_owned()), ..Default::default() };
    lumenna.edit_block(&idle, otherwise, lumenna_host::BlockScope::Occurrence { date: "2099-01-09".to_owned() }).unwrap();
    lumenna.assign(&task, &worked, None, None).unwrap();
    lumenna.delete_block(&idle).unwrap();
    lumenna.delete_block(&worked).unwrap();
    let deleted = || {
        let (snapshot, _) = lumenna.store().snapshot();
        let projects = snapshot.projects.values().filter(|p| p.deleted_at.is_some()).map(|p| p.name.clone());
        let sections = snapshot.sections.values().filter(|s| s.deleted_at.is_some()).map(|s| s.name.clone());
        let labels = snapshot.labels.values().filter(|l| l.deleted_at.is_some()).map(|l| l.name.clone());
        let filters = snapshot.saved_filters.values().filter(|f| f.deleted_at.is_some()).map(|f| f.name.clone());
        let templates = snapshot.templates.values().filter(|t| t.deleted_at.is_some()).map(|t| t.name.clone());
        let blocks = snapshot.series.values().filter(|b| b.deleted_at.is_some()).map(|b| b.title.clone());
        projects.chain(sections).chain(labels).chain(filters).chain(templates).chain(blocks).collect::<Vec<_>>()
    };
    assert_eq!(deleted(), ["a project", "a section", "a label", "a filter", "a template", "an idle block", "a block worked in"]);
    let done = lumenna.erase_everything_deleted().unwrap();
    assert_eq!(done.announcement, "Erased the history of everything deleted");
    assert_eq!(deleted(), ["a block worked in"], "whose time is counted still");
    assert!(lumenna.store().snapshot().0.exceptions.is_empty());
}
