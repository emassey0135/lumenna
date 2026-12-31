//! Settings, the device's own settings, and undo.

use std::path::{Path, PathBuf};

use lumenna_core::edit;
use lumenna_core::model::{BraillePage, Verbosity};
use lumenna_store::backup::Policy;
use lumenna_store::undo::Step;

use crate::durability::{absolute, refuse_inside};
use crate::error::{LumennaError, Result};
use crate::resolve;
use crate::types::{Announced, Change, Setting, SettingList};
use crate::words::{count_line, time_text};
use crate::{DEVICE_KEYS, Lumenna, cloud_warning, repaired};

impl Lumenna {
    /// What this device signs in with, for Settings' page of it: none in a build that signs in to
    /// nothing by itself (the Apple Watch's).
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn listed_accounts(&self) -> Result<Option<lumenna_records::accounts::AccountList>> {
        #[cfg(feature = "sync")]
        return self.account_list().map(Some);
        #[cfg(not(feature = "sync"))]
        Ok(None)
    }

    /// This device's hooks, for Settings' page of them: none where nothing runs any.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn listed_hooks(&self) -> Result<Option<lumenna_records::hooks::HookList>> {
        #[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
        if self.hands.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return self.hooks().map(Some);
        }
        Ok(None)
    }

    /// Keeps a hook as Settings' questions made it ([`save_hook`](Self::save_hook)).
    ///
    /// # Errors
    ///
    /// As it, or where nothing runs any.
    pub fn keep_hook(&self, hook: lumenna_records::hooks::Hook) -> Result<crate::types::Change> {
        #[cfg(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown"))))]
        return self.save_hook(hook);
        #[cfg(not(all(feature = "sync", not(all(target_family = "wasm", target_os = "unknown")))))]
        {
            let _ = hook;
            Err(LumennaError::new("no hooks run on this device"))
        }
    }

    /// Every setting, in a fixed order — or the one named by `key`. The device's own settings
    /// come last.
    ///
    /// # Errors
    ///
    /// If there is no setting called `key`.
    pub fn settings(&self, key: Option<String>) -> Result<SettingList> {
        let settings = self.with(|store| Ok(repaired(store).settings))?;
        let all: Vec<Setting> = [
            ("cascade-complete-subtasks", settings.cascade_complete_subtasks.to_string()),
            ("show-completed-subtasks", settings.show_completed_subtasks.to_string()),
            (
                "verbosity",
                match settings.verbosity {
                    Verbosity::Terse => "terse".to_owned(),
                    Verbosity::Full => "full".to_owned(),
                },
            ),
            // `HH:MM`, as every time is shown and typed; jiff's own form carries seconds,
            // which nothing here has.
            ("all-day-reminder-hour", time_text(settings.all_day_reminder_hour)),
            ("day-start", time_text(settings.day_window.0)),
            ("day-end", time_text(settings.day_window.1)),
            ("week-start", format!("{:?}", settings.week_start).to_lowercase()),
            ("week-numbers", settings.week_numbers.to_string()),
            ("period", settings.period.as_str().to_owned()),
            ("drawing", settings.drawing.as_str().to_owned()),
            ("braille-cells", settings.braille.cells.to_string()),
            ("braille-lines", settings.braille.lines.to_string()),
            ("braille-contracted", settings.braille.contracted.to_string()),
            ("default-task-reminders", phrases(&settings.default_task_reminders)),
            ("default-block-reminders", phrases(&settings.default_block_reminders)),
            (
                "task-order",
                match settings.task_order {
                    lumenna_core::filter::Sort::Urgency => "urgency".to_owned(),
                    lumenna_core::filter::Sort::Added => "added".to_owned(),
                },
            ),
            ("urgency-weights", weights_phrase(&settings.urgency)),
            ("energy-capacity", settings.energy_capacity.map_or_else(|| "none".to_owned(), length_text)),
            ("best-hours", settings.best_hours.map(range_text).unwrap_or_default()),
            ("worst-hours", settings.worst_hours.map(range_text).unwrap_or_default()),
            ("energy-check-in", settings.energy_check_in.map(time_text).unwrap_or_default()),
            ("briefing", settings.briefing.map(time_text).unwrap_or_default()),
        ]
        .into_iter()
        .map(|(key, value)| described(key, value))
        .chain(self.device_settings()?)
        .collect();

        match key {
            Some(key) => {
                let found = all
                    .into_iter()
                    .find(|setting| setting.key == key)
                    .ok_or_else(|| LumennaError::new(format!("no setting called '{key}'")))?;
                Ok(SettingList {
                    announcement: found.value.clone(),
                    notices: Vec::new(),
                    settings: vec![found],
                })
            }
            None => Ok(SettingList {
                announcement: count_line(all.len(), "setting"),
                notices: Vec::new(),
                settings: all,
            }),
        }
    }

    /// Changes a setting. Most sync to every device; `backup-dir`, `backup-keep`,
    /// `backup-every` and `clock` are this device's alone, and say so.
    ///
    /// # Errors
    ///
    /// If there is no such setting, or the value cannot be read.
    pub fn set_setting(&self, key: &str, value: &str) -> Result<Change> {
        if DEVICE_KEYS.contains(&key) {
            return self.set_device_setting(key, value);
        }
        self.told(|store| {
            let before = repaired(store).settings;
            let mut after = before.clone();
            match key {
                "show-completed-subtasks" => after.show_completed_subtasks = resolve::yes_or_no(value)?,
                "cascade-complete-subtasks" => {
                    after.cascade_complete_subtasks = resolve::yes_or_no(value)?;
                }
                "verbosity" => {
                    after.verbosity = match value.to_lowercase().as_str() {
                        "terse" => Verbosity::Terse,
                        "full" => Verbosity::Full,
                        _ => return Err(LumennaError::new("verbosity is terse or full")),
                    };
                }
                "all-day-reminder-hour" => after.all_day_reminder_hour = resolve::time(value)?,
                "day-start" => after.day_window.0 = resolve::time(value)?,
                "day-end" => after.day_window.1 = resolve::time(value)?,
                "week-start" => {
                    after.week_start = lumenna_parse::date::weekday_of(&value.to_lowercase())
                        .ok_or_else(|| {
                            LumennaError::new(format!("'{value}' is not a day of the week"))
                        })?;
                }
                "week-numbers" => after.week_numbers = resolve::yes_or_no(value)?,
                "period" => {
                    after.period = lumenna_core::period::Period::read(value).ok_or_else(|| LumennaError::new("a week, month, quarter or year is shown"))?;
                }
                "drawing" => {
                    after.drawing = lumenna_core::model::Drawn::read(value).ok_or_else(|| LumennaError::new("days and weeks are drawn automatic, always or never"))?;
                }
                "braille-cells" => after.braille.cells = whole(value, BraillePage::CELLS, "the cells in a braille line are")?,
                "braille-lines" => after.braille.lines = whole(value, BraillePage::LINES, "the lines on a braille page are")?,
                "braille-contracted" => after.braille.contracted = resolve::yes_or_no(value)?,
                "default-task-reminders" => after.default_task_reminders = triggers(value, false)?,
                "default-block-reminders" => after.default_block_reminders = triggers(value, true)?,
                "urgency-weights" => after.urgency = weights(value)?,
                "energy-capacity" => {
                    after.energy_capacity = match value.trim().to_lowercase().as_str() {
                        "" | "none" | "no limit" | "off" => None,
                        _ => match resolve::minutes(value)? {
                            0 => None,
                            minutes => Some(minutes),
                        },
                    };
                }
                "best-hours" => after.best_hours = range(value)?,
                "worst-hours" => after.worst_hours = range(value)?,
                "energy-check-in" | "briefing" => {
                    let time = match value.trim().to_lowercase().as_str() {
                        "" | "off" | "never" | "none" => None,
                        _ => Some(resolve::time(value)?),
                    };
                    if key == "briefing" { after.briefing = time } else { after.energy_check_in = time }
                }
                "task-order" => {
                    after.task_order = match value.to_lowercase().as_str() {
                        "urgency" => lumenna_core::filter::Sort::Urgency,
                        "added" => lumenna_core::filter::Sort::Added,
                        _ => return Err(LumennaError::new("task order is urgency or added")),
                    };
                }
                other => return Err(LumennaError::new(format!("no setting called '{other}'"))),
            }
            let change = edit::update_settings(before, after);
            if change.is_empty() {
                return Ok(Change::unchanged("nothing changed"));
            }
            store.apply_recorded(&change)?;
            Ok(Change::announced(changed_to(key, value), &change))
        })
    }

    /// Undoes the last change made on this device.
    ///
    /// The history is this device's alone and survives restarts, so this reverses what the
    /// last command did whichever client did it. Anything changed since by something else is
    /// kept, and each such field is a notice. Always announced: without a visual channel, an
    /// undo that did less than asked can go unnoticed for minutes.
    ///
    /// # Errors
    ///
    /// If the history or the store cannot be read.
    pub fn undo(&self) -> Result<Change> {
        self.step(false)
    }

    /// Redoes the change most recently undone.
    ///
    /// # Errors
    ///
    /// If the history or the store cannot be read.
    pub fn redo(&self) -> Result<Change> {
        self.step(true)
    }
}

