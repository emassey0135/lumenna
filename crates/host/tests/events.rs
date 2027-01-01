//! Calendar files taken in: an invitation, one event another person shared, a whole calendar.

use lumenna_host::types::Opened;
use lumenna_host::{ExportFormat, Imported, Lumenna, Question};
use lumenna_records::proposals::TimeStyle;

fn open() -> (tempfile::TempDir, std::sync::Arc<Lumenna>) {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().join("profile").to_str().unwrap()).unwrap();
    (directory, lumenna)
}

fn file(lines: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Somebody//EN\r\nMETHOD:REQUEST\r\n{lines}\r\nEND:VCALENDAR\r\n")
}

fn event(uid: &str, title: &str, lines: &str) -> String {
    format!("BEGIN:VEVENT\r\nUID:{uid}\r\nSUMMARY:{title}\r\n{lines}\r\nEND:VEVENT")
}

fn take(lumenna: &Lumenna, text: &str) -> (String, Vec<String>) {
    match lumenna.import_bytes("invite.ics", text.as_bytes(), &[]).unwrap() {
        Imported::Export { done } => (done.announcement, done.notices),
        other => panic!("{other:?}"),
    }
}

fn asked(lumenna: &Lumenna, text: &str) -> (String, String) {
    match lumenna.open_file("invite.ics", text.as_bytes(), TimeStyle::TwelveHour).unwrap() {
        Opened::Asks(Question::Confirm { title, message, .. }) => (title, message),
        other => panic!("{other:?}"),
    }
}

/// Each block's title, when it is, and what else its row says.
fn blocks(lumenna: &Lumenna) -> Vec<String> {
    let rows = lumenna.list_blocks().unwrap().rows;
    rows.into_iter().map(|row| format!("{} {} {}, {}", row.title, row.due.unwrap_or_default(), row.due_time.unwrap_or_default(), row.value.unwrap_or_default())).collect()
}

const AT_NINE: &str = "DTSTART:20990108T090000\r\nDTEND:20990108T100000\r\nLOCATION:Room 4";

#[test]
fn an_invitation_is_read_back_then_made_a_block_that_one_undo_takes_away_and_the_file_makes_again() {
    let (_directory, lumenna) = open();
    let invite = file(&event("a@b", "Review", AT_NINE));
    assert_eq!(asked(&lumenna, &invite), ("Add Review?".to_owned(), "On Thursday 8 January 2099 at 9:00 AM, 1 hour, at Room 4".to_owned()));
    assert_eq!(blocks(&lumenna), Vec::<String>::new(), "nothing is written by asking");
    assert_eq!(take(&lumenna, &invite), ("Added block Review".to_owned(), vec![]));
    let there = ["Review on Thursday 8 January 2099 09:00, 1 hour, at Room 4"];
    assert_eq!(blocks(&lumenna), there);
    lumenna.undo().unwrap();
    assert_eq!(blocks(&lumenna), Vec::<String>::new());
    take(&lumenna, &invite);
    assert_eq!(blocks(&lumenna), there);
}

#[test]
fn an_invitation_sent_again_changes_what_it_changed_and_leaves_what_the_person_did() {
    let (_directory, lumenna) = open();
    take(&lumenna, &file(&event("a@b", "Review", AT_NINE)));
    let id = lumenna.list_blocks().unwrap().rows[0].id.split('@').next().unwrap().to_owned();
    let mine = lumenna_host::BlockEdit { title: Some("Budget review".to_owned()), ..Default::default() };
    lumenna.edit_block(&id, mine, lumenna_host::BlockScope::Series).unwrap();
    let later = file(&event("a@b", "Review", "DTSTART:20990108T110000\r\nDTEND:20990108T120000\r\nLOCATION:Room 4"));
    let (title, message) = asked(&lumenna, &later);
    assert_eq!(title, "Update Budget review?");
    assert!(message.contains("11:00 AM"), "{message}");
    assert_eq!(take(&lumenna, &later).0, "Updated block Budget review");
    assert_eq!(blocks(&lumenna), ["Budget review on Thursday 8 January 2099 11:00, 1 hour, at Room 4"]);
    assert_eq!(take(&lumenna, &later).0, "invite.ics holds nothing new");
    assert!(matches!(lumenna.open_file("invite.ics", later.as_bytes(), TimeStyle::TwelveHour).unwrap(), Opened::Nothing(said) if said == "invite.ics holds nothing new"));
}

