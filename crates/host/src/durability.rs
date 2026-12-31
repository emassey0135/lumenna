//! Backups, restore, export and import.
//!
//! Two kinds of output, kept visibly apart: a **backup** is the whole history,
//! deleted tasks included, and an **export** is the present state with nothing from the
//! trash. What each announces says which it is, because confusing them is how someone emails
//! a "task list" that holds everything they ever deleted.

use std::path::{Path, PathBuf};

use jiff::{Timestamp, ZonedDateTime};
use lumenna_core::edit;
use lumenna_store::export::{self, Imported as ExportFile};
use lumenna_store::{Store, backup};

use crate::error::{LumennaError, Result};
use crate::types::{
    Announced, BackupDone, BackupFile, ExportFormat, Exported, ImportDone, Imported, RestoreDone, SharedEvent,
};
use crate::words::{count_line, to_u32};
use crate::{Lumenna, repaired};

/// How [`Lumenna::export`]'s refusal of a file that exists ends, for a client to add how it is
/// asked to replace one there: the check and the sentence are the surface's alone.
pub const NOT_ASKED_TO_REPLACE: &str = "replacing it was not asked for";

/// How the refusal of a file of no known kind ends.
const NOR_ANOTHERS: &str = "nor a file of another app's that Lumenna can read";

/// The settings that stay on this device.
pub const DEVICE_KEYS: &[&str] = &["backup-dir", "backup-keep", "backup-every", "clock", "reminders", "links", "link-token"];

/// Which generation of the store's history this device's automatic backups were last taken
/// of (empty for the first): the store's own record, so every process on the device acts on
/// an erasure once.
const BACKUPS_OF: &str = "backups-of";

