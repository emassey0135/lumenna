//! User preferences.

use jiff::civil;

use super::{ReminderAnchor, Trigger};

/// Preferences, synced.
///
/// These are decisions about the person, not about the machine, so they belong in a
/// document. Device-specific choices — muting all reminders on one laptop, which tree nodes
/// are expanded — are local-only state and are deliberately not here.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Settings {
    /// Whether completing a parent completes its subtasks.
    ///
    /// Because this can change, completions record what caused them rather than deriving it.
    pub cascade_complete_subtasks: bool,
    /// How much the core says when it announces something.
    ///
    /// A **core** setting, not a per-UI one, because the core generates the announcement
    /// text — one setting, honoured identically on all eleven targets.
    pub verbosity: Verbosity,
    /// The reminders a task with a due date takes when it has none of its own.
    pub default_task_reminders: Vec<Trigger>,
    /// The reminders a block takes when it has none of its own.
    pub default_block_reminders: Vec<Trigger>,
    /// What a date-only due date means when a reminder needs a time to count back from.
    pub all_day_reminder_hour: civil::Time,
    /// Waking hours. Bounds re-flow: the planner may not push a block past the end of your
    /// day to make the arithmetic work.
    pub day_window: (civil::Time, civil::Time),
    /// Which day a week starts on.
    #[cfg_attr(feature = "serde", serde(with = "weekday"))]
    pub week_start: civil::Weekday,
    /// Whether weeks are numbered where a week, month, quarter or year is shown.
    #[cfg_attr(feature = "serde", serde(default))]
    pub week_numbers: bool,
    /// What Weeks and Months opens on.
    #[cfg_attr(feature = "serde", serde(default))]
    pub period: crate::period::Period,
    /// Whether days, weeks and months are drawn beside their lists.
    #[cfg_attr(feature = "serde", serde(default))]
    pub drawing: Drawn,
    /// How a braille file is laid out.
    #[cfg_attr(feature = "serde", serde(default))]
    pub braille: BraillePage,
    /// How much each part of a task's urgency counts.
    #[cfg_attr(feature = "serde", serde(default))]
    pub urgency: crate::urgency::Coefficients,
    /// The order task lists are in, unless a query says otherwise.
    #[cfg_attr(feature = "serde", serde(default))]
    pub task_order: crate::filter::Sort,
    /// Whether a list shows a task's completed subtasks under it, checked, where a list leaves
    /// completed tasks out.
    #[cfg_attr(feature = "serde", serde(default))]
    pub show_completed_subtasks: bool,
    /// What a usual day has room for, in minutes of ordinary work ([`crate::energy`]): Plan the
    /// Day stops before it is spent. None, the default, is no limit.
    #[cfg_attr(feature = "serde", serde(default))]
    pub energy_capacity: Option<u32>,
    /// How the person said their energy is today, for the day it names alone.
    #[cfg_attr(feature = "serde", serde(default))]
    pub energy_today: Option<crate::energy::CheckIn>,
    /// The time of day the person's energy is best, for a block not marked itself.
    #[cfg_attr(feature = "serde", serde(default))]
    pub best_hours: Option<crate::energy::TimeRange>,
    /// The time of day it is worst.
    #[cfg_attr(feature = "serde", serde(default))]
    pub worst_hours: Option<crate::energy::TimeRange>,
    /// When to ask, each day, how the person's energy is: a reminder of its own. None, the
    /// default, never asks.
    #[cfg_attr(feature = "serde", serde(default))]
    pub energy_check_in: Option<civil::Time>,
    /// When to give the day's briefing, each day ([`crate::remind::briefing_key`]). None, the default, never.
    #[cfg_attr(feature = "serde", serde(default))]
    pub briefing: Option<civil::Time>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            cascade_complete_subtasks: true,
            verbosity: Verbosity::Full,
            default_task_reminders: Vec::new(),
            default_block_reminders: vec![Trigger::before(ReminderAnchor::BlockStart, 5)],
            all_day_reminder_hour: civil::time(9, 0, 0, 0),
            day_window: (civil::time(8, 0, 0, 0), civil::time(22, 0, 0, 0)),
            week_start: civil::Weekday::Monday,
            week_numbers: false,
            period: crate::period::Period::Week,
            drawing: Drawn::Automatic,
            braille: BraillePage::default(),
            urgency: crate::urgency::Coefficients::default(),
            task_order: crate::filter::Sort::Urgency,
            show_completed_subtasks: false,
            energy_capacity: None,
            energy_today: None,
            best_hours: None,
            worst_hours: None,
            energy_check_in: None,
            briefing: None,
        }
    }
}

/// How a braille file is laid out, as the person's embosser has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BraillePage {
    /// Cells in a line.
    pub cells: u32,
    /// Lines on a page.
    pub lines: u32,
    /// Whether it is contracted.
    pub contracted: bool,
}

impl BraillePage {
    /// How many cells a line may have.
    pub const CELLS: std::ops::RangeInclusive<u32> = 20..=100;
    /// How many lines a page may have.
    pub const LINES: std::ops::RangeInclusive<u32> = 10..=60;
}

impl Default for BraillePage {
    /// The commonest page of an embosser on 11 by 11.5 inch paper.
    fn default() -> Self {
        Self { cells: 40, lines: 25, contracted: true }
    }
}

/// Whether days, weeks and months are drawn beside their lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
pub enum Drawn {
    /// But while a screen is explored by touch with a screen reader, where the drawing's part of
    /// it would say nothing.
    #[default]
    Automatic,
    /// Always.
    Always,
    /// Never.
    Never,
}

impl Drawn {
    /// Every one, the default first.
    pub const ALL: [Self; 3] = [Self::Automatic, Self::Always, Self::Never];

    /// Its word: "automatic".
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Always => "always",
            Self::Never => "never",
        }
    }

    /// The one `word` names, however it is cased.
    #[must_use]
    pub fn read(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|drawn| drawn.as_str().eq_ignore_ascii_case(word.trim()))
    }
}

/// How much detail announcements carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Verbosity {
    /// *"Review PR, overdue."*
    Terse,
    /// The full sentence every time: *"2:00 PM, one hour, Deep work, work block, three
    /// tasks assigned."*
    #[default]
    Full,
}

/// `jiff` serializes dates and times but not weekdays, so a weekday is written as its number,
/// Monday being one.
#[cfg(feature = "serde")]
mod weekday {
    use jiff::civil::Weekday;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(day: &Weekday, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_i8(day.to_monday_one_offset())
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Weekday, D::Error> {
        let number = i8::deserialize(d)?;
        Weekday::from_monday_one_offset(number).map_err(serde::de::Error::custom)
    }
}
