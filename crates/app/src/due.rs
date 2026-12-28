//! Reminders due: what came due and has not been dealt with, each with the core's buttons.
//!
//! When to look is the shell's (a running app every twenty seconds, a browser tab also on
//! coming back); what came due, what each says and what its buttons do are the core's; which
//! are still listed is the app's. Each new one is said, and shown as the platform shows a
//! notification.

use crux_core::Command;
use crux_core::render::render;
use lumenna_records::{ActionKind, LumennaError};
use lumenna_records::reminders::{DueReminder, DueReminders, ReminderFiring};
use serde::{Deserialize, Serialize};

use crate::host::{For, HostRequest};
use crate::model::Screen;
use crate::{Effect, Event, Lumenna, host, proposal, refused, say, write};

/// What the person, or the shell's clock, does about reminders due.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DueEvent {
    /// Look for what came due after `since` (RFC 3339) until now.
    Look {
        /// When the shell last looked.
        since: String,
        /// The moment looked at, RFC 3339: the shell's clock, which says when to look; now when
        /// absent.
        #[serde(default)]
        now: Option<String>,
    },
    /// Look for what came due over the last day and was not dealt with, by the app's own clock:
    /// what a list of reminders due looks at as it opens.
    LookBack,
    /// One of a reminder's buttons pressed, by the reminder's `id` and the button's (`DueButton::id`):
    /// `carry`, `replan`, `stop`, `low`, `dismiss` or `snooze`, as the events of those names. A shell hands a
    /// button back this way, never choosing the event itself.
    Press {
        /// The reminder, `Due::id`.
        id: String,
        /// The button, `DueButton::id`.
        button: String,
    },
    /// Dismiss one, on every device.
    Dismiss(String),
    /// Snooze one for the core's ten minutes.
    Snooze(String),
    /// Carry the work a block left short on to its next block, and dismiss the reminder.
    Carry(String),
    /// Stop the timer whose sitting's planned length ran out, and dismiss the reminder.
    Stop(String),
    /// Say the person is low today, answering the day's energy check-in, and dismiss it.
    Low(String),
    /// Open Replan from Now for an overrun; the warning is dismissed once something is replanned.
    Replan(String),
    /// Open Replan from Now for an overrun the platform gave itself (`Device::deliver_reminders`,
    /// the system's notification), which this app's list may never have held: the firing it is,
    /// a `DueReminder`'s `key` and `occurrence`, is dismissed once something is replanned. What
    /// every shell sends for an overrun's Replan button outside the app.
    ReplanFiring {
        /// The reminder, as a `DueReminder`'s `key`.
        key: String,
        /// Which firing of it, ISO.
        occurrence: String,
    },
}

/// Every button a reminder can have, by `DueButton::id`, in the order each reminder's own
/// (`Due::buttons`) are in: for a device whose menu or keys are the whole list's rather than a row's.
pub const BUTTONS: &[&str] = &["carry", "replan", "stop", "low", "dismiss", "snooze"];

/// How far back a list of reminders due looks as it opens (`DueEvent::LookBack`).
pub const LOOK_BACK_HOURS: i64 = 24;

impl DueEvent {
    /// The event a reminder's button `button` is, for the reminder `id`; none for a button the
    /// core has not.
    #[must_use]
    pub fn pressed(id: &str, button: &str) -> Option<DueEvent> {
        let id = id.to_owned();
        match button {
            "carry" => Some(DueEvent::Carry(id)),
            "replan" => Some(DueEvent::Replan(id)),
            "stop" => Some(DueEvent::Stop(id)),
            "low" => Some(DueEvent::Low(id)),
            "dismiss" => Some(DueEvent::Dismiss(id)),
            "snooze" => Some(DueEvent::Snooze(id)),
            _ => None,
        }
    }
}

/// One reminder due, as listed.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Due {
    /// What tells it apart: a notification's tag, the page's element.
    pub id: String,
    /// A notification's title.
    pub title: String,
    /// The whole message.
    pub text: String,
    /// The core's Dismiss.
    pub dismiss: String,
    /// The core's Snooze, but for a summary of what was missed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snooze: Option<String>,
    /// At a block's end with work left short: the core's Carry Forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carry: Option<String>,
    /// When a block's work outruns its time: the core's Replan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replan: Option<String>,
    /// When a sitting's planned length ran out with its timer running: the core's Stop Timer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<String>,
    /// The sitting Stop Timer stops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sitting: Option<String>,
    /// The day's energy check-in: the core's I'm Low Today.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low: Option<String>,
    /// What carrying forward carries: `<series>@<date>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    /// What dismissing it dismisses: itself, or for a summary, everything missed.
    pub firings: Vec<DueReminder>,
    /// Its buttons, in the order every platform shows them: what it offers of its own (Carry
    /// Forward, Replan, Stop Timer) first, then Dismiss and Snooze. Each is handed back as its `DueEvent`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<DueButton>,
}