impl Lumenna {
    /// After a real erasure, here or taken in from another device, by this process or another:
    /// the automatic backups, which hold what was erased, are deleted, and a fresh one is
    /// taken of the new history when automatic backups are on. Looked at whenever the store's
    /// generation is not the one last seen, so it costs nothing otherwise.
    ///
    /// Never fails the operation it runs beside: the erasure has happened whatever becomes of
    /// the backups, and an unreachable backup folder must not stop every answer. A failure is
    /// said as a notice, and this process does not try again; `backups-of` stays as it was, so
    /// the next process to open the store does.
    pub(crate) fn follow_erasure(&self, store: &mut Store) {
        let generation = store.generation().unwrap_or_default().to_owned();
        let mut seen = self.generation_seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen.as_deref() == Some(generation.as_str()) {
            return;
        }
        if let Err(error) = self.clear_backups_after_erasure(store, &generation) {
            self.unsaid.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!(
                "The automatic backups could not be cleared after the erasure: {error}. Those \
                 taken before it still hold what was erased; this is tried again the next time \
                 the store is opened"
            ));
        }
        *seen = Some(generation);
    }

    /// What [`follow_erasure`](Self::follow_erasure) does, once per generation on this device.
    fn clear_backups_after_erasure(&self, store: &mut Store, generation: &str) -> Result<()> {
        let backed_up = store.local_value(BACKUPS_OF)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        if backed_up.as_deref().unwrap_or_default() != generation {
            #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
            {
                let policy = self.backup_policy()?;
                let unread = store.remove_backups(&policy)?;
                if unread > 0 {
                    self.unsaid.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!(
                        "{} in {} could not be read, so nothing says it is this store's, and it was left there: \
                         one of this store's may hold what was erased, and is yours to delete",
                        count_line(unread, "backup"),
                        policy.directory.display()
                    ));
                }
                if policy.every.is_some() {
                    store.back_up_to(&policy, Timestamp::now())?;
                }
            }
            // What came of this device's hooks names what they were set off by.
            for (key, _) in store.local_values(crate::HOOK_LOG)? {
                store.remove_local_value(&key)?;
            }
            store.set_local_value(BACKUPS_OF, generation.as_bytes())?;
        }
        Ok(())
    }

    /// Which generation of the store's history this device holds, empty for the first: for a
    /// client that keeps its automatic backups where this process cannot reach (the web's,
    /// in a folder the person chose), to delete them when it moves on after an erasure, as
    /// [`follow_erasure`](Self::follow_erasure) does everywhere else.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn generation(&self) -> Result<String> {
        self.with(|store| Ok(store.generation().unwrap_or_default().to_owned()))
    }

    /// Backs up the whole store now, history included — into the configured directory, or
    /// `to` if given.
    ///
    /// # Errors
    ///
    /// If `to` is inside the profile, or the backup cannot be written.
    pub fn backup(&self, to: Option<String>) -> Result<BackupDone> {
        let mut policy = self.backup_policy()?;
        if let Some(to) = to {
            policy.directory = absolute(Path::new(&to));
            policy.shared = policy.directory != self.own_backup_directory();
            refuse_inside(&self.directory, &policy.directory)?;
        }
        let mut store = self.store();
        let written = store.back_up_to(&policy, Timestamp::now())?;
        let kept = store.backups(&policy)?.len();
        drop(store);
        let path = written.path;
        let mut done = BackupDone {
            announcement: format!("Backed up to {}", path.display()),
            notices: Vec::new(),
            path: path.display().to_string(),
            kept: to_u32(kept),
        };
        done.notices.extend(written.pruning_failed);
        done.notices.extend(cloud_warning(&policy.directory));
        Ok(done)
    }

    /// A backup taken now, as a file's contents rather than a file: for a client that saves
    /// it where the person chooses — the browser, as a download. It is a whole backup, history
    /// and trash included, which [`import_bytes`](Self::import_bytes) or
    /// [`restore`](Self::restore) read back.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn backup_file(&self) -> Result<BackupFile> {
        let bytes = self.store().backup()?;
        Ok(BackupFile {
            announcement: "Backed up, the whole history and the trash included".to_owned(),
            notices: Vec::new(),
            name: backup::file_name(Timestamp::now()),
            bytes,
        })
    }

    /// Takes a backup if the newest is older than the device's `backup-every`, and says
    /// where it went — or nothing, if none was due.
    ///
    /// Every client calls this opportunistically — at launch, before a one-shot command,
    /// hourly in anything resident — because a schedule only exists where something stays
    /// running.
    ///
    /// # Errors
    ///
    /// If a backup was due and could not be written.
    pub fn back_up_if_due(&self) -> Result<Option<String>> {
        let policy = self.backup_policy()?;
        let written = self.store().back_up_if_due(&policy, Timestamp::now())?;
        Ok(written.map(|written| written.path.display().to_string()))
    }

    /// Merges a backup into the store.
    ///
    /// Nothing in the store is lost: what the backup has that the store lacks comes in, and
    /// the rest is left alone. A task deleted after the backup was taken stays deleted.
    ///
    /// # Errors
    ///
    /// If the file cannot be read or is not a backup.
    pub fn restore(&self, path: &str) -> Result<RestoreDone> {
        let file = Path::new(path);
        let bytes = read(file)?;
        if !backup::is_backup(&bytes) {
            return Err(LumennaError::new(format!(
                "{} is not a Lumenna backup; if it is an export, import it instead",
                file.display()
            )));
        }
        self.told(|store| {
            self.merged();
            restore_bytes(store, file, &bytes)
        })
    }

    /// The current state, with no history and nothing from the trash — written to `path`,
    /// or returned as [`Exported::content`] when there is none.
    ///
    /// JSON is complete and is what [`import`](Self::import) reads back. Markdown and org
    /// are task lists for reading; todo.txt is one for other tools, and comes back in; ics is
    /// the blocks, for any calendar.
    ///
    /// # Errors
    ///
    /// If `path` is inside the profile, exists and `replace` is not set, or cannot be written.
    pub fn export(
        &self,
        format: ExportFormat,
        path: Option<String>,
        replace: bool,
    ) -> Result<Exported> {
        let now = ZonedDateTime::now();
        let content = self.with(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            Ok(match format {
                ExportFormat::Json => export::export_json_keeping(&snapshot, now.timestamp(), store.documents()),
                ExportFormat::Markdown => export::markdown(&snapshot, &now),
                ExportFormat::Org => export::org(&snapshot, &now),
                ExportFormat::Ics => export::ics(&snapshot, now.timestamp()),
                ExportFormat::TodoTxt => export::todo_txt(&snapshot, &now),
            })
        })?;
        let notices: Vec<String> = format.leaves_out().map(str::to_owned).into_iter().collect();
        self.exported(format.word(), content, notices, path, replace)
    }

    /// `content`, of the format `word`, written to `path` for the person, or returned as
    /// [`Exported::content`] when there is none.
    ///
    /// # Errors
    ///
    /// If the file cannot be written, or is there already and `replace` is not said.
    pub fn exported(&self, word: &str, content: String, notices: Vec<String>, path: Option<String>, replace: bool) -> Result<Exported> {
        let format = word.to_owned();
        let Some(path) = path else {
            return Ok(Exported { announcement: format!("Exported as {word}"), notices, format, path: None, content: Some(content) });
        };
        let file = Path::new(&path);
        self.write_out(file, &content, replace)?;
        let path = file.display().to_string();
        Ok(Exported { announcement: format!("Exported as {word} to {path}"), notices, format, path: Some(path), content: None })
    }

    /// Writes `content` to `file` for the person, outside the profile.
    fn write_out(&self, file: &Path, content: &str, replace: bool) -> Result<()> {
        // Written over the store itself, or anything beside it, the export would take what it
        // was made from with it.
        if inside(&self.directory, file) {
            return Err(LumennaError::new(format!(
                "{} is inside the profile directory; an export there could overwrite the store \
                 it was made from",
                file.display()
            )));
        }
        if file.exists() && !replace {
            return Err(LumennaError::new(format!("{} already exists, and {NOT_ASKED_TO_REPLACE}", file.display())));
        }
        write_whole(file, content.as_bytes())?;
        Ok(())
    }

    /// An event as a calendar file for somebody else: the block `target` names, or one day of a
    /// repeating one (`<series>@<date>`), its notes with it only where asked. Sent again after a
    /// change, it updates the one they have. Written to `path`, or returned as
    /// [`SharedEvent::content`] when there is none.
    ///
    /// # Errors
    ///
    /// If there is no such block or it does not happen that day, or the file cannot be written.
    pub fn share_block(&self, target: &str, with_notes: bool, path: Option<String>, replace: bool) -> Result<SharedEvent> {
        let now = ZonedDateTime::now();
        let home = now.time_zone().iana_name().map(lumenna_core::model::TzName::new);
        let (name, title, content) = self.with(|store| {
            store.load_all_years()?;
            let snapshot = repaired(store);
            let (block, day) = match lumenna_records::resolve::split_day(target) {
                Ok((block, day)) => (block, Some(lumenna_records::resolve::date(Some(day), &now, snapshot.settings.week_start)?)),
                Err(_) => (target, None),
            };
            let id = lumenna_records::resolve::series_id(&snapshot, block)?;
            let content = export::ics_event(&snapshot, id, day, with_notes, home.as_ref(), now.timestamp())
                .ok_or_else(|| LumennaError::new("that block does not happen that day"))?;
            let title = snapshot.series[&id].title.clone();
            Ok((lumenna_records::exports::event_name(&title), title, content))
        })?;
        let Some(path) = path else {
            return Ok(SharedEvent { announcement: format!("Made a calendar file of {title}"), notices: Vec::new(), name, path: None, content: Some(content) });
        };
        let file = Path::new(&path);
        self.write_out(file, &content, replace)?;
        let path = file.display().to_string();
        Ok(SharedEvent { announcement: format!("Made a calendar file of {title}, {path}"), notices: Vec::new(), name, path: Some(path), content: None })
    }

    /// Reads a file into the store, whichever kind it is: a JSON export, a backup, or a file
    /// another task manager exports (`lumenna-import`).
    ///
    /// Records keep their identifiers, so importing the same file twice changes nothing the
    /// second time. Nothing missing from the file is removed.
    ///
    /// A file that cannot be read until something is said of it comes back as a question
    /// ([`Imported::Asks`]), nothing written; `answers` are what was picked so far.
    ///
    /// # Errors
    ///
    /// If the file cannot be read, or is of no kind that can be imported.
    pub fn import(&self, path: &str, answers: &[String]) -> Result<Imported> {
        self.import_bytes(path, &read(Path::new(path))?, answers)
    }

    /// [`import`](Self::import), from a file's contents rather than its path: what a client
    /// has that was handed a file rather than a name for one — the browser's upload. `name`
    /// is what to call the file in what is said.
    ///
    /// # Errors
    ///
    /// If the contents are of no kind that can be imported.
    pub fn import_bytes(&self, name: &str, bytes: &[u8], answers: &[String]) -> Result<Imported> {
        let file = Path::new(name);
        if backup::is_backup(bytes) {
            return self
                .told(|store| {
                    self.merged();
                    restore_bytes(store, file, bytes)
                })
                .map(|done| Imported::Backup { done });
        }
        if let Some(imported) = self.import_theirs(name, bytes, answers)? {
            return Ok(imported);
        }
        let imported = export_of(name, bytes)?;
        // Told, so a repair the import made necessary is said on its own answer.
        self.told(|store| {
            self.merged();
            let called = file.file_name().unwrap_or(file.as_os_str());
            let report = store.import(&imported, &format!("Imported {}", called.display()))?;
            let announcement = if imported.is_empty() {
                format!("{} holds nothing to import", file.display())
            } else {
                format!(
                    "Imported {}: {} new, {} updated, {} already the same",
                    file.display(),
                    report.created,
                    report.updated,
                    report.unchanged
                )
            };
            let mut done = ImportDone {
                announcement,
                notices: Vec::new(),
                created: to_u32(report.created),
                updated: to_u32(report.updated),
                unchanged: to_u32(report.unchanged),
                skipped: to_u32(report.skipped),
                block: None,
            };
            let unplaced = report.skipped - report.erased;
            if unplaced > 0 {
                done = done.note(format!(
                    "left out {} whose block is in neither the file nor this store",
                    count_line(unplaced, "assignment")
                ));
            }
            if report.erased > 0 {
                done = done.note(format!(
                    "left out {} erased for good here, so that importing does not bring them back",
                    count_line(report.erased, "record")
                ));
            }
            Ok(done)
        })
        .map(|done| Imported::Export { done })
    }
}

