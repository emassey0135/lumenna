//! What another device, another build or a slip of the finger can store is read by every device
//! at every start, so nothing a store can hold may bring one down: a length of eight thousand
//! years, an offset longer than history, a day at either end of the calendar. Refusing it as it
//! is typed would not do, since it can arrive already made.

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use jiff::civil::{Date, Time, date, time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use lumenna_core::custom::CustomFields;
use lumenna_core::external::{self, Fetched, Source, Told};
use lumenna_core::model::{
    AssignmentStatus, BlockAssignment, BlockException, BlockKind, BlockRef, BlockSeries, Due, DayChange, ExceptionAction, ExternalProvider,
    ExternalRef, Project, Recurrence, Reminder, ReminderAck, ReminderAction, ReminderAnchor, ReminderTarget, Start, Task, TaskCompletion, Trigger,
    TzName,
};
use lumenna_core::order::OrderKey;
use lumenna_core::snapshot::Snapshot;
use lumenna_core::{edit, remind};
use lumenna_records as records;
use lumenna_records::proposals::TimeStyle;
use proptest::prelude::*;
use proptest::sample::select;

fn now() -> ZonedDateTime {
    date(2026, 5, 6).at(10, 0, 0, 0).in_tz("America/New_York").unwrap()
}

fn minutes() -> impl Strategy<Value = u32> {
    select(vec![1, 45, 60, 1439, 1440, 100_000, u32::MAX / 2, u32::MAX - 1, u32::MAX])
}

/// Days about today as often as those at the calendar's ends, so that what is extreme meets the
/// day every device works out.
fn day() -> impl Strategy<Value = Date> {
    let ends = vec![Date::MIN, Date::MIN.tomorrow().unwrap(), date(1, 1, 1), date(1970, 1, 1), Date::MAX.yesterday().unwrap(), Date::MAX];
    prop_oneof![2 => select(vec![date(2026, 5, 5), date(2026, 5, 6), date(2026, 5, 7)]), 1 => select(ends)]
}

fn clock() -> impl Strategy<Value = Time> {
    select(vec![Time::MIN, time(9, 0, 0, 0), time(10, 0, 0, 0), time(23, 59, 0, 0), Time::MAX])
}

fn moment() -> impl Strategy<Value = Timestamp> {
    let near = |hours: i64| now().timestamp() + jiff::SignedDuration::from_hours(hours);
    select(vec![Timestamp::MIN, Timestamp::UNIX_EPOCH, near(-24), near(-1), near(1), Timestamp::MAX])
}

fn zone() -> impl Strategy<Value = Option<TzName>> {
    select(vec![None, Some("Pacific/Kiritimati"), Some("Pacific/Niue"), Some("Atlantis/Lost")]).prop_map(|z| z.map(TzName::new))
}

fn rule() -> impl Strategy<Value = Option<String>> {
    let rules = ["FREQ=DAILY", "FREQ=DAILY;INTERVAL=65535", "FREQ=WEEKLY;COUNT=4294967295", "FREQ=MONTHLY;BYMONTHDAY=31", "FREQ=YEARLY", "FREQ=NEVER"];
    prop_oneof![2 => Just(None), 1 => select(rules.to_vec()).prop_map(|r| Some(r.to_owned()))]
}

fn trigger() -> impl Strategy<Value = Trigger> {
    let anchors = vec![
        ReminderAnchor::Due,
        ReminderAnchor::BlockStart,
        ReminderAnchor::BlockEnd,
        ReminderAnchor::Absolute(Timestamp::MAX.to_zoned_datetime(TimeZone::UTC)),
    ];
    (select(anchors), select(vec![i32::MIN, i32::MIN + 2, -5, 0, 5, i32::MAX])).prop_map(|(anchor, offset_mins)| Trigger { anchor, offset_mins })
}

/// Fields of the person's own as another build could leave them: named with nothing, with what the
/// syntax itself is made of, or in letters whose capitals are longer.
fn custom() -> impl Strategy<Value = CustomFields> {
    let names = vec!["", " ", "=", "\"", "Client", "client", "ß", "İ", "a=\"b\"\n"];
    proptest::collection::vec((select(names), select(vec!["", "Acme", "\"", "e\ne"])), 0..3).prop_map(|given| {
        let mut fields = CustomFields::default();
        for (name, text) in given {
            fields.set(name, Some(text.to_owned()));
        }
        fields
    })
}

/// Where a record comes from, if anywhere: a source only read or not, that says a few of its fields,
/// one no build has heard of among them, and a day.
fn outside() -> impl Strategy<Value = Option<ExternalRef>> {
    let said = vec!["title", "due", "start_time", "timezone", "parent_id", "weather", "on:2026-05-06", "on:never"];
    let external = (any::<bool>(), any::<bool>(), proptest::sample::subsequence(said, 0..5), moment()).prop_map(|(read_only, gone, said, last_synced)| ExternalRef {
        provider: ExternalProvider::IcsUrl,
        source: "feed".to_owned(),
        also: std::collections::BTreeSet::new(),
        external_id: String::new(),
        read_only,
        said: said.into_iter().map(|field| (field.to_owned(), "0".to_owned())).collect(),
        gone,
        last_synced,
    });
    proptest::option::of(external)
}

fn task() -> impl Strategy<Value = Task> {
    (
        (custom(), outside()),
        proptest::option::of((day(), proptest::option::of(clock()), zone(), rule(), any::<bool>())),
        (proptest::option::of(day()), proptest::option::of(day())),
        (proptest::option::of(minutes()), proptest::option::of(minutes()), proptest::option::of(minutes())),
        (moment(), proptest::option::of(moment())),
    )
        .prop_map(|((custom, external), due, (start, deadline), (estimate, sitting, put_off), (created_at, kept_at))| Task {
            custom,
            external,
            due: due.map(|(date, time, timezone, rule, from_completion)| Due {
                time,
                timezone,
                recurrence: rule.map(|rrule| Recurrence { rrule, from_completion }),
                ..Due::on(date)
            }),
            start: start.map(Start::On),
            deadline,
            estimate_mins: estimate,
            sitting_mins: sitting,
            kept_put_off: put_off,
            created_at,
            kept_at,
            ..Task::new(lumenna_core::id::ProjectId::INBOX, "Essay", OrderKey::middle())
        })
}

fn block() -> impl Strategy<Value = BlockSeries> {
    let kinds = vec![BlockKind::Work, BlockKind::Break, BlockKind::Event];
    let lengths = (minutes(), proptest::option::of(minutes()));
    // Days with no time of day, how much of each, and the way there.
    let whole = prop_oneof![9 => Just(None), 1 => select(vec![0, 1, 3, 366, 367, u32::MAX]).prop_map(Some)];
    let outside = (whole, proptest::option::of(minutes()), proptest::option::of(minutes()), custom(), self::outside());
    ((day(), proptest::option::of(day())), clock(), lengths, outside, rule(), zone(), select(kinds)).prop_map(
        |((start, end), at, (length, least), (days, day_mins, travel_mins, custom, external), rrule, timezone, kind)| BlockSeries {
            days,
            day_mins,
            travel_mins,
            custom,
            external,
            // Longer than one may be made: an older build could make it, and it is kept.
            duration_mins: length,
            min_duration_mins: least,
            // A rule is walked from its first day, and refused after enough steps: a repeating
            // block of the year one is slow, never a crash, and would hide what the rest do.
            start_date: if rrule.is_some() { start.max(date(2025, 1, 1)) } else { start },
            end_date: if rrule.is_some() { end } else { Some(start) },
            rrule,
            timezone,
            ..BlockSeries::one_off("Deep work", kind, start, at, 60).unwrap()
        },
    )
}

/// What a sitting holds, and which task and block it is of, by place.
type Sat = (usize, usize, Option<u32>, (u32, u32), Option<Timestamp>, AssignmentStatus, Date);

fn sitting() -> impl Strategy<Value = Sat> {
    let statuses = vec![
        AssignmentStatus::Planned,
        AssignmentStatus::InProgress,
        AssignmentStatus::Worked,
        AssignmentStatus::Skipped,
        AssignmentStatus::Deferred,
    ];
    let logged = (prop_oneof![Just(0), minutes()], select(vec![0, 59, u32::MAX]));
    (0..3usize, 0..4usize, proptest::option::of(minutes()), logged, proptest::option::of(moment()), select(statuses), day())
}

prop_compose! {
    fn world()(
        tasks in proptest::collection::vec(task(), 3),
        blocks in proptest::collection::vec(block(), 4),
        sittings in proptest::collection::vec(sitting(), 0..6),
        changed in proptest::collection::vec((0..4usize, day(), proptest::option::of(minutes()), proptest::option::of(clock())), 0..3),
        reminders in proptest::collection::vec((0..7usize, trigger()), 0..4),
        done in proptest::collection::vec((0..3usize, moment(), proptest::option::of(day())), 0..3),
        acks in proptest::collection::vec((0..8usize, day(), moment(), proptest::option::of(moment())), 0..3),
        waits in proptest::collection::vec((0..3usize, 0..3usize, select(vec![0, 1, 731, u32::MAX])), 0..3),
        defaults in (proptest::collection::vec(trigger(), 0..2), proptest::collection::vec(trigger(), 0..2)),
        window in (clock(), clock()),
        (hour, check_in, capacity, low, review) in (clock(), proptest::option::of(clock()), proptest::option::of(minutes()), any::<bool>(), proptest::option::of(minutes())),
    ) -> Snapshot {
        let mut snapshot = Snapshot::default();
        let inbox = Project::inbox();
        let work = Project { review_every_days: review, ..Project::new("Work", OrderKey::middle()) };
        snapshot.projects.extend([(inbox.id, inbox), (work.id, work)]);
        for &(which, date, duration_mins, start_time) in &changed {
            let action = ExceptionAction::Modified(DayChange { start_time, duration_mins, ..DayChange::default() });
            snapshot.exceptions.insert((blocks[which].id, date), BlockException { series_id: blocks[which].id, original_date: date, action });
        }
        for &(task, block, planned_mins, (accumulated_mins, extra_secs), running_since, status, on) in &sittings {
            let block = &blocks[block];
            let block_ref = if block.is_recurring() { BlockRef::Occurrence(block.id, on) } else { BlockRef::OneOff(block.id) };
            let sitting = BlockAssignment {
                planned_mins, accumulated_mins, extra_secs, running_since, status,
                ..BlockAssignment::new(block_ref, tasks[task].id, OrderKey::middle())
            };
            snapshot.assignments.insert(sitting.id, sitting);
        }
        for (target, trigger) in reminders {
            let target = tasks.get(target).map_or_else(|| ReminderTarget::Block(blocks[target - 3].id), |t| ReminderTarget::Task(t.id));
            let any = Reminder::new(ReminderTarget::Day, Trigger::at(ReminderAnchor::Absolute(now())));
            let template = any.or_else(|_| Reminder::new(ReminderTarget::Task(tasks[0].id), Trigger::at(ReminderAnchor::Due))).unwrap();
            let reminder = Reminder { target, trigger, ..template };
            snapshot.reminders.insert(reminder.id, reminder);
        }
        for (task, completed_at, occurrence) in done {
            let completion = TaskCompletion { completed_at, ..TaskCompletion::new(tasks[task].id, occurrence) };
            snapshot.completions.insert(completion.id, completion);
        }
        let keys: Vec<_> = blocks.iter().flat_map(|b| [remind::carry_key(b.id), remind::overrun_key(b.id)]).collect();
        for (key, occurrence_date, acked_at, again) in acks {
            let action = again.map_or(ReminderAction::Dismissed, |at| ReminderAction::Snoozed { until: at.to_zoned_datetime(TimeZone::UTC) });
            let acked_by = lumenna_core::id::NodeId::from_bytes([1; 32]);
            let ack = ReminderAck { reminder_id: keys[key], occurrence_date, action, acked_at, acked_by, target: None, set_for: None };
            snapshot.acks.insert((keys[key], occurrence_date), ack);
        }
        let ids: Vec<_> = tasks.iter().map(|task| task.id).collect();
        snapshot.tasks.extend(tasks.into_iter().map(|t| (t.id, t)));
        for (task, on, days) in waits {
            let task = snapshot.tasks.get_mut(&ids[task]).unwrap();
            task.depends.insert(ids[on]);
            task.gaps.insert(ids[on], days);
        }
        snapshot.series.extend(blocks.into_iter().map(|b| (b.id, b)));
        let settings = &mut snapshot.settings;
        (settings.default_task_reminders, settings.default_block_reminders) = defaults;
        settings.day_window = window;
        settings.all_day_reminder_hour = hour;
        settings.energy_check_in = check_in;
        settings.briefing = check_in;
        settings.energy_capacity = capacity;
        settings.energy_today = low.then(|| lumenna_core::energy::CheckIn { date: now().date(), level: lumenna_core::energy::Energy::Low });
        snapshot
    }
}

/// One thing a device works out, and its name.
type Read<'a> = (&'static str, Box<dyn Fn() + 'a>);

/// What every device works out for itself, by name. An answer or a refusal is well either way.
fn reads(snapshot: &Snapshot) -> Vec<Read<'_>> {
    let now = now();
    let around = |hours: i64| now.timestamp() + jiff::SignedDuration::from_hours(hours);
    let (before, after) = (around(-24), around(48));
    let here = now.time_zone().clone();
    let mut reads: Vec<Read<'_>> = Vec::new();
    macro_rules! read {
        ($name:literal, $what:expr) => {{
            let (now, here) = (now.clone(), here.clone());
            let _ = &here;
            reads.push(($name, Box::new(move || { let (now, here) = (&now, &here); let _ = here; let _ = $what(now, here); })));
        }};
    }
    read!("reminders", |_: &ZonedDateTime, here: &TimeZone| {
        for firing in remind::firings(snapshot, before, after, here, None).firings {
            let _ = remind::target_of(snapshot, firing.key);
            let _ = remind::dealt_with_at(snapshot, firing.key, firing.occurrence, before, here, None);
        }
    });
    read!("a reminder answered", |now: &ZonedDateTime, here: &TimeZone| {
        for (key, day) in snapshot.acks.keys() {
            let _ = remind::dealt_with_at(snapshot, *key, *day, now.timestamp(), here, None);
        }
    });
    read!("the day", |now: &ZonedDateTime, _: &TimeZone| {
        for day in [now.date(), now.date().tomorrow().unwrap(), Date::MIN, Date::MAX] {
            if let Ok(plan) = records::plan::plan(snapshot, day, now) {
                records::day::carries(snapshot, &plan, now);
            }
        }
    });
    read!("blocks", |now: &ZonedDateTime, _: &TimeZone| {
        for id in snapshot.series.keys() {
            let _ = records::plan::block_shown(snapshot, &id.to_string());
        }
        records::plan::blocks(snapshot, now.date())
    });
    read!("blocks to choose", |now: &ZonedDateTime, _: &TimeZone| {
        for day in [now.date(), Date::MIN] {
            let _ = records::plan::work_blocks(snapshot, day, 2, now);
            for task in snapshot.tasks.keys() {
                let _ = records::choices::blocks_for(snapshot, Some(&task.to_string()), Some(&day.to_string()), Some(2), now);
            }
        }
    });
    read!("now", |now: &ZonedDateTime, _: &TimeZone| records::plan::where_now(snapshot, now));
    read!("what now", |now: &ZonedDateTime, _: &TimeZone| records::choices::what_now(snapshot, now));
    read!("the timer", |now: &ZonedDateTime, _: &TimeZone| records::controls::timer_now(snapshot, now));
    read!("the timer's control", |now: &ZonedDateTime, _: &TimeZone| records::controls::timer_control(snapshot, now));
    read!("the glance", |now: &ZonedDateTime, _: &TimeZone| records::glance::timeline(snapshot, now, after));
    read!("the glance at the end of time", |_: &ZonedDateTime, here: &TimeZone| {
        records::glance::timeline(snapshot, &Timestamp::MAX.to_zoned_datetime(here.clone()), Timestamp::MAX)
    });
    read!("Plan the Day", |now: &ZonedDateTime, _: &TimeZone| {
        for day in [None, Some(Date::MIN.to_string())] {
            let _ = records::dayplan::propose(snapshot, day.as_deref(), TimeStyle::TwelveHour, &Default::default(), now);
        }
    });
    read!("Replan from Now", |now: &ZonedDateTime, _: &TimeZone| {
        records::replan::propose(snapshot, TimeStyle::TwelveHour, Default::default(), now, true)
    });
    read!("the report", |now: &ZonedDateTime, _: &TimeZone| records::report::report(snapshot, now));
    read!("the review", |now: &ZonedDateTime, _: &TimeZone| records::review::review(snapshot, now));
    read!("the history", |now: &ZonedDateTime, _: &TimeZone| records::lists::history(snapshot, now));
    read!("upcoming", |now: &ZonedDateTime, _: &TimeZone| records::lists::upcoming(snapshot, now));
    read!("weeks and months", |now: &ZonedDateTime, _: &TimeZone| {
        for period in lumenna_core::period::Period::ALL {
            for day in [now.date(), Date::MIN, Date::MAX] {
                let _ = records::period::period(snapshot, period, day, now);
            }
        }
    });
    read!("looking ahead", |now: &ZonedDateTime, _: &TimeZone| records::ahead::ahead(snapshot, now, &records::ahead::forecast(snapshot, now)));
    read!("the briefing", |now: &ZonedDateTime, _: &TimeZone| records::ahead::briefing(snapshot, now));
    read!("tasks", |now: &ZonedDateTime, _: &TimeZone| {
        for query in ["", "all sort by urgency", "overdue", "assigned", "unassigned | started | missed", "deleted", "client=*", "client=Acme"] {
            let _ = records::lists::tasks(snapshot, query, now);
        }
    });
    read!("a task", |now: &ZonedDateTime, _: &TimeZone| {
        let facts = snapshot.facts();
        for task in snapshot.tasks.values() {
            let _ = records::plan::task_shown(snapshot, &task.id.to_string(), now);
            let _ = records::types::TaskDetail::of(task, snapshot, now);
            let _ = records::review::streak_of(snapshot, task, now);
            let _ = records::review::asked_of(snapshot, task, now);
            let _ = facts.states_of(task, now);
        }
    });
    read!("a fetch", |now: &ZonedDateTime, _: &TimeZone| {
        let day = now.date();
        for whole in [None, Some(day..=day), Some(Date::MIN..=Date::MIN), Some(Date::MAX..=Date::MAX), Some(day..=Date::MIN)] {
            let source = Source { provider: ExternalProvider::IcsUrl, id: "feed".to_owned(), read_only: true };
            let days = snapshot.exceptions.values().map(|held| (held.original_date, held.action.clone())).collect();
            let task = |t: &Task| Told { external_id: t.id.to_string(), record: t.clone(), says: &["title", "due"], days: Default::default() };
            let block = |b: &BlockSeries| Told { external_id: b.id.to_string(), record: b.clone(), says: &["title", "rrule"], days: std::clone::Clone::clone(&days) };
            let fetched = Fetched {
                source,
                projects: snapshot.projects.values().cloned().collect(),
                sections: Vec::new(),
                tasks: snapshot.tasks.values().map(task).collect(),
                blocks: snapshot.series.values().map(block).collect(),
                whole,
            };
            let edit = external::take_in(snapshot, &fetched, &BTreeSet::new(), now.timestamp());
            let _ = external::refused(&edit, |id| snapshot.series.get(&id).cloned());
        }
    });
    read!("the sidebar", |now: &ZonedDateTime, _: &TimeZone| records::places::sidebar(snapshot, now));
    read!("search", |now: &ZonedDateTime, _: &TimeZone| {
        let _ = records::search::documents(snapshot, now);
        records::search::results(snapshot, "e", now)
    });
    read!("changes", |now: &ZonedDateTime, _: &TimeZone| {
        for id in snapshot.tasks.keys() {
            let _ = edit::complete_task(snapshot, *id, now);
            let _ = edit::uncomplete_task(snapshot, *id);
            let _ = edit::trash_task(snapshot, *id);
        }
        for id in snapshot.series.keys() {
            let _ = edit::trash_series(snapshot, *id);
        }
        for (id, sitting) in &snapshot.assignments {
            let cap = edit::timer_cap(snapshot, sitting.block_ref);
            let _ = edit::stop_timer(snapshot, *id, 2026, cap, now);
            let _ = edit::defer_sitting(snapshot, *id, 2026, now);
        }
        edit::repair(snapshot)
    });
    reads
}