#[test]
fn notes_added_to_an_invitation_stay_when_it_is_sent_again_with_others_and_one_undo_takes_those_back() {
    let (_directory, lumenna) = open();
    let sent = |notes: &str| file(&event("a@b", "Review", &format!("{AT_NINE}\r\nDESCRIPTION:{notes}")));
    take(&lumenna, &sent("Bring the plan."));
    let id = lumenna.list_blocks().unwrap().rows[0].id.split('@').next().unwrap().to_owned();
    let mine = lumenna_host::BlockEdit { notes: Some("Bring the plan. Ask about May.".to_owned()), ..Default::default() };
    lumenna.edit_block(&id, mine, lumenna_host::BlockScope::Series).unwrap();
    let notes = || lumenna.show_block(&id).unwrap().notes;
    assert_eq!(asked(&lumenna, &sent("Bring the new plan.")).0, "Update Review?");
    take(&lumenna, &sent("Bring the new plan."));
    assert_eq!(notes(), "Bring the new plan. Ask about May.");
    lumenna.undo().unwrap();
    assert_eq!(notes(), "Bring the plan. Ask about May.");
}

#[test]
fn an_event_called_off_goes_to_the_trash_and_comes_back_if_it_is_on_again() {
    let (_directory, lumenna) = open();
    let on = file(&event("a@b", "Review", AT_NINE));
    let off = on.replace("METHOD:REQUEST", "METHOD:CANCEL");
    assert_eq!(take(&lumenna, &off).1, ["1 event that has been called off is not here"]);
    take(&lumenna, &on);
    assert_eq!(asked(&lumenna, &off).0, "Delete Review?");
    assert_eq!(take(&lumenna, &off).0, "Deleted block Review");
    assert_eq!(blocks(&lumenna), Vec::<String>::new());
    take(&lumenna, &on);
    assert_eq!(blocks(&lumenna).len(), 1);
}

#[test]
fn one_the_person_deleted_stays_deleted_and_is_said() {
    let (_directory, lumenna) = open();
    let invite = file(&event("a@b", "Review", AT_NINE));
    take(&lumenna, &invite);
    let id = lumenna.list_blocks().unwrap().rows[0].id.split('@').next().unwrap().to_owned();
    lumenna.delete_block(&id).unwrap();
    assert_eq!(take(&lumenna, &invite), ("invite.ics holds nothing new".to_owned(), vec!["1 event is in the trash here, and stays there".to_owned()]));
}

#[test]
fn a_day_of_a_repeating_event_sent_by_itself_changes_that_day_alone() {
    let (_directory, lumenna) = open();
    let weekly = "DTSTART;TZID=America/New_York:20990105T090000\r\nDURATION:PT30M\r\nRRULE:FREQ=WEEKLY;BYDAY=MO";
    take(&lumenna, &file(&event("a@b", "Review", weekly)));
    let day = "RECURRENCE-ID;TZID=America/New_York:20990112T090000\r\nDTSTART;TZID=America/New_York:20990112T140000\r\nDURATION:PT30M";
    assert_eq!(take(&lumenna, &file(&event("a@b", "Review", day))).0, "Updated block Review");
    assert_eq!(blocks(&lumenna).len(), 1);
    let ics = lumenna.export(ExportFormat::Ics, None, false).unwrap().content.unwrap();
    assert!(ics.contains("RECURRENCE-ID;TZID=America/New_York:20990112T090000\r\nDTSTART;TZID=America/New_York:20990112T140000"), "{ics}");

    let moved = "RECURRENCE-ID;TZID=America/New_York:20990119T090000\r\nDTSTART;TZID=America/New_York:20990120T090000\r\nDURATION:PT30M";
    let (said, _) = take(&lumenna, &file(&event("a@b", "Review", moved)));
    assert_eq!(said, "Imported invite.ics: 1 new, 1 updated");
    let ics = lumenna.export(ExportFormat::Ics, None, false).unwrap().content.unwrap();
    assert!(ics.contains("EXDATE;TZID=America/New_York:20990119T090000"), "{ics}");
}