/// The JSON export the file `name` holds.
pub(crate) fn export_of(name: &str, bytes: &[u8]) -> Result<ExportFile> {
    let text = std::str::from_utf8(bytes).map_err(|_| LumennaError::new(format!("{name} is not a Lumenna export or backup, {NOR_ANOTHERS}")))?;
    export::parse_json(text).map_err(|error| LumennaError::new(format!("{error}, {NOR_ANOTHERS}")))
}

fn restore_bytes(store: &mut Store, file: &Path, bytes: &[u8]) -> Result<RestoreDone> {
    let restored = store.restore(bytes)?;
    fold_inbox(store)?;
    let announcement = if restored.changed == 0 {
        format!("{} holds nothing this store does not already have", file.display())
    } else {
        format!(
            "Restored from {}: {} brought in changes",
            file.display(),
            count_line(restored.changed, "document")
        )
    };
    let mut done = RestoreDone {
        announcement,
        notices: Vec::new(),
        documents: to_u32(restored.documents),
        changed: to_u32(restored.changed),
        unknown: restored.unknown.clone(),
    };
    if !restored.unknown.is_empty() {
        done = done.note(format!(
            "left out {} this version does not know ({}); a newer Lumenna can restore them",
            count_line(restored.unknown.len(), "document"),
            restored.unknown.join(", ")
        ));
    }
    Ok(done)
}

