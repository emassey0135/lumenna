//! Reminders as records: what a notification shows, and a task's or block's list of them.

use lumenna_core::id::ReminderId;
use lumenna_core::model::{Delivery, Reminder, ReminderAnchor, ReminderTarget, Trigger};
use lumenna_core::snapshot::Snapshot;
use serde::{Deserialize, Serialize};

use crate::error::{LumennaError, Result};
use crate::resolve;
use crate::words::{capitalised, count_line, duration};

/// How old a firing may be and still be said on its own; older ones, from while nothing was
/// running, are folded into one summary rather than read out one by one.
pub const STALE_MINS: i64 = 5;

/// How long a snooze lasts from a notification's own button.
pub const SNOOZE_MINS: u32 = 10;

/// One firing, as a notification shows it.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DueReminder {
    /// The reminder, for dismissing or snoozing it: its own identifier, or a default's.
    pub key: String,
    /// Which occurrence, ISO: with `key`, what a dismissal names.
    pub occurrence: String,
    /// When it goes off, RFC 3339.
    pub at: String,
    /// What it is about: a task's or a block series' identifier, or, of the day's own, the launch it opens
    /// (`Event::Launch`): `energy-today` for its check-in, `ahead` for its briefing.
    pub target: String,
    /// `task`, `block` or `day`.
    pub kind: String,
    /// What it is about, by name: a notification's title.
    pub title: String,
    /// The whole message, in the verbosity this device's settings ask.
    pub text: String,
    /// The same, said of the past, for a summary of what was missed: "Deep work started".
    pub missed: String,
    /// The notification's button that dismisses it, on every device.
    pub dismiss: String,
    /// The notification's button that snoozes it for [`SNOOZE_MINS`]. Empty for a sitting's
    /// time running out, which is said once and never again.
    pub snooze: String,
    /// At a block's end with work left short: the button that carries it forward
    /// ([`Lumenna::carry_rest_forward`] of `target@occurrence`). Empty when there is none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub carry: String,
    /// When a block's planned work outruns its time: the button that opens Replan from Now.
    /// Empty when there is none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub replan: String,
    /// When a sitting's planned length ran out with its timer running: the button that stops
    /// that timer, the core's Stop Timer. Empty when there is none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stop: String,
    /// The sitting whose time ran out, which Stop Timer stops. Empty but for a time running out.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sitting: String,
    /// The day's energy check-in (`kind` `day`): the button that says the person is low today,
    /// the core's I'm Low Today (`Lumenna::check_in_energy` of `low`); opening it asks the whole
    /// question (Energy Today). Empty for every other reminder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub low: String,
}

/// Which firing a reminder's button answers, and what about: what a notification keeps of the
/// [`DueReminder`] it shows, for a button pressed when the app may not be running
/// (`Lumenna::answer_reminder`).
#[boltffi::data]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderFiring {
    /// [`DueReminder::key`].
    pub key: String,
    /// [`DueReminder::occurrence`].
    pub occurrence: String,
    /// [`DueReminder::target`]: the block Carry Forward carries from. Read for no other button.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    /// [`DueReminder::sitting`]: the sitting Stop Timer stops. Read for no other button.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sitting: String,
}

impl From<&DueReminder> for ReminderFiring {
    fn from(due: &DueReminder) -> Self {
        Self { key: due.key.clone(), occurrence: due.occurrence.clone(), target: due.target.clone(), sitting: due.sitting.clone() }
    }
}

/// What reminders to give now, or over a while.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DueReminders {
    /// How many, or why none.
    pub announcement: String,
    /// Anything else worth saying.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// To show one by one, in time order.
    pub due: Vec<DueReminder>,
    /// Those too old to show one by one, from while nothing was running.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missed: Vec<DueReminder>,
    /// What to show for `missed`, as one notification: "2 reminders missed: Deep work
    /// started, Call the bank was due." Empty when nothing was missed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub missed_summary: String,
    /// Whether another process on this device gives reminders, so this one gives none: ask
    /// again every few seconds, to take over when it stops.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elsewhere: bool,
}

