//! Reminders through the surface: what an app is handed, what it says, and dealing with one.

use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use lumenna_host::{Lumenna, NewBlock};

fn open() -> (tempfile::TempDir, Lumenna) {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
    (directory, std::sync::Arc::try_unwrap(lumenna).ok().unwrap())
}

/// A one-off block on today `minutes_from_now` from now, as `HH:MM`, so the tests do not
/// depend on the hour they run.
fn block_in(lumenna: &Lumenna, title: &str, minutes_from_now: i64, assign: Option<&str>) -> String {
    let start = ZonedDateTime::now().checked_add(SignedDuration::from_mins(minutes_from_now)).unwrap();
    lumenna
        .add_block(NewBlock {
            title: title.to_owned(),
            at: format!("{:02}:{:02}", start.hour(), start.minute()),
            minutes: 30,
            date: Some(start.date().to_string()),
            kind: "work".to_owned(),
            ..NewBlock::default()
        })
        .unwrap();
    let block = lumenna.list_blocks().unwrap().rows.into_iter().find(|r| r.title == title).unwrap();
    if let Some(task) = assign {
        let id = lumenna.add_task(task).unwrap().affected.tasks[0].clone();
        lumenna.assign(&id, &block.id, None, None).unwrap();
    }
    block.id.split('@').next().unwrap().to_owned()
}

fn hours(h: i64) -> String {
    Timestamp::now().checked_add(SignedDuration::from_hours(h)).unwrap().to_string()
}

#[test]
fn a_block_takes_the_default_and_its_notification_says_what_it_holds() {
    let (_directory, lumenna) = open();
    block_in(&lumenna, "Deep work", 60, Some("Review PR"));
    let upcoming = lumenna.upcoming_reminders(hours(3)).unwrap();
    let deep = upcoming.due.iter().find(|n| n.title == "Deep work").expect("the default, 5 minutes before");
    assert_eq!(deep.text, "Deep work starts in 5 minutes — 1 task assigned, Review PR");
    assert_eq!(deep.kind, "block");
}

#[test]
fn terse_announcements_leave_out_what_a_block_holds() {
    let (_directory, lumenna) = open();
    lumenna.set_setting("verbosity", "terse").unwrap();
    block_in(&lumenna, "Deep work", 60, Some("Review PR"));
    let upcoming = lumenna.upcoming_reminders(hours(3)).unwrap();
    assert_eq!(upcoming.due[0].text, "Deep work starts in 5 minutes");
}

#[test]
fn terse_reminder_sentences_leave_out_the_name_the_list_already_says() {
    let (_directory, lumenna) = open();
    lumenna.set_setting("verbosity", "terse").unwrap();
    let series = block_in(&lumenna, "Deep work", 60, None);
    let added = lumenna.add_reminder(series.clone(), "end".to_owned(), 0).unwrap();
    assert_eq!(added.announcement, "Reminding when it ends");
    let id = lumenna.reminders_of(series).unwrap().reminders[0].id.clone();
    assert_eq!(lumenna.remove_reminder(id).unwrap().announcement, "No longer reminding when it ends");
}

#[test]
fn a_reminder_of_its_own_replaces_the_defaults_and_can_be_removed() {
    let (_directory, lumenna) = open();
    let series = block_in(&lumenna, "Deep work", 60, None);
    assert_eq!(lumenna.reminders_of(series.clone()).unwrap().announcement, "1 reminder, the defaults");
    let added = lumenna.add_reminder(series.clone(), "end".to_owned(), 0).unwrap();
    assert_eq!(added.announcement, "Reminding of Deep work when it ends");
    let list = lumenna.reminders_of(series.clone()).unwrap();
    assert_eq!(list.reminders.len(), 1);
    assert!(list.reminders[0].own);
    assert_eq!(list.reminders[0].words, "when it ends");
    let texts: Vec<String> = lumenna.upcoming_reminders(hours(3)).unwrap().due.into_iter().map(|n| n.text).collect();
    assert_eq!(texts, ["Deep work is ending"]);
    lumenna.remove_reminder(list.reminders[0].id.clone()).unwrap();
    assert_eq!(lumenna.reminders_of(series).unwrap().announcement, "1 reminder, the defaults");
}

#[test]
fn a_dismissed_firing_is_gone_and_a_snoozed_one_comes_back_later() {
    let (_directory, lumenna) = open();
    block_in(&lumenna, "Deep work", 60, None);
    block_in(&lumenna, "Review", 90, None);
    let upcoming = lumenna.upcoming_reminders(hours(3)).unwrap().due;
    let (deep, review) = (&upcoming[0], &upcoming[1]);
    lumenna.dismiss_reminder(deep.key.clone(), deep.occurrence.clone()).unwrap();
    lumenna.snooze_reminder(review.key.clone(), review.occurrence.clone(), Some(10)).unwrap();
    let after = lumenna.upcoming_reminders(hours(3)).unwrap().due;
    assert_eq!(after.len(), 1, "only the snoozed one");
    assert_eq!(after[0].title, "Review");
    let at: Timestamp = after[0].at.parse().unwrap();
    assert!(at < Timestamp::now().checked_add(SignedDuration::from_mins(11)).unwrap(), "ten minutes from now");
}

