//! A block begun yesterday and still under way: lengthened, ended, and ended with the day. Its own
//! binary, since these operations take the clock as it is, and this one sets its zone so that the
//! clock reads midday: a block is at most a day long, so in the last minutes of one none that
//! began the day before is still under way with room to be lengthened.

#[path = "shared/midday.rs"]
mod midday;

use lumenna_host::{Lumenna, NewBlock};

fn open() -> (tempfile::TempDir, Lumenna) {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
    (directory, std::sync::Arc::try_unwrap(lumenna).ok().unwrap())
}

/// A block every day from late in it through the next: yesterday's is under way at midday.
fn since_yesterday() -> NewBlock {
    NewBlock {
        at: "23:59".to_owned(),
        minutes: 1430,
        date: Some("yesterday".to_owned()),
        repeat: Some("every day".to_owned()),
        title: "Late shift".to_owned(),
        kind: "work".to_owned(),
        ..NewBlock::default()
    }
}

#[test]
fn a_block_begun_yesterday_is_lengthened_and_ended_from_today_and_ended_with_the_day() {
    // SAFETY: the binary's only test, setting the zone before anything reads it or the clock.
    unsafe { std::env::set_var("TZ", midday::zone()) };
    lengthened_and_ended_from_today();
    ended_with_the_day_which_clears_tonights();
}

fn lengthened_and_ended_from_today() {
    let (_directory, lumenna) = open();
    lumenna.add_block(since_yesterday()).unwrap();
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

fn ended_with_the_day_which_clears_tonights() {
    let (_directory, lumenna) = open();
    lumenna.add_block(since_yesterday()).unwrap();
    assert_eq!(lumenna.end_day(true).unwrap().announcement, "Ended Late shift and cleared 1 block");
    let today = lumenna.plan(None).unwrap();
    assert!(today.blocks.is_empty(), "{today:?}");
    assert_eq!(today.cancelled.len(), 1);
}
