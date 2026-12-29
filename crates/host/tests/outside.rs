//! Blocks as a calendar has them: no time of day, several days, a place, the time to get there and
//! a link, through every operation that sets or says them.

use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use lumenna_host::{ActionKind, BlockEdit, BlockScope, Lumenna, NewBlock, Subject};

fn open() -> (tempfile::TempDir, Lumenna) {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
    (directory, std::sync::Arc::try_unwrap(lumenna).ok().unwrap())
}

fn all_day(title: &str, days: u32, date: &str) -> NewBlock {
    NewBlock { title: title.to_owned(), days: Some(days), date: Some(date.to_owned()), kind: "work".to_owned(), ..NewBlock::default() }
}

fn meeting() -> NewBlock {
    NewBlock {
        title: "Dentist".to_owned(),
        at: "15:00".to_owned(),
        minutes: 60,
        date: Some("2026-05-06".to_owned()),
        kind: "event".to_owned(),
        location: Some(" Smith Hall ".to_owned()),
        travel_minutes: Some(25),
        link: Some("meet.example.com/abc".to_owned()),
        ..NewBlock::default()
    }
}

fn id_of(lumenna: &Lumenna, title: &str) -> String {
    lumenna.list_blocks().unwrap().rows.into_iter().find(|row| row.title == title).unwrap().id
}

#[test]
fn a_block_of_several_days_is_listed_on_each_before_what_has_a_time() {
    let (_directory, lumenna) = open();
    let added = lumenna.add_block(all_day("Conference", 3, "2026-05-05")).unwrap();
    assert_eq!(added.announcement, "Added block Conference for 3 days from 2026-05-05");
    lumenna.add_block(meeting()).unwrap();
    let day = lumenna.plan(Some("2026-05-06".to_owned())).unwrap();
    let titles: Vec<&str> = day.blocks.iter().map(|b| b.title.as_str()).collect();
    assert_eq!(titles, ["Conference", "Dentist"]);
    let conference = &day.blocks[0];
    assert_eq!((conference.start.as_deref(), conference.days, conference.day), (None, Some(3), Some(2)));
    assert_eq!((conference.date.as_str(), conference.when.as_str()), ("2026-05-06", ""));
    assert_eq!(conference.details[..2], ["day 2 of 3".to_owned(), "work block".to_owned()]);
    assert!(matches!(day.timeline.first(), Some(lumenna_host::PlanItem::Block { row: 1 })), "{:?}", day.timeline);
    let dentist = &day.blocks[1].details;
    for part in ["at Smith Hall", "25 minutes to get there", "a link to join"] {
        assert!(dentist.iter().any(|said| said == part), "{part}: {dentist:?}");
    }
    assert!(lumenna.plan(Some("2026-05-08".to_owned())).unwrap().blocks.is_empty(), "over after its last day");
}

#[test]
fn a_task_put_in_a_block_of_several_days_is_in_it_on_each() {
    let (_directory, lumenna) = open();
    lumenna.add_block(all_day("Conference", 3, "2026-05-05")).unwrap();
    let task = lumenna.add_task("Slides").unwrap().affected.tasks[0].clone();
    let offered = lumenna.work_blocks(Some("2026-05-04".to_owned()), Some(7)).unwrap().blocks;
    assert_eq!(offered.len(), 1, "offered once, not on each of its days: {offered:?}");
    lumenna.assign(&task, &offered[0].id, None, Some(30)).unwrap();
    for day in ["2026-05-05", "2026-05-07"] {
        let plan = lumenna.plan(Some(day.to_owned())).unwrap();
        assert_eq!(plan.blocks[0].assignments[0].title, "Slides", "{day}");
        assert_eq!(plan.blocks[0].id, offered[0].id, "one block, whichever of its days");
    }
}

