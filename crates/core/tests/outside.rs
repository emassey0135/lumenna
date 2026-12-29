//! Blocks with no time of day, the time it takes to get to one, where it is and what joins it.

use std::collections::{BTreeMap, BTreeSet};

use jiff::ZonedDateTime;
use jiff::civil::{Date, date, time};
use lumenna_core::dayplan::propose_day;
use lumenna_core::energy::{CheckIn, Energy};
use lumenna_core::model::{
    AssignmentStatus, BlockAssignment, BlockException, BlockKind, BlockRef, BlockSeries, DayChange, ExceptionAction, Project, Start, Task,
    TaskCompletion,
};
use lumenna_core::order::OrderKey;
use lumenna_core::reflow::{Proposed, propose_reflow};
use lumenna_core::remind::{firings, leave_key};
use lumenna_core::snapshot::Snapshot;
use lumenna_core::suggestions::Reason;

const DAY: Date = date(2026, 10, 20);

fn at(day: Date, hour: i8, minute: i8) -> ZonedDateTime {
    day.at(hour, minute, 0, 0).in_tz("Europe/London").unwrap()
}

fn store() -> Snapshot {
    let mut snapshot = Snapshot::default();
    let inbox = Project::inbox();
    snapshot.projects.insert(inbox.id, inbox);
    snapshot.settings.day_window = (time(9, 0, 0, 0), time(17, 0, 0, 0));
    snapshot.settings.all_day_reminder_hour = time(8, 0, 0, 0);
    snapshot
}

fn block(snapshot: &mut Snapshot, title: &str, kind: BlockKind, start: i8, minutes: u32, set: impl FnOnce(&mut BlockSeries)) -> BlockSeries {
    let mut series = BlockSeries::one_off(title, kind, DAY, time(start, 0, 0, 0), minutes).unwrap();
    set(&mut series);
    snapshot.series.insert(series.id, series.clone());
    series
}

fn task(snapshot: &mut Snapshot, title: &str, minutes: u32) -> Task {
    let mut task = Task::new(lumenna_core::ProjectId::INBOX, title, OrderKey::middle());
    task.estimate_mins = Some(minutes);
    snapshot.tasks.insert(task.id, task.clone());
    task
}

fn sitting(snapshot: &mut Snapshot, block: BlockRef, task: &Task, minutes: u32) -> BlockAssignment {
    let mut sitting = BlockAssignment::new(block, task.id, OrderKey::middle());
    sitting.planned_mins = Some(minutes);
    snapshot.assignments.insert(sitting.id, sitting.clone());
    sitting
}

fn titles(spans: &[lumenna_core::lived::Span]) -> Vec<&str> {
    spans.iter().map(|span| span.occurrence.title.as_str()).collect()
}

#[test]
fn a_block_of_several_days_is_in_each_of_them_before_the_timed_ones_and_takes_no_time() {
    let mut snapshot = store();
    block(&mut snapshot, "Work", BlockKind::Work, 9, 60, |_| {});
    let trip = block(&mut snapshot, "Trip", BlockKind::Event, 9, 60, |b| {
        b.days = Some(3);
        b.end_date = None;
        b.rrule = Some("FREQ=WEEKLY".to_owned());
    });
    let now = at(DAY, 9, 30);
    assert_eq!(titles(&snapshot.held(DAY, &now)), ["Trip", "Work"]);
    assert_eq!(titles(&snapshot.lived(DAY, &now)), ["Work"], "never the block under way");
    for (days, held) in [(-1, false), (0, true), (2, true), (3, false), (7, true), (9, true), (10, false)] {
        let day = DAY.checked_add(jiff::Span::new().days(days)).unwrap();
        assert_eq!(!snapshot.spans(&(day..=day), now.time_zone()).all_day_on(day).is_empty(), held, "{days} days on");
        assert_eq!(snapshot.is_in(trip.reference(DAY), day, &now), (0..3).contains(&days), "{days} days on, that week's");
    }
    let spans = snapshot.spans(&(DAY..=DAY), now.time_zone());
    assert_eq!(spans.taken(DAY), [(540, 600)]);
    assert_eq!(spans.free(DAY, 540, 1020, 15), [(600, 1020)]);
}

