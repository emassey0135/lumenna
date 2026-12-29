//! Replanning the rest of today: said in full before anything changes, then applied as
//! accepted, and refused if the day has moved since.

use lumenna_host::{Lumenna, NewBlock, ReplanPins, TimeStyle};

const NOW: &str = "2026-05-06T10:40";

fn open() -> (tempfile::TempDir, Lumenna) {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
    (directory, std::sync::Arc::try_unwrap(lumenna).ok().unwrap())
}

fn block(lumenna: &Lumenna, title: &str, kind: &str, at: &str, minutes: u32) {
    lumenna
        .add_block(NewBlock {
            title: title.to_owned(),
            at: at.to_owned(),
            minutes,
            date: Some("2026-05-06".to_owned()),
            kind: kind.to_owned(),
            ..NewBlock::default()
        })
        .unwrap();
}

#[test]
fn a_replan_says_every_change_in_the_clock_asked_for_and_changes_nothing_by_itself() {
    let (_directory, lumenna) = open();
    block(&lumenna, "Deep work", "work", "09:00", 120);
    block(&lumenna, "Lunch", "break", "10:30", 30);
    let proposal = lumenna.replan(TimeStyle::TwelveHour, ReplanPins::default(), Some(NOW.to_owned())).unwrap();
    assert_eq!(proposal.announcement, "Lunch moves from 10:30 AM to 11:00 AM.");
    let again = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), Some(NOW.to_owned())).unwrap();
    assert_eq!(again.announcement, "Lunch moves from 10:30 to 11:00.", "nothing was applied in between");
}

#[test]
fn an_accepted_replan_is_applied_once_and_a_stale_one_is_refused() {
    let (_directory, lumenna) = open();
    block(&lumenna, "Deep work", "work", "09:00", 120);
    block(&lumenna, "Lunch", "break", "10:30", 30);
    let proposal = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), Some(NOW.to_owned())).unwrap();
    let applied = lumenna.apply_replan(proposal.clone(), proposal.changes.clone(), Some(NOW.to_owned())).unwrap();
    assert!(applied.announcement.starts_with("Replanned"), "{}", applied.announcement);
    assert!(applied.next.changes.is_empty(), "taken whole, nothing is left to change");
    let after = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), Some(NOW.to_owned())).unwrap();
    assert!(after.changes.is_empty(), "{}", after.announcement);
    assert!(
        lumenna.apply_replan(proposal.clone(), proposal.changes, Some(NOW.to_owned())).is_err(),
        "Lunch no longer starts at 10:30"
    );
    lumenna.undo().unwrap();
    let undone = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), Some(NOW.to_owned())).unwrap();
    assert_eq!(undone.changes.len(), 1, "one undo takes the whole replan back");
}

#[test]
fn a_block_anchored_since_a_replan_was_proposed_is_not_moved_by_it() {
    let (_directory, lumenna) = open();
    block(&lumenna, "Deep work", "work", "09:00", 120);
    block(&lumenna, "Lunch", "break", "10:30", 30);
    let proposal = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), Some(NOW.to_owned())).unwrap();
    let lunch = proposal.changes[0].target.clone();
    let anchor = lumenna_host::BlockEdit { anchored: Some(true), ..Default::default() };
    lumenna.edit_block(&lunch, anchor, lumenna_host::BlockScope::Series).unwrap();
    let refused = lumenna.apply_replan(proposal.clone(), proposal.changes, Some(NOW.to_owned())).unwrap_err();
    assert!(refused.message().contains("changed since"), "{}", refused.message());
}

