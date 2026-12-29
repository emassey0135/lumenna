//! Which blocks are in a day and when: one answer for Today, the glance, Now, free time and the
//! planner, on this device's clock.

use jiff::ZonedDateTime;
use jiff::civil::{Date, Time, date, time};
use lumenna_core::model::{BlockAssignment, BlockException, BlockKind, BlockSeries, ExceptionAction, Project, Task, TzName};
use lumenna_core::order::OrderKey;
use lumenna_core::snapshot::Snapshot;
use lumenna_records::plan::{Now, plan, where_now};
use lumenna_records::PlanItem;
use lumenna_records::proposals::{DayPins, ReplanPins, TimeStyle};

const TUESDAY: Date = date(2026, 10, 20);

fn at(moment: &str) -> ZonedDateTime {
    moment.parse().unwrap()
}

fn add(snapshot: &mut Snapshot, title: &str, day: Date, start: Time, minutes: u32, zone: Option<&str>) -> BlockSeries {
    let mut series = BlockSeries::one_off(title, BlockKind::Work, day, start, minutes).unwrap();
    series.timezone = zone.map(TzName::new);
    snapshot.series.insert(series.id, series.clone());
    series
}

fn daily(snapshot: &mut Snapshot, title: &str, start: Time, minutes: u32) -> BlockSeries {
    let mut series = add(snapshot, title, date(2026, 10, 1), start, minutes, None);
    series.rrule = Some("FREQ=DAILY".to_owned());
    series.end_date = None;
    snapshot.series.insert(series.id, series.clone());
    series
}

/// A day's blocks as "start end title when".
fn blocks(snapshot: &Snapshot, day: Date, now: &ZonedDateTime) -> Vec<String> {
    plan(snapshot, day, now).unwrap().blocks.into_iter().map(|b| format!("{} {} {} {}", b.start.unwrap(), b.end.unwrap(), b.title, b.when).trim().to_owned()).collect()
}

/// Its free time, as "start end".
fn free(snapshot: &Snapshot, day: Date, now: &ZonedDateTime) -> Vec<String> {
    plan(snapshot, day, now)
        .unwrap()
        .timeline
        .into_iter()
        .filter_map(|item| if let PlanItem::Free { start, end, .. } = item { Some(format!("{start} {end}")) } else { None })
        .collect()
}

#[test]
fn last_nights_block_is_in_today_until_it_ends_and_its_hours_are_not_free() {
    let mut snapshot = Snapshot::default();
    snapshot.settings.day_window = (time(6, 0, 0, 0), time(22, 0, 0, 0));
    let shift = daily(&mut snapshot, "Late shift", time(23, 0, 0, 0), 480);
    let early = at("2026-10-20T05:30:00[UTC]");
    assert_eq!(blocks(&snapshot, TUESDAY, &early), ["23:00 07:00 Late shift now", "23:00 07:00 Late shift upcoming"]);
    let today = plan(&snapshot, TUESDAY, &early).unwrap();
    assert_eq!(today.blocks[0].id, format!("{}@2026-10-19", shift.id), "named by its own day");
    assert_eq!(today.blocks[0].date, "2026-10-19", "and says it began last night");
    assert!(!today.timeline.iter().any(|item| matches!(item, PlanItem::Now { .. })), "now is inside it");
    assert_eq!(free(&snapshot, TUESDAY, &early), ["07:00 22:00"]);
    assert!(matches!(where_now(&snapshot, &early), Now::Block(occurrence, 90) if occurrence.date == date(2026, 10, 19)));

    // Over, it is last night's again: tonight's is all today has, and its hours stay taken.
    let later = at("2026-10-20T07:00:00[UTC]");
    assert_eq!(blocks(&snapshot, TUESDAY, &later), ["23:00 07:00 Late shift upcoming"]);
    assert_eq!(free(&snapshot, TUESDAY, &later), ["07:00 22:00"]);
    // Any other day has the one that starts on it.
    assert_eq!(blocks(&snapshot, date(2026, 10, 19), &early), ["23:00 07:00 Late shift"]);
    assert_eq!(blocks(&snapshot, date(2026, 10, 21), &early), ["23:00 07:00 Late shift"]);
}