#[test]
fn a_block_with_no_time_of_day_is_on_the_same_dates_whatever_zone_the_device_is_in() {
    let mut snapshot = store();
    block(&mut snapshot, "Holiday", BlockKind::Event, 9, 60, |b| {
        b.days = Some(1);
        b.timezone = Some(lumenna_core::model::TzName::new("Pacific/Auckland"));
    });
    for zone in ["Pacific/Auckland", "America/Los_Angeles", "UTC"] {
        let now = DAY.at(12, 0, 0, 0).in_tz(zone).unwrap();
        assert_eq!(snapshot.held(DAY, &now).len(), 1, "{zone}");
        assert!(snapshot.held(DAY.tomorrow().unwrap(), &now).is_empty(), "{zone}");
    }
}

#[test]
fn plan_the_day_fills_an_all_day_block_with_what_the_timed_ones_leave_free() {
    let mut snapshot = store();
    let work = block(&mut snapshot, "Work", BlockKind::Work, 9, 120, |_| {});
    block(&mut snapshot, "Meeting", BlockKind::Event, 12, 180, |b| b.travel_mins = Some(60));
    let any = block(&mut snapshot, "Any time", BlockKind::Work, 9, 60, |b| b.days = Some(1));
    // Free from 9 to 5: 3 to 5 alone, the hour before the meeting being the way to it.
    for title in ["a", "b", "c", "d"] {
        task(&mut snapshot, title, 60);
    }
    let long = task(&mut snapshot, "long", 120);
    let plan = |snapshot: &Snapshot, now: &ZonedDateTime| propose_day(snapshot, DAY, now, &BTreeMap::new(), &BTreeSet::new(), &BTreeSet::new());
    let given = |snapshot: &Snapshot, now: &ZonedDateTime, series: &BlockSeries| {
        plan(snapshot, now).sittings.iter().filter(|s| s.block.series_id() == series.id).map(|s| s.minutes).sum::<u32>()
    };
    let morning = at(DAY, 8, 0);
    assert_eq!((given(&snapshot, &morning, &work), given(&snapshot, &morning, &any)), (120, 120));
    assert_eq!(given(&snapshot, &at(DAY, 15, 30), &any), 90, "what is left of the free time");
    // What is in it already takes its room.
    sitting(&mut snapshot, any.reference(DAY), &long, 120);
    assert_eq!(given(&snapshot, &morning, &any), 0);
    // A length the person gives it is what it has, whatever is free.
    snapshot.series.get_mut(&any.id).unwrap().day_mins = Some(180);
    assert_eq!(given(&snapshot, &morning, &any), 60);
}

#[test]
fn two_blocks_with_no_time_of_day_share_the_one_free_time() {
    let mut snapshot = store();
    snapshot.settings.day_window = (time(9, 0, 0, 0), time(11, 0, 0, 0));
    for title in ["Errands", "Reading"] {
        block(&mut snapshot, title, BlockKind::Work, 9, 60, |b| b.days = Some(1));
    }
    for title in ["a", "b", "c", "d"] {
        task(&mut snapshot, title, 60);
    }
    let plan = propose_day(&snapshot, DAY, &at(DAY, 8, 0), &BTreeMap::new(), &BTreeSet::new(), &BTreeSet::new());
    assert_eq!(plan.sittings.iter().map(|s| s.minutes).sum::<u32>(), 120);
}

#[test]
fn a_task_in_a_block_of_several_days_is_planned_on_each_and_left_only_once_the_last_is_gone() {
    let mut snapshot = store();
    let week = block(&mut snapshot, "Exam week", BlockKind::Work, 9, 60, |b| b.days = Some(3));
    let revise = task(&mut snapshot, "Revise", 60);
    let planned = sitting(&mut snapshot, week.reference(DAY), &revise, 60);
    let last = DAY.checked_add(jiff::Span::new().days(2)).unwrap();
    let after = last.tomorrow().unwrap();
    let ahead = |now: &ZonedDateTime| snapshot.facts().has_sitting_ahead(revise.id, now);
    assert!(ahead(&at(last, 12, 0)) && !ahead(&at(after, 12, 0)));
    assert!(!snapshot.facts().was_left(&planned, &at(last, 12, 0)) && snapshot.facts().was_left(&planned, &at(after, 12, 0)));
    // Planning tomorrow from today, it is in a block then already.
    let tomorrow = DAY.tomorrow().unwrap();
    block(&mut snapshot, "Work", BlockKind::Work, 9, 60, |b| {
        b.start_date = tomorrow;
        b.end_date = Some(tomorrow);
    });
    let plan = propose_day(&snapshot, tomorrow, &at(DAY, 12, 0), &BTreeMap::new(), &BTreeSet::new(), &BTreeSet::new());
    assert!(plan.sittings.is_empty(), "{plan:?}");
}