impl Lumenna {
    fn step(&self, redo: bool) -> Result<Change> {
        self.told(|store| {
            let taken = if redo { store.redo()? } else { store.undo()? };
            Ok(match taken {
                Step::Nothing => {
                    Change::unchanged(if redo { "nothing to redo" } else { "nothing to undo" })
                }
                Step::Unreadable => Change::unchanged(
                    "the last change was saved by a different version of Lumenna and cannot \
                     be reversed by this one; it has been set aside, and the one before it is \
                     next",
                ),
                Step::Done(reverted) => {
                    let verb = if redo { "Redid" } else { "Undid" };
                    let mut change = Change::announced(
                        format!("{verb}: {}", reverted.description),
                        &reverted.applied,
                    );
                    if reverted.applied.is_empty() && reverted.kept.is_empty() {
                        change = change.note("it was already that way");
                    }
                    for kept in reverted.kept {
                        change = change.note(kept);
                    }
                    change
                }
            })
        })
    }

    /// Where this device's own settings live: a file in the profile directory, never in a
    /// document, because they are about this machine and must not sync. Where this
    /// laptop keeps its backups means nothing on a phone.
    fn device_settings_path(&self) -> PathBuf {
        self.directory.join("device-settings")
    }

    /// A setting that belongs to this device alone.
    pub(crate) fn device_setting(&self, key: &str) -> Option<String> {
        let text = std::fs::read_to_string(self.device_settings_path()).ok()?;
        text.lines()
            .filter_map(|line| line.split_once('\t'))
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_owned())
    }

    /// Writes a device setting; `None` puts it back to its default. One writer at a time among
    /// this device's processes, the file replaced whole: read, changed and written back with
    /// another between, it would lose the other's setting.
    pub(crate) fn write_device_setting(&self, key: &str, value: Option<&str>) -> Result<()> {
        // Let go of as it is dropped. Where a file cannot be locked, written all the same.
        let lock = std::fs::File::create(self.directory.join("device-settings.lock"));
        let _held = lock.ok().filter(|file| file.lock().is_ok());
        let text = match std::fs::read_to_string(self.device_settings_path()) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            // Taken for empty, every other setting in it would go.
            Err(error) => return Err(LumennaError::new(format!("this device's settings could not be read: {error}"))),
        };
        let mut lines: Vec<String> = text
            .lines()
            .filter(|line| line.split_once('\t').is_some_and(|(k, _)| k != key))
            .map(ToOwned::to_owned)
            .collect();
        if let Some(value) = value {
            lines.push(format!("{key}\t{value}"));
        }
        let mut body = lines.join("\n");
        if !body.is_empty() {
            body.push('\n');
        }
        crate::durability::write_whole(&self.device_settings_path(), body.as_bytes())?;
        Ok(())
    }

    /// Where backups go when nothing says otherwise: beside the profile directory, never
    /// inside it.
    ///
    /// Backups belong outside the live database's directory, so that a bug that corrupts
    /// one cannot take both, and inside the platform data directory rather than anywhere a
    /// cloud service syncs. A sibling of the profile is both. `LUMENNA_BACKUP_DIR` overrides
    /// it, which is mostly for tests and for anyone running a second profile.
    #[must_use]
    pub fn default_backup_directory(&self) -> PathBuf {
        if let Some(explicit) = std::env::var_os("LUMENNA_BACKUP_DIR") {
            return PathBuf::from(explicit);
        }
        self.own_backup_directory()
    }

    /// The folder beside the profile, named for it, which no other profile's backups go to.
    pub(crate) fn own_backup_directory(&self) -> PathBuf {
        let name = self
            .directory
            .file_name()
            .map_or_else(|| "lumenna".to_owned(), |n| n.to_string_lossy().into_owned());
        self.directory.parent().map_or_else(
            || self.directory.join("..").join(format!("{name}-backups")),
            |parent| parent.join(format!("{name}-backups")),
        )
    }

    /// The backup policy in force on this device.
    ///
    /// # Errors
    ///
    /// If a stored device setting cannot be read — which only a hand-edited file produces.
    pub fn backup_policy(&self) -> Result<Policy> {
        let directory = self
            .device_setting("backup-dir")
            .map_or_else(|| self.default_backup_directory(), PathBuf::from);
        let keep = match self.device_setting("backup-keep") {
            Some(text) => parse_keep(&text)?,
            None => Policy::DEFAULT_KEEP,
        };
        let every = match self.device_setting("backup-every") {
            Some(text) => parse_every(&text)?,
            None => Some(Policy::DEFAULT_EVERY),
        };
        let shared = directory != self.own_backup_directory();
        Ok(Policy { directory, shared, keep, every })
    }

    /// The clock this device's own `clock` setting says, for a client whose platform has none to
    /// follow; none while it was never set.
    #[must_use]
    pub fn clock_setting(&self) -> Option<lumenna_records::proposals::TimeStyle> {
        use lumenna_records::proposals::TimeStyle;
        match self.device_setting("clock")?.as_str() {
            "12-hour" => Some(TimeStyle::TwelveHour),
            _ => Some(TimeStyle::TwentyFourHour),
        }
    }

    /// Whether an app that always runs here goes on syncing behind the others, on until it is
    /// turned off: a braille reader's `background` setting (`BackgroundKind::ReaderSync`), which
    /// that app offers and keeps here, since the reader has nowhere of its own for it.
    #[must_use]
    pub fn syncs_behind(&self) -> bool {
        self.device_setting(lumenna_records::background::KEY).as_deref() != Some("false")
    }

    /// Keeps whether an app that always runs here goes on syncing behind the others.
    ///
    /// # Errors
    ///
    /// If it cannot be written: what was kept stands.
    pub fn set_syncs_behind(&self, on: bool) -> Result<()> {
        self.write_device_setting(lumenna_records::background::KEY, (!on).then_some("false"))
    }

    /// The device settings' current values.
    fn device_settings(&self) -> Result<Vec<Setting>> {
        let policy = self.backup_policy()?;
        let mut settings = vec![
            described("backup-dir", policy.directory.display().to_string()),
            described("backup-keep", policy.keep.to_string()),
            described(
                "backup-every",
                policy.every.map_or_else(
                    || "off".to_owned(),
                    |every| {
                        let hours = every.as_hours();
                        if hours % 24 == 0 {
                            format!("{}d", hours / 24)
                        } else {
                            format!("{hours}h")
                        }
                    },
                ),
            ),
            // For a client with no clock setting of its own to follow, as a terminal has none.
            described("clock", self.device_setting("clock").unwrap_or_else(|| "24-hour".to_owned())),
            described("reminders", self.device_setting("reminders").unwrap_or_else(|| "true".to_owned())),
        ];
        // On is having a token, so there is never one without the other.
        let token = self.device_setting("link-token");
        settings.push(described("links", token.is_some().to_string()));
        settings.extend(token.map(|token| described("link-token", token)));
        Ok(settings)
    }

    fn set_device_setting(&self, key: &str, value: &str) -> Result<Change> {
        let mut notices = Vec::new();
        match key {
            "backup-dir" => {
                // "default", or a line left empty, as a device that types the folder empties it.
                if value.trim().is_empty() || value.trim().eq_ignore_ascii_case("default") {
                    self.write_device_setting(key, None)?;
                } else {
                    let directory = absolute(Path::new(value));
                    refuse_inside(&self.directory, &directory)?;
                    self.write_device_setting(key, Some(&directory.display().to_string()))?;
                    // Say this where the location is chosen, not in documentation.
                    notices.push(
                        "backups hold your whole history, including every task you have \
                         deleted; keep them somewhere only you can read"
                            .to_owned(),
                    );
                    notices.extend(cloud_warning(&directory));
                }
            }
            "backup-keep" => {
                let keep = parse_keep(value)?;
                self.write_device_setting(key, Some(&keep.to_string()))?;
            }
            "backup-every" => {
                parse_every(value)?;
                self.write_device_setting(key, Some(&value.trim().to_lowercase()))?;
            }
            "reminders" => {
                let on = resolve::yes_or_no(value)?;
                self.write_device_setting(key, if on { None } else { Some("false") })?;
            }
            "clock" => {
                let clock = match value.trim().to_lowercase().as_str() {
                    "24-hour" | "24" => "24-hour",
                    "12-hour" | "12" => "12-hour",
                    _ => return Err(LumennaError::new("clock is 24-hour or 12-hour")),
                };
                self.write_device_setting(key, Some(clock))?;
            }
            "links" => match (resolve::yes_or_no(value)?, self.device_setting("link-token")) {
                (true, None) => self.write_device_setting("link-token", Some(&lumenna_core::id::secret()))?,
                (true, Some(_)) => {}
                (false, _) => self.write_device_setting("link-token", None)?,
            },
            "link-token" => {
                if self.device_setting(key).is_none() {
                    return Err(LumennaError::new("turn on links from other apps first"));
                }
                // Emptied for a new one, or typed as the apps have it already.
                let token = match value.trim() {
                    "" | "new" => lumenna_core::id::secret(),
                    typed if typed.len() >= lumenna_records::links::SHORTEST_TOKEN && typed.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) => typed.to_owned(),
                    _ => {
                        return Err(LumennaError::new(format!(
                            "a link token is at least {} letters and digits; leave it empty for a new one",
                            lumenna_records::links::SHORTEST_TOKEN
                        )));
                    }
                };
                self.write_device_setting(key, Some(&token))?;
            }
            other => return Err(LumennaError::new(format!("no setting called '{other}'"))),
        }
        let effective = self
            .device_settings()?
            .into_iter()
            .find(|setting| setting.key == key)
            .map_or_else(|| value.to_owned(), |setting| setting.value);
        let mut change = Change::local(format!("{}, on this device only", changed_to(key, &effective)));
        change.notices = notices;
        Ok(change)
    }
}

