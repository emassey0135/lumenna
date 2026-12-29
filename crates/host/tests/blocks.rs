//! What a block can be given beyond its time and kind, timers that pause, and the details
//! the core words for every app.

use lumenna_host::{BlockEdit, BlockScope, DeviceView, Lumenna, NewBlock};

fn open() -> (tempfile::TempDir, Lumenna) {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
    (directory, std::sync::Arc::try_unwrap(lumenna).ok().unwrap())
}

fn block(title: &str, kind: &str) -> NewBlock {
    NewBlock {
        title: title.to_owned(),
        at: "00:00".to_owned(),
        minutes: 1439,
        date: Some("today".to_owned()),
        kind: kind.to_owned(),
        ..NewBlock::default()
    }
}

#[test]
fn a_block_keeps_its_notes_flags_floor_filter_last_day_and_colour() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    lumenna
        .add_block(NewBlock {
            notes: Some("Phone off.".to_owned()),
            anchored: Some(true),
            min_minutes: Some(30),
            task_filter: Some("#Work".to_owned()),
            until: Some("2027-01-31".to_owned()),
            colour: Some("Teal".to_owned()),
            repeat: Some("every day".to_owned()),
            ..block("Deep work", "work")
        })
        .unwrap();
    let id = lumenna.list_blocks().unwrap().rows[0].id.clone();
    let shown = lumenna.show_block(&id).unwrap();
    assert_eq!(shown.notes, "Phone off.");
    assert!(shown.accepts_tasks && shown.counts_capacity && shown.anchored);
    assert_eq!(shown.min_minutes, Some(30));
    assert_eq!(shown.task_filter.as_deref(), Some("#Work"));
    assert_eq!(shown.until.as_deref(), Some("2027-01-31"));
    assert_eq!(shown.colour.as_deref(), Some("teal"));

    let clear = BlockEdit {
        notes: Some(String::new()),
        anchored: Some(false),
        min_minutes: Some(0),
        task_filter: Some(String::new()),
        until: Some("none".to_owned()),
        colour: Some(String::new()),
        ..BlockEdit::default()
    };
    lumenna.edit_block(&id, clear, BlockScope::Series).unwrap();
    let shown = lumenna.show_block(&id).unwrap();
    assert_eq!(shown.notes, "");
    assert!(!shown.anchored);
    assert_eq!((shown.min_minutes, shown.task_filter, shown.until, shown.colour), (None, None, None, None));
}

#[test]
fn one_day_takes_only_what_an_exception_holds() {
    let (_directory, lumenna) = open();
    lumenna.add_block(NewBlock { repeat: Some("every day".to_owned()), ..block("Run", "break") }).unwrap();
    let id = lumenna.list_blocks().unwrap().rows[0].id.clone();
    let today = lumenna.plan(None).unwrap().date;
    let notes = BlockEdit { notes: Some("hill".to_owned()), ..BlockEdit::default() };
    let refused = lumenna.edit_block(&id, notes, BlockScope::Occurrence { date: today.clone() });
    assert!(refused.unwrap_err().message().contains("every occurrence"));

    let takes = BlockEdit { accepts_tasks: Some(true), ..BlockEdit::default() };
    lumenna.edit_block(&id, takes, BlockScope::Occurrence { date: today }).unwrap();
    let day = lumenna.plan(None).unwrap();
    assert!(day.blocks[0].accepts_tasks);
    assert!(day.blocks[0].details.contains(&"takes tasks".to_owned()), "{:?}", day.blocks[0].details);
    assert!(day.blocks[0].details.contains(&"changed for this day".to_owned()));
}

#[test]
fn a_last_day_needs_a_repeating_block_and_a_filter_has_to_read() {
    let (_directory, lumenna) = open();
    let once = lumenna.add_block(NewBlock { until: Some("tomorrow".to_owned()), ..block("Dentist", "event") });
    assert!(once.unwrap_err().message().contains("happens once"));
    let filter = lumenna.add_block(NewBlock { task_filter: Some("due before:".to_owned()), ..block("Focus", "work") });
    assert!(filter.is_err(), "a filter that does not read is refused when it is set");
}