#[test]
fn replanning_keeps_the_time_to_get_to_a_block_free_and_leaves_an_all_day_one_alone() {
    let mut snapshot = store();
    block(&mut snapshot, "Any time", BlockKind::Work, 9, 60, |b| b.days = Some(1));
    // It ran until 11:30; the work after it would run into the way to the dentist at 1.
    block(&mut snapshot, "Overrun", BlockKind::Work, 9, 150, |_| {});
    let write = block(&mut snapshot, "Write", BlockKind::Work, 11, 60, |b| b.min_duration_mins = Some(60));
    let dentist = block(&mut snapshot, "Dentist", BlockKind::Event, 13, 30, |b| b.travel_mins = Some(45));
    let changes = propose_reflow(&snapshot, &at(DAY, 11, 15), 17 * 60, &[]).changes;
    // Half past eleven to a quarter past twelve is too short, so it goes after.
    let [Proposed::Block { series, to_start, .. }] = changes.as_slice() else { panic!("{changes:?}") };
    assert_eq!((*series, *to_start), (write.id, 13 * 60 + 30));

    // Moved for the day to somewhere nearer, there is room.
    snapshot.series.get_mut(&dentist.id).unwrap().travel_mins = Some(30);
    let changes = propose_reflow(&snapshot, &at(DAY, 11, 15), 17 * 60, &[]).changes;
    let [Proposed::Block { to_start, .. }] = changes.as_slice() else { panic!("{changes:?}") };
    assert_eq!(*to_start, 11 * 60 + 30);
}

#[test]
fn a_movable_block_reached_from_another_starts_once_there_and_one_set_out_for_already_stays() {
    let mut snapshot = store();
    let gym = block(&mut snapshot, "Gym", BlockKind::Break, 11, 60, |b| b.travel_mins = Some(30));
    assert!(propose_reflow(&snapshot, &at(DAY, 10, 45), 17 * 60, &[]).changes.is_empty(), "free, they may be on the way");
    block(&mut snapshot, "Work", BlockKind::Work, 9, 110, |_| {});
    let changes = propose_reflow(&snapshot, &at(DAY, 10, 45), 17 * 60, &[]).changes;
    let [Proposed::Block { series, to_start, .. }] = changes.as_slice() else { panic!("{changes:?}") };
    assert_eq!((*series, *to_start), (gym.id, 11 * 60 + 20));
}

#[test]
fn the_time_to_leave_is_said_that_long_before_the_start_and_by_the_days_own_time_to_get_there() {
    let mut snapshot = store();
    snapshot.settings.default_block_reminders.clear();
    let lecture = block(&mut snapshot, "Lecture", BlockKind::Event, 13, 60, |b| {
        b.travel_mins = Some(45);
        b.rrule = Some("FREQ=DAILY".to_owned());
        b.end_date = None;
        b.location = Some("Smith Hall".to_owned());
    });
    let next = DAY.tomorrow().unwrap();
    let there = DayChange { travel_mins: Some(0), location: Some(String::new()), link: Some("https://example.com".to_owned()), ..DayChange::default() };
    let change = BlockException { series_id: lecture.id, original_date: next, action: ExceptionAction::Modified(there) };
    snapshot.exceptions.insert((lecture.id, next), change);
    let zone = at(DAY, 0, 0).time_zone().clone();
    let until = next.tomorrow().unwrap();
    let found = firings(&snapshot, at(DAY, 0, 0).timestamp(), at(until, 0, 0).timestamp(), &zone, None).firings;
    assert_eq!(found.iter().map(|f| (f.key, f.at, f.anchor_at, f.leave)).collect::<Vec<_>>(), [(
        leave_key(lecture.id),
        at(DAY, 12, 15).timestamp(),
        at(DAY, 13, 0).timestamp(),
        true
    )]);
    assert_eq!(lumenna_core::remind::target_of(&snapshot, leave_key(lecture.id)), Some(lumenna_core::model::ReminderTarget::Block(lecture.id)));
    let online = &snapshot.day(next)[0];
    assert_eq!((online.location.as_deref(), online.travel_mins, online.link.as_deref()), (None, None, Some("https://example.com")));
}