/// One of a reminder's buttons.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DueButton {
    /// Which: `carry`, `replan`, `stop`, `low`, `dismiss`, `snooze`, as `DueEvent::Carry`,
    /// `Replan`, `Stop`, `Low`, `Dismiss`, `Snooze`.
    pub id: String,
    /// Its name, the core's, in the shell's capitals.
    pub title: String,
    /// Its letter on a braille device (`braille::due_letter`); empty for Dismiss, which is the
    /// delete keys'.
    #[serde(default)]
    pub letter: String,
    /// What a notification's own button says once done, where the app is not there to say the
    /// write's own sentence: empty for Replan, which opens a screen.
    pub said: String,
}

/// A reminder's buttons, in order.
fn buttons(
    carry: Option<&String>,
    replan: Option<&String>,
    stop: Option<&String>,
    low: Option<&String>,
    dismiss: &str,
    snooze: Option<&String>,
) -> Vec<DueButton> {
    let button = |id: &str, title: &str, said: String| DueButton {
        id: id.to_owned(),
        title: title.to_owned(),
        letter: crate::braille::due_letter(id).unwrap_or_default().to_owned(),
        said,
    };
    let snoozed = format!("Snoozed for {}", lumenna_records::words::duration(lumenna_records::reminders::SNOOZE_MINS));
    carry
        .map(|title| button("carry", title, String::new()))
        .into_iter()
        .chain(replan.map(|title| button("replan", title, String::new())))
        .chain(stop.map(|title| button("stop", title, lumenna_records::words::timer_stopped())))
        .chain(low.map(|title| button("low", title, lumenna_records::energy::LOW_SAID.to_owned())))
        .chain([button("dismiss", dismiss, "Dismissed".to_owned())])
        .chain(snooze.map(|title| button("snooze", title, snoozed.clone())))
        .collect()
}

/// A notification to show as the platform shows one.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// What tells it apart.
    pub id: String,
    /// Its title.
    pub title: String,
    /// Its text.
    pub text: String,
}

impl crux_core::capability::Operation for Notice {
    type Output = ();
}

/// What `found` adds to the list, one by one and the missed as one summary.
#[must_use]
pub fn arrived(found: &DueReminders) -> Vec<Due> {
    let mut out = Vec::new();
    if !found.missed_summary.is_empty()
        && let Some(first) = found.missed.first()
    {
        out.push(Due {
            id: format!("missed-{}-{}", first.key, first.occurrence),
            title: "Lumenna".to_owned(),
            text: found.missed_summary.clone(),
            dismiss: first.dismiss.clone(),
            snooze: None,
            carry: None,
            replan: None,
            stop: None,
            sitting: None,
            low: None,
            block: None,
            firings: found.missed.clone(),
            buttons: buttons(None, None, None, None, &first.dismiss, None),
        });
    }
    for reminder in &found.due {
        out.push(Due {
            id: format!("{}-{}", reminder.key, reminder.occurrence),
            title: reminder.title.clone(),
            text: reminder.text.clone(),
            dismiss: reminder.dismiss.clone(),
            snooze: (!reminder.snooze.is_empty()).then(|| reminder.snooze.clone()),
            carry: (!reminder.carry.is_empty()).then(|| reminder.carry.clone()),
            replan: (!reminder.replan.is_empty()).then(|| reminder.replan.clone()),
            stop: (!reminder.stop.is_empty()).then(|| reminder.stop.clone()),
            sitting: (!reminder.sitting.is_empty()).then(|| reminder.sitting.clone()),
            low: (!reminder.low.is_empty()).then(|| reminder.low.clone()),
            block: Some(format!("{}@{}", reminder.target, reminder.occurrence)),
            firings: vec![reminder.clone()],
            buttons: buttons(
                Some(&reminder.carry).filter(|c| !c.is_empty()),
                Some(&reminder.replan).filter(|r| !r.is_empty()),
                Some(&reminder.stop).filter(|s| !s.is_empty()),
                Some(&reminder.low).filter(|l| !l.is_empty()),
                &reminder.dismiss,
                Some(&reminder.snooze).filter(|s| !s.is_empty()),
            ),
        });
    }
    out
}

