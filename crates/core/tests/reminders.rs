//! When reminders fire, worked out from the synced records alone.

use jiff::civil::{date, time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use lumenna_core::id::{NodeId, ProjectId, ReminderId, TaskId};
use lumenna_core::model::{
    BlockException, BlockKind, BlockSeries, Delivery, Due, ExceptionAction, Project, Reminder,
    ReminderAck, ReminderAction, ReminderAnchor, ReminderTarget, Task, TaskCompletion, Trigger,
};
use lumenna_core::order::OrderKey;
use lumenna_core::remind::{default_key, firings};
use lumenna_core::snapshot::Snapshot;
use lumenna_core::SeriesId;

fn zone() -> TimeZone {
    TimeZone::get("America/New_York").unwrap()
}

fn at(y: i16, m: i8, d: i8, h: i8, min: i8) -> Timestamp {
    date(y, m, d).at(h, min, 0, 0).to_zoned_datetime(zone()).unwrap().timestamp()
}

struct World {
    snapshot: Snapshot,
    project: ProjectId,
}

impl World {
    fn new() -> Self {
        let mut snapshot = Snapshot::default();
        let inbox = Project::inbox();
        let project = inbox.id;
        snapshot.projects.insert(inbox.id, inbox);
        // No defaults unless a test asks for them, so each test says what fires.
        snapshot.settings.default_block_reminders = Vec::new();
        snapshot.settings.default_task_reminders = Vec::new();
        Self { snapshot, project }
    }

    fn task(&mut self, title: &str, due: Due) -> TaskId {
        let mut task = Task::new(self.project, title, OrderKey::middle());
        task.due = Some(due);
        let id = task.id;
        self.snapshot.tasks.insert(id, task);
        id
    }

    fn daily(&mut self, title: &str, h: i8, m: i8, minutes: u32) -> SeriesId {
        let mut series = BlockSeries::one_off(title, BlockKind::Work, date(2026, 3, 1), time(h, m, 0, 0), minutes).unwrap();
        series.rrule = Some("FREQ=DAILY".to_owned());
        series.end_date = None;
        let id = series.id;
        self.snapshot.series.insert(id, series);
        id
    }

    fn remind(&mut self, target: ReminderTarget, trigger: Trigger) -> Reminder {
        let reminder = Reminder::new(target, trigger).unwrap();
        self.snapshot.reminders.insert(reminder.id, reminder.clone());
        reminder
    }

    fn fired(&self, from: Timestamp, until: Timestamp) -> Vec<Timestamp> {
        firings(&self.snapshot, from, until, &zone(), None).firings.into_iter().map(|f| f.at).collect()
    }
}

#[test]
fn a_block_reminder_fires_before_each_occurrence_and_not_on_a_cancelled_one() {
    let mut world = World::new();
    let deep = world.daily("Deep work", 9, 0, 120);
    world.remind(ReminderTarget::Block(deep), Trigger::before(ReminderAnchor::BlockStart, 5));
    world.snapshot.exceptions.insert(
        (deep, date(2026, 5, 7)),
        BlockException { series_id: deep, original_date: date(2026, 5, 7), action: ExceptionAction::Cancelled },
    );
    let fired = world.fired(at(2026, 5, 6, 0, 0), at(2026, 5, 9, 0, 0));
    assert_eq!(fired, [at(2026, 5, 6, 8, 55), at(2026, 5, 8, 8, 55)], "not on the 7th, which was cancelled");
}

#[test]
fn a_block_without_reminders_of_its_own_takes_the_defaults_and_one_with_them_does_not() {
    let mut world = World::new();
    world.snapshot.settings.default_block_reminders = vec![Trigger::before(ReminderAnchor::BlockStart, 5)];
    world.daily("Deep work", 9, 0, 120);
    let lunch = world.daily("Lunch", 12, 0, 30);
    world.remind(ReminderTarget::Block(lunch), Trigger::at(ReminderAnchor::BlockEnd));
    let fired = world.fired(at(2026, 5, 6, 0, 0), at(2026, 5, 7, 0, 0));
    assert_eq!(fired, [at(2026, 5, 6, 8, 55), at(2026, 5, 6, 12, 30)]);
}

#[test]
fn a_task_reminder_counts_from_its_due_time_or_the_all_day_hour() {
    let mut world = World::new();
    let call = world.task("Call the bank", Due::at(date(2026, 5, 6), time(15, 0, 0, 0)));
    let rent = world.task("Pay rent", Due::on(date(2026, 5, 6)));
    world.remind(ReminderTarget::Task(call), Trigger::before(ReminderAnchor::Due, 30));
    world.remind(ReminderTarget::Task(rent), Trigger::at(ReminderAnchor::Due));
    let fired = world.fired(at(2026, 5, 6, 0, 0), at(2026, 5, 7, 0, 0));
    assert_eq!(fired, [at(2026, 5, 6, 9, 0), at(2026, 5, 6, 14, 30)], "the all-day hour is 9:00");
}

#[test]
fn a_completed_or_trashed_task_fires_nothing() {
    let mut world = World::new();
    let done = world.task("Done already", Due::at(date(2026, 5, 6), time(15, 0, 0, 0)));
    let trashed = world.task("Thrown away", Due::at(date(2026, 5, 6), time(16, 0, 0, 0)));
    world.remind(ReminderTarget::Task(done), Trigger::at(ReminderAnchor::Due));
    world.remind(ReminderTarget::Task(trashed), Trigger::at(ReminderAnchor::Due));
    let completion = TaskCompletion::new(done, None);
    world.snapshot.completions.insert(completion.id, completion);
    world.snapshot.tasks.get_mut(&trashed).unwrap().deleted_at = Some(Timestamp::now());
    assert!(world.fired(at(2026, 5, 6, 0, 0), at(2026, 5, 7, 0, 0)).is_empty());
}

#[test]
fn a_dismissal_stops_one_firing_and_a_snooze_moves_it() {
    let mut world = World::new();
    let deep = world.daily("Deep work", 9, 0, 120);
    let reminder = world.remind(ReminderTarget::Block(deep), Trigger::at(ReminderAnchor::BlockStart));
    let ack = |date, action| ReminderAck {
        reminder_id: reminder.id,
        occurrence_date: date,
        action,
        acked_at: Timestamp::now(),
        acked_by: NodeId::from_bytes([1; 32]),
        target: None,
        set_for: None,
    };
    world.snapshot.acks.insert((reminder.id, date(2026, 5, 6)), ack(date(2026, 5, 6), ReminderAction::Dismissed));
    let later = date(2026, 5, 7).at(9, 10, 0, 0).to_zoned_datetime(zone()).unwrap();
    world.snapshot.acks.insert((reminder.id, date(2026, 5, 7)), ack(date(2026, 5, 7), ReminderAction::Snoozed { until: later }));
    let fired = world.fired(at(2026, 5, 6, 0, 0), at(2026, 5, 8, 0, 0));
    assert_eq!(fired, [at(2026, 5, 7, 9, 10)], "the 6th dismissed, the 7th snoozed ten minutes");
}

/// What was done with `key`'s firing on `day`, at `acked_at`.
fn done(key: ReminderId, day: jiff::civil::Date, action: ReminderAction, acked_at: Timestamp) -> ReminderAck {
    ReminderAck { reminder_id: key, occurrence_date: day, action, acked_at, acked_by: NodeId::from_bytes([1; 32]), target: None, set_for: None }
}

#[test]
fn a_reminder_dismissed_fires_again_once_its_task_or_block_is_moved_later_that_day() {
    let mut world = World::new();
    let day = date(2026, 5, 6);
    let call = world.task("Call the bank", Due::at(day, time(9, 0, 0, 0)));
    let deep = world.daily("Deep work", 9, 0, 120);
    let due = world.remind(ReminderTarget::Task(call), Trigger::at(ReminderAnchor::Due));
    let start = world.remind(ReminderTarget::Block(deep), Trigger::before(ReminderAnchor::BlockStart, 5));
    for (id, acked_at) in [(due.id, at(2026, 5, 6, 9, 1)), (start.id, at(2026, 5, 6, 8, 56))] {
        world.snapshot.acks.insert((id, day), done(id, day, ReminderAction::Dismissed, acked_at));
    }
    let window = (at(2026, 5, 6, 0, 0), at(2026, 5, 7, 0, 0));
    assert!(world.fired(window.0, window.1).is_empty(), "dismissed, both of them");

    world.snapshot.tasks.get_mut(&call).unwrap().due = Some(Due::at(day, time(15, 0, 0, 0)));
    let later = ExceptionAction::Modified { start_time: Some(time(11, 0, 0, 0)), duration_mins: None, title: None, kind: None, flags: None };
    world.snapshot.exceptions.insert((deep, day), BlockException { series_id: deep, original_date: day, action: later });
    assert_eq!(world.fired(window.0, window.1), [at(2026, 5, 6, 10, 55), at(2026, 5, 6, 15, 0)]);

    world.snapshot.acks.insert((due.id, day), done(due.id, day, ReminderAction::Dismissed, at(2026, 5, 6, 15, 1)));
    assert_eq!(world.fired(window.0, window.1), [at(2026, 5, 6, 10, 55)], "and dismissed where it went");
}

#[test]
fn a_reminder_dealt_with_stays_so_where_the_time_it_was_set_for_comes_later() {
    use lumenna_core::model::TzName;
    let (london, honolulu) = (jiff::tz::TimeZone::get("Europe/London").unwrap(), jiff::tz::TimeZone::get("Pacific/Honolulu").unwrap());
    let mut world = World::new();
    let day = date(2026, 5, 6);
    let call = world.task("Call the bank", Due::at(day, time(9, 0, 0, 0)));
    let deep = world.daily("Deep work", 9, 0, 120);
    let due = world.remind(ReminderTarget::Task(call), Trigger::before(ReminderAnchor::Due, 10));
    let end = world.remind(ReminderTarget::Block(deep), Trigger::at(ReminderAnchor::BlockEnd));
    let in_london = |h, m| day.at(h, m, 0, 0).to_zoned_datetime(london.clone()).unwrap().timestamp();
    for (id, h, m) in [(due.id, 8, 50), (end.id, 11, 0)] {
        let edit = lumenna_core::edit::acknowledge(&world.snapshot, done(id, day, ReminderAction::Dismissed, in_london(h, m)), String::new());
        let [lumenna_core::edit::Change::Ack(ack)] = &edit.changes[..] else { panic!("{edit:?}") };
        world.snapshot.acks.insert((id, day), ack.after.clone().unwrap());
    }
    let rest_of_day = |world: &World, zone: &jiff::tz::TimeZone| {
        let until = day.at(23, 0, 0, 0).to_zoned_datetime(zone.clone()).unwrap().timestamp();
        let found = firings(&world.snapshot, in_london(11, 30), until, zone, None).firings;
        found.into_iter().map(|f| f.at.to_zoned_datetime(zone.clone()).time()).collect::<Vec<_>>()
    };
    assert!(rest_of_day(&world, &honolulu).is_empty(), "both dealt with in London");

    // Moved later that day, it is another moment, there as anywhere.
    world.snapshot.tasks.get_mut(&call).unwrap().due = Some(Due::at(day, time(10, 0, 0, 0)));
    assert_eq!(rest_of_day(&world, &honolulu), [time(9, 50, 0, 0)]);
    // So it is once held to another zone, where the same time on the clock comes later.
    let held = Due { timezone: Some(TzName::new("Pacific/Honolulu")), ..Due::at(day, time(9, 0, 0, 0)) };
    world.snapshot.tasks.get_mut(&call).unwrap().due = Some(held);
    assert_eq!(rest_of_day(&world, &london), [time(19, 50, 0, 0)]);
    // A dismissal from a build that does not say what it was set for is read as it always was.
    world.snapshot.acks.values_mut().for_each(|ack| ack.set_for = None);
    assert_eq!(rest_of_day(&world, &honolulu).len(), 2);
}

#[test]
fn a_dismissal_from_a_device_whose_clock_is_a_little_behind_still_counts_and_a_snooze_stands() {
    let mut world = World::new();
    let day = date(2026, 5, 6);
    let call = world.task("Call the bank", Due::at(day, time(9, 0, 0, 0)));
    let due = world.remind(ReminderTarget::Task(call), Trigger::at(ReminderAnchor::Due));
    let window = (at(2026, 5, 6, 0, 0), at(2026, 5, 7, 0, 0));
    world.snapshot.acks.insert((due.id, day), done(due.id, day, ReminderAction::Dismissed, at(2026, 5, 6, 8, 56)));
    assert!(world.fired(window.0, window.1).is_empty(), "four minutes behind");

    let until = day.at(9, 10, 0, 0).to_zoned_datetime(zone()).unwrap();
    world.snapshot.acks.insert((due.id, day), done(due.id, day, ReminderAction::Snoozed { until }, at(2026, 5, 6, 9, 0)));
    world.snapshot.tasks.get_mut(&call).unwrap().due = Some(Due::at(day, time(15, 0, 0, 0)));
    assert_eq!(world.fired(window.0, window.1), [at(2026, 5, 6, 9, 10)], "when the person asked for it");
}

#[test]
fn an_overrun_warning_dismissed_stays_dismissed_though_its_moment_moves_as_work_is_logged() {
    use lumenna_core::model::{BlockAssignment, BlockRef};
    let mut world = World::new();
    let day = date(2026, 5, 6);
    let deep = world.daily("Deep work", 9, 0, 60);
    let essay = world.task("Essay", Due::on(date(2026, 6, 1)));
    // The rest of the day is taken, so the overrun fits nowhere after it.
    world.snapshot.settings.day_window.1 = time(10, 0, 0, 0);
    let mut sitting = BlockAssignment::new(BlockRef::Occurrence(deep, day), essay, OrderKey::middle());
    sitting.planned_mins = Some(90);
    world.snapshot.assignments.insert(sitting.id, sitting.clone());
    let key = lumenna_core::remind::overrun_key(deep);
    let overruns = |world: &World| {
        firings(&world.snapshot, at(2026, 5, 6, 0, 0), at(2026, 5, 7, 0, 0), &zone(), None).firings.iter().filter(|f| f.key == key).count()
    };
    assert_eq!(overruns(&world), 1);
    world.snapshot.acks.insert((key, day), done(key, day, ReminderAction::Dismissed, at(2026, 5, 6, 9, 1)));
    sitting.start(at(2026, 5, 6, 9, 20));
    world.snapshot.assignments.insert(sitting.id, sitting);
    assert_eq!(overruns(&world), 0);
}

#[test]
fn a_default_dismissed_on_one_device_is_dismissed_on_all() {
    let mut world = World::new();
    world.snapshot.settings.default_block_reminders = vec![Trigger::before(ReminderAnchor::BlockStart, 5)];
    let deep = world.daily("Deep work", 9, 0, 120);
    let key = default_key(&ReminderTarget::Block(deep), &Trigger::before(ReminderAnchor::BlockStart, 5));
    world.snapshot.acks.insert(
        (key, date(2026, 5, 6)),
        ReminderAck {
            reminder_id: key,
            occurrence_date: date(2026, 5, 6),
            action: ReminderAction::Dismissed,
            acked_at: Timestamp::now(),
            acked_by: NodeId::from_bytes([2; 32]),
            target: None,
            set_for: None,
        },
    );
    assert!(world.fired(at(2026, 5, 6, 0, 0), at(2026, 5, 7, 0, 0)).is_empty());
}

#[test]
fn a_reminder_for_other_devices_fires_nowhere_else_and_still_keeps_the_defaults_off() {
    let mut world = World::new();
    world.snapshot.settings.default_block_reminders = vec![Trigger::before(ReminderAnchor::BlockStart, 5)];
    let deep = world.daily("Deep work", 9, 0, 120);
    let laptop = NodeId::from_bytes([1; 32]);
    let mut reminder = world.remind(ReminderTarget::Block(deep), Trigger::at(ReminderAnchor::BlockStart));
    reminder.delivery = Delivery::OnlyDevices([laptop].into_iter().collect());
    world.snapshot.reminders.insert(reminder.id, reminder);
    let window = (at(2026, 5, 6, 0, 0), at(2026, 5, 7, 0, 0));
    let on = |device| firings(&world.snapshot, window.0, window.1, &zone(), device).firings.len();
    assert_eq!(on(Some(laptop)), 1);
    assert_eq!(on(Some(NodeId::from_bytes([2; 32]))), 0, "and no default in its place");
    assert_eq!(on(None), 0);
}

#[test]
fn a_block_in_the_springs_skipped_hour_starts_after_it_and_keeps_its_length() {
    let mut world = World::new();
    let early = world.daily("Early", 2, 30, 60);
    world.remind(ReminderTarget::Block(early), Trigger::at(ReminderAnchor::BlockStart));
    world.remind(ReminderTarget::Block(early), Trigger::at(ReminderAnchor::BlockEnd));
    // 8 March 2026: 2:00 becomes 3:00 in New York.
    let fired = world.fired(at(2026, 3, 8, 0, 0), at(2026, 3, 8, 12, 0));
    let local: Vec<_> = fired.iter().map(|t| t.to_zoned_datetime(zone()).time()).collect();
    assert_eq!(local, [time(3, 30, 0, 0), time(4, 30, 0, 0)], "moved past the gap, an hour long");
}

#[test]
fn a_block_across_the_autumn_change_lasts_its_real_minutes() {
    let mut world = World::new();
    let night = world.daily("Night", 0, 30, 120);
    world.remind(ReminderTarget::Block(night), Trigger::at(ReminderAnchor::BlockEnd));
    // 1 November 2026: 2:00 goes back to 1:00, so two real hours from 0:30 end at 1:30.
    let fired = world.fired(at(2026, 11, 1, 0, 0), at(2026, 11, 1, 12, 0));
    assert_eq!(fired.len(), 1);
    let start = date(2026, 11, 1).at(0, 30, 0, 0).to_zoned_datetime(zone()).unwrap().timestamp();
    assert_eq!(fired[0].duration_since(start), jiff::SignedDuration::from_hours(2));
    assert_eq!(fired[0].to_zoned_datetime(zone()).time(), time(1, 30, 0, 0));
}

#[test]
fn the_window_is_exclusive_at_its_start_so_back_to_back_checks_fire_each_once() {
    let mut world = World::new();
    let deep = world.daily("Deep work", 9, 0, 120);
    world.remind(ReminderTarget::Block(deep), Trigger::at(ReminderAnchor::BlockStart));
    let nine = at(2026, 5, 6, 9, 0);
    assert_eq!(world.fired(nine.checked_sub(1.minute()).unwrap(), nine).len(), 1);
    assert!(world.fired(nine, nine.checked_add(1.minute()).unwrap()).is_empty());
}

#[test]
fn checks_in_any_steps_fire_exactly_what_one_check_over_the_whole_time_does() {
    let mut world = World::new();
    world.snapshot.settings.default_block_reminders = vec![Trigger::before(ReminderAnchor::BlockStart, 5)];
    world.daily("Deep work", 9, 0, 120);
    let late = world.daily("Late", 23, 30, 60);
    world.remind(ReminderTarget::Block(late), Trigger::after(ReminderAnchor::BlockEnd, 15));
    let call = world.task("Call", Due::at(date(2026, 3, 9), time(10, 0, 0, 0)));
    world.remind(ReminderTarget::Task(call), Trigger::before(ReminderAnchor::Due, 90));
    // A week across the spring change, checked in steps of uneven length.
    let (start, end) = (at(2026, 3, 5, 0, 0), at(2026, 3, 12, 0, 0));
    let whole = world.fired(start, end);
    for step_mins in [1_i64, 7, 59, 60, 61, 333, 1440, 2000] {
        let mut stepped = Vec::new();
        let mut from = start;
        while from < end {
            let until = from.checked_add(jiff::SignedDuration::from_mins(step_mins)).unwrap().min(end);
            stepped.extend(world.fired(from, until));
            from = until;
        }
        assert_eq!(stepped, whole, "in steps of {step_mins} minutes");
    }
    assert!(whole.len() >= 15, "{}", whole.len());
}

#[test]
fn a_series_whose_rule_cannot_be_expanded_is_named_and_every_other_block_still_fires() {
    let mut world = World::new();
    let deep = world.daily("Deep work", 9, 0, 120);
    let broken = world.daily("Broken", 10, 0, 30);
    world.snapshot.series.get_mut(&broken).unwrap().rrule = Some("FREQ=SOMETIMES".to_owned());
    world.remind(ReminderTarget::Block(deep), Trigger::before(ReminderAnchor::BlockStart, 5));
    world.remind(ReminderTarget::Block(broken), Trigger::before(ReminderAnchor::BlockStart, 5));
    let found = firings(&world.snapshot, at(2026, 5, 6, 0, 0), at(2026, 5, 6, 23, 0), &zone(), None);
    assert_eq!(found.firings.iter().map(|f| f.at).collect::<Vec<_>>(), vec![at(2026, 5, 6, 8, 55)]);
    assert_eq!(found.unreadable, vec![broken]);
}

#[test]
fn work_left_short_is_carried_on_the_earliest_reminder_after_the_end_whatever_order_they_were_made_in() {
    use lumenna_core::model::{AssignmentStatus, BlockAssignment, BlockRef};
    let mut world = World::new();
    let deep = world.daily("Deep work", 9, 0, 60);
    let later = world.remind(ReminderTarget::Block(deep), Trigger::after(ReminderAnchor::BlockEnd, 10));
    let at_end = world.remind(ReminderTarget::Block(deep), Trigger::at(ReminderAnchor::BlockEnd));
    let essay = world.task("Essay", Due::on(date(2026, 6, 1)));
    let mut sitting = BlockAssignment::new(BlockRef::Occurrence(deep, date(2026, 5, 6)), essay, OrderKey::middle());
    (sitting.status, sitting.planned_mins, sitting.accumulated_mins) = (AssignmentStatus::Worked, Some(60), 20);
    world.snapshot.assignments.insert(sitting.id, sitting);
    let found = firings(&world.snapshot, at(2026, 5, 6, 9, 30), at(2026, 5, 6, 11, 0), &zone(), None).firings;
    let carrying: Vec<_> = found.iter().filter(|f| f.carry).map(|f| f.key).collect();
    assert_eq!(carrying, vec![at_end.id], "not {:?}", later.id);
}

#[test]
fn a_running_timer_says_once_that_its_sittings_planned_length_is_used_up() {
    use lumenna_core::model::{BlockAssignment, BlockRef};
    use lumenna_core::remind::time_up_key;
    let mut world = World::new();
    let deep = world.daily("Deep work", 9, 0, 120);
    let essay = world.task("Essay", Due::on(date(2026, 5, 8)));
    let mut sitting = BlockAssignment::new(BlockRef::Occurrence(deep, date(2026, 5, 6)), essay, OrderKey::middle());
    sitting.planned_mins = Some(25);
    sitting.set_logged_mins(5);
    let id = sitting.id;
    world.snapshot.assignments.insert(id, sitting.clone());
    assert!(world.fired(at(2026, 5, 6, 9, 0), at(2026, 5, 6, 10, 30)).is_empty(), "paused, it never runs out");

    sitting.start(at(2026, 5, 6, 9, 10));
    world.snapshot.assignments.insert(id, sitting.clone());
    let fired = firings(&world.snapshot, at(2026, 5, 6, 9, 0), at(2026, 5, 6, 10, 30), &zone(), None).firings;
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].at, at(2026, 5, 6, 9, 30), "twenty minutes left of twenty-five, from 9:10");
    assert_eq!((fired[0].key, fired[0].target), (time_up_key(id), ReminderTarget::Task(essay)));
    assert_eq!(fired[0].time_up.map(|t| t.planned), Some(25));
    assert_eq!(lumenna_core::remind::target_of(&world.snapshot, time_up_key(id)), Some(ReminderTarget::Task(essay)));

    world.snapshot.acks.insert(
        (time_up_key(id), date(2026, 5, 6)),
        ReminderAck {
            reminder_id: time_up_key(id),
            occurrence_date: date(2026, 5, 6),
            action: ReminderAction::Dismissed,
            acked_at: Timestamp::now(),
            acked_by: NodeId::from_bytes([1; 32]),
            target: None,
            set_for: None,
        },
    );
    assert!(world.fired(at(2026, 5, 6, 9, 0), at(2026, 5, 6, 10, 30)).is_empty(), "dismissed, said no more");
}

