//! Backups and imports as a file's contents rather than a path — what a browser has.

use lumenna_host::{ExportFormat, Imported, Lumenna, TaskEdit};

fn open() -> (tempfile::TempDir, std::sync::Arc<Lumenna>) {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().join("profile").to_str().unwrap()).unwrap();
    (directory, lumenna)
}

#[test]
fn a_backup_taken_as_bytes_restores_into_another_store_through_import_bytes() {
    let (_one, here) = open();
    here.add_task("Write report").unwrap();
    let file = here.backup_file().unwrap();
    assert!(file.name.starts_with("lumenna-") && file.name.ends_with(".lumbak"), "{}", file.name);

    let (_two, there) = open();
    let imported = there.import_bytes(&file.name, &file.bytes, &[]).unwrap();
    assert!(matches!(imported, Imported::Backup { .. }), "{imported:?}");
    let titles: Vec<String> = there.list_tasks("").unwrap().rows.into_iter().map(|row| row.title).collect();
    assert_eq!(titles, ["Write report"]);
}

#[test]
fn contents_that_are_neither_an_export_nor_a_backup_are_refused() {
    let (_directory, lumenna) = open();
    let refused = lumenna.import_bytes("notes.md", b"not lumenna", &[]).unwrap_err();
    assert!(refused.message().contains("not a Lumenna export"), "{}", refused.message());
}

/// What an import says it did, and its notices.
fn imported(lumenna: &Lumenna, name: &str, bytes: &[u8]) -> (String, Vec<String>) {
    match lumenna.import_bytes(name, bytes, &[]).unwrap() {
        Imported::Export { done } => (done.announcement, done.notices),
        other => panic!("{other:?}"),
    }
}

fn titles(lumenna: &Lumenna, query: &str) -> Vec<String> {
    lumenna.list_tasks(query).unwrap().rows.into_iter().map(|row| row.title).collect()
}

const TODOIST: &str = "TYPE,CONTENT,DESCRIPTION,PRIORITY,INDENT,AUTHOR,RESPONSIBLE,DATE,DATE_LANG,TIMEZONE\n\
    task,Write report @desk,,1,1,,,every monday,en,\ntask,Find the figures,,4,2,,,,en,\ntask,Water plants,,4,1,,,jeden Tag,de,\n";

#[test]
fn another_apps_file_is_imported_once_and_undone_as_one_change() {
    let (_directory, lumenna) = open();
    let (said, notices) = imported(&lumenna, "/home/me/Work.csv", TODOIST.as_bytes());
    assert_eq!(said, "Imported Work.csv from Todoist: 1 project, 3 tasks");
    assert_eq!(
        notices,
        ["1 date could not be read, and is in its task's notes as it was written", "Todoist leaves completed tasks out of the file"]
    );
    assert_eq!(titles(&lumenna, "#Work"), ["Write report", "Find the figures", "Water plants"]);

    let (said, notices) = imported(&lumenna, "Work.csv", TODOIST.as_bytes());
    assert_eq!(said, "Work.csv holds nothing new");
    assert_eq!(notices[0], "3 tasks were here already, and are as they were");
    assert_eq!(titles(&lumenna, "").len(), 3);

    let undone = lumenna.undo().unwrap();
    assert!(undone.announcement.contains("Imported Work.csv"), "{}", undone.announcement);
    assert!(titles(&lumenna, "").is_empty());
    assert!(imported(&lumenna, "Work.csv", TODOIST.as_bytes()).0.contains("3 tasks"));
    assert_eq!(titles(&lumenna, "").len(), 3);
}

#[test]
fn another_apps_file_that_cannot_be_read_is_refused_by_its_name() {
    let (_directory, lumenna) = open();
    let refused = lumenna.import_bytes("Work.csv", b"TYPE,CONTENT,INDENT\ntask,\"Oh,1\n", &[]).unwrap_err();
    assert!(refused.message().starts_with("cannot import Work.csv: line 2 opens a quotation mark"), "{}", refused.message());
}

#[test]
fn an_export_inside_the_profile_is_refused_so_it_cannot_write_over_the_store() {
    let (directory, lumenna) = open();
    lumenna.add_task("Write report").unwrap();
    let store = lumenna.store_path().display().to_string();
    let refused = lumenna.export(ExportFormat::Markdown, Some(store), true).unwrap_err();
    assert!(refused.message().contains("inside the profile directory"), "{}", refused.message());
    let beside = lumenna.path().join("tasks.md").display().to_string();
    assert!(lumenna.export(ExportFormat::Markdown, Some(beside), false).is_err(), "anywhere in it");
    assert_eq!(lumenna.list_tasks("").unwrap().rows.len(), 1, "the store is as it was");
    let outside = directory.path().join("tasks.md").display().to_string();
    lumenna.export(ExportFormat::Markdown, Some(outside), false).unwrap();
}