/// How many backups to keep: a whole number, at least one.
///
/// # Errors
///
/// If it is not.
pub fn parse_keep(text: &str) -> Result<usize> {
    text.trim()
        .parse::<usize>()
        .ok()
        .filter(|n| *n >= 1)
        .ok_or_else(|| LumennaError::new(format!("'{text}' is not a number of backups to keep")))
}

/// A whole number of `taken`: "the cells in a braille line are 20 to 100, not '9'" where it is none, `what` being how that begins.
fn whole(text: &str, taken: std::ops::RangeInclusive<u32>, what: &str) -> Result<u32> {
    let number = text.trim().parse().ok().filter(|n| taken.contains(n));
    number.ok_or_else(|| LumennaError::new(format!("{what} {} to {}, not '{}'", taken.start(), taken.end(), text.trim())))
}

/// How often a backup is due: `24h`, `7d`, a bare number of hours, or `off`.
///
/// # Errors
///
/// If it is none of those.
pub fn parse_every(text: &str) -> Result<Option<jiff::SignedDuration>> {
    let text = text.trim().to_lowercase();
    if matches!(text.as_str(), "off" | "never" | "no") {
        return Ok(None);
    }
    let (number, hours_per) = match text.strip_suffix('d') {
        Some(days) => (days, 24),
        None => (text.strip_suffix('h').unwrap_or(&text), 1),
    };
    number
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .and_then(|n| n.checked_mul(hours_per))
        .and_then(jiff::SignedDuration::try_from_hours)
        .map(Some)
        .ok_or_else(|| {
            LumennaError::new(format!(
                "'{text}' is not an interval; say something like 24h, 7d, or off"
            ))
        })
}