#[test]
fn a_skipped_block_is_said_and_frees_its_time() {
    let (_directory, lumenna) = open();
    block(&lumenna, "Deep work", "work", "09:00", 120);
    block(&lumenna, "Lunch", "break", "10:30", 30);
    let lunch = lumenna.list_blocks().unwrap().rows.iter().find(|r| r.title == "Lunch").unwrap().id.clone();
    let lunch = lunch.split('@').next().unwrap().to_owned();
    let proposal = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins { skip: vec![lunch], ..ReplanPins::default() }, Some(NOW.to_owned())).unwrap();
    assert_eq!(proposal.announcement, "Lunch is skipped today.");
    lumenna.apply_replan(proposal.clone(), proposal.changes, Some(NOW.to_owned())).unwrap();
    let plan = lumenna.plan(Some("2026-05-06".to_owned())).unwrap();
    assert!(!plan.blocks.iter().any(|b| b.title == "Lunch"), "{:?}", plan.blocks.iter().map(|b| &b.title).collect::<Vec<_>>());
}

#[test]
fn work_that_no_longer_fits_leaves_its_block_before_any_block_moves() {
    let (_directory, lumenna) = open();
    block(&lumenna, "Deep work", "work", "09:00", 60);
    let deep = lumenna.list_blocks().unwrap().rows[0].id.clone();
    for (title, minutes) in [("Essay", 40), ("Email", 30)] {
        let task = lumenna.add_task(title).unwrap().task.unwrap().id;
        lumenna.assign(&task, &deep, Some("2026-05-06".to_owned()), Some(minutes)).unwrap();
    }
    let proposal = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), Some("2026-05-06T09:20".to_owned())).unwrap();
    // The day is long past, so no block of its week is still to come to take it.
    assert_eq!(
        proposal.announcement,
        "Email does not fit in Deep work and goes back to the list, since no block this week takes it."
    );
    lumenna.apply_replan(proposal.clone(), proposal.changes, Some("2026-05-06T09:20".to_owned())).unwrap();
    let plan = lumenna.plan(Some("2026-05-06".to_owned())).unwrap();
    let left: Vec<_> = plan.blocks[0].assignments.iter().map(|a| a.title.clone()).collect();
    assert_eq!(left, ["Essay"]);
}

#[test]
fn a_change_taken_alone_is_made_and_the_rest_of_the_day_is_proposed_again_around_what_was_turned_down() {
    let (_directory, lumenna) = open();
    block(&lumenna, "Deep work", "work", "09:00", 120);
    block(&lumenna, "Lunch", "break", "10:30", 30);
    block(&lumenna, "Review", "work", "11:00", 60);
    let proposal = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), Some(NOW.to_owned())).unwrap();
    assert_eq!(proposal.announcement, "Lunch moves from 10:30 to 11:00; Review moves from 11:00 to 11:30 and shortens from 1 hour to 30 minutes.");
    // Only Review's change is taken: Lunch, turned down, is kept where it is, so the next
    // proposal says what that leaves, rather than the day being left half-moved in silence.
    let review = proposal.changes[1].clone();
    let done = lumenna.apply_replan(proposal, vec![review], Some(NOW.to_owned())).unwrap();
    assert_eq!(done.next.pins.keep.len(), 1);
    assert_eq!(
        done.announcement,
        "Replanned: Review moves from 11:00 to 11:30 and shortens from 1 hour to 30 minutes. \
         What is under way runs into Lunch at 10:30: stop now to make it, or miss it."
    );
}

#[test]
fn other_options_shorten_or_skip_a_block_and_say_what_that_costs_and_saves() {
    let (_directory, lumenna) = open();
    block(&lumenna, "Deep work", "work", "09:00", 120);
    block(&lumenna, "Lunch", "break", "10:30", 30);
    block(&lumenna, "Review", "work", "11:00", 60);
    let proposal = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), Some(NOW.to_owned())).unwrap();
    let said: Vec<_> = proposal.alternatives.iter().map(|a| a.sentence.as_str()).collect();
    assert_eq!(
        said,
        [
            // The minimum binds the proposal, never an option, which says the price instead;
            // shortening costs less than skipping, so it comes first.
            "Let Lunch shorten from 30 minutes to 15 minutes: 15 minutes less break. \
             Then Review moves from 11:00 to 11:15 and shortens from 1 hour to 45 minutes.",
            "Skip Lunch today, your only break left today. Then nothing else needs to change.",
            "Skip Review today. Then Lunch moves from 10:30 to 11:00.",
        ]
    );
    let shortened = lumenna.replan(TimeStyle::TwentyFourHour, proposal.alternatives[0].pins.clone(), Some(NOW.to_owned())).unwrap();
    assert_eq!(
        shortened.announcement,
        "Lunch moves from 10:30 to 11:00 and shortens from 30 minutes to 15 minutes; \
         Review moves from 11:00 to 11:15 and shortens from 1 hour to 45 minutes."
    );
    // Taking one is asking again with its pins: the skip is then a change to make.
    let skipped = lumenna.replan(TimeStyle::TwentyFourHour, proposal.alternatives[1].pins.clone(), Some(NOW.to_owned())).unwrap();
    assert_eq!(skipped.announcement, "Lunch is skipped today.");
    assert!(skipped.alternatives.is_empty(), "nothing does better than nothing moving");
}