#[test]
fn a_break_that_takes_tasks_is_offered_for_them() {
    let (_directory, lumenna) = open();
    lumenna.add_block(NewBlock { accepts_tasks: Some(true), ..block("Train", "break") }).unwrap();
    lumenna.add_block(block("Lunch", "break")).unwrap();
    let offered: Vec<String> = lumenna.work_blocks(None, Some(1)).unwrap().blocks.into_iter().map(|b| b.title).collect();
    assert_eq!(offered, ["Train"]);
    let day = lumenna.plan(None).unwrap();
    let train = day.blocks.iter().find(|b| b.title == "Train").unwrap();
    assert_eq!(train.details[1..], ["break block".to_owned(), "now".to_owned(), "takes tasks".to_owned(), "nothing assigned".to_owned()]);
    let lunch = day.blocks.iter().find(|b| b.title == "Lunch").unwrap();
    assert!(!lunch.details.iter().any(|d| d.contains("assigned")), "{:?}", lunch.details);
}

#[test]
fn a_timer_pauses_resumes_and_stops() {
    let (_directory, lumenna) = open();
    lumenna.add_task("write the chapter").unwrap();
    lumenna.add_block(block("Focus", "work")).unwrap();
    let task = lumenna.list_tasks("").unwrap().rows[0].id.clone();
    let series = lumenna.plan(None).unwrap().blocks[0].series.clone();
    lumenna.assign(&task, &series, None, Some(45)).unwrap();
    let sitting = || lumenna.plan(None).unwrap().blocks[0].assignments[0].clone();

    lumenna.start_timer(&sitting().id).unwrap();
    assert!(sitting().running);
    assert_eq!(sitting().status, "in progress");

    let paused = lumenna.pause_timer(&sitting().id).unwrap();
    assert!(paused.changed);
    assert!(paused.announcement.starts_with("Paused timer"));
    assert!(!sitting().running);
    assert_eq!(sitting().status, "paused");
    assert_eq!(sitting().details[..2], ["paused".to_owned(), "45 minutes planned".to_owned()]);

    let again = lumenna.pause_timer(&sitting().id).unwrap();
    assert!(!again.changed, "pausing a paused timer changes nothing");

    assert_eq!(lumenna.start_timer(&sitting().id).unwrap().announcement, "Resumed timer");
    assert!(sitting().running);
    lumenna.pause_timer(&sitting().id).unwrap();

    // Stopping a paused sitting is what ends it.
    let stopped = lumenna.stop_timer(&sitting().id, None).unwrap();
    assert!(stopped.changed);
    assert_eq!(sitting().status, "worked");
}

fn device(this: bool, success: Option<&str>, error: Option<&str>, attempt: Option<&str>) -> DeviceView {
    DeviceView {
        name: "Kitchen Mac".to_owned(),
        platform: "macos".to_owned(),
        node_id: "ab12".to_owned(),
        this_device: this,
        paired_at: "2026-10-01T09:00:00Z".to_owned(),
        last_attempt: attempt.map(str::to_owned),
        last_success: success.map(str::to_owned),
        last_error: error.map(str::to_owned),
        connected: None,
        schema_version: lumenna_core::model::SCHEMA_VERSION,
        status: Vec::new(),
        actions: Vec::new(),
        offered: Vec::new(),
    }
}

#[test]
fn a_device_says_how_syncing_with_it_last_went() {
    use lumenna_host::words::device_status;
    let now: jiff::Timestamp = "2026-10-04T12:00:00Z".parse().unwrap();
    assert_eq!(device_status(&device(true, None, None, None), now, true), ["this device"]);
    assert_eq!(device_status(&device(false, None, None, None), now, true), ["not synced yet"]);
    assert_eq!(
        device_status(&device(false, Some("2026-10-04T11:55:00Z"), None, None), now, true),
        ["last synced 5 minutes ago"]
    );
    assert_eq!(
        device_status(
            &device(false, Some("2026-10-03T12:00:00Z"), Some("timed out"), Some("2026-10-04T11:00:00Z")),
            now,
            true
        ),
        ["last attempt 1 hour ago failed: timed out", "last synced 1 day ago"]
    );
}