/// What a change of a setting says: its name as a settings screen gives it, then the value,
/// an option's by its own words ("Completing a task completes its subtasks: Off").
fn changed_to(key: &str, value: &str) -> String {
    let setting = described(key, value.to_owned());
    let value = setting.options.iter().find(|o| o.id.eq_ignore_ascii_case(value.trim())).map_or(value, |o| o.title.as_str());
    let title = if setting.title.is_empty() { key } else { setting.title.as_str() };
    format!("{title}: {value}")
}

/// A setting with what every settings screen says of it: its name, its control, what it
/// can be, whether it syncs. Nine clients each had their own copy of this table.
/// What a time setting takes.
const TIME: &str = lumenna_records::fields::TIME_HINT;

fn described(key: &str, value: String) -> Setting {
    use crate::types::SettingKind as K;
    let options = |pairs: &[(&str, &str)]| -> Vec<crate::actions::Choice> {
        pairs
            .iter()
            .map(|(id, title)| crate::actions::Choice { id: (*id).to_owned(), title: (*title).to_owned(), ..Default::default() })
            .collect()
    };
    let weekdays = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    let (title, kind, options, hint) = match key {
        "cascade-complete-subtasks" => (
            "Completing a task completes its subtasks",
            K::Toggle,
            options(&[("true", "On"), ("false", "Off")]),
            "",
        ),
        "show-completed-subtasks" => (
            "Show completed subtasks",
            K::Toggle,
            options(&[("true", "On"), ("false", "Off")]),
            "Under their task, checked, in lists that leave completed tasks out.",
        ),
        "verbosity" => ("Announcements", K::Choice, options(&[("full", "Full sentences"), ("terse", "Terse")]), ""),
        "all-day-reminder-hour" => ("All-day reminders at", K::Time, Vec::new(), TIME),
        "day-start" => ("Day starts", K::Time, Vec::new(), TIME),
        "day-end" => ("Day ends", K::Time, Vec::new(), TIME),
        "week-start" => (
            "Week starts on",
            K::Choice,
            weekdays
                .iter()
                .map(|day| crate::actions::Choice {
                    id: (*day).to_owned(),
                    title: format!("{}{}", day[..1].to_uppercase(), &day[1..]),
                    ..Default::default()
                })
                .collect(),
            "",
        ),
        "week-numbers" => (
            "Week numbers",
            K::Toggle,
            options(&[("true", "On"), ("false", "Off")]),
            "In Weeks and Months. Weeks starting on Monday are numbered as calendars in Europe number them (ISO), any others from the week with 1 January.",
        ),
        "period" => (
            "Weeks and Months opens on",
            K::Choice,
            options(&[("week", "Week"), ("month", "Month"), ("quarter", "Quarter"), ("year", "Year")]),
            "",
        ),
        "braille-cells" => ("Cells in a braille line", K::Number, Vec::new(), "20 to 100: as many as your embosser puts in a line."),
        "braille-lines" => ("Lines on a braille page", K::Number, Vec::new(), "10 to 60, the last of them for the page's number."),
        "braille-contracted" => ("Contracted braille", K::Toggle, options(&[("true", "On"), ("false", "Off")]), "Unified English Braille either way."),
        "drawing" => (
            "Days and weeks drawn to scale",
            K::Choice,
            options(&[("automatic", "Automatic"), ("always", "Always"), ("never", "Never")]),
            "Beside their lists. Automatic leaves the drawing out of a screen explored by touch with a screen reader, which reads the list and would find nothing in it.",
        ),
        "backup-every" => (
            "Automatic backups",
            K::Choice,
            options(&[("12h", "Every 12 hours"), ("1d", "Every day"), ("7d", "Every week"), ("off", "Off")]),
            "A backup holds your whole history, including every task you deleted. It stays on this device.",
        ),
        "backup-keep" => ("Backups kept", K::Number, Vec::new(), ""),
        "backup-dir" => ("Backups go to", K::Folder, Vec::new(), "Empty for the default folder."),
        "reminders" => (
            "Reminders on this device",
            K::Toggle,
            options(&[("true", "On"), ("false", "Off")]),
            "Off silences them here alone; every other device still gives them.",
        ),
        "default-task-reminders" => (
            "Reminders for a task with a due date",
            K::Line,
            Vec::new(),
            "Such as 30m before, or at due; several separated by commas. Empty for none. A task with reminders of its own takes those instead.",
        ),
        "default-block-reminders" => (
            "Reminders for a block",
            K::Line,
            Vec::new(),
            "Such as 5m before start, or at end; several separated by commas. Empty for none. A block with reminders of its own takes those instead.",
        ),
        "task-order" => (
            "Task lists are in",
            K::Choice,
            options(&[("urgency", "Most urgent first"), ("added", "The order added")]),
            "A subtask stays under its task either way. A list's query can end in sort: urgency or sort: added to choose for itself.",
        ),
        "urgency-weights" => (
            "How urgency is weighed",
            K::Line,
            Vec::new(),
            "What each part adds to a task's urgency, which orders suggestions: due (the most, at a week overdue), priority (p1 to p4), age (the most, at a year), started, blocking, blocked, in a block today. A part left out, or the whole line empty, takes its default.",
        ),
        "links" => (
            "Other apps can run commands by link",
            K::Toggle,
            options(&[("true", "On"), ("false", "Off")]),
            "Any app can always open Lumenna or add a task with a link, such as lumenna://add?text=Buy%20milk. On, an app given the link token can run commands too, and read what they answer.",
        ),
        "link-token" => (
            "Link token",
            K::Line,
            Vec::new(),
            "Goes in a link that runs a command, as token=. Whoever has it can read and change your tasks on this device, so give it only to apps you trust. Empty it for a new one, which shuts out the apps that had the old.",
        ),
        "clock" => ("Clock", K::Choice, options(&[("12-hour", "12-hour"), ("24-hour", "24-hour")]), ""),
        "energy-capacity" => (
            "A usual day has room for",
            K::Choice,
            lumenna_records::energy::capacity_options()
                .into_iter()
                .map(|(id, title)| crate::actions::Choice { id, title, ..Default::default() })
                .collect(),
            "How much work Plan the Day plans on a usual day: a task rated high energy counts double, low half. Half of it on a day you say you are low, half again on a high one. No limit plans as much as your blocks hold.",
        ),
        "best-hours" => (
            "Your energy is best",
            K::Line,
            Vec::new(),
            "A time of day, such as 9am to noon: demanding work is planned in the blocks that start then. Empty for none. A block marked best or worst says so itself.",
        ),
        "worst-hours" => (
            "Your energy is worst",
            K::Line,
            Vec::new(),
            "A time of day, such as 2pm to 4pm: light work is planned in the blocks that start then. Empty for none.",
        ),
        "energy-check-in" => (
            "Ask how your energy is at",
            K::Line,
            Vec::new(),
            "A time, such as 8:30am, to be asked each day, until you say. Empty never asks.",
        ),
        "briefing" => (
            "Give the day's briefing at",
            K::Line,
            Vec::new(),
            "A time, such as 7:30am, to be told each day how many blocks it has, the hours booked and free, and what is due. Looking Ahead opens from it. Empty never does.",
        ),
        _ => ("", K::Choice, Vec::new(), ""),
    };
    Setting {
        key: key.to_owned(),
        value,
        title: title.to_owned(),
        kind,
        options,
        syncs: !DEVICE_KEYS.contains(&key),
        hint: hint.to_owned(),
    }
}