#[test]
fn a_block_held_to_another_place_is_on_the_day_and_at_the_time_it_starts_here() {
    let mut snapshot = Snapshot::default();
    // Nine on Wednesday morning in Tokyo is Tuesday evening in New York.
    let call = add(&mut snapshot, "Call Tokyo", date(2026, 10, 21), time(9, 0, 0, 0), 60, Some("Asia/Tokyo"));
    let now = at("2026-10-20T12:00:00[America/New_York]");
    assert_eq!(blocks(&snapshot, TUESDAY, &now), ["20:00 21:00 Call Tokyo upcoming"]);
    assert!(blocks(&snapshot, date(2026, 10, 21), &now).is_empty());
    let block = plan(&snapshot, TUESDAY, &now).unwrap().blocks.remove(0);
    assert_eq!((block.id.as_str(), block.date.as_str()), (format!("{}@2026-10-21", call.id).as_str(), "2026-10-20"));
    assert!(block.details.contains(&"held to Asia/Tokyo time".to_owned()), "{:?}", block.details);
    // The form for that day keeps the block's own time, which is what saving it writes.
    assert_eq!(lumenna_records::day_block_fields(block).start, "09:00");
    assert_eq!(free(&snapshot, TUESDAY, &now).len(), 2, "around it, not at nine");

    let upcoming = lumenna_records::lists::upcoming(&snapshot, &now).unwrap();
    let row = upcoming.rows.iter().find(|row| row.title == "Call Tokyo").unwrap();
    assert_eq!((row.due_time.as_deref(), row.ends.as_deref()), (Some("20:00"), Some("21:00")));
    assert!(row.id.contains("2026-10-21"), "{}", row.id);

    // Where the clock is the same, nothing is said to differ.
    let there = at("2026-10-21T08:00:00[Asia/Tokyo]");
    assert_eq!(plan(&snapshot, date(2026, 10, 21), &there).unwrap().blocks[0].own_start, None);
}

#[test]
fn a_day_cancelled_of_a_block_held_elsewhere_is_on_the_day_it_would_start_here_and_restored_by_its_own() {
    let mut snapshot = Snapshot::default();
    let mut call = daily(&mut snapshot, "Call Tokyo", time(9, 0, 0, 0), 60);
    call.timezone = Some(TzName::new("Asia/Tokyo"));
    snapshot.series.insert(call.id, call.clone());
    let exception =
        BlockException { series_id: call.id, original_date: date(2026, 10, 21), action: ExceptionAction::Cancelled };
    snapshot.exceptions.insert((call.id, exception.original_date), exception);
    let now = at("2026-10-20T12:00:00[America/New_York]");
    let today = plan(&snapshot, TUESDAY, &now).unwrap();
    assert!(today.blocks.is_empty());
    assert_eq!((today.cancelled[0].start.as_deref().unwrap(), today.cancelled[0].date.as_str()), ("20:00", "2026-10-21"));
    assert_eq!(today.cancelled[0].actions[0].target, format!("{}@2026-10-21", call.id));
}

#[test]
fn a_block_ends_when_its_reminder_says_across_a_change_of_the_clocks() {
    let mut snapshot = Snapshot::default();
    add(&mut snapshot, "Night", date(2026, 10, 31), time(23, 0, 0, 0), 240, None);
    let now = at("2026-10-31T12:00:00[America/New_York]");
    assert_eq!(blocks(&snapshot, date(2026, 10, 31), &now), ["23:00 02:00 Night upcoming"]);
}

/// Today, the glance and Now say the same of every half hour of a week, in zones either side of
/// the clocks changing, with blocks that overlap, run past midnight, last a day and are held to
/// other places.
#[test]
fn today_the_glance_and_now_agree_at_every_moment() {
    for zone in ["UTC", "America/New_York", "Asia/Tokyo", "Pacific/Kiritimati", "Pacific/Pago_Pago"] {
        let mut snapshot = Snapshot::default();
        daily(&mut snapshot, "Late shift", time(23, 0, 0, 0), 480);
        daily(&mut snapshot, "Lunch", time(12, 0, 0, 0), 60);
        add(&mut snapshot, "All day", date(2026, 11, 1), time(9, 0, 0, 0), 1440, None);
        for (title, held) in [("Tokyo", "Asia/Tokyo"), ("London", "Europe/London"), ("Samoa", "Pacific/Pago_Pago")] {
            let mut series = daily(&mut snapshot, title, time(22, 30, 0, 0), 120);
            series.timezone = Some(TzName::new(held));
            snapshot.series.insert(series.id, series);
        }
        let mut now = at(&format!("2026-10-30T00:00:00[{zone}]"));
        for _ in 0..(7 * 48) {
            let today = plan(&snapshot, now.date(), &now).unwrap();
            let glance = lumenna_records::glance::timeline(&snapshot, &now, now.timestamp()).unwrap().remove(0);
            let current = today.blocks.iter().find(|b| b.when == "now");
            let next = today.blocks.iter().find(|b| b.when == "upcoming");
            let seen = |b: &lumenna_records::PlanBlock| (b.id.clone(), b.start.clone().unwrap(), b.end.clone().unwrap());
            let glanced = |b: &lumenna_records::glance::GlanceBlock| (b.id.clone(), b.start.clone(), b.end.clone());
            assert_eq!(current.map(seen), glance.current.as_ref().map(glanced), "{now}");
            assert_eq!(next.map(seen), glance.next.as_ref().map(glanced), "{now}");
            match where_now(&snapshot, &now) {
                Now::Block(occurrence, _) => {
                    assert_eq!(Some(format!("{}@{}", occurrence.series_id, occurrence.date)), current.map(|b| b.id.clone()), "{now}");
                }
                Now::Free(..) | Now::Leaving(..) => assert!(current.is_none(), "{now}"),
            }
            now = now.saturating_add(jiff::SignedDuration::from_mins(30));
        }
    }
}