#[test]
fn a_work_block_let_below_its_minimum_says_the_minimum_it_goes_under() {
    let (_directory, lumenna) = open();
    // Deep work runs to 11:10; Review, at its 30-minute minimum, no longer fits before Class.
    block(&lumenna, "Deep work", "work", "09:00", 130);
    block(&lumenna, "Review", "work", "11:00", 60);
    block(&lumenna, "Class", "event", "11:30", 60);
    let proposal = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), Some(NOW.to_owned())).unwrap();
    assert_eq!(proposal.announcement, "Review moves from 11:00 to 12:30 and shortens from 1 hour to 30 minutes.");
    assert_eq!(
        proposal.alternatives[0].sentence,
        "Let Review shorten to 20 minutes, under its minimum of 30 minutes. Then nothing else needs to change."
    );
}

#[test]
fn a_sitting_keeps_the_part_its_block_has_room_for_and_the_rest_leaves() {
    let (_directory, lumenna) = open();
    block(&lumenna, "Deep work", "work", "09:00", 60);
    let deep = lumenna.list_blocks().unwrap().rows[0].id.clone();
    for (title, minutes) in [("Essay", 20), ("Draft", 40)] {
        let task = lumenna.add_task(title).unwrap().task.unwrap().id;
        lumenna.assign(&task, &deep, Some("2026-05-06".to_owned()), Some(minutes)).unwrap();
    }
    let at = Some("2026-05-06T09:20".to_owned());
    let proposal = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), at.clone()).unwrap();
    assert_eq!(proposal.announcement, "Draft keeps 20 minutes in Deep work, and the other 20 minutes go back to the list.");
    let done = lumenna.apply_replan(proposal.clone(), proposal.changes, at).unwrap();
    assert!(done.next.changes.is_empty(), "the rest of the day fits now: {}", done.next.announcement);
}

#[test]
fn a_split_taken_alone_is_made_and_the_sitting_turned_down_stays() {
    let (_directory, lumenna) = open();
    block(&lumenna, "Deep work", "work", "00:00", 1440);
    let deep = lumenna.list_blocks().unwrap().rows[0].id.clone();
    for title in ["Essay", "Email"] {
        let task = lumenna.add_task(title).unwrap().task.unwrap().id;
        lumenna.assign(&task, &deep, Some("2026-05-06".to_owned()), Some(1440)).unwrap();
    }
    let proposal = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), Some(NOW.to_owned())).unwrap();
    let second = proposal.changes[1].clone();
    assert_eq!(second.kind, "split", "{}", proposal.announcement);
    let done = lumenna.apply_replan(proposal, vec![second], Some(NOW.to_owned())).unwrap();
    assert!(done.announcement.starts_with("Replanned: Essay keeps"), "{}", done.announcement);
    // The day-long sitting kept still fills the rest of the day, so the next proposal moves Essay.
    assert_eq!(done.next.changes.len(), 1, "{}", done.next.announcement);
}