/// `world` with what the person did at `now` done to it: the firing of `id` on `day` answered.
fn answer(world: &mut World, id: ReminderId, day: jiff::civil::Date, action: ReminderAction, now: Timestamp) {
    let edit = lumenna_core::edit::acknowledge(&world.snapshot, done(id, day, action, now), String::new());
    make(world, &edit);
}

/// The reminders and acknowledgements `edit` changes, changed.
fn make(world: &mut World, edit: &lumenna_core::edit::Edit) {
    use lumenna_core::edit::Change;
    for change in &edit.changes {
        match change {
            Change::Reminder(to) => {
                let after = to.after.clone().unwrap();
                world.snapshot.reminders.insert(after.id, after);
            }
            Change::Ack(to) => {
                let key = to.after.as_ref().or(to.before.as_ref()).map(|ack| (ack.reminder_id, ack.occurrence_date)).unwrap();
                match &to.after {
                    Some(ack) => world.snapshot.acks.insert(key, ack.clone()),
                    None => world.snapshot.acks.remove(&key),
                };
            }
            other => panic!("{other:?}"),
        }
    }
}

/// `id` set for `trigger` instead, at `now`.
fn set_for(world: &mut World, id: ReminderId, trigger: Trigger, now: Timestamp) {
    let after = Reminder { trigger, ..world.snapshot.reminders[&id].clone() };
    let edit = lumenna_core::edit::change_reminder(&world.snapshot, after, &now.to_zoned_datetime(zone()), "Changed".to_owned()).unwrap();
    make(world, &edit);
}