crate::announced!(DueReminders, ReminderList);

impl DueReminders {
    /// Nothing given, since another process on this device gives reminders: ask again soon.
    #[must_use]
    pub fn elsewhere() -> Self {
        Self {
            announcement: "Another app on this device gives reminders".to_owned(),
            notices: Vec::new(),
            due: Vec::new(),
            missed: Vec::new(),
            missed_summary: String::new(),
            elsewhere: true,
        }
    }
}

/// One reminder a task or block has, its own or a default.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderView {
    /// Its identifier: what removing it takes. A default's cannot be removed alone.
    pub id: String,
    /// The task or block it is for, by identifier.
    #[serde(default)]
    pub target: String,
    /// What that is called.
    #[serde(default)]
    pub about: String,
    /// Whether it is the target's own, rather than a default from settings.
    pub own: bool,
    /// `due`, `start`, `end` or `absolute`.
    pub anchor: String,
    /// Minutes: negative before, positive after.
    pub offset_mins: i32,
    /// For `absolute`, the moment, RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// For `absolute`, its day, ISO, and its time, `HH:MM`, in the moment's own zone: for the
    /// app to say in its clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<String>,
    /// See `day`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
    /// Where it fires, when that is not every device: "only on Kitchen iPad". Empty for all.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub delivery: String,
    /// How it reads: "5 minutes before it starts".
    pub words: String,
    /// What can be done to it: Remove, for one of its own; nothing for a default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<crate::actions::Action>,
    /// What can be done to it, in short, as a view offers it (see [`crate::actions::Offered`]);
    /// empty outside a view, where `actions` are whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offered: Vec<crate::actions::Offered>,
}

impl ReminderView {
    /// When it goes off, whole: its `words`, with the time of a moment of its own.
    #[must_use]
    pub fn when(&self) -> String {
        self.time.as_ref().map_or_else(|| self.words.clone(), |time| format!("{} at {time}", self.words))
    }
}

/// The reminders a task or block has.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderList {
    /// How many, and whether they are its own or the defaults.
    pub announcement: String,
    /// Anything else worth saying.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
    /// Them, in time order of what they count from.
    pub reminders: Vec<ReminderView>,
    /// What can be done to the list: Add Reminder, which asks for a phrase.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<crate::actions::Action>,
    /// What can be done to the list, in short, as a view offers it (see [`crate::actions::Offered`]);
    /// empty outside a view, where `actions` are whole.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offered: Vec<crate::actions::Offered>,
}

/// "in 5 minutes", "now", "5 minutes ago": the gap between a firing and what it is about.
pub fn gap(offset_mins: i32) -> (String, std::cmp::Ordering) {
    let minutes = offset_mins.unsigned_abs();
    (duration(minutes), 0.cmp(&offset_mins))
}

/// What a trigger reads as in a sentence: "5 minutes before it starts", or for a moment of its
/// own its day in words and its time as `HH:MM`, "on Friday 15 May 2026 at 14:30".
pub fn trigger_words(trigger: &Trigger) -> String {
    match &trigger.anchor {
        ReminderAnchor::Absolute(at) => format!("{} at {}", listed_words(trigger), crate::words::time_text(at.time())),
        _ => listed_words(trigger),
    }
}

/// What a trigger reads as on a target's list: as [`trigger_words`], but a moment of its own is
/// its day alone, "on Friday 15 May 2026", since the list's line adds the time from the view's
/// `time` in the person's clock.
pub fn listed_words(trigger: &Trigger) -> String {
    let (span, when) = gap(trigger.offset_mins);
    let (verb, at) = match &trigger.anchor {
        ReminderAnchor::BlockStart => ("it starts", "when it starts"),
        ReminderAnchor::BlockEnd => ("it ends", "when it ends"),
        ReminderAnchor::Due => ("it is due", "when it is due"),
        ReminderAnchor::Absolute(at) => return format!("on {}", lumenna_core::time::long_date(at.date())),
    };
    match when {
        std::cmp::Ordering::Greater => format!("{span} before {verb}"),
        std::cmp::Ordering::Equal => at.to_owned(),
        std::cmp::Ordering::Less => format!("{span} after {verb}"),
    }
}