#[test]
fn a_replan_never_moves_a_sitting_worked_on_since_it_was_proposed_nor_takes_a_change_twice() {
    let (_directory, lumenna) = open();
    block(&lumenna, "Deep work", "work", "09:00", 60);
    let deep = lumenna.list_blocks().unwrap().rows[0].id.clone();
    for (title, minutes) in [("Essay", 40), ("Email", 30)] {
        let task = lumenna.add_task(title).unwrap().task.unwrap().id;
        lumenna.assign(&task, &deep, Some("2026-05-06".to_owned()), Some(minutes)).unwrap();
    }
    let at = || Some("2026-05-06T09:20".to_owned());
    let proposal = lumenna.replan(TimeStyle::TwentyFourHour, ReplanPins::default(), at()).unwrap();
    let email = proposal.changes[0].clone();
    lumenna.stop_timer(&email.target, Some(10)).unwrap();
    let refused = lumenna.apply_replan(proposal.clone(), proposal.changes.clone(), at()).unwrap_err();
    assert_eq!(refused.message(), "the day has changed since this was proposed");
    assert_eq!(lumenna.plan(Some("2026-05-06".to_owned())).unwrap().blocks[0].assignments.len(), 2, "the work logged is there yet");
    lumenna.undo().unwrap();
    let done = lumenna.apply_replan(proposal, vec![email.clone(), email.clone()], at()).unwrap();
    assert_eq!(done.change.announcement, format!("Replanned: {}", email.sentence));
}

#[test]
fn every_replan_change_says_the_same_destination_in_the_same_clock() {
    let study = |lumenna: &Lumenna| {
        lumenna
            .add_block(NewBlock {
                title: "Study".to_owned(),
                at: "14:00".to_owned(),
                minutes: 120,
                date: Some("2026-05-07".to_owned()),
                kind: "work".to_owned(),
                ..NewBlock::default()
            })
            .unwrap();
    };
    let said = |lumenna: &Lumenna, now: &str| {
        [TimeStyle::TwelveHour, TimeStyle::TwentyFourHour]
            .map(|style| lumenna.replan(style, ReplanPins::default(), Some(now.to_owned())).unwrap().announcement)
    };
    let sitting = |lumenna: &Lumenna, title: &str, block: &str, mins: u32| {
        let id = lumenna.add_task(title).unwrap().affected.tasks[0].clone();
        let series = lumenna.list_blocks().unwrap().rows.into_iter().find(|r| r.title == block).unwrap().id;
        lumenna.assign(&id, &series, Some("2026-05-06".to_owned()), Some(mins)).unwrap();
        id
    };

    // The second sitting split, then moved whole.
    for (sittings, words) in [
        ([("Essay", 20), ("Draft", 40)], "Draft keeps 20 minutes in Deep work, and the other 20 minutes move to Study tomorrow at "),
        ([("Essay", 40), ("Email", 30)], "Email does not fit in Deep work and moves to Study tomorrow at "),
    ] {
        let (_directory, lumenna) = open();
        study(&lumenna);
        block(&lumenna, "Deep work", "work", "09:00", 60);
        for (title, minutes) in sittings {
            sitting(&lumenna, title, "Deep work", minutes);
        }
        assert_eq!(said(&lumenna, "2026-05-06T09:20"), ["2:00 PM", "14:00"].map(|at| format!("{words}{at}.")));
    }

    // Lightened, on a low day.
    let (_directory, lumenna) = open();
    study(&lumenna);
    block(&lumenna, "Morning", "work", "12:00", 120);
    lumenna.set_setting("energy-capacity", "2h").unwrap();
    let essay = sitting(&lumenna, "Essay", "Morning", 45);
    lumenna.edit_task(&essay, lumenna_host::TaskEdit { energy: Some("high".to_owned()), ..Default::default() }).unwrap();
    sitting(&lumenna, "Email", "Morning", 45);
    lumenna.check_in_energy("low", Some(NOW.to_owned())).unwrap();
    let [twelve, twenty_four] = said(&lumenna, NOW);
    assert!(twelve.contains("leaves Morning to lighten today") && twelve.contains("and moves to Study tomorrow at 2:00 PM"), "{twelve}");
    assert!(twenty_four.contains("and moves to Study tomorrow at 14:00"), "{twenty_four}");
}