fn moment(y: i16, m: i8, d: i8, h: i8, min: i8) -> Trigger {
    Trigger::at(ReminderAnchor::Absolute(at(y, m, d, h, min).to_zoned_datetime(zone())))
}

#[test]
fn a_reminder_dismissed_or_snoozed_goes_off_at_the_new_time_it_is_set_for_and_at_no_other() {
    let day = date(2026, 5, 6);
    let window = (at(2026, 5, 6, 0, 0), at(2026, 5, 7, 0, 0));
    let snoozed = ReminderAction::Snoozed { until: at(2026, 5, 6, 9, 5).to_zoned_datetime(zone()) };
    // Old: 8:55, by a count or as a moment of its own. New: 9:30, by either.
    let counted = Trigger::before(ReminderAnchor::BlockStart, 65);
    let own = moment(2026, 5, 6, 8, 55);
    for old in [&counted, &own] {
        for new in [Trigger::before(ReminderAnchor::BlockStart, 30), moment(2026, 5, 6, 9, 30)] {
            for action in [&ReminderAction::Dismissed, &snoozed] {
                let mut world = World::new();
                let deep = world.daily("Deep work", 10, 0, 60);
                let id = world.remind(ReminderTarget::Block(deep), old.clone()).id;
                answer(&mut world, id, day, action.clone(), at(2026, 5, 6, 8, 55));
                set_for(&mut world, id, new.clone(), at(2026, 5, 6, 8, 57));
                assert_eq!(world.fired(window.0, window.1), [at(2026, 5, 6, 9, 30)], "{old:?} {action:?}, then {new:?}");
                // An older build, which reads any dismissal of the day as the day's: nothing is left
                // for it to read.
                assert!(world.snapshot.acks.is_empty());
            }
        }
    }
}