/// A trigger as the phrase a person types for it, which is read back as the same (the host's
/// `parse_reminder`): "5m before start", "at end", or a moment of its own by this device's clock,
/// as every phrase is read: "on 2026-05-15 at 14:30".
#[must_use]
pub fn trigger_phrase(trigger: &Trigger) -> String {
    if let ReminderAnchor::Absolute(at) = &trigger.anchor {
        return at.with_time_zone(jiff::tz::TimeZone::system()).strftime("on %Y-%m-%d at %H:%M").to_string();
    }
    let anchor = anchor_word(&trigger.anchor);
    let minutes = trigger.offset_mins.unsigned_abs();
    let span = match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h{m}m"),
    };
    match trigger.offset_mins {
        0 => format!("at {anchor}"),
        n if n < 0 => format!("{span} before {anchor}"),
        _ => format!("{span} after {anchor}"),
    }
}

/// A reminder anchor as its word.
pub fn anchor_word(anchor: &ReminderAnchor) -> &'static str {
    match anchor {
        ReminderAnchor::Due => "due",
        ReminderAnchor::BlockStart => "start",
        ReminderAnchor::BlockEnd => "end",
        ReminderAnchor::Absolute(_) => "absolute",
    }
}

/// Where a reminder fires, in words; empty for every device.
pub fn delivery_words(snapshot: &Snapshot, delivery: &Delivery) -> String {
    let names = |set: &std::collections::BTreeSet<lumenna_core::id::NodeId>| {
        let names: Vec<String> =
            set.iter().map(|id| snapshot.devices.get(id).map_or_else(|| "a device not paired now".to_owned(), |d| d.name.clone())).collect();
        crate::words::listed(&names)
    };
    match delivery {
        Delivery::AllDevices => String::new(),
        Delivery::OnlyDevices(set) => format!("only on {}", names(set)),
        Delivery::ExceptDevices(set) => format!("on every device but {}", names(set)),
    }
}

/// What a reminder's Deliver On offers: every device, then each paired device alone and each
/// left out, the way it fires now marked.
pub fn delivery_choices(snapshot: &Snapshot, delivery: &Delivery) -> Vec<crate::actions::Choice> {
    let now = |id: &str| {
        let current = match delivery {
            Delivery::AllDevices => "all".to_owned(),
            Delivery::OnlyDevices(set) if set.len() == 1 => format!("only:{}", set.iter().next().map(ToString::to_string).unwrap_or_default()),
            Delivery::ExceptDevices(set) if set.len() == 1 => format!("except:{}", set.iter().next().map(ToString::to_string).unwrap_or_default()),
            _ => String::new(),
        };
        (current == id).then(|| "as it is now".to_owned())
    };
    let mut choices = vec![crate::actions::Choice { id: "all".to_owned(), title: "Every device".to_owned(), detail: now("all"), ..Default::default() }];
    for (way, words) in [("only", "Only on"), ("except", "Every device but")] {
        for device in snapshot.devices.values() {
            let id = format!("{way}:{}", device.node_id);
            choices.push(crate::actions::Choice { detail: now(&id), id, title: format!("{words} {}", device.name), ..Default::default() });
        }
    }
    choices
}

/// A target's identifier; empty for the day, which has none.
fn target_id(target: ReminderTarget) -> String {
    match target {
        ReminderTarget::Task(id) => id.to_string(),
        ReminderTarget::Block(id) => id.to_string(),
        ReminderTarget::Day => String::new(),
    }
}

/// Why a default reminder is not changed or removed from the task or block that takes it.
pub const DEFAULT: &str = "It is a default reminder, changed in Settings. A reminder of its own takes the place of the defaults.";

/// Whether `target` has a time for a reminder to be counted from: a task with no due date has none.
fn counts(snapshot: &Snapshot, target: ReminderTarget) -> bool {
    match target {
        ReminderTarget::Task(id) => snapshot.tasks.get(&id).is_some_and(|t| t.due.is_some()),
        ReminderTarget::Block(_) => true,
        ReminderTarget::Day => false,
    }
}