/// A backup of a store with its own Inbox brings a second Inbox in ([`Store::import`] folds an
/// export's itself).
/// Folding it is the app's doing, not the person's, so it is not recorded for undo.
fn fold_inbox(store: &mut Store) -> Result<()> {
    let edit = edit::adopt_inbox(&repaired(store));
    if !edit.is_empty() {
        store.apply(&edit)?;
    }
    Ok(())
}

/// Writes `contents` to `path` whole or not at all: beside it first, then moved into its place,
/// so a full disk or a process stopped midway leaves the file that was there as it was. A link
/// is followed, and the file replaced keeps its permissions. Where nothing may be made beside it
/// (a system that lets an app at one file alone), it is written in place.
///
/// # Errors
///
/// If the file cannot be written.
pub fn write_whole(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU32, Ordering};
    // Each write's own, among this process's threads and every other process.
    static MADE: AtomicU32 = AtomicU32::new(0);
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let part = target.with_file_name(format!(".lumenna-{}-{}.part", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed)));
    let Ok(mut file) = std::fs::OpenOptions::new().write(true).create_new(true).open(&part) else {
        return std::fs::write(&target, contents);
    };
    let written = (|| {
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        if let Ok(replaced) = std::fs::metadata(&target) {
            std::fs::set_permissions(&part, replaced.permissions())?;
        }
        std::fs::rename(&part, &target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

fn read(file: &Path) -> Result<Vec<u8>> {
    read_file(file).map_err(|error| LumennaError::new(format!("cannot read {}: {error}", file.display())))
}

/// Reads a file the person chose to read in, or that another app opened Lumenna with. A backup or an
/// export of Lumenna's own is as big as it is; any other too big to be taken in is refused before it is
/// read, since a film picked by mistake would take all the memory a braille reader has.
///
/// # Errors
///
/// If it cannot be read, or is too big.
pub fn read_file(file: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut file = std::fs::File::open(file)?;
    let size = file.metadata().map_or(0, |about| about.len());
    let mut bytes = Vec::new();
    file.by_ref().take(1024).read_to_end(&mut bytes)?;
    // An export says it is one as it begins, however it is laid out.
    let begins: String = String::from_utf8_lossy(&bytes).chars().filter(|c| !c.is_whitespace() && *c != '\u{feff}').collect();
    if backup::is_backup(&bytes) || begins.starts_with(&format!("{{\"format\":\"{}\"", lumenna_store::export::FORMAT)) {
        file.read_to_end(&mut bytes)?;
        return Ok(bytes);
    }
    let most = lumenna_import::most_of(&bytes);
    if size <= most as u64 {
        // One that says no size, or grows as it is read, is read no further either.
        file.take((most + 1 - bytes.len()) as u64).read_to_end(&mut bytes)?;
        if bytes.len() <= most {
            return Ok(bytes);
        }
    }
    Err(std::io::Error::other(lumenna_import::too_big()))
}

pub(crate) fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    }
}

/// A path with symbolic links resolved, as far as it exists.
///
/// A backup directory is usually chosen before it exists, so only its nearest existing
/// ancestor can be resolved; the rest is carried over as written. Without that, a link along
/// the way — macOS reaches its temporary and home directories through them — makes a path
/// inside the profile look outside it.
fn resolved(path: &Path) -> PathBuf {
    let path = absolute(path);
    let mut existing = path.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            return rest.iter().rev().fold(real, |acc: PathBuf, part| acc.join(part));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => return path,
        }
    }
}