const WEEKLY: &str = "DTSTART:20990105T090000\r\nDURATION:PT30M\r\nRRULE:FREQ=WEEKLY;BYDAY=MO";

#[test]
fn a_day_sent_by_itself_is_read_back_as_that_day_will_be() {
    let (_directory, lumenna) = open();
    take(&lumenna, &file(&event("a@b", "Review", WEEKLY)));
    let later = file(&event("a@b", "Review", "RECURRENCE-ID:20990112T090000\r\nDTSTART:20990112T140000\r\nDURATION:PT30M"));
    let (title, message) = asked(&lumenna, &later);
    assert_eq!(title, "Update Review?");
    assert_eq!(message, "It is here already. That day alone: On Monday 12 January 2099 at 2:00 PM, 30 minutes.");
    let Imported::Export { done } = lumenna.import_bytes("invite.ics", later.as_bytes(), &[]).unwrap() else { panic!() };
    assert!(done.block.unwrap().ends_with("@2099-01-12"), "it is shown on that day");
    let off = file(&event("a@b", "Review", "RECURRENCE-ID:20990119T090000\r\nDTSTART:20990119T090000\r\nSTATUS:CANCELLED"));
    assert_eq!(asked(&lumenna, &off).1, "It is here already. Off that day: On Monday 19 January 2099 at 9:00 AM, 30 minutes.");
    // With its event moved too, the day is said at the time it will have.
    let both = file(&(event("a@b", "Review", &WEEKLY.replace("T09", "T10")) + "\r\n" + &event("a@b", "Review", "RECURRENCE-ID:20990126T100000\r\nDTSTART:20990126T100000\r\nDURATION:PT1H")));
    let message = asked(&lumenna, &both).1;
    assert!(message.contains("That day alone: On Monday 26 January 2099 at 10:00 AM, 1 hour"), "{message}");
}

#[test]
fn a_day_moved_to_another_day_goes_when_its_event_or_that_day_is_called_off() {
    let moved = file(&event("a@b", "Review", "RECURRENCE-ID:20990119T090000\r\nDTSTART:20990120T090000\r\nDURATION:PT30M"));
    let whole = file(&event("a@b", "Review", WEEKLY));
    let off = whole.replace("METHOD:REQUEST", "METHOD:CANCEL");
    let day_off = moved.replace("METHOD:REQUEST", "METHOD:CANCEL");
    let day_back = moved.replace("DTSTART:20990120", "DTSTART:20990119");
    for (then, left) in [(&off, 0), (&day_off, 1), (&day_back, 1), (&whole, 1)] {
        let (_directory, lumenna) = open();
        take(&lumenna, &whole);
        take(&lumenna, &moved);
        assert_eq!(blocks(&lumenna).len(), 2);
        take(&lumenna, then);
        assert_eq!(blocks(&lumenna).len(), left, "{then}");
        lumenna.undo().unwrap();
        assert_eq!(blocks(&lumenna).len(), 2, "one undo brings both back");
    }
    // One whose event was never here.
    let (_directory, lumenna) = open();
    take(&lumenna, &moved);
    assert_eq!(take(&lumenna, &day_off).0, "Deleted block Review");
}

#[test]
fn a_file_changes_no_day_of_an_event_a_calendar_keeps() {
    use lumenna_core::external::{Fetched, Source, Told};
    use lumenna_core::model::{BlockKind, BlockSeries, ExternalProvider};
    let (_directory, lumenna) = open();
    let mut weekly = BlockSeries::one_off("Review", BlockKind::Event, jiff::civil::date(2099, 1, 5), jiff::civil::time(9, 0, 0, 0), 30).unwrap();
    (weekly.rrule, weekly.end_date) = (Some("FREQ=WEEKLY".to_owned()), None);
    let source = Source { provider: ExternalProvider::IcsUrl, id: "https://example.com/team.ics".to_owned(), read_only: true };
    let told = Told { external_id: "a@b".to_owned(), record: weekly, says: &["title", "start_time"], days: Default::default() };
    let fetched = Fetched { source, projects: vec![], sections: vec![], tasks: vec![], blocks: vec![told], whole: None };
    lumenna.store().take_in(&fetched, lumenna_core::time::now()).unwrap();
    let off = file(&event("a@b", "Review", "RECURRENCE-ID:20990112T090000\r\nDTSTART:20990112T090000\r\nSTATUS:CANCELLED"));
    let (said, notices) = take(&lumenna, &off);
    assert_eq!((said.as_str(), notices[0].as_str()), ("invite.ics holds nothing new", "1 event comes from a calendar here already, which keeps it as it is"));
}