#[test]
fn an_all_day_block_starts_and_ends_for_its_reminders_at_waking_hours_never_midnight() {
    use lumenna_core::model::{ReminderAnchor, Trigger};
    let mut snapshot = store();
    snapshot.settings.default_block_reminders = vec![Trigger::at(ReminderAnchor::BlockStart), Trigger::at(ReminderAnchor::BlockEnd)];
    let block = block(&mut snapshot, "Conference", BlockKind::Work, 9, 60, |b| {
        b.days = Some(2);
        b.travel_mins = Some(30);
    });
    let notes = task(&mut snapshot, "Notes", 60);
    sitting(&mut snapshot, block.reference(DAY), &notes, 60);
    let zone = at(DAY, 0, 0).time_zone().clone();
    let until = DAY.checked_add(jiff::Span::new().days(4)).unwrap();
    let found = firings(&snapshot, at(DAY, 0, 0).timestamp(), at(until, 0, 0).timestamp(), &zone, None).firings;
    let last = DAY.tomorrow().unwrap();
    assert_eq!(
        found.iter().map(|f| (f.at, f.all_day, f.carry, f.leave, f.overrun.is_some())).collect::<Vec<_>>(),
        [(at(DAY, 8, 0).timestamp(), true, false, false, false), (at(last, 17, 0).timestamp(), true, true, false, false)]
    );
}

#[test]
fn a_block_that_takes_time_to_get_to_ends_the_free_time_an_overrun_may_use() {
    let mut snapshot = store();
    snapshot.settings.default_block_reminders.clear();
    let work = block(&mut snapshot, "Work", BlockKind::Work, 9, 60, |_| {});
    let write = task(&mut snapshot, "Write", 90);
    sitting(&mut snapshot, work.reference(DAY), &write, 90);
    let call = block(&mut snapshot, "Call", BlockKind::Event, 11, 30, |_| {});
    let zone = at(DAY, 0, 0).time_zone().clone();
    let said_at = |snapshot: &Snapshot| {
        let found = firings(snapshot, at(DAY, 0, 0).timestamp(), at(DAY, 23, 0).timestamp(), &zone, None).firings;
        found.iter().find(|f| f.overrun.is_some()).map(|f| f.at)
    };
    assert_eq!(said_at(&snapshot), Some(at(DAY, 9, 30).timestamp()), "an hour free after it holds what is over until then");
    snapshot.series.get_mut(&call.id).unwrap().travel_mins = Some(45);
    assert_eq!(said_at(&snapshot), Some(at(DAY, 9, 0).timestamp()));
    // Leaving for it before the work ends leaves nothing free, not the time after it.
    snapshot.series.get_mut(&call.id).unwrap().travel_mins = Some(90);
    assert_eq!(said_at(&snapshot), Some(at(DAY, 9, 0).timestamp()));
}

#[test]
fn a_timer_in_an_all_day_block_is_not_cut_off_by_the_length_it_was_not_given() {
    let mut snapshot = store();
    let any = block(&mut snapshot, "Any time", BlockKind::Work, 9, 30, |b| b.days = Some(1));
    let write = task(&mut snapshot, "Write", 90);
    let mut running = sitting(&mut snapshot, any.reference(DAY), &write, 90);
    running.start(at(DAY, 10, 0).timestamp());
    assert_eq!(running.status, AssignmentStatus::InProgress);
    let had = lumenna_core::edit::time_had(&snapshot, &running, at(DAY, 12, 0).timestamp());
    assert_eq!((had.mins, had.capped), (120, false));
}