/// One look covering two asked for while another was under way: from the earlier start to the
/// later end, `None` being now, the latest of all. A look given the moment a platform's alarm went
/// off must not be cut short by one at the app's own clock, which can lag behind it.
fn covering(first: (String, Option<String>), then: (String, Option<String>)) -> (String, Option<String>) {
    let at = |text: &str| text.parse::<jiff::Timestamp>().ok();
    let since = match (at(&first.0), at(&then.0)) {
        (Some(a), Some(b)) if b < a => then.0,
        _ => first.0,
    };
    let now = match (&first.1, &then.1) {
        (None, _) | (_, None) => None,
        (Some(a), Some(b)) => match (at(a), at(b)) {
            (Some(x), Some(y)) if x > y => first.1,
            _ => then.1,
        },
    };
    (since, now)
}

/// Whether the reminder `id` due offers what `has` asks of it.
fn offers(model: &Screen, id: &str, has: impl Fn(&Due) -> bool) -> bool {
    model.due.iter().any(|d| d.id == id && has(d))
}

/// Why a reminder does not offer `kind`.
fn not_offered(kind: ActionKind) -> String {
    lumenna_records::not_offered(kind, lumenna_records::Subject::Reminder, false)
}

/// Whether the store has an acknowledgement — dismissed, snoozed — of `firing`, from this
/// device or another: not one of an earlier firing under the same key, before its snooze ended
/// or its task or block was moved later. A warning whose moment moves by itself, or the day's
/// question, is dealt with once for its day.
fn acknowledged(snapshot: &lumenna_core::snapshot::Snapshot, firing: &DueReminder) -> bool {
    let (Ok(id), Ok(date)) = (firing.key.trim().parse(), firing.occurrence.parse::<jiff::civil::Date>()) else { return false };
    let Some(ack) = snapshot.acks.get(&(id, date)) else { return false };
    moves_itself(firing)
        || firing.at.parse::<jiff::Timestamp>().map_or(true, |at| {
            let snooze_ended =
                matches!(&ack.action, lumenna_core::model::ReminderAction::Snoozed { until } if until.timestamp() == at);
            !snooze_ended && ack.answers(at, lumenna_core::remind::set_for(snapshot, id, date).as_ref())
        })
}

/// Whether the reminder that went off as `firing` is set for later now: its own time changed, or
/// its task or block moved. It comes again then, and listed still, what is done with this one would
/// be done with that.
fn set_for_later(snapshot: &lumenna_core::snapshot::Snapshot, firing: &DueReminder, now: &jiff::ZonedDateTime) -> bool {
    use lumenna_core::model::ReminderAnchor;
    let (Ok(id), Ok(date), Ok(at)) =
        (firing.key.trim().parse(), firing.occurrence.parse::<jiff::civil::Date>(), firing.at.parse::<jiff::Timestamp>())
    else {
        return false;
    };
    if moves_itself(firing) {
        return false;
    }
    match lumenna_core::remind::set_moments(snapshot, id, &[date], now.time_zone()).get(&date) {
        Some((set, _)) => *set > at && *set > now.timestamp(),
        // A moment of its own, on another day.
        None => snapshot.reminders.get(&id).is_some_and(|reminder| {
            reminder.deleted_at.is_none() && matches!(&reminder.trigger.anchor, ReminderAnchor::Absolute(moment) if moment.date() != date)
        }),
    }
}

/// Whether `firing`'s moment moves by itself, as the day goes: an overrun's, a length used up, the
/// day's question.
fn moves_itself(firing: &DueReminder) -> bool {
    !firing.replan.is_empty() || !firing.stop.is_empty() || !firing.low.is_empty()
}

impl Screen {
    /// Takes off the list every reminder due whose firings have all been dealt with, here or on
    /// another device, or are set for later now: the store says so, whoever did it.
    pub(crate) fn drop_acknowledged(&mut self) {
        let Some(store) = &self.store else { return };
        let (snapshot, now) = (std::sync::Arc::clone(&store.snapshot), store.now.clone());
        let gone = |firing: &DueReminder| acknowledged(&snapshot, firing) || set_for_later(&snapshot, firing, &now);
        self.due.retain(|due| due.firings.is_empty() || !due.firings.iter().all(gone));
    }
}

impl Lumenna {
    /// Has the host do what the reminder `id`'s `button` does (`Lumenna::answer_reminder`); it
    /// leaves the list once the host has done it, and stays, its failure said, if the host could
    /// not. A second press meanwhile does nothing.
    fn deal(&self, id: &str, button: &str, model: &mut Screen) -> Command<Effect, Event> {
        let Some(item) = model.due.iter().find(|d| d.id == id).cloned() else { return Command::done() };
        if model.sending(|what| matches!(what, For::Due(dealing) if dealing == id)) {
            return Command::done();
        }
        let firings = item.firings.iter().map(Into::into).collect();
        write(model, HostRequest::AnswerReminder { button: button.to_owned(), firings }, For::Due(item.id)).1
    }