#[test]
fn a_block_goes_between_a_time_of_day_and_none_and_back_to_the_time_it_had() {
    let (_directory, lumenna) = open();
    lumenna.add_block(meeting()).unwrap();
    let id = id_of(&lumenna, "Dentist");
    let edit = |edit: BlockEdit| lumenna.edit_block(&id, edit, BlockScope::Series);
    edit(BlockEdit { days: Some(1), ..BlockEdit::default() }).unwrap();
    assert_eq!(lumenna.show_block(&id).unwrap().days, Some(1));
    let refused = edit(BlockEdit { minutes: Some(30), ..BlockEdit::default() }).unwrap_err();
    assert!(refused.message().contains("all day"), "{}", refused.message());
    edit(BlockEdit { days: Some(0), ..BlockEdit::default() }).unwrap();
    let refused = edit(BlockEdit { days: Some(2), minutes: Some(30), ..BlockEdit::default() }).unwrap_err();
    assert!(refused.message().contains("all day"), "both at once: {}", refused.message());
    let back = lumenna.plan(Some("2026-05-06".to_owned())).unwrap().blocks.remove(0);
    assert_eq!((back.start.as_deref(), back.duration_mins, back.travel_mins), (Some("15:00"), 60, Some(25)));
    edit(BlockEdit { days: Some(2), ..BlockEdit::default() }).unwrap();
    edit(BlockEdit { at: Some("9am".to_owned()), ..BlockEdit::default() }).unwrap();
    assert_eq!(lumenna.show_block(&id).unwrap().days, None, "given a time, it has one");
}

#[test]
fn one_day_may_be_elsewhere_and_nowhere_and_the_rest_stay() {
    let (_directory, lumenna) = open();
    lumenna.add_block(NewBlock { repeat: Some("every day".to_owned()), ..meeting() }).unwrap();
    let id = id_of(&lumenna, "Dentist");
    let on = |date: &str| BlockScope::Occurrence { date: date.to_owned() };
    let edit = BlockEdit { location: Some("Annex".to_owned()), travel_minutes: Some(0), link: Some("none".to_owned()), ..BlockEdit::default() };
    lumenna.edit_block(&id, edit, on("2026-05-07")).unwrap();
    lumenna.edit_block(&id, BlockEdit { location: Some(String::new()), ..BlockEdit::default() }, on("2026-05-08")).unwrap();
    let shown = |date: &str| {
        let block = lumenna.plan(Some(date.to_owned())).unwrap().blocks.remove(0);
        (block.location, block.travel_mins, block.link.is_some())
    };
    assert_eq!(shown("2026-05-06"), (Some("Smith Hall".to_owned()), Some(25), true));
    assert_eq!(shown("2026-05-07"), (Some("Annex".to_owned()), None, false));
    assert_eq!(shown("2026-05-08"), (None, Some(25), true));
    // A later change to that day keeps what it had.
    lumenna.edit_block(&id, BlockEdit { title: Some("Check-up".to_owned()), ..BlockEdit::default() }, on("2026-05-07")).unwrap();
    assert_eq!(shown("2026-05-07").0.as_deref(), Some("Annex"));
    let refused = lumenna.edit_block(&id, BlockEdit { days: Some(2), ..BlockEdit::default() }, on("2026-05-07")).unwrap_err();
    assert!(refused.message().contains("every occurrence"));
}

#[test]
fn what_is_no_link_or_too_long_is_refused() {
    let (_directory, lumenna) = open();
    let refused = |block: NewBlock| lumenna.add_block(block).unwrap_err().message().to_owned();
    assert!(refused(NewBlock { link: Some("file:///etc/passwd".to_owned()), ..meeting() }).contains("web address"));
    assert!(refused(NewBlock { travel_minutes: Some(1441), ..meeting() }).contains("more than a day"));
    assert!(refused(all_day("Sabbatical", 367, "today")).contains("366 days"));
    assert!(lumenna.list_blocks().unwrap().rows.is_empty(), "nothing half made");
}