#[test]
fn a_block_of_the_persons_own_that_comes_back_is_left_as_it_is() {
    let (_directory, lumenna) = open();
    let (_other, there) = open();
    let new = lumenna_host::NewBlock { title: "Planning".to_owned(), kind: "event".to_owned(), date: Some("2099-01-08".to_owned()), at: "9:00".to_owned(), minutes: 45, ..Default::default() };
    lumenna.add_block(new).unwrap();
    let ics = lumenna.export(ExportFormat::Ics, None, false).unwrap().content.unwrap();
    assert_eq!(take(&lumenna, &ics), ("invite.ics holds nothing to import".to_owned(), vec!["Planning is a block of your own, and is as it was".to_owned()]));
    take(&there, &ics);
    assert_eq!(blocks(&there), blocks(&lumenna));
    // And sent on by them, it is the same event still.
    let theirs = there.export(ExportFormat::Ics, None, false).unwrap().content.unwrap();
    assert!(take(&lumenna, &theirs).1[0].starts_with("Planning is a block of your own"));
}

#[test]
fn what_opening_any_other_file_would_do_is_said_first() {
    let (_directory, lumenna) = open();
    let todo = lumenna.open_file("/tmp/todo.txt", b"(A) Call Sam", TimeStyle::TwelveHour).unwrap();
    assert!(matches!(todo, Opened::Asks(Question::Confirm { title, .. }) if title == "Import todo.txt?"));
    let backup = lumenna.backup_file().unwrap();
    let backup = lumenna.open_file("a.lumbak", &backup.bytes, TimeStyle::TwelveHour).unwrap();
    assert!(matches!(backup, Opened::Asks(Question::Confirm { title, .. }) if title == "Restore a.lumbak?"));
    assert!(lumenna.open_file("photo.png", b"\x89PNG\0\0\0\x0d", TimeStyle::TwelveHour).is_err());
}

#[test]
fn a_day_sent_by_itself_leaves_what_the_person_did_that_day_until_it_says_something_new() {
    let (_directory, lumenna) = open();
    let whole = file(&event("a@b", "Review", WEEKLY));
    take(&lumenna, &whole);
    let day = |hour: u8| file(&event("a@b", "Review", &format!("RECURRENCE-ID:20990112T090000\r\nDTSTART:20990112T{hour}0000\r\nDURATION:PT30M\r\nLOCATION:Room 4")));
    take(&lumenna, &day(14));
    let id = lumenna.list_blocks().unwrap().rows[0].id.split('@').next().unwrap().to_owned();
    let that_day = |lumenna: &Lumenna| {
        let block = lumenna.plan(Some("2099-01-12".to_owned())).unwrap().blocks.remove(0);
        (block.title, block.start.unwrap_or_default())
    };
    let mine = lumenna_host::BlockEdit { title: Some("Budget review".to_owned()), ..Default::default() };
    lumenna.edit_block(&id, mine, lumenna_host::BlockScope::Occurrence { date: "2099-01-12".to_owned() }).unwrap();
    assert_eq!(that_day(&lumenna), ("Budget review".to_owned(), "14:00".to_owned()));
    assert_eq!(take(&lumenna, &day(14)).0, "invite.ics holds nothing new");
    assert_eq!(that_day(&lumenna), ("Budget review".to_owned(), "14:00".to_owned()));
    // The day is as the rest again once the whole event says nothing of it.
    lumenna.undo().unwrap();
    assert_eq!(that_day(&lumenna).0, "Review");
    take(&lumenna, &whole);
    assert_eq!(that_day(&lumenna), ("Review".to_owned(), "09:00".to_owned()));
}