/// A length as a setting shows it: `4h`, `90m`.
fn length_text(minutes: u32) -> String {
    if minutes.is_multiple_of(60) { format!("{}h", minutes / 60) } else { format!("{minutes}m") }
}

/// A time of day as its setting shows it: "09:00 to 12:00".
fn range_text(range: lumenna_core::energy::TimeRange) -> String {
    format!("{} to {}", time_text(range.start), time_text(range.end))
}

/// A time of day as typed: "9am to noon", "09:00-12:00", or empty for none.
fn range(text: &str) -> Result<Option<lumenna_core::energy::TimeRange>> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let lower = text.to_lowercase();
    let (start, end) = lower
        .split_once(" to ")
        .or_else(|| lower.split_once(" - "))
        .or_else(|| lower.split_once('-'))
        .ok_or_else(|| LumennaError::new(format!("'{text}' is not a time of day; say something like 9am to noon")))?;
    let (start, end) = (resolve::time(start)?, resolve::time(end)?);
    if end <= start {
        return Err(LumennaError::new(format!("'{text}' ends before it starts")));
    }
    Ok(Some(lumenna_core::energy::TimeRange { start, end }))
}

/// Triggers as the defaults' setting shows them: "5m before start, at end".
fn phrases(triggers: &[lumenna_core::model::Trigger]) -> String {
    triggers.iter().map(crate::reminders::trigger_phrase).collect::<Vec<_>>().join(", ")
}