#[test]
fn a_reminder_snoozed_and_dismissed_ahead_of_time_does_not_come_at_its_own_time_and_one_moved_later_does() {
    let (_directory, lumenna) = open();
    let id = lumenna.add_task("Call the bank").unwrap().affected.tasks[0].clone();
    let due = |days: i64| {
        let day = ZonedDateTime::now().date().checked_add(jiff::Span::new().days(days)).unwrap();
        move |time: &str| lumenna_host::TaskEdit { due: Some(format!("{day} {time}")), ..Default::default() }
    };
    lumenna.edit_task(&id, due(1)("09:00")).unwrap();
    lumenna.add_reminder(id.clone(), "due".to_owned(), 0).unwrap();
    let upcoming = || lumenna.upcoming_reminders(hours(72)).unwrap().due;
    let first = upcoming().remove(0);
    lumenna.snooze_reminder(first.key.clone(), first.occurrence.clone(), Some(10)).unwrap();
    lumenna.dismiss_reminder(first.key.clone(), first.occurrence.clone()).unwrap();
    assert!(upcoming().is_empty());
    lumenna.dismiss_reminder(first.key.clone(), first.occurrence.clone()).unwrap();
    assert!(upcoming().is_empty(), "dismissed twice is still dismissed");
    lumenna.edit_task(&id, due(1)("15:00")).unwrap();
    assert_eq!(upcoming().len(), 1);
}

#[test]
fn what_came_while_nothing_ran_is_one_summary_and_what_is_fresh_is_said_alone() {
    let (_directory, lumenna) = open();
    let task = lumenna.add_task("Call the bank").unwrap().affected.tasks[0].clone();
    let due = ZonedDateTime::now().checked_sub(SignedDuration::from_mins(40)).unwrap();
    lumenna
        .edit_task(&task, lumenna_host::TaskEdit { due: Some(format!("{} {:02}:{:02}", due.date(), due.hour(), due.minute())), ..Default::default() })
        .unwrap();
    lumenna.add_reminder(task, "due".to_owned(), 0).unwrap();
    let fresh = lumenna.add_task("Water plants").unwrap().affected.tasks[0].clone();
    let soon = ZonedDateTime::now().checked_sub(SignedDuration::from_mins(1)).unwrap();
    lumenna
        .edit_task(&fresh, lumenna_host::TaskEdit { due: Some(format!("{} {:02}:{:02}", soon.date(), soon.hour(), soon.minute())), ..Default::default() })
        .unwrap();
    lumenna.add_reminder(fresh, "due".to_owned(), 0).unwrap();
    let since = Timestamp::now().checked_sub(SignedDuration::from_hours(2)).unwrap().to_string();
    let due = lumenna.reminders_due(since, None).unwrap();
    assert_eq!(due.missed_summary, "1 reminder missed: Call the bank was due.");
    assert_eq!(due.due.len(), 1);
    assert_eq!(due.due[0].text, "Water plants is due now");
}

#[test]
fn reminders_turned_off_on_this_device_give_nothing_here() {
    let (_directory, lumenna) = open();
    block_in(&lumenna, "Deep work", 60, None);
    lumenna.set_setting("reminders", "off").unwrap();
    let upcoming = lumenna.upcoming_reminders(hours(3)).unwrap();
    assert!(upcoming.due.is_empty());
    assert_eq!(upcoming.announcement, "Reminders are off on this device");
    let setting = lumenna.settings(Some("reminders".to_owned())).unwrap().settings.remove(0);
    assert!(!setting.syncs, "it is this device's alone");
}

#[test]
fn one_process_gives_reminders_and_delivery_picks_up_where_it_stopped() {
    let (_directory, lumenna) = open();
    let lock = lumenna.take_reminders().unwrap().expect("nobody else holds it");
    assert!(lumenna.take_reminders().unwrap().is_none(), "a second holder would say every reminder twice");
    block_in(&lumenna, "Deep work", 60, None);
    let fire: Timestamp = lumenna.upcoming_reminders(hours(3)).unwrap().due[0].at.parse().unwrap();
    let minutes = |m: i64| fire.checked_add(SignedDuration::from_mins(m)).unwrap().to_string();
    // The first delivery starts from its own moment: nothing is owed from before it ran.
    assert!(lumenna.deliver_reminders(lock.clone(), Some(minutes(-2))).unwrap().due.is_empty());
    let given = lumenna.deliver_reminders(lock.clone(), Some(minutes(1))).unwrap();
    assert_eq!(given.due.len(), 1, "the default, five minutes before Deep work");
    assert!(lumenna.deliver_reminders(lock.clone(), Some(minutes(2))).unwrap().due.is_empty(), "given once");
    drop(lock);
    assert!(lumenna.take_reminders().unwrap().is_some(), "free again once let go");
}