#[test]
fn a_reminder_dealt_with_and_set_for_a_time_already_past_stays_dealt_with() {
    let day = date(2026, 5, 6);
    let window = (at(2026, 5, 6, 0, 0), at(2026, 5, 7, 0, 0));
    let snoozed = ReminderAction::Snoozed { until: at(2026, 5, 6, 10, 5).to_zoned_datetime(zone()) };
    for action in [ReminderAction::Dismissed, snoozed] {
        // Earlier than it was, and later than it was but gone by now all the same.
        for mins in [30, 5] {
            let mut world = World::new();
            let deep = world.daily("Deep work", 9, 50, 60);
            let id = world.remind(ReminderTarget::Block(deep), Trigger::before(ReminderAnchor::BlockStart, 20)).id;
            answer(&mut world, id, day, action.clone(), at(2026, 5, 6, 9, 30));
            set_for(&mut world, id, Trigger::before(ReminderAnchor::BlockStart, mins), at(2026, 5, 6, 9, 55));
            assert!(world.fired(window.0, window.1).is_empty(), "{action:?}, {mins} minutes before");
            let next = world.fired(at(2026, 5, 7, 0, 0), at(2026, 5, 8, 0, 0));
            assert_eq!(next.len(), 1, "and the next day's goes off");
        }
    }
}