#[test]
fn a_watch_says_only_a_devices_version_since_it_never_syncs_with_one_directly() {
    use lumenna_host::words::device_status;
    let now: jiff::Timestamp = "2026-10-04T12:00:00Z".parse().unwrap();
    assert!(device_status(&device(false, None, None, None), now, false).is_empty(), "not \"not synced yet\"");
    let mut older = device(false, Some("2026-10-04T11:55:00Z"), None, None);
    older.schema_version = 0;
    assert_eq!(device_status(&older, now, false), ["runs an older version of Lumenna, so update it"]);
}

#[test]
fn the_days_hours_of_work_follow_the_flag_not_the_kind() {
    let (_directory, lumenna) = open();
    let short = |title: &str, at: &str, kind: &str| NewBlock { at: at.to_owned(), minutes: 60, ..block(title, kind) };
    lumenna.add_block(NewBlock { counts_capacity: Some(true), ..short("Study", "09:00", "break") }).unwrap();
    lumenna.add_block(NewBlock { counts_capacity: Some(false), ..short("Admin", "11:00", "work") }).unwrap();
    let summary = lumenna.plan(None).unwrap().summary;
    assert!(summary.contains("1 hour of work"), "{summary}");
}

#[test]
fn a_device_on_another_version_says_so() {
    use lumenna_host::words::device_status;
    let now: jiff::Timestamp = "2026-10-04T12:00:00Z".parse().unwrap();
    let ours = lumenna_core::model::SCHEMA_VERSION;
    let older = DeviceView { schema_version: ours - 1, ..device(false, Some("2026-10-04T11:55:00Z"), None, None) };
    assert_eq!(device_status(&older, now, true)[0], "runs an older version of Lumenna, so update it");
    let newer = DeviceView { schema_version: ours + 1, ..device(false, None, None, None) };
    assert_eq!(device_status(&newer, now, true), ["runs a newer version of Lumenna, so update this device", "not synced yet"]);
}

#[test]
fn a_block_ending_at_midnight_is_never_past_on_its_own_day() {
    // Its end wraps to 00:00, which every time of day is at or after.
    let (_directory, lumenna) = open();
    lumenna.add_block(NewBlock { at: "23:00".to_owned(), minutes: 60, ..block("Late", "work") }).unwrap();
    let plan = lumenna.plan(None).unwrap();
    assert_ne!(plan.blocks[0].when, "past");
}

#[test]
fn a_repeating_block_starting_on_a_day_it_never_falls_on_starts_on_its_first_and_says_so() {
    let (_directory, lumenna) = open();
    let added = lumenna
        .add_block(NewBlock {
            title: "Standup".to_owned(),
            at: "09:00".to_owned(),
            minutes: 15,
            date: Some("next tuesday".to_owned()),
            kind: "work".to_owned(),
            repeat: Some("every monday".to_owned()),
            ..NewBlock::default()
        })
        .unwrap();
    assert_eq!(added.notices.len(), 1, "{:?}", added.notices);
    assert!(added.notices[0].starts_with("It starts ") && added.notices[0].ends_with(", the first day it repeats on."), "{:?}", added.notices);
    let id = lumenna.list_blocks().unwrap().rows[0].id.clone();
    assert_eq!(lumenna.show_block(&id).unwrap().start_date.parse::<jiff::civil::Date>().unwrap().weekday(), jiff::civil::Weekday::Monday);
    // A day it falls on says nothing.
    let plain = lumenna
        .add_block(NewBlock { repeat: Some("every day".to_owned()), date: Some("tomorrow".to_owned()), title: "Walk".to_owned(), ..block("Walk", "break") })
        .unwrap();
    assert!(plain.notices.is_empty(), "{:?}", plain.notices);
}