#[test]
fn a_reminder_is_added_and_removed_through_the_actions_every_app_offers() {
    let (_directory, lumenna) = open();
    let series = block_in(&lumenna, "Deep work", 120, None);
    let row = lumenna.list_blocks().unwrap().rows.remove(0);
    let open = row.actions.iter().find(|a| a.title == "Reminders").expect("a block's row opens its reminders");
    assert_eq!(open.question, lumenna_host::Question::Form);
    let list = lumenna.reminders_of(series.clone()).unwrap();
    let add = list.actions[0].clone();
    assert_eq!(add.title, "Add Reminder");
    lumenna.act(add.clone(), lumenna_host::Answer::Text { text: "10m after end".to_owned() }).unwrap();
    assert!(lumenna.act(add, lumenna_host::Answer::Text { text: "when it feels right".to_owned() }).is_err());
    let list = lumenna.reminders_of(series.clone()).unwrap();
    assert_eq!(list.reminders[0].words, "10 minutes after it ends");
    let titles: Vec<&str> = list.reminders[0].actions.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(titles, ["Change Time", "Remove Reminder"]);
    let remove = list.reminders[0].actions[1].clone();
    lumenna.act(remove, lumenna_host::Answer::Yes).unwrap();
    assert_eq!(lumenna.reminders_of(series).unwrap().announcement, "1 reminder, the defaults");
}

#[test]
fn a_task_with_no_due_date_offers_reminders_at_a_moment_and_takes_no_defaults() {
    let (_directory, lumenna) = open();
    let someday = lumenna.add_task("someday").unwrap().affected.tasks[0].clone();
    lumenna.add_task("call the bank tomorrow 3pm").unwrap();
    let rows = lumenna.list_tasks("").unwrap().rows;
    let offers = |title: &str| rows.iter().find(|r| r.title == title).unwrap().actions.iter().any(|a| a.title == "Reminders");
    assert!(offers("someday"));
    assert!(offers("call the bank"));
    let list = lumenna.reminders_of(someday.clone()).unwrap();
    assert_eq!(list.announcement, "No reminders", "the defaults count from a due date it lacks");
    assert!(list.notices[0].contains("a moment of its own"), "{:?}", list.notices);
    let lumenna_host::Question::Text { hint, .. } = &list.actions[0].question else { panic!() };
    assert_eq!(hint, "A day and a time, such as tomorrow at 9am.");
}

#[test]
fn a_reminder_at_a_moment_fires_then_and_a_day_alone_or_a_moment_past_is_refused() {
    let (_directory, lumenna) = open();
    let task = lumenna.add_task("water the plants").unwrap().affected.tasks[0].clone();
    let add = lumenna.reminders_of(task.clone()).unwrap().actions.remove(0);
    let at = ZonedDateTime::now().checked_add(SignedDuration::from_mins(90)).unwrap();
    let phrase = format!("{} at {:02}:{:02}", at.date(), at.hour(), at.minute());
    lumenna.act(add.clone(), lumenna_host::Answer::Text { text: format!("on {phrase}") }).unwrap();
    let list = lumenna.reminders_of(task.clone()).unwrap();
    let reminder = &list.reminders[0];
    assert_eq!(reminder.anchor, "absolute");
    assert_eq!(reminder.day.as_deref(), Some(at.date().to_string().as_str()));
    assert_eq!(reminder.time.as_deref(), Some(format!("{:02}:{:02}", at.hour(), at.minute()).as_str()));
    let fires = lumenna.upcoming_reminders(hours(3)).unwrap().due;
    assert_eq!(fires.len(), 1, "{fires:?}");
    assert!(fires[0].text.contains("water the plants"), "{}", fires[0].text);

    let refused = |text: &str| match lumenna.act(add.clone(), lumenna_host::Answer::Text { text: text.to_owned() }) {
        Err(error) => error.to_string(),
        Ok(_) => panic!("{text} was taken"),
    };
    assert!(refused("tomorrow").contains("say a time"), "{}", refused("tomorrow"));
    assert!(refused("yesterday at 9am").contains("passed"), "{}", refused("yesterday at 9am"));
    assert!(refused("when it feels right").contains("not a reminder"));
}

#[test]
fn the_defaults_are_set_as_phrases_and_read_back_as_them() {
    let (_directory, lumenna) = open();
    let get = |key: &str| lumenna.settings(Some(key.to_owned())).unwrap().settings.remove(0).value;
    assert_eq!(get("default-block-reminders"), "5m before start");
    lumenna.set_setting("default-block-reminders", "5m before start, at end").unwrap();
    assert_eq!(get("default-block-reminders"), "5m before start, at end");
    lumenna.set_setting("default-task-reminders", "1h30m before").unwrap();
    assert_eq!(get("default-task-reminders"), "1h30m before due");
    assert!(lumenna.set_setting("default-task-reminders", "at end").is_err(), "a task has no end");
    lumenna.set_setting("default-block-reminders", "").unwrap();
    assert_eq!(get("default-block-reminders"), "");
}

#[test]
fn a_notifications_buttons_are_the_cores() {
    let (_directory, lumenna) = open();
    block_in(&lumenna, "Deep work", 60, None);
    let first = lumenna.upcoming_reminders(hours(3)).unwrap().due.remove(0);
    assert_eq!((first.dismiss.as_str(), first.snooze.as_str()), ("Dismiss", "Snooze 10 Minutes"));
}