#[test]
fn device_settings_written_at_once_are_all_kept() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().to_str().unwrap().to_owned();
    drop(Lumenna::open(&path).unwrap());
    // Each writer its own connection, as `lum`, its service and an app are.
    let settings = [("backup-keep", ["3", "4"]), ("backup-every", ["6h", "12h"]), ("clock", ["12-hour", "24-hour"]), ("reminders", ["false", "false"])];
    std::thread::scope(|scope| {
        for (key, values) in settings {
            let path = &path;
            scope.spawn(move || {
                let lumenna = Lumenna::open(path).unwrap();
                for round in 0..50 {
                    lumenna.set_setting(key, values[round % 2]).unwrap();
                }
            });
        }
    });
    let kept = std::fs::read_to_string(directory.path().join("device-settings")).unwrap();
    for (key, _) in settings {
        assert!(kept.lines().any(|line| line.starts_with(&format!("{key}\t"))), "{key} is gone: {kept}");
    }
}

#[test]
fn a_dialog_for_a_backup_or_an_import_admits_the_files_lumenna_makes() {
    use lumenna_records::exports;
    let (_directory, lumenna) = open();
    let extension = |name: &str| name.rsplit_once('.').unwrap().1.to_owned();
    assert_eq!(extension(&lumenna.backup_file().unwrap().name), exports::BACKUP);
    let export = exports::export_name(ExportFormat::Json, jiff::civil::date(2026, 10, 4));
    assert!([extension(&export).as_str(), exports::BACKUP].iter().all(|made| exports::IMPORTABLE.contains(made)));
}

#[test]
fn the_clock_setting_is_none_until_it_is_set() {
    use lumenna_records::proposals::TimeStyle;
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
    assert_eq!(lumenna.clock_setting(), None);
    lumenna.set_setting("clock", "12").unwrap();
    assert_eq!(lumenna.clock_setting(), Some(TimeStyle::TwelveHour));
    lumenna.set_setting("clock", "24-hour").unwrap();
    assert_eq!(lumenna.clock_setting(), Some(TimeStyle::TwentyFourHour));
}

#[test]
fn device_settings_that_cannot_be_read_are_not_written_over() {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
    let file = directory.path().join("device-settings");
    std::fs::write(&file, b"backup-keep\t3\nbackup-dir\t/caf\xe9\n").unwrap();
    assert!(lumenna.set_setting("clock", "12-hour").is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"backup-keep\t3\nbackup-dir\t/caf\xe9\n");
}

#[test]
fn a_todo_txt_exported_changes_nothing_here_and_is_the_same_tasks_anywhere_else() {
    let (_one, here) = open();
    here.add_project("Home Office", None).unwrap();
    here.add_task("Write report #\"Home Office\" @deep_work p1 every monday at 9am").unwrap();
    let add = |text: &str| here.add_task(text).unwrap().affected.tasks[0].clone();
    let (call, rent) = (add("Call"), add("Pay rent p2 every 3 days"));
    imported(&here, "todo.txt", b"Pack the bag id:1 due:2030-01-14\nSocks p:1");
    let bag = here.list_tasks("").unwrap().rows.into_iter().find(|row| row.title == "Pack the bag").unwrap().id;
    let edit = |id: &str, edit: TaskEdit| here.edit_task(id, edit).unwrap();
    edit(&bag, TaskEdit { fields: Some(vec!["Client name=Acme_and co".to_owned(), "2nd phone=/a: b".to_owned(), "Mark=_x".to_owned(), "Share=//server/a".to_owned(), "due=2031-01-01".to_owned(), "rec=1w".to_owned()]), estimate: Some("90m".to_owned()), start: Some("someday".to_owned()), ..TaskEdit::default() });
    edit(&call, TaskEdit { title: Some("Call due:never +1234".to_owned()), deadline: Some("2030-02-01".to_owned()), ..TaskEdit::default() });
    here.complete_task(&call).unwrap();
    let ends = ["see https://example.com/a", "at 10:30", "with _a:b", "in \\x", "of a:", "for @home"];
    for end in ends {
        edit(&add("Some title"), TaskEdit { title: Some(format!("A title {end}")), ..TaskEdit::default() });
    }
    edit(&rent, TaskEdit { project: Some("Home Office".to_owned()), ..TaskEdit::default() });
    let written = |lumenna: &Lumenna| {
        let exported = lumenna.export(ExportFormat::TodoTxt, None, false).unwrap();
        assert!(exported.notices[0].contains("no notes"), "{:?}", exported.notices);
        exported.content.unwrap()
    };
    let list = written(&here);
    assert_eq!(list.lines().count(), 11, "{list}");
    assert!(list.contains("+Home_Office") && list.contains(" p:"), "{list}");

    let (said, notices) = imported(&here, "todo.txt", list.as_bytes());
    assert_eq!((said.as_str(), notices[0].as_str()), ("todo.txt holds nothing new", "11 tasks were here already, and are as they were"));
    assert_eq!(written(&here), list);

    let (_two, there) = open();
    imported(&there, "todo.txt", list.as_bytes());
    assert_eq!(written(&there), list);
    let titles = titles(&there, "");
    assert!(ends.iter().all(|end| titles.contains(&format!("A title {end}"))), "{titles:?}");
}