/// The defaults' setting read back: phrases separated by commas, or empty for none.
fn triggers(text: &str, block: bool) -> Result<Vec<lumenna_core::model::Trigger>> {
    text.split(',')
        .map(str::trim)
        .filter(|phrase| !phrase.is_empty() && !phrase.eq_ignore_ascii_case("none"))
        .map(|phrase| crate::reminders::parse_trigger(phrase, block))
        .collect()
}

/// The urgency weights as the setting says them: "due 12, priority 6 3.9 1.8 0, age 2, …".
fn weights_phrase(c: &lumenna_core::urgency::Coefficients) -> String {
    let [p1, p2, p3, p4] = c.priority;
    format!(
        "due {}, priority {p1} {p2} {p3} {p4}, age {}, started {}, blocking {}, blocked {}, in a block today {}",
        c.due, c.age, c.started, c.blocking, c.blocked, c.assigned_today
    )
}

/// Reads the urgency weights' line: parts separated by commas, each a name and its number
/// (priority four, p1 first). A part left out takes its default.
fn weights(value: &str) -> Result<lumenna_core::urgency::Coefficients> {
    let mut c = lumenna_core::urgency::Coefficients::default();
    for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let split = part.find(|ch: char| ch == '-' || ch == '+' || ch.is_ascii_digit() || ch == '.').unwrap_or(part.len());
        let (name, numbers) = part.split_at(split);
        let numbers: Vec<f32> = numbers
            .split_whitespace()
            .map(|n| n.parse::<f32>().ok().filter(|n| n.is_finite()))
            .collect::<Option<_>>()
            .ok_or_else(|| LumennaError::new(format!("'{part}' needs a number after its name, such as due 12")))?;
        let one = || match numbers.as_slice() {
            [n] => Ok(*n),
            _ => Err(LumennaError::new(format!("'{part}' takes one number"))),
        };
        match name.trim().to_lowercase().as_str() {
            "due" => c.due = one()?,
            "age" => c.age = one()?,
            "started" => c.started = one()?,
            "blocking" => c.blocking = one()?,
            "blocked" => c.blocked = one()?,
            "in a block today" => c.assigned_today = one()?,
            "priority" => {
                c.priority = <[f32; 4]>::try_from(numbers.as_slice())
                    .map_err(|_| LumennaError::new("priority takes four numbers, p1 to p4, such as priority 6 3.9 1.8 0"))?;
            }
            other => {
                return Err(LumennaError::new(format!(
                    "'{other}' is not part of urgency: due, priority, age, started, blocking, blocked, or in a block today"
                )));
            }
        }
    }
    Ok(c)
}

#[cfg(test)]
mod weight_tests {
    use super::*;

    #[test]
    fn the_weights_read_back_as_they_are_said() {
        let said = weights_phrase(&lumenna_core::urgency::Coefficients::default());
        assert_eq!(said, "due 12, priority 6 3.9 1.8 0, age 2, started 4, blocking 8, blocked -5, in a block today -1");
        assert_eq!(weights(&said).unwrap(), lumenna_core::urgency::Coefficients::default());
        assert_eq!(weights("").unwrap(), lumenna_core::urgency::Coefficients::default());
        let changed = weights("due 20, blocked -8").unwrap();
        assert_eq!((changed.due, changed.blocked, changed.age), (20.0, -8.0, 2.0));
        assert!(weights("priority 1 2").is_err());
        assert!(weights("deadline 3").is_err());
        assert!(weights("due soon").is_err());
    }
}
