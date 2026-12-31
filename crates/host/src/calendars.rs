//! What is done to the calendars followed: listing them, naming and colouring them, which are shown,
//! and removing one. The rules are `lumenna_core::calendars`', the words `lumenna_records::calendars`';
//! adding one and reading it again ask the network, and are the accounts' (`accounts::feeds`).

use jiff::ZonedDateTime;
use lumenna_core::calendars as rules;
use lumenna_core::model::Calendar;
use lumenna_core::snapshot::Snapshot;
use lumenna_records::calendars::{self as told, Calendars};
use lumenna_records::types::Rows;

use crate::error::{LumennaError, Result};
use crate::tasks::record_or;
use crate::types::Change;
use crate::{Lumenna, named, repaired, resolve};

impl Lumenna {
    /// The calendars followed, by name, each with how this device reads it.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn list_calendars(&self) -> Result<Calendars> {
        #[cfg_attr(not(feature = "sync"), allow(unused_mut))]
        let mut listed = self.told(|store| Ok(told::calendars(&repaired(store))))?;
        #[cfg(feature = "sync")]
        self.say_how_read(&mut listed)?;
        Ok(listed)
    }

    /// What is coming in the calendar `name`, by when it is.
    ///
    /// # Errors
    ///
    /// If none is called so.
    pub fn list_calendar(&self, name: &str) -> Result<Rows> {
        let now = ZonedDateTime::now();
        self.with(|store| {
            store.load_all_years()?;
            told::coming(&repaired(store), name, &now)
        })
    }

    /// Renames a calendar on the person's devices; the calendar itself keeps its name.
    ///
    /// # Errors
    ///
    /// If none is called so, or the new name is blank.
    pub fn rename_calendar(&self, name: &str, to: &str) -> Result<Change> {
        named("calendar", "a name", to)?;
        self.change_calendar(name, "it is already called that", |snapshot, calendar| Ok(rules::rename(snapshot, calendar.id, to.trim())?))
    }

    /// Gives a calendar a colour by name, which its events are drawn in, or takes it off.
    ///
    /// # Errors
    ///
    /// If none is called so, or the palette has no such colour.
    pub fn recolour_calendar(&self, name: &str, colour: Option<String>) -> Result<Change> {
        let colour = colour.map(|colour| lumenna_records::colours::colour_named(&colour)).transpose()?.flatten();
        self.change_calendar(name, "it is already that colour", |snapshot, calendar| Ok(rules::recolour(snapshot, calendar.id, colour)?))
    }

    /// Leaves a calendar's events out of everything, or shows them again.
    ///
    /// # Errors
    ///
    /// If none is called so.
    pub fn hide_calendar(&self, name: &str, hidden: bool) -> Result<Change> {
        let already = if hidden { "it is already hidden" } else { "it is already shown" };
        self.change_calendar(name, already, |snapshot, calendar| Ok(rules::hide(snapshot, calendar.id, hidden)?))
    }

    /// Has a calendar be in `sets`, names separated by commas, and in no other.
    ///
    /// # Errors
    ///
    /// If none is called so, or a name is too long.
    pub fn put_calendar_in_sets(&self, name: &str, sets: &str) -> Result<Change> {
        let sets = rules::read_sets(sets).map_err(LumennaError::new)?;
        self.change_calendar(name, "it is already in just those", |snapshot, calendar| Ok(rules::put_in_sets(snapshot, calendar.id, &sets)?))
    }

    /// Shows the calendars of `set` and hides the rest, or shows every one.
    ///
    /// # Errors
    ///
    /// If no calendar is in that set.
    pub fn show_calendars(&self, set: Option<&str>) -> Result<Change> {
        self.told(|store| {
            let snapshot = repaired(store);
            let known = rules::sets(&snapshot);
            if let Some(set) = set.filter(|set| !known.iter().any(|known| lumenna_core::suggest::same_name(known, set))) {
                let there = if known.is_empty() { "no calendar is in one yet".to_owned() } else { format!("there is {}", lumenna_core::words::listed(&known)) };
                return Err(LumennaError::new(format!("no set of calendars is called '{set}': {there}")));
            }
            record_or(store, &rules::show_only(&snapshot, set)?, "those are the calendars shown already")
        })
    }

    /// Stops following a calendar, on every device: its events go with it.
    ///
    /// # Errors
    ///
    /// If none is called so.
    pub fn remove_calendar(&self, name: &str) -> Result<Change> {
        let now = lumenna_core::time::now();
        self.change_calendar(name, "nothing changed", |snapshot, calendar| Ok(rules::remove(snapshot, calendar.id, now)?))
    }

    /// Records what `edit` makes of the calendar `name`, `otherwise` said where that is nothing. It is
    /// worked out with every calendar's events there, hidden ones' too.
    fn change_calendar(&self, name: &str, otherwise: &str, edit: impl FnOnce(&Snapshot, &Calendar) -> Result<lumenna_core::edit::Edit>) -> Result<Change> {
        self.told(|store| {
            store.load_all_years()?;
            let (snapshot, _) = store.snapshot();
            let edit = edit(&snapshot, resolve::calendar(&snapshot, name)?)?;
            record_or(store, &edit, otherwise)
        })
    }
}