#[test]
fn a_block_made_to_repeat_or_to_happen_once_keeps_its_sittings_on_its_first_day() {
    let (_directory, lumenna) = open();
    lumenna.add_block(NewBlock { date: Some("2026-05-06".to_owned()), ..block("Deep work", "work") }).unwrap();
    let id = lumenna.list_blocks().unwrap().rows[0].id.clone();
    let essay = lumenna.add_task("Essay").unwrap().task.unwrap().id;
    lumenna.assign(&essay, &id, None, None).unwrap();
    let held = |day: &str| -> Vec<(String, u32)> {
        let plan = lumenna.plan(Some(day.to_owned())).unwrap();
        plan.blocks.iter().flat_map(|b| b.assignments.iter().map(|a| (a.id.clone(), a.minutes))).collect()
    };
    let sitting = held("2026-05-06")[0].0.clone();
    lumenna.stop_timer(&sitting, Some(20)).unwrap();
    let was = vec![(sitting.clone(), 20)];
    let repeat = |phrase: &str| {
        lumenna.edit_block(&id, BlockEdit { repeat: Some(phrase.to_owned()), ..BlockEdit::default() }, BlockScope::Series).unwrap()
    };

    repeat("every day");
    assert_eq!(held("2026-05-06"), was);
    assert!(held("2026-05-07").is_empty());
    lumenna.undo().unwrap();
    assert_eq!(held("2026-05-06"), was);
    lumenna.redo().unwrap();
    repeat("none");
    assert_eq!(held("2026-05-06"), was);
    // The first day a repetition falls on, where the block's own is not one.
    repeat("every friday");
    assert_eq!(held("2026-05-08"), was);
    lumenna.stop_timer(&sitting, Some(30)).unwrap();
    assert_eq!(held("2026-05-08"), [(sitting, 30)]);
}

#[test]
fn a_block_made_to_repeat_from_a_day_in_the_next_year_takes_its_sittings_there_and_they_can_still_be_changed() {
    let (_directory, lumenna) = open();
    lumenna.add_block(NewBlock { date: Some("2026-12-30".to_owned()), ..block("Deep work", "work") }).unwrap();
    let id = lumenna.list_blocks().unwrap().rows[0].id.clone();
    let essay = lumenna.add_task("Essay").unwrap().task.unwrap().id;
    lumenna.assign(&essay, &id, None, None).unwrap();
    let held = |day: &str| -> Vec<(String, u32)> {
        let plan = lumenna.plan(Some(day.to_owned())).unwrap();
        plan.blocks.iter().flat_map(|b| b.assignments.iter().map(|a| (a.id.clone(), a.minutes))).collect()
    };
    let sitting = held("2026-12-30")[0].0.clone();
    let friday = BlockEdit { repeat: Some("every friday".to_owned()), ..BlockEdit::default() };
    lumenna.edit_block(&id, friday, BlockScope::Series).unwrap();
    assert_eq!(held("2027-01-01"), [(sitting.clone(), 0)]);
    lumenna.stop_timer(&sitting, Some(20)).unwrap();
    assert_eq!(held("2027-01-01"), [(sitting.clone(), 20)]);

    lumenna.undo().unwrap();
    lumenna.undo().unwrap();
    assert_eq!(held("2026-12-30"), [(sitting.clone(), 0)]);
    lumenna.stop_timer(&sitting, Some(10)).unwrap();
    assert_eq!(held("2026-12-30"), [(sitting, 10)], "back in its own year");
}

