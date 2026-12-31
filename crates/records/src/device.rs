//! What a device's own apps hold that Lumenna can take in where the person lets it: the calendars it
//! already has, the birthdays of its contacts, and the lists of Apple's Reminders. The platform hands
//! these over as it has them; what each becomes is the core's.

use lumenna_core::model::Priority;
use serde::{Deserialize, Serialize};

use crate::actions::{Action, ActionKind, Question, Subject};

/// What an account is with that is this device's own calendars.
pub const CALENDARS: &str = "Calendars on This Device";

/// What one is with that is the birthdays of its contacts.
pub const BIRTHDAYS: &str = "Birthdays from Contacts";

/// Whether an account with `service` is of what this device holds itself, and so is nothing to sign in
/// with nor to hand to another.
#[must_use]
pub fn is_here(service: &str) -> bool {
    [CALENDARS, BIRTHDAYS].contains(&service)
}

/// A calendar this device has.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCalendar {
    /// Its identifier, on this device alone.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// The account it is in, as the device calls it: "iCloud".
    pub account: String,
    /// Its colour, `#RRGGBB`.
    pub colour: Option<String>,
    /// What it holds between the days asked for.
    pub events: Vec<DeviceEvent>,
    /// The same as iCalendar, where the platform hands it over so.
    pub icalendar: Option<String>,
}

/// An event of a calendar's, or one day of a repeating one that is otherwise than the rest.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceEvent {
    /// What every calendar that has it knows it by, its `UID`; a repeating one's days have the one.
    pub uid: String,
    /// What it is called.
    pub title: String,
    /// Its notes.
    pub notes: String,
    /// Where it is.
    pub location: Option<String>,
    /// Its link.
    pub link: Option<String>,
    /// When it starts, in milliseconds since 1970: a repeating one, its first day. One of whole days, the
    /// midnight its first begins with by UTC.
    pub starts: i64,
    /// When it ends; one of whole days, the midnight after its last, by UTC.
    pub ends: i64,
    /// Whether it is of whole days.
    pub all_day: bool,
    /// The time zone it is kept in, by its IANA name.
    pub zone: Option<String>,
    /// How it repeats, as an `RRULE`.
    pub rule: Option<String>,
    /// For one that repeats, when each of its days between those asked for starts, as the platform has
    /// them, but for those that are events of their own: what its rule gives and is not here is left out.
    pub seen: Vec<i64>,
    /// For one day of a repeating event that is otherwise: when it would have started.
    pub instead_of: Option<i64>,
    /// Whether it is called off, or the person has said they will not be there.
    pub off: bool,
}

/// Somebody in this device's contacts who has a day to be remembered.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevicePerson {
    /// Their name.
    pub name: String,
    /// When they were born.
    pub birthday: Option<YearlyDay>,
    /// Their anniversary.
    pub anniversary: Option<YearlyDay>,
}

/// A day of each year, and the year it began in where that is known.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearlyDay {
    /// The year.
    pub year: Option<i16>,
    /// The month, from 1.
    pub month: i8,
    /// The day of it, from 1.
    pub day: i8,
}

/// A reminder of Apple's Reminders.
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceReminder {
    /// What its service knows it by.
    pub id: String,
    /// What its service knows the list it is in by: two accounts can each have one of a name.
    pub list_id: String,
    /// What that list is called.
    pub list: String,
    /// What it is called.
    pub title: String,
    /// Its notes.
    pub notes: String,
    /// Its link.
    pub link: Option<String>,
    /// Its priority, as iCalendar counts: 1 the highest, 9 the lowest, 0 for none.
    pub priority: i32,
    /// The day it is due, `YYYY-MM-DD`.
    pub due: Option<String>,
    /// The time it is due then, `HH:MM`.
    pub due_time: Option<String>,
    /// How it repeats, as an `RRULE`.
    pub rule: Option<String>,
    /// Whether it is done.
    pub done: bool,
    /// When it was, in milliseconds since 1970.
    pub done_at: Option<i64>,
    /// When it was made.
    pub made_at: Option<i64>,
}

/// What `priority`, as iCalendar counts, is here: Apple's high is 1, its medium 5 and its low 9.
#[must_use]
pub fn priority(priority: i32) -> Priority {
    match priority {
        1..=4 => Priority::P1,
        5 => Priority::P2,
        6..=9 => Priority::P3,
        _ => Priority::P4,
    }
}

/// What a platform says of why Lumenna asks to read this device's calendars, as it asks.
pub const WHY_CALENDARS: &str = "Lumenna shows the events of your calendars among your blocks, and never changes them.";

/// Why it asks for contacts.
pub const WHY_CONTACTS: &str = "Lumenna shows the birthdays and anniversaries of your contacts as a calendar, and keeps nothing else of them.";

/// Why it asks for Apple's Reminders.
pub const WHY_REMINDERS: &str = "Lumenna imports your reminders as tasks when you ask it to, and never changes them.";

fn asked(kind: ActionKind, subject: Subject, title: &str, message: &str, yes: &str) -> Action {
    let asks = Question::Confirm { title: format!("{title}?"), message: message.to_owned(), yes: yes.to_owned() };
    Action::new(kind, subject, title, String::new()).asking(asks)
}

/// What follows what this device holds, where it can hand that over: its calendars and its contacts'
/// birthdays.
#[must_use]
pub fn follow() -> [Action; 2] {
    [
        asked(
            ActionKind::FollowDevice,
            Subject::Calendar,
            "Add Calendars on This Device",
            "Every calendar this device has is followed, and its events are read, never changed. They reach your other devices as they sync, so adding them on one device is enough.",
            "Add Calendars",
        ),
        asked(
            ActionKind::FollowBirthdays,
            Subject::Calendar,
            "Add Birthdays from Contacts",
            "The birthdays and anniversaries of your contacts become a calendar, which reaches your other devices as they sync. Nothing else of a contact is kept.",
            "Add Birthdays",
        ),
    ]
}

/// What brings Apple's Reminders in.
#[must_use]
pub fn import_reminders() -> Action {
    asked(
        ActionKind::ImportReminders,
        Subject::Account,
        "Import from Reminders",
        "Each list becomes a project and each reminder in it a task, yours in Lumenna from then on. Nothing is changed in Reminders. Imported again, only what is new there is added.",
        "Import",
    )
}

/// What is said as `kind` begins; none where it is none of these.
#[must_use]
pub fn asking(kind: ActionKind) -> Option<&'static str> {
    match kind {
        ActionKind::FollowDevice => Some("Reading this device's calendars"),
        ActionKind::FollowBirthdays => Some("Reading your contacts' birthdays"),
        ActionKind::ImportReminders => Some("Reading your reminders"),
        _ => None,
    }
}

/// Why nothing was read of `what`, which the person has not let Lumenna read.
#[must_use]
pub fn not_let(what: &str) -> String {
    format!("Lumenna is not allowed to read your {what}. Allow it in this device's own settings, where it says what each app may read, then try again.")
}