    pub(crate) fn due(&self, event: DueEvent, model: &mut Screen) -> Command<Effect, Event> {
        match event {
            // One look with the host at a time; those asked for meanwhile go as one after it,
            // so a burst of them (a clock moved on, a tab come back) is not a queue of them.
            DueEvent::Look { since, now } => {
                if model.looking {
                    model.look_next = Some(match model.look_next.take() {
                        Some(waiting) => covering(waiting, (since, now)),
                        None => (since, now),
                    });
                    return Command::done();
                }
                model.looking = true;
                host(HostRequest::RemindersDue { since, now })
            }
            DueEvent::LookBack => {
                // The app's own clock: the store's moment, else the device's.
                let now = model.store.as_ref().map_or_else(jiff::Timestamp::now, |store| store.now.timestamp());
                let since = now.checked_sub(jiff::SignedDuration::from_hours(LOOK_BACK_HOURS)).unwrap_or(now);
                self.due(DueEvent::Look { since: since.to_string(), now: Some(now.to_string()) }, model)
            }
            DueEvent::Press { id, button } => match DueEvent::pressed(&id, &button) {
                Some(event) => self.due(event, model),
                // No button of the core's: nothing a reminder offered was pressed.
                None => Command::done(),
            },
            DueEvent::Dismiss(id) => self.deal(&id, "dismiss", model),
            // A summary of what was missed has no Snooze: refused in the core's words.
            DueEvent::Snooze(id) if offers(model, &id, |d| d.stop.is_some()) => refused(lumenna_records::words::time_up_not_snoozed()),
            DueEvent::Snooze(id) if !offers(model, &id, |d| d.snooze.is_some()) => refused(lumenna_records::words::snooze_not_offered()),
            DueEvent::Snooze(id) => self.deal(&id, "snooze", model),
            // A reminder without the button refuses it, in the core's words.
            DueEvent::Carry(id) if !offers(model, &id, |d| d.carry.is_some()) => refused(not_offered(ActionKind::CarryRest)),
            // One this screen holds without Replan refuses it. One it never held — the system's
            // notification, on a platform that schedules them and never looks here — opens Replan
            // all the same: its button is what was pressed.
            DueEvent::Replan(id) if offers(model, &id, |d| d.replan.is_none()) => refused(not_offered(ActionKind::Replan)),
            DueEvent::Carry(id) => self.deal(&id, "carry", model),
            DueEvent::Stop(id) if !offers(model, &id, |d| d.stop.is_some()) => refused(not_offered(ActionKind::StopTimer)),
            DueEvent::Stop(id) => self.deal(&id, "stop", model),
            DueEvent::Low(id) if !offers(model, &id, |d| d.low.is_some()) => refused(not_offered(ActionKind::CheckIn)),
            DueEvent::Low(id) => self.deal(&id, "low", model),
            // Today, with Replan from Now open over it. Cancelled, the warning stays; something
            // replanned, it is dismissed.
            DueEvent::Replan(id) => {
                let opened = model.show_day(None).and(self.propose(proposal::Kind::Replan, model));
                // Only a warning held here is dismissed once something is replanned: the system
                // dismissed its own as it was pressed.
                model.replanning =
                    model.due.iter().find(|d| d.id == id).map(|d| d.firings.iter().map(Into::into).collect()).unwrap_or_default();
                opened
            }
            DueEvent::ReplanFiring { key, occurrence } => {
                let opened = model.show_day(None).and(self.propose(proposal::Kind::Replan, model));
                model.replanning = vec![ReminderFiring { key, occurrence, ..ReminderFiring::default() }];
                opened
            }
        }
    }