#[test]
fn a_block_that_repeats_differently_keeps_its_last_day_unless_it_happened_once() {
    let (_directory, lumenna) = open();
    let ending = NewBlock { until: Some("2099-01-31".to_owned()), repeat: Some("every weekday".to_owned()), ..block("Course", "work") };
    lumenna.add_block(ending).unwrap();
    let id = lumenna.list_blocks().unwrap().rows[0].id.clone();
    let repeating = |repeat: &str| BlockEdit { repeat: Some(repeat.to_owned()), ..BlockEdit::default() };
    lumenna.edit_block(&id, repeating("every monday"), BlockScope::Series).unwrap();
    assert_eq!(lumenna.show_block(&id).unwrap().until.as_deref(), Some("2099-01-31"));
    // Once, whose last day is its own, then repeating again: for good.
    lumenna.edit_block(&id, repeating("none"), BlockScope::Series).unwrap();
    lumenna.edit_block(&id, repeating("every day"), BlockScope::Series).unwrap();
    assert_eq!(lumenna.show_block(&id).unwrap().until, None);
}

#[test]
fn a_block_ends_only_while_under_way_and_a_day_named_is_the_day_made_longer() {
    let (_directory, lumenna) = open();
    let daily = NewBlock { at: "00:00".to_owned(), minutes: 60, repeat: Some("every day".to_owned()), ..block("Run", "break") };
    lumenna.add_block(daily).unwrap();
    let id = lumenna.list_blocks().unwrap().rows[0].id.clone();
    let tomorrow = jiff::ZonedDateTime::now().date().tomorrow().unwrap().to_string();
    let id = id.split('@').next().unwrap().to_owned();
    let named = format!("{id}@{tomorrow}");
    assert_eq!(lumenna.end_block_now(&named).unwrap_err().to_string(), "that block is not under way");
    lumenna.extend_block(&named, 15).unwrap();
    let length = |day: Option<String>| lumenna.plan(day).unwrap().blocks[0].duration_mins;
    assert_eq!((length(None), length(Some(tomorrow))), (60, 75), "the day named, not today");

    // Not begun yet, but in the last minute of a day, when it has.
    if jiff::ZonedDateTime::now().time() < jiff::civil::time(23, 58, 0, 0) {
        lumenna.add_block(NewBlock { at: "23:59".to_owned(), minutes: 1, ..block("Late", "event") }).unwrap();
        let late = lumenna.list_blocks().unwrap().rows.into_iter().find(|r| r.title == "Late").unwrap().id;
        assert_eq!(lumenna.end_block_now(&late).unwrap_err().to_string(), "that block is not under way");
    }
}

#[test]
fn one_minute_logged_is_said_as_one_minute() {
    let (_directory, lumenna) = open();
    lumenna.add_block(block("Deep work", "work")).unwrap();
    let id = lumenna.list_blocks().unwrap().rows[0].id.clone();
    let task = lumenna.add_task("Essay").unwrap().affected.tasks[0].clone();
    lumenna.assign(&task, &id, None, None).unwrap();
    let sitting = lumenna.plan(None).unwrap().blocks[0].assignments[0].id.clone();
    assert_eq!(lumenna.stop_timer(&sitting, Some(1)).unwrap().announcement, "Logged 1 minute");
    assert_eq!(lumenna.stop_timer(&sitting, Some(1)).unwrap().announcement, "1 minute was already logged");
    lumenna.start_timer(&sitting).unwrap();
    assert_eq!(lumenna.stop_timer(&sitting, None).unwrap().announcement, "Logged 1 minute");
}

#[test]
fn a_blocks_notes_edited_in_its_form_keep_what_another_device_added_meanwhile() {
    let (_dir, lumenna) = open();
    lumenna.add_block(NewBlock { notes: Some("The hill.".to_owned()), ..block("Run", "break") }).unwrap();
    let id = lumenna.list_blocks().unwrap().rows[0].id.clone();
    let before = lumenna_host::block_fields(lumenna.show_block(&id).unwrap());
    let after = lumenna_host::BlockFields { notes: "The hill. Twice.".to_owned(), ..before.clone() };
    lumenna.edit_block(&id, BlockEdit { notes: Some("Warm up. The hill.".to_owned()), ..BlockEdit::default() }, BlockScope::Series).unwrap();
    let edit = lumenna_host::block_edit(before, after).unwrap().unwrap();
    lumenna.edit_block(&id, edit, BlockScope::Series).unwrap();
    assert_eq!(lumenna.show_block(&id).unwrap().notes, "Warm up. The hill. Twice.");
}