#[test]
fn a_block_offers_its_meeting_and_its_place_only_where_it_has_them() {
    let (_directory, lumenna) = open();
    lumenna.add_block(meeting()).unwrap();
    lumenna.add_block(NewBlock { title: "Call".to_owned(), link: Some("tel:+15551234567".to_owned()), location: None, ..meeting() }).unwrap();
    lumenna.add_block(NewBlock { title: "Lunch".to_owned(), link: None, location: None, ..meeting() }).unwrap();
    let opens = |title: &str| {
        let actions = lumenna.actions_of(Subject::Series, &id_of(&lumenna, title)).unwrap();
        let opening = actions.into_iter().filter(|a| matches!(a.kind, ActionKind::Join | ActionKind::OpenPlace));
        opening.map(|a| format!("{}: {}", a.title, a.other.unwrap_or_default())).collect::<Vec<_>>()
    };
    assert_eq!(opens("Dentist"), ["Join Meeting: https://meet.example.com/abc", "Open in Maps: Smith Hall"]);
    assert_eq!(opens("Call"), ["Call to Join: tel:+15551234567"]);
    assert!(opens("Lunch").is_empty());
}

#[test]
fn a_block_with_no_time_of_day_never_ends_early_or_runs_longer() {
    let (_directory, lumenna) = open();
    let today = ZonedDateTime::now().date().to_string();
    lumenna.add_block(all_day("Holiday", 1, &today)).unwrap();
    let id = lumenna.plan(None).unwrap().blocks.remove(0).id;
    assert!(lumenna.end_block_now(&id).unwrap_err().message().contains("no time of day"));
    assert!(lumenna.extend_block(&id, 15).unwrap_err().message().contains("no time of day"));
}

#[test]
fn a_low_day_with_only_blocks_of_no_time_of_day_offers_to_be_lightened_while_something_is_in_them() {
    let (_directory, lumenna) = open();
    let today = ZonedDateTime::now().date().to_string();
    lumenna.add_block(all_day("Tax day", 1, &today)).unwrap();
    let offered = || lumenna.plan(None).unwrap().actions.iter().any(|action| action.kind == ActionKind::Replan);
    lumenna.check_in_energy("low", None).unwrap();
    assert!(!offered(), "nothing is in it");
    let forms = lumenna.add_task("Forms").unwrap().affected.tasks[0].clone();
    lumenna.assign(&forms, &id_of(&lumenna, "Tax day"), Some(today), Some(30)).unwrap();
    assert!(offered());
    lumenna.check_in_energy("medium", None).unwrap();
    assert!(!offered(), "only a low day is lightened");
}

#[test]
fn what_to_work_on_in_free_time_starts_with_what_today_was_given_and_stops_when_it_is_time_to_leave() {
    let (_directory, lumenna) = open();
    lumenna.add_block(all_day("Tax day", 1, "2026-05-06")).unwrap();
    lumenna.add_block(meeting()).unwrap();
    let forms = lumenna.add_task("Forms").unwrap().affected.tasks[0].clone();
    lumenna.add_task("Email p1").unwrap();
    lumenna.assign(&forms, &id_of(&lumenna, "Tax day"), Some("2026-05-06".to_owned()), Some(30)).unwrap();
    let at = |time: &str| lumenna.what_should_i_work_on(Some(format!("2026-05-06T{time}"))).unwrap();
    let titles: Vec<String> = at("13:00").choices.into_iter().map(|c| c.title).collect();
    assert_eq!(titles, ["Forms", "Email"], "its sitting first, and offered once");
    let leaving = at("14:40");
    assert!(leaving.choices.is_empty());
    assert_eq!(leaving.announcement, "Time to leave for Dentist, which starts in 20 minutes.");
}

#[test]
fn a_block_it_takes_time_to_get_to_says_when_to_leave_and_where() {
    let (_directory, lumenna) = open();
    let start = ZonedDateTime::now().checked_add(SignedDuration::from_mins(90)).unwrap();
    let at = format!("{:02}:{:02}", start.hour(), start.minute());
    lumenna.add_block(NewBlock { at, date: Some(start.date().to_string()), minutes: 10, ..meeting() }).unwrap();
    let until = Timestamp::now().checked_add(SignedDuration::from_hours(3)).unwrap().to_string();
    let due: Vec<String> = lumenna.upcoming_reminders(until).unwrap().due.into_iter().map(|due| due.text).collect();
    assert!(due.contains(&"Time to leave for Dentist. It starts in 25 minutes, at Smith Hall".to_owned()), "{due:?}");
}