/// One reminder of `target`'s as its list shows it.
pub fn view(snapshot: &Snapshot, target: ReminderTarget, id: ReminderId, trigger: &Trigger, delivery: Option<&Delivery>) -> ReminderView {
    let words = listed_words(trigger);
    let own = delivery.is_some();
    let devices = snapshot.devices.len() > 1;
    let hint = crate::actions::reminder_hint(matches!(target, ReminderTarget::Block(_)), counts(snapshot, target));
    ReminderView {
        actions: if own { crate::actions::reminder(&id.to_string(), trigger, hint, devices) } else { Vec::new() },
        offered: Vec::new(),
        delivery: delivery.map(|d| delivery_words(snapshot, d)).unwrap_or_default(),
        id: id.to_string(),
        target: target_id(target),
        about: target_name(snapshot, target),
        own,
        anchor: anchor_word(&trigger.anchor).to_owned(),
        offset_mins: trigger.offset_mins,
        at: match &trigger.anchor {
            ReminderAnchor::Absolute(at) => Some(at.timestamp().to_string()),
            _ => None,
        },
        day: match &trigger.anchor {
            ReminderAnchor::Absolute(at) => Some(at.date().to_string()),
            _ => None,
        },
        time: match &trigger.anchor {
            ReminderAnchor::Absolute(at) => Some(crate::words::time_text(at.time())),
            _ => None,
        },
        words,
    }
}

/// The task or block `input` names.
pub fn reminder_target(snapshot: &Snapshot, input: &str) -> Result<ReminderTarget> {
    if let Ok(id) = resolve::task_id(snapshot, input) {
        return Ok(ReminderTarget::Task(id));
    }
    resolve::series_id(snapshot, input)
        .map(ReminderTarget::Block)
        .map_err(|_| LumennaError::new(format!("nothing here matches '{input}'")))
}

/// What is said of a block whose repetition no device can read: its reminders are left out,
/// and every other block's still fire.
#[must_use]
pub fn unreadable_words(snapshot: &Snapshot, series: lumenna_core::id::SeriesId) -> String {
    format!(
        "Reminders for {} are left out: its repetition cannot be read",
        target_name(snapshot, ReminderTarget::Block(series))
    )
}

/// What a reminder target is called.
pub fn target_name(snapshot: &Snapshot, target: ReminderTarget) -> String {
    match target {
        ReminderTarget::Task(id) => snapshot.tasks.get(&id).map(|t| t.title.clone()),
        ReminderTarget::Block(id) => snapshot.series.get(&id).map(|s| s.title.clone()),
        ReminderTarget::Day => Some("The day".to_owned()),
    }
    .unwrap_or_default()
}

/// Where a reminder of its own comes among a target's: in the order they fire, a block's start
/// before its end, each by its offset, then the moments of their own. By offset alone, "at end"
/// came before "10 minutes before it starts".
fn firing_order(reminder: &Reminder) -> (u8, i32, Option<jiff::Timestamp>) {
    match &reminder.trigger.anchor {
        ReminderAnchor::Due | ReminderAnchor::BlockStart => (0, reminder.trigger.offset_mins, None),
        ReminderAnchor::BlockEnd => (1, reminder.trigger.offset_mins, None),
        ReminderAnchor::Absolute(at) => (2, 0, Some(at.timestamp())),
    }
}

/// Every reminder set on a task or a block itself, by what each is for: those of one in the
/// trash left out, as their list is.
#[must_use]
pub fn reminders_set(snapshot: &Snapshot) -> ReminderList {
    let listed = |target: ReminderTarget| match target {
        ReminderTarget::Task(id) => snapshot.tasks.get(&id).is_some_and(|t| !t.is_deleted()),
        ReminderTarget::Block(id) => snapshot.series.get(&id).is_some_and(|s| s.deleted_at.is_none()),
        ReminderTarget::Day => false,
    };
    let mut set: Vec<&Reminder> = snapshot.reminders.values().filter(|r| r.deleted_at.is_none() && listed(r.target)).collect();
    set.sort_by_cached_key(|r| (target_name(snapshot, r.target).to_lowercase(), target_id(r.target), firing_order(r)));
    ReminderList {
        announcement: match set.len() {
            0 => "No task or block has a reminder of its own".to_owned(),
            n => format!("{} set on tasks and blocks", capitalised(&count_line(n, "reminder"))),
        },
        notices: Vec::new(),
        reminders: set.iter().map(|r| view(snapshot, r.target, r.id, &r.trigger, Some(&r.delivery))).collect(),
        actions: Vec::new(),
        offered: Vec::new(),
    }
}