fn later(minutes: i64) -> Timestamp {
    Timestamp::now().checked_add(SignedDuration::from_mins(minutes)).unwrap()
}

#[test]
fn a_system_that_keeps_what_it_was_given_misses_only_what_came_past_its_window() {
    let (_directory, lumenna) = open();
    block_in(&lumenna, "Deep work", 30, None);
    block_in(&lumenna, "Review", 120, None);
    assert!(lumenna.missed_at(Vec::new(), true, later(0)).unwrap().due.is_empty(), "the first time, nothing");
    // Handed an hour ahead: Deep work's reminder, not Review's.
    let until = later(60).to_string();
    let handed = lumenna.upcoming_reminders(until.clone()).unwrap();
    assert_eq!(handed.due.len(), 1);
    lumenna.reminders_handed_over(until, Vec::new()).unwrap();
    // Unopened for three hours: Review's came past the window, so it was never shown.
    let missed = lumenna.missed_at(Vec::new(), true, later(180)).unwrap();
    assert_eq!(missed.missed_summary, "1 reminder missed: Review started.");
}

/// More than a system holds, the last few firing at one moment: the cut falls among them.
#[test]
fn what_is_past_the_most_a_system_holds_is_missed_once_and_only_what_it_was_not_handed() {
    let (_directory, lumenna) = open();
    for hour in 1..4 {
        for name in ["a", "b", "c"] {
            block_in(&lumenna, &format!("{name}{hour}"), hour * 60, None);
        }
    }
    lumenna.missed_at(Vec::new(), true, later(0)).unwrap();
    let until = later(48 * 60).to_string();
    let mut all = lumenna.upcoming_reminders(until.clone()).unwrap().due;
    all.sort_by(|a, b| a.at.cmp(&b.at));
    assert_eq!(all.len(), 9);
    let left = all.split_off(7);
    assert_eq!(left[0].at, all[6].at, "a tie at the cut");
    lumenna.reminders_handed_over(until, left.clone()).unwrap();
    // Asking again, as another client may, hands nothing over.
    lumenna.upcoming_reminders(later(72 * 60).to_string()).unwrap();

    // The first of them handed is given; a window handed over later still leaves these two.
    assert_eq!(lumenna.missed_at(Vec::new(), true, later(100)).unwrap().missed, []);
    lumenna.handed_over_at(&later(50 * 60).to_string(), &[], later(4 * 60)).unwrap();
    let missed = lumenna.missed_at(Vec::new(), true, later(5 * 60)).unwrap();
    assert_eq!(missed.missed, left);
    assert_eq!(lumenna.missed_at(Vec::new(), true, later(6 * 60)).unwrap().missed, [], "said once");
}

/// The Timer control arms without looking for what was missed first.
#[test]
fn what_fired_after_a_window_ran_out_is_still_missed_once_another_is_handed_over() {
    let (_directory, lumenna) = open();
    block_in(&lumenna, "Review", 120, None);
    lumenna.missed_at(Vec::new(), true, later(0)).unwrap();
    lumenna.reminders_handed_over(later(60).to_string(), Vec::new()).unwrap();
    lumenna.handed_over_at(&later(50 * 60).to_string(), &[], later(150)).unwrap();
    let missed = lumenna.missed_at(Vec::new(), true, later(180)).unwrap();
    assert_eq!(missed.missed_summary, "1 reminder missed: Review started.");
}

#[test]
fn a_system_whose_restart_clears_its_alarms_misses_what_it_did_not_show() {
    let (_directory, lumenna) = open();
    block_in(&lumenna, "Deep work", 30, None);
    block_in(&lumenna, "Review", 120, None);
    lumenna.missed_at(Vec::new(), false, later(0)).unwrap();
    let all = lumenna.upcoming_reminders(later(180).to_string()).unwrap().due;
    let deep = all.iter().find(|n| n.title == "Deep work").unwrap();
    // Deep work's alarm went off and was shown; then the phone was off past Review's.
    let shown = vec![format!("{}@{}", deep.key, deep.occurrence)];
    let missed = lumenna.missed_at(shown, false, later(180)).unwrap();
    assert_eq!(missed.missed_summary, "1 reminder missed: Review started.");
    assert!(lumenna.missed_at(Vec::new(), false, later(181)).unwrap().missed.is_empty(), "said once");
}

#[test]
fn a_reminder_is_delivered_only_to_a_paired_device_and_already_everywhere_changes_nothing() {
    let (_directory, lumenna) = open();
    let task = lumenna.add_task("call the bank tomorrow 3pm").unwrap().affected.tasks[0].clone();
    let add = lumenna.reminders_of(task.clone()).unwrap().actions.remove(0);
    lumenna.act(add, lumenna_host::Answer::Text { text: "at due".to_owned() }).unwrap();
    let reminder = lumenna.reminders_of(task).unwrap().reminders.remove(0);
    assert!(!reminder.actions.iter().any(|a| a.title == "Deliver On"), "an unpaired device has nowhere else to choose");
    let unchanged = lumenna.deliver_reminder(reminder.id.clone(), "all".to_owned()).unwrap();
    assert_eq!(unchanged.announcement, "it fires there already");
    let stranger = "0".repeat(64);
    let refused = lumenna.deliver_reminder(reminder.id.clone(), format!("only:{stranger}")).unwrap_err().to_string();
    assert!(refused.contains("not paired"), "{refused}");
    assert!(lumenna.deliver_reminder(reminder.id, "somewhere".to_owned()).is_err());
}