    /// What a look for reminders due found, and the store as it was then: whatever the store says
    /// was dealt with since, here or on another device, leaves the list, for a shell that looks but
    /// is never told the store moved.
    pub(crate) fn found(
        &self,
        result: Result<lumenna_records::reminders::DueReminders, LumennaError>,
        store: Option<crate::host::Arrival>,
        model: &mut Screen,
    ) -> Command<Effect, Event> {
        model.looking = false;
        if let Some(store) = store {
            model.take(store);
            model.drop_acknowledged();
            model.settle();
        }
        let next = match model.look_next.take() {
            Some((since, now)) => {
                model.looking = true;
                host(HostRequest::RemindersDue { since, now })
            }
            None => Command::done(),
        };
        let Ok(found) = result else { return next };
        let mut said = Command::done();
        for item in arrived(&found) {
            if model.due.iter().any(|d| d.id == item.id) {
                continue;
            }
            // Each is said, always, and shown as a notification where the platform allows.
            let notice: Command<Effect, Event> =
                Command::notify_shell(Notice { id: item.id.clone(), title: item.title.clone(), text: item.text.clone() }).into();
            said = said.and(self::say(item.text.clone())).and(notice);
            model.due.push(item);
        }
        render().and(said).and(next)
    }
}

#[cfg(test)]
mod tests {
    use super::{BUTTONS, DueEvent, DueReminder, acknowledged, buttons, covering};

    fn look(since: &str, now: Option<&str>) -> (String, Option<String>) {
        (since.to_owned(), now.map(str::to_owned))
    }

    #[test]
    fn a_reminder_given_here_leaves_the_list_once_dismissed_in_a_zone_where_its_time_came_first() {
        use lumenna_core::model::{Due, ReminderAck, ReminderAction, ReminderAnchor, ReminderTarget, SetFor, Task, Trigger};
        let nine = jiff::civil::date(2026, 5, 6).at(9, 0, 0, 0);
        let mut snapshot = lumenna_core::snapshot::Snapshot::default();
        let mut task = Task::new(lumenna_core::ProjectId::INBOX, "Call the bank", lumenna_core::order::OrderKey::middle());
        task.due = Some(Due::at(nine.date(), nine.time()));
        let trigger = Trigger::at(ReminderAnchor::Due);
        let key = lumenna_core::remind::default_key(&ReminderTarget::Task(task.id), &trigger);
        snapshot.settings.default_task_reminders = vec![trigger];
        snapshot.tasks.insert(task.id, task);
        // Given at 9:00 in New York, dismissed at 9:00 in London.
        let firing = DueReminder {
            key: key.to_string(),
            occurrence: nine.date().to_string(),
            at: "2026-05-06T13:00:00Z".to_owned(),
            target: String::new(),
            kind: String::new(),
            title: String::new(),
            text: String::new(),
            missed: String::new(),
            dismiss: String::new(),
            snooze: String::new(),
            carry: String::new(),
            replan: String::new(),
            stop: String::new(),
            sitting: String::new(),
            low: String::new(),
        };
        for (set_for, gone) in [(None, false), (Some(SetFor { clock: nine, zone: None }), true)] {
            let ack = ReminderAck {
                reminder_id: key,
                occurrence_date: nine.date(),
                action: ReminderAction::Dismissed,
                acked_at: "2026-05-06T08:00:00Z".parse().unwrap(),
                acked_by: lumenna_core::id::NodeId::from_bytes([1; 32]),
                target: None,
                set_for,
            };
            snapshot.acks.insert((key, nine.date()), ack);
            assert_eq!(acknowledged(&snapshot, &firing), gone);
        }
    }

    #[test]
    fn every_button_a_reminder_can_have_is_listed_in_its_order_and_is_an_event() {
        let title = &String::new();
        let every = buttons(Some(title), Some(title), Some(title), Some(title), title, Some(title));
        assert_eq!(every.iter().map(|button| button.id.as_str()).collect::<Vec<_>>(), BUTTONS);
        assert!(BUTTONS.iter().all(|button| DueEvent::pressed("reminder", button).is_some()));
    }

    #[test]
    fn looks_asked_for_meanwhile_go_as_one_from_the_earlier_start_to_the_later_end() {
        // An alarm's moment, then a look back by an app clock that had not reached it.
        let alarm = look("2026-11-27T05:35:59Z", Some("2026-11-27T05:36:00Z"));
        let back = look("2026-11-26T05:35:30Z", Some("2026-11-27T05:35:30Z"));
        assert_eq!(covering(alarm.clone(), back.clone()), look("2026-11-26T05:35:30Z", Some("2026-11-27T05:36:00Z")));
        assert_eq!(covering(back, alarm), look("2026-11-26T05:35:30Z", Some("2026-11-27T05:36:00Z")));
    }

    #[test]
    fn a_look_until_now_keeps_the_merged_look_until_now() {
        let until_now = look("2026-11-27T05:00:00Z", None);
        let earlier = look("2026-11-27T04:00:00Z", Some("2026-11-27T05:36:00Z"));
        assert_eq!(covering(until_now, earlier), look("2026-11-27T04:00:00Z", None));
    }
}