/// What every way of setting a block's length says of one longer than a day.
const TOO_LONG: &str = "a block can last at most 24 hours";

#[test]
fn no_way_of_setting_a_blocks_length_makes_one_longer_than_a_day() {
    let (_directory, lumenna) = open();
    let of = |minutes: u32| NewBlock { minutes, ..block("Rest", "event") };
    let refused = |result: Result<lumenna_host::types::Change, lumenna_host::LumennaError>| assert_eq!(result.unwrap_err().message(), TOO_LONG);
    refused(lumenna.add_block(of(1441)));
    assert_eq!(lumenna.add_task("block Rest 9am for 25h").unwrap_err().message(), TOO_LONG);
    lumenna.add_block(NewBlock { repeat: Some("every day".to_owned()), ..of(1440) }).unwrap();
    let today = lumenna.plan(None).unwrap().blocks[0].clone();
    let edit = |minutes: u32| BlockEdit { minutes: Some(minutes), ..BlockEdit::default() };
    refused(lumenna.edit_block(&today.series, edit(1441), BlockScope::Series));
    refused(lumenna.edit_block(&today.series, edit(1441), BlockScope::Occurrence { date: "today".to_owned() }));
    refused(lumenna.extend_block(&today.id, 1));
    assert!(!today.actions.iter().any(|a| a.kind == lumenna_host::ActionKind::Extend), "nothing is offered that is only refused");
    assert_eq!(lumenna.plan(None).unwrap().blocks[0].duration_mins, 1440);
    assert_eq!(lumenna.edit_block(&today.series, edit(0), BlockScope::Series).unwrap_err().message(), "a block must last at least one minute");
}

#[test]
fn a_longer_block_already_stored_shows_and_everything_but_its_length_can_be_changed() {
    use lumenna_core::model::{BlockKind, BlockSeries};
    let (_directory, lumenna) = open();
    let today = jiff::ZonedDateTime::now().date();
    let mut week = BlockSeries::one_off("Conference", BlockKind::Event, today, jiff::civil::Time::midnight(), 60).unwrap();
    week.duration_mins = 7 * 24 * 60;
    let id = week.id.to_string();
    lumenna.store().write(|docs| docs.put_series(&week, None)).unwrap();
    assert_eq!(lumenna.plan(None).unwrap().blocks[0].duration_mins, 7 * 24 * 60);
    // The length it has, sent back with what did change, is no length set.
    let edit = BlockEdit { title: Some("Meeting".to_owned()), at: Some("08:00".to_owned()), minutes: Some(7 * 24 * 60), ..BlockEdit::default() };
    lumenna.edit_block(&id, edit, BlockScope::Series).unwrap();
    let shown = lumenna.show_block(&id).unwrap();
    assert_eq!((shown.title.as_str(), shown.minutes), ("Meeting", 7 * 24 * 60));
    let shorter = BlockEdit { minutes: Some(48 * 60), ..BlockEdit::default() };
    assert_eq!(lumenna.edit_block(&id, shorter, BlockScope::Series).unwrap_err().message(), TOO_LONG);

    // An export of it comes back whole.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("lumenna.json").to_str().unwrap().to_owned();
    lumenna.export(lumenna_host::ExportFormat::Json, Some(path.clone()), true).unwrap();
    let (_other, elsewhere) = open();
    elsewhere.import(&path, &[]).unwrap();
    assert_eq!(elsewhere.show_block(&id).unwrap().minutes, 7 * 24 * 60);
}