#[test]
fn a_task_held_to_a_time_zone_says_so_and_its_reminder_fires_at_that_zones_time() {
    let (_directory, lumenna) = open();
    let task = lumenna.add_task("call Delhi tomorrow at 3pm").unwrap().affected.tasks[0].clone();
    let add = lumenna.reminders_of(task.clone()).unwrap().actions.remove(0);
    lumenna.act(add, lumenna_host::Answer::Text { text: "at due".to_owned() }).unwrap();
    let floating: Timestamp = lumenna.upcoming_reminders(hours(48)).unwrap().due[0].at.parse().unwrap();

    let row = lumenna.list_tasks("").unwrap().rows.remove(0);
    // One whose clock no machine this is run on keeps: a zone at the same time as here is not said.
    let zone = row.actions.iter().find(|a| a.title == "Time Zone").expect("a task due at a time offers it").clone();
    assert!(lumenna.act(zone.clone(), lumenna_host::Answer::Text { text: "Atlantis/Lost".to_owned() }).is_err());
    lumenna.act(zone, lumenna_host::Answer::Text { text: "asia/kolkata".to_owned() }).unwrap();
    let row = lumenna.list_tasks("").unwrap().rows.remove(0);
    assert!(row.value.as_deref().unwrap_or_default().contains("Asia/Kolkata time"), "{:?}", row.value);

    let held: Timestamp = lumenna.upcoming_reminders(hours(48)).unwrap().due[0].at.parse().unwrap();
    let tomorrow = ZonedDateTime::now().date().tomorrow().unwrap();
    let there = tomorrow.at(15, 0, 0, 0).in_tz("Asia/Kolkata").unwrap().timestamp();
    assert_eq!(held, there, "3pm in Delhi, wherever this device is");
    let here = tomorrow.at(15, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp();
    assert_eq!(floating, here, "a floating time is this device's");
}

#[test]
fn a_task_held_to_a_time_zone_stays_held_to_it_when_its_due_date_moves() {
    let (_directory, lumenna) = open();
    let task = lumenna.add_task("call Delhi tomorrow at 3pm").unwrap().affected.tasks[0].clone();
    lumenna.set_task_zone(&task, Some("Asia/Kolkata".to_owned())).unwrap();
    let edit = |due: &str| lumenna_host::TaskEdit { due: Some(due.to_owned()), ..Default::default() };
    lumenna.edit_task(&task, edit("in 2 days at 4pm")).unwrap();
    let value = |lumenna: &Lumenna| lumenna.list_tasks("").unwrap().rows.remove(0).value.unwrap_or_default();
    assert!(value(&lumenna).contains("Asia/Kolkata time"), "{}", value(&lumenna));
    // A day alone has no time to hold to a zone.
    lumenna.edit_task(&task, edit("tomorrow")).unwrap();
    assert!(!value(&lumenna).contains("Asia/Kolkata"), "{}", value(&lumenna));
}

/// A block under way that ends in an hour with Essay left short of its planned hour, its own
/// reminder at its end, and a block to carry the rest to tomorrow: the block's end, as the
/// reminder says it.
fn ending_short(lumenna: &Lumenna) -> lumenna_host::DueReminder {
    let series = block_in(lumenna, "Deep work", -10, None);
    lumenna.add_reminder(series.clone(), "end".to_owned(), 0).unwrap();
    let tomorrow = ZonedDateTime::now().date().tomorrow().unwrap().to_string();
    let admin = NewBlock { title: "Admin".to_owned(), at: "09:00".to_owned(), minutes: 60, date: Some(tomorrow), kind: "work".to_owned(), ..NewBlock::default() };
    lumenna.add_block(admin).unwrap();
    let essay = lumenna.add_task("Essay").unwrap().affected.tasks[0].clone();
    let day = lumenna.show_block(&series).unwrap().start_date;
    lumenna.assign(&essay, &series, Some(day), Some(60)).unwrap();
    at_its_end(lumenna).expect("its end offers the rest on")
}

fn at_its_end(lumenna: &Lumenna) -> Option<lumenna_host::DueReminder> {
    lumenna.upcoming_reminders(hours(3)).unwrap().due.into_iter().find(|d| d.text.starts_with("Deep work is ending"))
}

#[test]
fn a_reminders_carry_forward_dismisses_it_and_one_undo_takes_both_back() {
    let (_directory, lumenna) = open();
    let due = ending_short(&lumenna);
    assert_eq!(due.carry, "Carry Forward");
    let tomorrow = || lumenna.plan(Some("tomorrow".to_owned())).unwrap().blocks[0].assignments.len();
    let carried = lumenna.answer_reminder("carry", &[(&due).into()]).unwrap();
    assert_eq!(carried.announcement, "Carried forward Essay to Admin");
    assert_eq!((at_its_end(&lumenna).map(|d| d.text), tomorrow()), (None, 1), "carried, and dealt with on every device");
    assert_eq!(lumenna.undo().unwrap().announcement, "Undid: Carried forward Essay to Admin");
    assert_eq!((at_its_end(&lumenna).map(|d| d.carry), tomorrow()), (Some("Carry Forward".to_owned()), 0), "as it was, to be answered again");
}

#[test]
fn a_summarys_dismiss_and_a_snooze_are_each_one_change_whatever_they_answer() {
    let (_directory, lumenna) = open();
    block_in(&lumenna, "Deep work", 60, None);
    block_in(&lumenna, "Review", 90, None);
    let due = || lumenna.upcoming_reminders(hours(3)).unwrap().due;
    let firings: Vec<_> = due().iter().map(Into::into).collect();
    assert_eq!(firings.len(), 2);
    assert_eq!(lumenna.answer_reminder("dismiss", &firings).unwrap().announcement, "Dismissed");
    assert!(due().is_empty());
    lumenna.undo().unwrap();
    assert_eq!(due().len(), 2, "both back at once");
    assert_eq!(lumenna.answer_reminder("snooze", &firings).unwrap().announcement, "Snoozed for 10 minutes");
    lumenna.undo().unwrap();
    assert_eq!(due().iter().map(lumenna_host::ReminderFiring::from).collect::<Vec<_>>(), firings);
    assert!(lumenna.answer_reminder("replan", &firings).is_err(), "Replan is a screen of the app's");
    assert!(lumenna.answer_reminder("dismiss", &[]).is_err(), "nothing was answered");
}

#[test]
fn a_reminder_shown_is_to_be_taken_away_once_it_is_dealt_with_anywhere() {
    let (_directory, lumenna) = open();
    let now = ZonedDateTime::now();
    let task = |title: &str, minutes: i64| {
        let due = now.checked_sub(SignedDuration::from_mins(minutes)).unwrap();
        let id = lumenna.add_task(&format!("{title} {} at {}", due.date(), due.strftime("%H:%M"))).unwrap().affected.tasks[0].clone();
        lumenna.add_reminder(id.clone(), "due".to_owned(), 0).unwrap();
        id
    };
    task("Call the bank", 3);
    let done = task("Pay rent", 2);
    task("Post the letter", 1);
    let since = now.timestamp().checked_sub(SignedDuration::from_mins(30)).unwrap().to_string();
    let shown: Vec<lumenna_host::ReminderFiring> = lumenna.reminders_due(since, None).unwrap().due.iter().map(Into::into).collect();
    assert_eq!(shown.len(), 3);
    let gone = || lumenna.reminders_dealt_with(shown.clone(), None).unwrap();
    assert_eq!(gone(), [], "each is still due");
    lumenna.snooze_reminder(shown[0].key.clone(), shown[0].occurrence.clone(), None).unwrap();
    assert_eq!(gone(), [shown[0].clone()], "snoozed: it comes again");
    lumenna.complete_task(&done).unwrap();
    assert_eq!(gone(), shown[..2]);
    lumenna.dismiss_reminder(shown[2].key.clone(), shown[2].occurrence.clone()).unwrap();
    assert_eq!(gone(), shown);
}

#[test]
fn stopping_the_timer_or_saying_low_from_a_reminder_dismisses_it_in_the_same_change() {
    let (_directory, lumenna) = open();
    let series = block_in(&lumenna, "Deep work", -10, None);
    let essay = lumenna.add_task("Essay").unwrap().affected.tasks[0].clone();
    let day = lumenna.show_block(&series).unwrap().start_date;
    lumenna.assign(&essay, &series, Some(day.clone()), Some(25)).unwrap();
    let sitting = || lumenna.plan(Some(day.clone())).unwrap().blocks.into_iter().find(|b| b.title == "Deep work").unwrap().assignments.remove(0);
    lumenna.start_timer(&sitting().id).unwrap();
    let up = || lumenna.upcoming_reminders(hours(1)).unwrap().due.into_iter().find(|d| !d.stop.is_empty());
    let due = up().expect("its planned length runs out");
    let stopped = lumenna.answer_reminder("stop", &[(&due).into()]).unwrap();
    assert_eq!(stopped.announcement, "Logged 0 minutes");
    assert!(!sitting().running);
    lumenna.undo().unwrap();
    assert!(sitting().running && up().is_some(), "running again, and to be said again");
    // Stopped elsewhere already: said, and dealt with all the same.
    lumenna.stop_timer(&sitting().id, None).unwrap();
    let again = lumenna.answer_reminder("stop", &[(&due).into()]).unwrap();
    assert_eq!(again.announcement, "that timer is not running; no minutes logged");
    assert_eq!(lumenna.undo().unwrap().announcement, "Undid: Dismissed", "the answer alone, nothing else having changed");

    let check_in = lumenna_host::ReminderFiring {
        key: lumenna_core::remind::check_in_key().to_string(),
        occurrence: ZonedDateTime::now().date().to_string(),
        ..Default::default()
    };
    let low = || lumenna.energy_today().unwrap().level;
    let before = low();
    assert!(lumenna.answer_reminder("low", &[check_in]).unwrap().announcement.starts_with("You are low today"));
    lumenna.undo().unwrap();
    assert_eq!(low(), before);
}

#[test]
fn a_reminder_answered_ahead_of_time_with_carry_stop_or_low_does_not_come_at_its_own_time() {
    let (_directory, lumenna) = open();
    let given = |due: &lumenna_host::DueReminder| {
        let at: Timestamp = due.at.parse().unwrap();
        let around = |mins| at.checked_add(SignedDuration::from_mins(mins)).unwrap().to_string();
        let window = lumenna.reminders_due(around(-1), Some(around(1))).unwrap();
        window.due.iter().any(|d| (&d.key, &d.occurrence) == (&due.key, &due.occurrence))
    };
    let answer = |button: &str, due: &lumenna_host::DueReminder| {
        assert!(given(due), "{button}: it comes unless it is answered");
        lumenna.answer_reminder(button, &[due.into()]).unwrap();
        assert!(!given(due), "{button}");
        let mut store = lumenna.store();
        store.load_all_years().unwrap();
        let ack = store.snapshot().0.acks[&(due.key.parse().unwrap(), due.occurrence.parse().unwrap())].clone();
        // What a device asks of it later: whether it was dealt with as late as it goes off.
        assert!(ack.acked_at >= due.at.parse().unwrap(), "{button}: {} for one at {}", ack.acked_at, due.at);
    };
    let ahead = || lumenna.upcoming_reminders(hours(47)).unwrap().due;

    answer("carry", &ending_short(&lumenna));

    let series = block_in(&lumenna, "Review", -5, None);
    let email = lumenna.add_task("Email").unwrap().affected.tasks[0].clone();
    let day = lumenna.show_block(&series).unwrap().start_date;
    lumenna.assign(&email, &series, Some(day.clone()), Some(25)).unwrap();
    let plan = lumenna.plan(Some(day)).unwrap();
    lumenna.start_timer(&plan.blocks.iter().find(|b| b.title == "Review").unwrap().assignments[0].id).unwrap();
    answer("stop", &ahead().into_iter().find(|d| !d.stop.is_empty()).expect("its planned length runs out"));

    lumenna.set_setting("energy-check-in", "09:00").unwrap();
    answer("low", &ahead().into_iter().find(|d| !d.low.is_empty()).expect("a check-in within two days"));
}

#[test]
fn the_days_briefing_says_what_the_day_holds_and_opens_looking_ahead() {
    let (_directory, lumenna) = open();
    let ahead = || lumenna.upcoming_reminders(hours(47)).unwrap().due.into_iter().filter(|d| d.kind == "day").collect::<Vec<_>>();
    assert!(ahead().is_empty(), "none unless the person sets one");
    lumenna.set_setting("briefing", "07:30").unwrap();
    let given = ahead();
    let first = given.first().expect("within two days");
    assert_eq!((first.target.as_str(), first.low.as_str()), ("ahead", ""));
    assert!(first.text.contains("free today"), "{}", first.text);
    lumenna.set_setting("energy-check-in", "09:00").unwrap();
    let targets: std::collections::BTreeSet<String> = ahead().into_iter().map(|d| d.target).collect();
    assert_eq!(targets.into_iter().collect::<Vec<_>>(), ["ahead", "energy-today"]);
    lumenna.set_setting("briefing", "").unwrap();
    assert!(ahead().iter().all(|d| d.target == "energy-today"));
}

#[test]
fn a_reminder_too_fresh_to_be_called_missed_is_caught_up_at_the_next_look() {
    let (_directory, lumenna) = open();
    block_in(&lumenna, "Deep work", 60, None);
    let fire: Timestamp = lumenna.upcoming_reminders(hours(3)).unwrap().due[0].at.parse().unwrap();
    let after = |seconds: i64| fire.checked_add(SignedDuration::from_secs(seconds)).unwrap();
    let look = |seconds| lumenna.missed_at(Vec::new(), false, after(seconds)).unwrap();
    look(-600);
    // Half a minute late may be the system about to give it.
    assert!(look(30).due.is_empty());
    let found = look(300);
    assert_eq!(found.due.len() + found.missed.len(), 1, "never given, so said now");
    let found = look(400);
    assert_eq!(found.due.len() + found.missed.len(), 0, "and once");
}

/// The only reminder `target` has.
fn only(lumenna: &Lumenna, target: &str) -> lumenna_host::ReminderView {
    let mut list = lumenna.reminders_of(target.to_owned()).unwrap().reminders;
    assert_eq!(list.len(), 1, "{list:?}");
    list.remove(0)
}

/// What Change Time asks of `reminder`, and the line it starts from.
fn changing(reminder: &lumenna_host::ReminderView) -> (lumenna_host::Action, String) {
    let action = reminder.actions.iter().find(|a| a.kind == lumenna_host::ActionKind::Edit).unwrap().clone();
    let lumenna_host::Question::Text { initial, .. } = action.question.clone() else { panic!("{action:?}") };
    (action, initial)
}

#[test]
fn a_reminders_time_is_changed_where_it_stands_and_the_line_starts_from_what_it_is_set_for() {
    let (_directory, lumenna) = open();
    let task = lumenna.add_task("call the bank tomorrow 3pm").unwrap().affected.tasks[0].clone();
    let block = block_in(&lumenna, "Deep work", 90, None);
    let say = |action: lumenna_host::Action, text: &str| lumenna.act(action, lumenna_host::Answer::Text { text: text.to_owned() });
    let tomorrow = ZonedDateTime::now().date().tomorrow().unwrap();
    let moment = format!("on {tomorrow} at 09:30");
    let of_task = ["30m before due", "at due", "1h5m after due", "2h before due", &moment];
    let of_block = ["5m before start", "at end", "10m after end", &moment, "at start"];
    for (target, phrases) in [(&task, of_task), (&block, of_block)] {
        lumenna.add_reminder_saying(target.clone(), "1m before".to_owned()).unwrap();
        let first = only(&lumenna, target);
        for phrase in phrases {
            let (action, _) = changing(&only(&lumenna, target));
            assert!(say(action, phrase).unwrap().announcement.starts_with("Now reminding of "));
            let now = only(&lumenna, target);
            assert_eq!(now.id, first.id);
            let (action, starts) = changing(&now);
            assert_eq!(starts, phrase);
            // Read back, it is the same: nothing changes.
            assert_eq!(say(action, &starts).unwrap().announcement, "it goes off then already");
        }
        lumenna.undo().unwrap();
        assert_eq!(changing(&only(&lumenna, target)).1, phrases[3], "one undo gives back the one before");
    }
    let (action, _) = changing(&only(&lumenna, &task));
    for wrong in ["at end", "gibberish", "on 2020-01-01 at 09:00", ""] {
        assert!(say(action.clone(), wrong).is_err(), "{wrong}");
    }
}

#[test]
fn a_moment_already_past_still_reads_back_as_itself() {
    let (_directory, lumenna) = open();
    let task = lumenna.add_task("call the bank").unwrap().affected.tasks[0].clone();
    let soon = ZonedDateTime::now().checked_add(SignedDuration::from_mins(30)).unwrap();
    lumenna.add_reminder_saying(task.clone(), soon.strftime("on %Y-%m-%d at %H:%M").to_string()).unwrap();
    let reminder = only(&lumenna, &task);
    let exported = lumenna.export(lumenna_host::ExportFormat::Json, None, false).unwrap().content.unwrap();
    let year_before = ZonedDateTime::now().year() - 1;
    let then = soon.with().year(year_before).build().unwrap();
    let past = exported.replace(&soon.strftime("%Y-%m-%dT%H:%M").to_string(), &then.strftime("%Y-%m-%dT%H:%M").to_string());
    let (_elsewhere, other) = open();
    other.import_bytes("past.json", past.as_bytes(), &[]).unwrap();
    let there = only(&other, &task);
    let (action, starts) = changing(&there);
    assert_eq!((there.id, starts.as_str()), (reminder.id, then.strftime("on %Y-%m-%d at %H:%M").to_string().as_str()));
    let unchanged = other.act(action, lumenna_host::Answer::Text { text: starts }).unwrap();
    assert_eq!(unchanged.announcement, "it goes off then already");
}

#[test]
fn a_reminder_dismissed_and_then_set_for_later_is_given_again_and_undoing_that_leaves_it_dismissed() {
    let (_directory, lumenna) = open();
    let block = block_in(&lumenna, "Deep work", 20, None);
    lumenna.add_reminder_saying(block.clone(), "25m before start".to_owned()).unwrap();
    let due = || {
        let found = lumenna.reminders_due(hours(-1), Some(hours(1))).unwrap();
        found.due.into_iter().chain(found.missed).collect::<Vec<_>>()
    };
    let given = due().remove(0);
    lumenna.dismiss_reminder(given.key.clone(), given.occurrence.clone()).unwrap();
    assert!(due().is_empty());
    lumenna.change_reminder(given.key.clone(), Some("5m before start"), None).unwrap();
    let again = due();
    assert_eq!((again.len(), &again[0].key), (1, &given.key));
    assert!(again[0].text.starts_with("Deep work starts in 5 minutes"));
    lumenna.undo().unwrap();
    assert!(due().is_empty());
}

#[test]
fn a_default_reminder_is_not_changed_from_one_task_and_says_why() {
    let (_directory, lumenna) = open();
    lumenna.set_setting("default-task-reminders", "10m before").unwrap();
    let task = lumenna.add_task("call the bank tomorrow 3pm").unwrap().affected.tasks[0].clone();
    let default = only(&lumenna, &task);
    assert!(!default.own && default.actions.is_empty(), "{default:?}");
    let refused = lumenna.change_reminder(default.id, Some("at due"), None).unwrap_err().to_string();
    assert_eq!(refused, "It is a default reminder, changed in Settings. A reminder of its own takes the place of the defaults.");
}