proptest! {
    // A quarter of the usual cases: each works out everything there is, some of it at the ends
    // of the calendar, where a rule has the most to walk.
    #![proptest_config(ProptestConfig { cases: ProptestConfig::default().cases / 4, max_shrink_iters: 200, ..ProptestConfig::default() })]

    #[test]
    fn nothing_a_store_can_hold_brings_down_what_every_device_works_out(snapshot in world()) {
        let fell: BTreeSet<&str> = reads(&snapshot)
            .into_iter()
            .filter(|(_, read)| catch_unwind(AssertUnwindSafe(read)).is_err())
            .map(|(name, _)| name)
            .collect();
        prop_assert!(fell.is_empty(), "{fell:?}");
    }
}

/// A block every day at nine, reminded of as it starts.
fn every_morning() -> (Snapshot, BlockSeries) {
    let mut snapshot = Snapshot::default();
    let start = date(2026, 5, 1);
    let daily = BlockSeries {
        rrule: Some("FREQ=DAILY".to_owned()),
        end_date: None,
        ..BlockSeries::one_off("Deep work", BlockKind::Work, start, time(9, 0, 0, 0), 60).unwrap()
    };
    snapshot.settings.default_block_reminders = vec![Trigger::at(ReminderAnchor::BlockStart)];
    snapshot.series.insert(daily.id, daily.clone());
    (snapshot, daily)
}