/// Whether `path` is the profile directory or anything in it.
fn inside(profile: &Path, path: &Path) -> bool {
    resolved(path).starts_with(resolved(profile))
}

/// A backup inside the directory it protects can be lost along with it.
pub(crate) fn refuse_inside(profile: &Path, directory: &Path) -> Result<()> {
    if inside(profile, directory) {
        return Err(LumennaError::new(format!(
            "{} is inside the profile directory; a backup there can be lost along with the \
             store it is meant to protect",
            directory.display()
        )));
    }
    Ok(())
}

/// A sentence saying a directory is probably synced to someone else's server, if it is.
///
/// Never default to a cloud-synced directory, and if the user chooses one, say so plainly
/// rather than silently complying. Recognised by the folder names the common services use;
/// on macOS, Desktop and Documents too, which iCloud syncs when that option is on.
#[must_use]
pub fn cloud_warning(directory: &Path) -> Option<String> {
    let service = cloud_service(directory)?;
    Some(format!(
        "{} looks like it is synced by {service}, so backups there leave this device for \
         someone else's server — with your whole history in them. That is your call to make; \
         it is not where Lumenna puts them by default",
        directory.display()
    ))
}

fn cloud_service(directory: &Path) -> Option<&'static str> {
    const SERVICES: &[(&str, &str)] = &[
        ("mobile documents", "iCloud"),
        ("icloud drive", "iCloud"),
        ("icloud", "iCloud"),
        ("cloudstorage", "a cloud storage service"),
        ("dropbox", "Dropbox"),
        ("onedrive", "OneDrive"),
        ("google drive", "Google Drive"),
        ("googledrive", "Google Drive"),
        ("my drive", "Google Drive"),
        ("nextcloud", "Nextcloud"),
        ("owncloud", "ownCloud"),
        ("pcloud", "pCloud"),
        ("box sync", "Box"),
        ("mega", "MEGA"),
    ];
    for component in directory.components() {
        let name = component.as_os_str().to_string_lossy().to_lowercase();
        // The folder name itself, or it followed by anything that is not part of a word:
        // "OneDrive - Work", "Dropbox (Personal)".
        let names = |folder: &str| {
            name.strip_prefix(folder)
                .is_some_and(|rest| rest.chars().next().is_none_or(|c| !c.is_alphanumeric()))
        };
        if let Some((_, service)) = SERVICES.iter().find(|(folder, _)| names(folder)) {
            return Some(service);
        }
    }
    if cfg!(target_os = "macos")
        && let Some(home) = std::env::var_os("HOME").map(PathBuf::from)
        && ["Desktop", "Documents"].iter().any(|d| directory.starts_with(home.join(d)))
    {
        return Some("iCloud, if Desktop and Documents syncing is on");
    }
    None
}