/// A daily block begun centuries ago, as a year mistyped makes it: further back than a rule is
/// followed, so none of its days can be worked out.
fn from_centuries_ago(lumenna: &Lumenna) -> String {
    use lumenna_core::model::{BlockKind, BlockSeries};
    let start = jiff::civil::date(202, 6, 1);
    let mut old = BlockSeries::one_off("Morning", BlockKind::Work, start, jiff::civil::time(9, 0, 0, 0), 60).unwrap();
    old.rrule = Some("FREQ=DAILY".to_owned());
    old.end_date = None;
    lumenna.store().write(|docs| docs.put_series(&old, None)).unwrap();
    old.id.to_string()
}

#[test]
fn a_block_whose_days_cannot_be_worked_out_is_named_on_the_day_and_the_rest_is_shown() {
    let (_directory, lumenna) = open();
    let old = from_centuries_ago(&lumenna);
    lumenna.add_block(NewBlock { repeat: Some("every day".to_owned()), minutes: 1440, ..block("Deep work", "work") }).unwrap();
    let left_out = "Morning is left out: the days it repeats on cannot be worked out. Blocks lists it, to change or delete.";

    for day in ["today", "tomorrow", "yesterday"] {
        assert_eq!(lumenna.plan(Some(day.to_owned())).unwrap().notices, [left_out], "{day}");
    }
    let plan = lumenna.plan(None).unwrap();
    assert_eq!(plan.blocks.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["Deep work"]);

    // Every other reader of the day goes on without it.
    lumenna.add_task("Report").unwrap();
    let upcoming = lumenna.upcoming().unwrap();
    assert_eq!(upcoming.rows.iter().filter(|r| r.title == "Deep work").count(), 7);
    assert_eq!(upcoming.notices, [left_out], "once, not once a day");
    let proposal = lumenna.propose_day_plan(None, lumenna_host::TimeStyle::TwelveHour, lumenna_host::DayPins::default(), None).unwrap();
    assert!(proposal.sittings.iter().all(|s| s.sentence.contains("Deep work")), "{proposal:?}");
    lumenna.replan(lumenna_host::TimeStyle::TwelveHour, lumenna_host::ReplanPins::default(), None).unwrap();
    assert_eq!(lumenna.work_blocks(None, None).unwrap().blocks.len(), 7);
    assert_eq!(lumenna.glance(1).unwrap()[0].current.as_ref().unwrap().title, "Deep work");
    assert_eq!(lumenna.search_documents().unwrap().iter().filter(|d| d.title == "Morning").count(), 1, "still found");

    // It is there to delete, and the days are whole again.
    assert!(lumenna.list_blocks().unwrap().rows.iter().any(|r| r.id.starts_with(&old)));
    lumenna.delete_block(&old).unwrap();
    assert!(lumenna.plan(None).unwrap().notices.is_empty());
}

/// A block that began late yesterday and runs through today: under way whenever the test runs.
fn since_yesterday(repeat: Option<&str>) -> NewBlock {
    NewBlock {
        at: "23:59".to_owned(),
        minutes: 1430,
        date: Some("yesterday".to_owned()),
        repeat: repeat.map(str::to_owned),
        ..block("Late shift", "work")
    }
}

#[test]
fn a_block_begun_yesterday_is_ended_and_lengthened_from_today() {
    let (_directory, lumenna) = open();
    lumenna.add_block(since_yesterday(Some("every day"))).unwrap();
    let yesterday = jiff::ZonedDateTime::now().date().yesterday().unwrap();
    let under_way = lumenna.plan(None).unwrap().blocks.remove(0);
    assert_eq!((under_way.when.as_str(), under_way.id.ends_with(&format!("@{yesterday}"))), ("now", true));
    lumenna.extend_block(&under_way.id, 5).unwrap();
    let day = lumenna.plan(None).unwrap();
    assert_eq!(day.blocks.iter().map(|b| b.duration_mins).collect::<Vec<_>>(), [1435, 1430], "tonight's keeps its length");

    assert_eq!(lumenna.end_block_now(&under_way.id).unwrap().announcement, "Ended Late shift");
    let today = lumenna.plan(None).unwrap();
    assert_eq!(today.blocks.iter().map(|b| b.when.as_str()).collect::<Vec<_>>(), ["upcoming"]);
    // Gone from today, it is yesterday's, and a day further back was never under way.
    let before = format!("{}@{}", under_way.series, yesterday.yesterday().unwrap());
    lumenna.end_block_now(&before).unwrap_err();
}