#[test]
fn a_reminder_as_far_off_as_one_can_be_and_a_snooze_of_long_ago_silence_no_other_block() {
    let (mut snapshot, daily) = every_morning();
    let now = now();
    let tomorrow = now.checked_add(jiff::Span::new().days(1)).unwrap();
    let comes = |snapshot: &Snapshot| {
        let found = remind::firings(snapshot, now.timestamp(), tomorrow.timestamp(), now.time_zone(), None);
        assert_eq!(found.unreadable, [], "its rule is read");
        found.firings.into_iter().map(|firing| (firing.occurrence, firing.trigger.offset_mins)).collect::<Vec<_>>()
    };
    assert_eq!(comes(&snapshot), [(date(2026, 5, 7), 0)]);

    let other = BlockSeries::one_off("Dentist", BlockKind::Event, now.date(), time(9, 0, 0, 0), 60).unwrap();
    for offset in [i32::MIN, i32::MAX] {
        let trigger = Trigger { anchor: ReminderAnchor::BlockStart, offset_mins: offset };
        let reminder = Reminder::new(ReminderTarget::Block(other.id), trigger).unwrap();
        snapshot.reminders.insert(reminder.id, reminder);
    }
    snapshot.series.insert(other.id, other);
    let key = remind::default_key(&ReminderTarget::Block(daily.id), &snapshot.settings.default_block_reminders[0]);
    let again = now.checked_add(jiff::SignedDuration::from_hours(1)).unwrap();
    let ack = ReminderAck {
        reminder_id: key,
        occurrence_date: Date::MIN,
        action: ReminderAction::Snoozed { until: again },
        acked_at: now.timestamp(),
        acked_by: lumenna_core::id::NodeId::from_bytes([1; 32]),
        target: None,
        set_for: None,
    };
    snapshot.acks.insert((key, Date::MIN), ack);
    assert_eq!(comes(&snapshot), [(date(2026, 5, 7), 0)]);
}