#[test]
fn a_dismissal_of_a_moment_another_device_has_changed_since_does_not_silence_the_new_one() {
    let day = date(2026, 5, 6);
    let mut world = World::new();
    let call = world.task("Call the bank", Due::on(day));
    let id = world.remind(ReminderTarget::Task(call), moment(2026, 5, 6, 9, 0)).id;
    let window = (at(2026, 5, 6, 0, 0), at(2026, 5, 7, 0, 0));
    for action in [ReminderAction::Dismissed, ReminderAction::Snoozed { until: at(2026, 5, 6, 9, 10).to_zoned_datetime(zone()) }] {
        answer(&mut world, id, day, action, at(2026, 5, 6, 9, 0));
        let was = world.snapshot.reminders[&id].clone();
        assert!(!world.fired(window.0, window.1).contains(&at(2026, 5, 6, 9, 0)));
        // Changed on a device that had not heard of the dismissal: both arrive.
        world.snapshot.reminders.get_mut(&id).unwrap().trigger = moment(2026, 5, 6, 15, 0);
        assert_eq!(world.fired(window.0, window.1), [at(2026, 5, 6, 15, 0)]);
        world.snapshot.reminders.insert(id, was);
    }
    // Dismissed by a build that did not say what for, it is read by when.
    world.snapshot.acks.insert((id, day), done(id, day, ReminderAction::Dismissed, at(2026, 5, 6, 9, 0)));
    assert!(world.fired(window.0, window.1).is_empty());
}