#[test]
fn the_way_to_a_block_early_tomorrow_takes_the_end_of_today() {
    let mut snapshot = store();
    let tomorrow = DAY.tomorrow().unwrap();
    block(&mut snapshot, "Airport", BlockKind::Event, 0, 60, |b| {
        b.start_date = tomorrow;
        b.end_date = Some(tomorrow);
        b.start_time = time(0, 15, 0, 0);
        b.travel_mins = Some(60);
    });
    let now = at(DAY, 12, 0);
    let spans = snapshot.spans(&(DAY..=DAY), now.time_zone());
    assert_eq!(spans.free(DAY, 22 * 60, 24 * 60, 1), [(22 * 60, 23 * 60 + 15)]);
    assert!(spans.on(DAY, &now).is_empty(), "it is tomorrow's block all the same");
}

#[test]
fn a_block_that_runs_into_the_way_to_one_that_never_moves_is_said_and_nothing_goes_on_top_of_it() {
    let mut snapshot = store();
    block(&mut snapshot, "Work", BlockKind::Work, 9, 60, |_| {});
    let dentist = block(&mut snapshot, "Dentist", BlockKind::Event, 10, 60, |b| {
        b.start_time = time(10, 15, 0, 0);
        b.travel_mins = Some(30);
    });
    let write = block(&mut snapshot, "Write", BlockKind::Work, 11, 60, |b| b.start_time = time(10, 30, 0, 0));
    let proposal = propose_reflow(&snapshot, &at(DAY, 9, 30), 17 * 60, &[]);
    assert_eq!(proposal.unplaceable, [dentist.id]);
    let [Proposed::Block { series, to_start, .. }] = proposal.changes.as_slice() else { panic!("{:?}", proposal.changes) };
    assert_eq!((*series, *to_start), (write.id, 11 * 60 + 15), "once it is over");

    // Free, they may have set out already.
    let mut free = store();
    block(&mut free, "Dentist", BlockKind::Event, 10, 60, |b| {
        b.start_time = time(10, 15, 0, 0);
        b.travel_mins = Some(30);
    });
    block(&mut free, "Write", BlockKind::Work, 10, 60, |_| {});
    assert!(propose_reflow(&free, &at(DAY, 9, 50), 17 * 60, &[]).unplaceable.is_empty());
}

fn low_on(snapshot: &mut Snapshot, day: Date) {
    snapshot.settings.energy_today = Some(CheckIn { date: day, level: Energy::Low });
}

#[test]
fn a_low_day_of_blocks_with_no_length_has_half_the_days_free_time_however_many_share_it() {
    let mut snapshot = store();
    low_on(&mut snapshot, DAY);
    let any = block(&mut snapshot, "Any time", BlockKind::Work, 9, 60, |b| b.days = Some(1));
    block(&mut snapshot, "Meeting", BlockKind::Event, 12, 120, |_| {});
    let write = task(&mut snapshot, "Write", 60);
    let plan = |snapshot: &Snapshot, hour| propose_day(snapshot, DAY, &at(DAY, hour, 0), &BTreeMap::new(), &BTreeSet::new(), &BTreeSet::new());
    let room = |snapshot: &Snapshot, hour| plan(snapshot, hour).capacity.map(|c| c.minutes);
    assert_eq!(room(&snapshot, 8), Some(180), "half of the six hours the meeting leaves");
    assert_eq!(plan(&snapshot, 8).sittings.len(), 1);
    assert_eq!(room(&snapshot, 16), Some(180), "of the whole day, as what it has spent is");
    // Worked in the same free time, one given a length of its own adds none to it.
    block(&mut snapshot, "Reading", BlockKind::Work, 9, 60, |b| (b.days, b.day_mins) = (Some(1), Some(60)));
    block(&mut snapshot, "Errands", BlockKind::Work, 9, 60, |b| b.days = Some(1));
    assert_eq!(room(&snapshot, 8), Some(180));

    sitting(&mut snapshot, any.reference(DAY), &write, 60);
    let proposal = propose_reflow(&snapshot, &at(DAY, 8, 0), 17 * 60, &[]);
    assert_eq!((proposal.changes.as_slice(), proposal.capacity.map(|c| c.minutes)), ([].as_slice(), Some(180)));
}