/// For a backup folder the person gave a browser, which this process cannot list itself:
/// whether a backup is due among the files `names` there, by the default policy (a browser has
/// no device settings of its own).
#[must_use]
pub fn folder_backup_due(names: &[String], now: jiff::Timestamp) -> bool {
    lumenna_store::backup::due_among(names, Some(lumenna_store::backup::Policy::DEFAULT_EVERY), now)
}

/// For such a folder: which of the files `names` to remove, the oldest backups beyond the
/// default number kept. Nothing else there is ever named.
#[must_use]
pub fn folder_backup_surplus(names: &[String]) -> Vec<String> {
    lumenna_store::backup::surplus_among(names, lumenna_store::backup::Policy::DEFAULT_KEEP, Timestamp::now())
}

/// For such a folder, after a real erasure: every backup among the files `names`, each holding
/// what was erased, to delete before one is taken of the new history, as
/// `follow_erasure` deletes a device's own. Nothing else there is ever named.
#[must_use]
pub fn folder_backups(names: &[String]) -> Vec<String> {
    names.iter().filter(|name| backup::taken_from_name(name).is_some()).cloned().collect()
}

/// What a backup folder a browser was given does, in a sentence: when backups are taken there
/// and how many are kept, by the default policy.
#[must_use]
pub fn folder_backup_words() -> String {
    let hours = backup::Policy::DEFAULT_EVERY.as_hours();
    let every = if hours == 24 { "once a day".to_owned() } else { format!("every {}", count_line(usize::try_from(hours).unwrap_or(0), "hour")) };
    format!(
        "While Lumenna is open, it backs up {every} into the folder you choose, and keeps the newest {}.",
        backup::Policy::DEFAULT_KEEP
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_cleared_after_an_erasure_names_every_backup_there_and_nothing_else() {
        let names: Vec<String> =
            ["lumenna-20260110T090000.000Z.lumbak", "notes.txt", "lumenna-20261024T120000.123Z.lumbak", "lumenna-old.lumbak"]
                .map(str::to_owned)
                .into();
        assert_eq!(folder_backups(&names), ["lumenna-20260110T090000.000Z.lumbak", "lumenna-20261024T120000.123Z.lumbak"]);
    }

    #[test]
    fn a_file_far_too_big_to_be_another_apps_is_not_read_and_a_backup_is_whatever_its_size() {
        let folder = tempfile::tempdir().unwrap();
        let of = |name: &str, begins: &[u8], size: u64| {
            use std::io::Write;
            let path = folder.path().join(name);
            let mut file = std::fs::File::create(&path).unwrap();
            file.write_all(begins).unwrap();
            // Empty beyond what it begins with.
            file.set_len(size).unwrap();
            read_file(&path)
        };
        let most = lumenna_import::LARGEST as u64;
        let film = of("film.mp4", b"\0\0\0\x18ftyp", most + 1).unwrap_err().to_string();
        assert!(film.contains("megabytes"), "{film}");
        assert!(of("tasks.csv", b"TYPE,CONTENT", most + 1).is_err());
        assert_eq!(of("tasks.csv", b"TYPE,CONTENT", most).unwrap().len() as u64, most);
        let lumenna = crate::Lumenna::open(folder.path().join("profile").to_str().unwrap()).unwrap();
        let backup = lumenna.backup_file().unwrap().bytes;
        let export = lumenna.export(ExportFormat::Json, None, false).unwrap().content.unwrap().into_bytes();
        for another in ["{\"tasks\":[]}", "TYPE,CONTENT\ntask,Look at lumenna-export"] {
            assert!(of("tasks", another.as_bytes(), most + 1).is_err(), "{another}");
        }
        for begins in [&backup[..], &export[..], b"PK\x03\x04"] {
            assert_eq!(of("own", begins, most + 1).unwrap().len() as u64, most + 1);
        }
        assert!(read_file(&folder.path().join("nowhere")).is_err());
    }

    #[test]
    fn a_file_is_replaced_whole_or_left_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("Tasks.json");
        write_whole(&file, b"first").unwrap();
        write_whole(&file, b"second").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"second");
        // What cannot be put in its place, a folder being there, changes nothing.
        let taken = folder.path().join("taken");
        std::fs::create_dir(&taken).unwrap();
        assert!(write_whole(&taken, b"third").is_err());
        assert!(write_whole(&folder.path().join("nowhere").join("Tasks.json"), b"fourth").is_err());
        let mut left: Vec<_> = std::fs::read_dir(folder.path()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["Tasks.json", "taken"], "nothing half written is left behind");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_replaced_keeps_its_permissions_and_a_link_to_it_stays_one() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let (file, link) = (folder.path().join("Tasks.json"), folder.path().join("link.json"));
        std::fs::write(&file, b"first").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        write_whole(&link, b"second").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"second");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    }

    #[test]
    fn the_common_sync_folders_are_recognised() {
        assert_eq!(cloud_service(Path::new("/Users/me/Dropbox/backups")), Some("Dropbox"));
        assert_eq!(
            cloud_service(Path::new("/Users/me/Library/Mobile Documents/com~apple~CloudDocs")),
            Some("iCloud")
        );
        assert_eq!(cloud_service(Path::new("C:/Users/me/OneDrive - Work/x")), Some("OneDrive"));
        assert_eq!(cloud_service(Path::new("/home/me/.local/share/lumenna-backups")), None);
    }
}