#[test]
fn ending_the_day_ends_the_block_begun_yesterday_and_clears_tonights() {
    let (_directory, lumenna) = open();
    lumenna.add_block(since_yesterday(Some("every day"))).unwrap();
    assert_eq!(lumenna.end_day(true).unwrap().announcement, "Ended Late shift and cleared 1 block");
    let today = lumenna.plan(None).unwrap();
    assert!(today.blocks.is_empty(), "{today:?}");
    assert_eq!(today.cancelled.len(), 1);
}

#[test]
fn a_block_held_elsewhere_skipped_by_replanning_is_cancelled_on_its_own_day() {
    let (_directory, lumenna) = open();
    // Half past midnight tomorrow on Christmas Island is today nearly everywhere else.
    let tomorrow = jiff::ZonedDateTime::now().date().tomorrow().unwrap();
    lumenna
        .add_block(NewBlock {
            at: "00:30".to_owned(),
            minutes: 30,
            date: Some("today".to_owned()),
            repeat: Some("every day".to_owned()),
            ..block("Call", "work")
        })
        .unwrap();
    let series = lumenna.list_blocks().unwrap().rows[0].id.split('@').next().unwrap().to_owned();
    lumenna.set_block_zone(&series, Some("Pacific/Kiritimati".to_owned())).unwrap();
    let now = format!("{}T00:00", jiff::ZonedDateTime::now().date());
    let id = lumenna.plan(None).unwrap().blocks.into_iter().map(|b| b.id).next().unwrap();
    assert_eq!(id, format!("{series}@{tomorrow}"));
    let pins = lumenna_host::ReplanPins { skip: vec![series.clone()], ..Default::default() };
    let proposal = lumenna.replan(lumenna_host::TimeStyle::TwelveHour, pins, Some(now.clone())).unwrap();
    let skip = proposal.changes.clone();
    assert_eq!(skip.iter().map(|c| c.kind.as_str()).collect::<Vec<_>>(), ["skip"], "{proposal:?}");
    lumenna.apply_replan(proposal, skip, Some(now)).unwrap();
    let today = lumenna.plan(None).unwrap();
    assert!(today.blocks.is_empty(), "{today:?}");
    assert_eq!(today.cancelled[0].date, tomorrow.to_string());
}

#[test]
fn a_device_says_whether_it_is_connected_now_unless_a_failure_says_so() {
    use lumenna_host::types::DeviceView;
    use lumenna_host::words::device_status;
    let now = "2026-10-04T12:00:00Z".parse().unwrap();
    let synced = |connected| DeviceView { connected, ..device(false, Some("2026-10-04T11:55:00Z"), None, None) };
    assert_eq!(device_status(&synced(Some(true)), now, true), ["connected now", "last synced 5 minutes ago"]);
    assert_eq!(device_status(&synced(Some(false)), now, true), ["not connected now", "last synced 5 minutes ago"]);
    assert_eq!(device_status(&synced(None), now, true), ["last synced 5 minutes ago"], "nothing syncs here to know it by");
    let failed = DeviceView { connected: Some(false), last_error: Some("could not reach it".to_owned()), ..synced(None) };
    assert_eq!(device_status(&failed, now, true)[0], "last attempt failed: could not reach it");
    let new = DeviceView { connected: Some(false), ..device(false, None, None, None) };
    assert_eq!(device_status(&new, now, true), ["not synced yet"]);
}