/// The reminders a task or block has: its own, or the defaults it takes.
///
/// # Errors
///
/// If nothing matches `target`.
pub fn reminders_of(snapshot: &Snapshot, target: &str) -> Result<ReminderList> {
    let target = reminder_target(snapshot, target)?;
    let mut own: Vec<&Reminder> = snapshot
        .reminders
        .values()
        .filter(|r| r.target == target && r.deleted_at.is_none())
        .collect();
    own.sort_by_key(|r| firing_order(r));
    // A task with no due date has nothing for the defaults to count from.
    let due = counts(snapshot, target);
    let views: Vec<ReminderView> = if own.is_empty() {
        let none = Vec::new();
        let defaults = match target {
            ReminderTarget::Task(_) if !due => &none,
            ReminderTarget::Task(_) => &snapshot.settings.default_task_reminders,
            ReminderTarget::Block(_) => &snapshot.settings.default_block_reminders,
            ReminderTarget::Day => &none,
        };
        defaults
            .iter()
            .map(|trigger| view(snapshot, target, lumenna_core::remind::default_key(&target, trigger), trigger, None))
            .collect()
    } else {
        own.iter().map(|r| view(snapshot, r.target, r.id, &r.trigger, Some(&r.delivery))).collect()
    };
    let mine = views.first().is_some_and(|v| v.own);
    let block = matches!(target, ReminderTarget::Block(_));
    Ok(ReminderList {
        offered: Vec::new(),
        announcement: match (views.len(), mine) {
            (0, _) => "No reminders".to_owned(),
            (n, true) => capitalised(&count_line(n, "reminder")),
            (n, false) => format!("{}, the defaults", capitalised(&count_line(n, "reminder"))),
        },
        notices: if due {
            Vec::new()
        } else {
            vec!["It has no due date, so a reminder for it is a moment of its own, such as tomorrow at 9am.".to_owned()]
        },
        reminders: views,
        actions: crate::actions::add_reminder(&target_id(target), &target_name(snapshot, target), block, due),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_core::id::NodeId;
    use lumenna_core::model::{Device, Task};

    fn device(byte: u8, name: &str) -> Device {
        Device {
            node_id: NodeId::from_bytes([byte; 32]),
            name: name.to_owned(),
            platform: "test".to_owned(),
            paired_at: jiff::Timestamp::UNIX_EPOCH,
            last_seen: jiff::Timestamp::UNIX_EPOCH,
            schema: 0,
            accounts: Vec::new(),
        }
    }

    #[test]
    fn a_reminder_of_its_own_chooses_its_devices_once_there_are_two_and_says_where_it_fires() {
        let mut snapshot = Snapshot::default();
        let task = Task::new(lumenna_core::id::ProjectId::INBOX, "water the plants", lumenna_core::order::OrderKey::middle());
        let target = ReminderTarget::Task(task.id);
        snapshot.tasks.insert(task.id, task.clone());
        let mut reminder = Reminder::new(target, Trigger::at(ReminderAnchor::Due)).unwrap();
        snapshot.reminders.insert(reminder.id, reminder.clone());
        snapshot.devices.insert(NodeId::from_bytes([1; 32]), device(1, "Mac"));
        let offers = |snapshot: &Snapshot| {
            reminders_of(snapshot, &task.id.to_string()).unwrap().reminders[0].actions.iter().map(|a| a.title.clone()).collect::<Vec<_>>()
        };
        assert_eq!(offers(&snapshot), ["Change Time", "Remove Reminder"], "one device has nowhere else to choose");

        snapshot.devices.insert(NodeId::from_bytes([2; 32]), device(2, "Kitchen iPad"));
        assert_eq!(offers(&snapshot), ["Change Time", "Deliver On", "Remove Reminder"]);
        let choices = delivery_choices(&snapshot, &reminder.delivery);
        let titles: Vec<&str> = choices.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Every device", "Only on Mac", "Only on Kitchen iPad", "Every device but Mac", "Every device but Kitchen iPad"]);
        assert_eq!(choices[0].detail.as_deref(), Some("as it is now"));

        reminder.delivery = Delivery::OnlyDevices([NodeId::from_bytes([2; 32])].into());
        snapshot.reminders.insert(reminder.id, reminder.clone());
        let list = reminders_of(&snapshot, &task.id.to_string()).unwrap();
        assert_eq!(list.reminders[0].delivery, "only on Kitchen iPad");
        let choices = delivery_choices(&snapshot, &reminder.delivery);
        assert_eq!(choices.iter().find(|c| c.detail.is_some()).unwrap().title, "Only on Kitchen iPad");
    }

    #[test]
    fn change_time_asks_the_line_add_reminder_asks_starting_from_what_it_is_set_for() {
        use crate::actions::Question;
        let mut snapshot = Snapshot::default();
        let mut task = Task::new(lumenna_core::id::ProjectId::INBOX, "water the plants", lumenna_core::order::OrderKey::middle());
        let reminder = Reminder::new(ReminderTarget::Task(task.id), Trigger::before(ReminderAnchor::Due, 65)).unwrap();
        snapshot.reminders.insert(reminder.id, reminder);
        for due in [None, Some(lumenna_core::model::Due::on(jiff::civil::date(2026, 5, 6)))] {
            task.due = due;
            snapshot.tasks.insert(task.id, task.clone());
            let list = reminders_of(&snapshot, &task.id.to_string()).unwrap();
            let change = &list.reminders[0].actions[0];
            assert_eq!((change.sentence.as_str(), change.primary), ("Change time", true));
            let Question::Text { title, label, initial, hint, yes, .. } = &change.question else { panic!("{change:?}") };
            let Question::Text { label: adds_label, hint: adds_hint, .. } = &list.actions[0].question else { panic!() };
            assert_eq!((label, hint), (adds_label, adds_hint));
            assert_eq!((title.as_str(), initial.as_str(), yes.as_str()), ("Change the reminder 1 hour 5 minutes before it is due", "1h5m before due", "Save"));
        }
    }

    #[test]
    fn a_blocks_own_reminders_are_listed_in_the_order_they_fire() {
        let mut snapshot = Snapshot::default();
        let block = lumenna_core::model::BlockSeries::one_off("Deep work", lumenna_core::model::BlockKind::Work, jiff::civil::date(2026, 5, 6), jiff::civil::time(9, 0, 0, 0), 60).unwrap();
        let target = ReminderTarget::Block(block.id);
        snapshot.series.insert(block.id, block.clone());
        for trigger in [Trigger::at(ReminderAnchor::BlockEnd), Trigger::before(ReminderAnchor::BlockStart, 10), Trigger::at(ReminderAnchor::BlockStart)] {
            let reminder = Reminder::new(target, trigger).unwrap();
            snapshot.reminders.insert(reminder.id, reminder);
        }
        let words: Vec<String> = reminders_of(&snapshot, &block.id.to_string()).unwrap().reminders.into_iter().map(|r| r.words).collect();
        assert_eq!(words, ["10 minutes before it starts", "when it starts", "when it ends"]);
    }

    #[test]
    fn a_moment_of_its_own_is_listed_by_its_day_for_the_app_to_add_its_time() {
        let at = jiff::civil::date(2027, 5, 14).at(14, 30, 0, 0).in_tz("Europe/London").unwrap();
        let trigger = Trigger { anchor: ReminderAnchor::Absolute(at), offset_mins: 0 };
        assert_eq!(listed_words(&trigger), "on Friday 14 May 2027");
        assert_eq!(trigger_words(&trigger), "on Friday 14 May 2027 at 14:30");
    }
}