#[test]
fn changing_a_reminder_writes_its_one_field_and_changing_nothing_writes_nothing() {
    let mut world = World::new();
    let deep = world.daily("Deep work", 9, 0, 60);
    let id = world.remind(ReminderTarget::Block(deep), Trigger::at(ReminderAnchor::BlockStart)).id;
    let other = world.remind(ReminderTarget::Block(deep), Trigger::at(ReminderAnchor::BlockEnd)).id;
    answer(&mut world, other, date(2026, 5, 6), ReminderAction::Dismissed, at(2026, 5, 6, 10, 0));
    let now = at(2026, 5, 6, 8, 0).to_zoned_datetime(zone());
    let was = world.snapshot.reminders[&id].clone();
    let change = |after: Reminder| lumenna_core::edit::change_reminder(&world.snapshot, after, &now, "Changed".to_owned()).unwrap();
    assert!(change(was.clone()).is_empty());
    let after = Reminder { trigger: Trigger::before(ReminderAnchor::BlockEnd, 10), ..was.clone() };
    let [lumenna_core::edit::Change::Reminder(to)] = &change(after.clone()).changes[..] else { panic!("another's dismissal is its own") };
    assert_eq!((to.before.as_ref(), to.after.as_ref()), (Some(&was), Some(&after)));
    let of_a_task = Reminder { trigger: Trigger::at(ReminderAnchor::Due), ..was };
    assert!(lumenna_core::edit::change_reminder(&world.snapshot, of_a_task, &now, String::new()).is_err());
}