#[test]
fn planning_a_later_day_of_a_block_already_begun_weighs_that_day() {
    let mut snapshot = store();
    let week = block(&mut snapshot, "Exam week", BlockKind::Work, 9, 60, |b| b.days = Some(3));
    let revise = task(&mut snapshot, "Revise", 60);
    sitting(&mut snapshot, week.reference(DAY), &revise, 60);
    let outline = task(&mut snapshot, "Outline", 60);
    let mut worked = sitting(&mut snapshot, week.reference(DAY), &outline, 45);
    (worked.status, worked.accumulated_mins) = (AssignmentStatus::Worked, 45);
    snapshot.assignments.insert(worked.id, worked);
    snapshot.tasks.get_mut(&outline.id).unwrap().start = Some(Start::Someday);
    let tomorrow = DAY.tomorrow().unwrap();
    let mut from_tomorrow = task(&mut snapshot, "Mock exam", 60);
    from_tomorrow.start = Some(Start::On(tomorrow));
    from_tomorrow.energy = Some(Energy::High);
    snapshot.tasks.insert(from_tomorrow.id, from_tomorrow.clone());
    low_on(&mut snapshot, DAY);
    snapshot.settings.energy_capacity = Some(240);
    let plan = |day| propose_day(&snapshot, day, &at(DAY, 8, 0), &BTreeMap::new(), &BTreeSet::new(), &BTreeSet::new());
    assert!(plan(DAY).sittings.is_empty(), "not before its start");
    let planned = plan(tomorrow);
    assert_eq!(planned.sittings.iter().map(|s| s.task).collect::<Vec<_>>(), [from_tomorrow.id]);
    assert!(!planned.sittings[0].reasons.iter().any(|r| matches!(r, Reason::Energy(_))), "low today says nothing of tomorrow");
    assert_eq!(planned.spent, 60, "what is still planned in the block is that day's too, and what was worked today is not");
}

#[test]
fn a_repeating_task_done_on_any_day_of_its_block_was_not_put_off() {
    let mut snapshot = store();
    let week = block(&mut snapshot, "Exam week", BlockKind::Work, 9, 60, |b| b.days = Some(3));
    let revise = task(&mut snapshot, "Revise", 60);
    let planned = sitting(&mut snapshot, week.reference(DAY), &revise, 60);
    let on = |days: i64| DAY.checked_add(jiff::Span::new().days(days)).unwrap();
    let after = at(on(3), 12, 0);
    let left_once_done = |occurrence: Date, done: Date| {
        let mut snapshot = snapshot.clone();
        let completion = TaskCompletion { completed_at: at(done, 12, 0).timestamp(), ..TaskCompletion::new(revise.id, Some(occurrence)) };
        snapshot.completions.insert(completion.id, completion);
        snapshot.facts().was_left(&planned, &after)
    };
    assert!(!left_once_done(DAY, DAY));
    assert!(!left_once_done(on(1), on(-1)), "ahead of its day");
    assert!(left_once_done(on(-1), on(-1)), "an earlier occurrence's says nothing of it");
}

#[test]
fn leaving_tonight_for_a_block_early_tomorrow_ends_the_free_time_an_overrun_may_use() {
    let mut snapshot = store();
    snapshot.settings.default_block_reminders.clear();
    snapshot.settings.day_window = (time(9, 0, 0, 0), time(23, 59, 0, 0));
    let work = block(&mut snapshot, "Work", BlockKind::Work, 21, 60, |_| {});
    let write = task(&mut snapshot, "Write", 60);
    sitting(&mut snapshot, work.reference(DAY), &write, 60);
    let zone = at(DAY, 0, 0).time_zone().clone();
    let said_at = |snapshot: &Snapshot| {
        let found = firings(snapshot, at(DAY, 0, 0).timestamp(), at(DAY, 23, 0).timestamp(), &zone, None).firings;
        found.iter().find(|f| f.overrun.is_some()).map(|f| f.at)
    };
    assert_eq!(said_at(&snapshot), None, "the two hours after it hold it all, never begun");
    let tomorrow = DAY.tomorrow().unwrap();
    block(&mut snapshot, "Airport", BlockKind::Event, 0, 60, |b| {
        b.start_date = tomorrow;
        b.end_date = Some(tomorrow);
        b.start_time = time(0, 15, 0, 0);
        b.travel_mins = Some(105);
    });
    assert_eq!(said_at(&snapshot), Some(at(DAY, 21, 30).timestamp()), "half an hour is free before leaving");
}