fn task(snapshot: &mut Snapshot, title: &str, minutes: u32) -> Task {
    let inbox = Project::inbox();
    let mut task = Task::new(inbox.id, title, OrderKey::middle());
    task.estimate_mins = Some(minutes);
    snapshot.projects.insert(inbox.id, inbox);
    snapshot.tasks.insert(task.id, task.clone());
    task
}

#[test]
fn plan_the_day_fills_last_nights_block_still_under_way_and_one_held_elsewhere_at_todays_times() {
    let mut snapshot = Snapshot::default();
    let night = add(&mut snapshot, "Late shift", date(2026, 10, 19), time(22, 0, 0, 0), 600, None);
    task(&mut snapshot, "Report", 60);
    let now = at("2026-10-20T06:30:00[America/New_York]");
    let proposal = lumenna_records::dayplan::propose(&snapshot, None, TimeStyle::TwentyFourHour, &DayPins::default(), &now).unwrap();
    assert_eq!(proposal.sittings[0].block, format!("{}@2026-10-19", night.id));

    snapshot.series.clear();
    let call = add(&mut snapshot, "Tokyo hours", date(2026, 10, 21), time(9, 0, 0, 0), 60, Some("Asia/Tokyo"));
    let proposal = lumenna_records::dayplan::propose(&snapshot, None, TimeStyle::TwentyFourHour, &DayPins::default(), &now).unwrap();
    assert_eq!(proposal.sittings[0].block, format!("{}@2026-10-21", call.id));
    assert!(proposal.sittings[0].sentence.contains("at 20:00"), "{}", proposal.sittings[0].sentence);
    // Already in it, it is not planned a second time.
    let report = snapshot.tasks.values().next().unwrap().id;
    let sitting = BlockAssignment::new(call.reference(call.start_date), report, OrderKey::middle());
    snapshot.assignments.insert(sitting.id, sitting);
    let proposal = lumenna_records::dayplan::propose(&snapshot, None, TimeStyle::TwentyFourHour, &DayPins::default(), &now).unwrap();
    assert!(proposal.sittings.is_empty(), "{proposal:?}");
}

#[test]
fn replanning_starts_after_last_nights_block_and_never_moves_one_held_elsewhere() {
    let mut snapshot = Snapshot::default();
    daily(&mut snapshot, "Late shift", time(23, 30, 0, 0), 600);
    let early = add(&mut snapshot, "Morning", TUESDAY, time(9, 0, 0, 0), 60, None);
    add(&mut snapshot, "Tokyo hours", date(2026, 10, 21), time(0, 0, 0, 0), 60, Some("Asia/Tokyo"));
    let now = at("2026-10-20T08:00:00[America/New_York]");
    let replan = lumenna_records::replan::propose(&snapshot, TimeStyle::TwentyFourHour, ReplanPins::default(), &now, false).unwrap();
    // The shift ends at 9:30, so the morning gives way; Tokyo's 11:00 stands.
    assert_eq!(replan.changes.len(), 1, "{replan:?}");
    assert_eq!(replan.changes[0].target, early.id.to_string());
    let ends = replan.changes[0].to_start + i64::from(replan.changes[0].to_mins);
    assert!(replan.changes[0].to_start >= 9 * 60 + 30 && ends <= 11 * 60, "{replan:?}");
    assert!(replan.unplaceable.is_empty(), "{replan:?}");

    // Skipping the daily block skips tonight's, not the one under way.
    let shift = snapshot.series.values().find(|s| s.title == "Late shift").unwrap().id.to_string();
    let pins = ReplanPins { skip: vec![shift], ..ReplanPins::default() };
    let replan = lumenna_records::replan::propose(&snapshot, TimeStyle::TwentyFourHour, pins, &now, false).unwrap();
    assert!(replan.changes.iter().any(|c| c.kind == "skip"), "{replan:?}");
    assert!(replan.changes.iter().any(|c| c.target == early.id.to_string()), "still under way until 9:30: {replan:?}");
}

#[test]
fn a_block_stored_longer_than_one_can_be_made_is_in_today_until_it_ends() {
    let mut snapshot = Snapshot::default();
    let mut trip = add(&mut snapshot, "Trip", date(2026, 10, 16), time(9, 0, 0, 0), 60, None);
    trip.duration_mins = 7 * 24 * 60;
    snapshot.series.insert(trip.id, trip);
    assert_eq!(blocks(&snapshot, TUESDAY, &at("2026-10-20T12:00:00[UTC]")), ["09:00 09:00 Trip now"]);
    assert!(free(&snapshot, TUESDAY, &at("2026-10-20T12:00:00[UTC]")).is_empty());
    assert!(blocks(&snapshot, date(2026, 10, 24), &at("2026-10-24T12:00:00[UTC]")).is_empty());
}