#[test]
fn a_block_line_makes_a_block_of_days() {
    let (_directory, lumenna) = open();
    lumenna.add_task("block Conference for 3 days 2026-05-05").unwrap();
    let shown = lumenna.show_block(&id_of(&lumenna, "Conference")).unwrap();
    assert_eq!((shown.days, shown.start_date.as_str()), (Some(3), "2026-05-05"));
}

/// What the shared file says of each `line`'s name, its folding undone.
fn said_in(file: &str, name: &str) -> Vec<String> {
    let whole = file.replace("\r\n ", "");
    whole.lines().filter(|line| line.starts_with(name)).map(str::to_owned).collect()
}

#[test]
fn an_event_shared_says_when_and_where_in_a_time_zone_and_keeps_what_is_only_the_persons() {
    let (_directory, lumenna) = open();
    lumenna.add_block(NewBlock { notes: Some("ask about the bill".to_owned()), ..meeting() }).unwrap();
    let id = id_of(&lumenna, "Dentist").split('@').next().unwrap().to_owned();
    let shared = lumenna.share_block(&id, false, None, false).unwrap();
    assert_eq!((shared.name.as_str(), shared.announcement.as_str()), ("Dentist.ics", "Made a calendar file of Dentist"));
    let file = shared.content.unwrap();
    let zone = jiff::tz::TimeZone::system().iana_name().map(str::to_owned);
    let start = zone.as_ref().map_or("DTSTART:20260506T150000".to_owned(), |zone| format!("DTSTART;TZID={zone}:20260506T150000"));
    assert_eq!(said_in(&file, "DTSTART").last(), Some(&start), "{file}");
    assert_eq!(said_in(&file, "UID"), [format!("UID:{id}@lumenna")], "the same each time, so a change updates it");
    assert_eq!(said_in(&file, "SEQUENCE").len(), 1);
    assert_eq!(said_in(&file, "LOCATION"), ["LOCATION:Smith Hall"]);
    assert!(!file.contains("the bill") && !file.contains("TRAVEL"), "{file}");
    assert!(lumenna.share_block(&id, true, None, false).unwrap().content.unwrap().contains("DESCRIPTION:ask about the bill"));
}

#[test]
fn one_day_of_a_repeating_event_is_shared_as_that_day_has_it() {
    let (directory, lumenna) = open();
    lumenna.add_block(NewBlock { repeat: Some("every wednesday".to_owned()), ..meeting() }).unwrap();
    let id = id_of(&lumenna, "Dentist").split('@').next().unwrap().to_owned();
    let later = BlockEdit { at: Some("16:00".to_owned()), ..BlockEdit::default() };
    lumenna.edit_block(&id, later, BlockScope::Occurrence { date: "2026-05-13".to_owned() }).unwrap();
    lumenna.cancel_occurrence(&id, "2026-05-20").unwrap();

    let day = lumenna.share_block(&format!("{id}@2026-05-13"), false, None, false).unwrap().content.unwrap();
    assert!(said_in(&day, "DTSTART").last().unwrap().ends_with("20260513T160000"), "{day}");
    assert!(said_in(&day, "UID")[0].starts_with("UID:20260513-"), "an event of its own");
    assert_eq!(said_in(&day, "BEGIN:VEVENT").len(), 1);
    assert!(lumenna.share_block(&format!("{id}@2026-05-20"), false, None, false).is_err(), "cancelled");
    assert!(lumenna.share_block(&format!("{id}@2026-05-14"), false, None, false).is_err(), "a day it is not on");

    let whole = lumenna.share_block(&id, false, None, false).unwrap().content.unwrap();
    assert_eq!((said_in(&whole, "RECURRENCE-ID").len(), said_in(&whole, "EXDATE").len()), (1, 1));

    let outside = tempfile::tempdir().unwrap();
    let path = Some(outside.path().join("Dentist.ics").display().to_string());
    assert!(lumenna.share_block(&id, false, Some(directory.path().join("Dentist.ics").display().to_string()), false).is_err());
    lumenna.share_block(&id, false, path.clone(), false).unwrap();
    assert!(lumenna.share_block(&id, false, path.clone(), false).is_err(), "never over a file unasked");
    lumenna.share_block(&id, false, path, true).unwrap();
}
