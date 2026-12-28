//! Backups and imports as a file's contents rather than a path — what a browser has.

use lumenna_host::{ExportFormat, Imported, Lumenna};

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
    let imported = there.import_bytes(&file.name, file.bytes).unwrap();
    assert!(matches!(imported, Imported::Backup { .. }), "{imported:?}");
    let titles: Vec<String> = there.list_tasks("").unwrap().rows.into_iter().map(|row| row.title).collect();
    assert_eq!(titles, ["Write report"]);
}

#[test]
fn contents_that_are_neither_an_export_nor_a_backup_are_refused() {
    let (_directory, lumenna) = open();
    let refused = lumenna.import_bytes("notes.txt", b"not lumenna".to_vec()).unwrap_err();
    assert!(refused.message().contains("not a Lumenna export"), "{}", refused.message());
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
    assert_eq!(exports::IMPORTABLE, [extension(&export).as_str(), exports::BACKUP]);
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