#[test]
fn a_block_of_several_days_is_said_to_end_when_it_does() {
    let mut snapshot = Snapshot::default();
    let now = now();
    let four_days_ago = now.date().checked_sub(jiff::Span::new().days(4)).unwrap();
    let day = BlockSeries::one_off("Camp", BlockKind::Event, four_days_ago, time(11, 0, 0, 0), 24 * 60).unwrap();
    let camp = BlockSeries { duration_mins: 4 * 24 * 60, ..day };
    snapshot.settings.default_block_reminders = vec![Trigger::at(ReminderAnchor::BlockEnd)];
    snapshot.series.insert(camp.id, camp);
    let later = now.checked_add(jiff::SignedDuration::from_hours(2)).unwrap();
    let found = remind::firings(&snapshot, now.timestamp(), later.timestamp(), now.time_zone(), None).firings;
    let ends: Vec<_> = found.iter().map(|firing| firing.at.to_zoned_datetime(now.time_zone().clone()).datetime()).collect();
    assert_eq!(ends, [now.date().at(11, 0, 0, 0)]);
}

#[test]
fn a_moment_past_either_end_of_the_calendar_is_that_end_never_one_in_between() {
    let zone = TimeZone::get("America/New_York").unwrap();
    assert_eq!(remind::instant(Date::MAX, time(23, 0, 0, 0), &zone), Timestamp::MAX);
    assert_eq!(remind::instant(Date::MIN, Time::MIN, &zone), Timestamp::MIN);
}
