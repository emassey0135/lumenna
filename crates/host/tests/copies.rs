//! Duplicating a task, a project and a block: what is said, what is in hand, and one undo.

use lumenna_host::{Action, ActionKind, Answer, Lumenna, NewBlock, Subject};

fn open() -> (tempfile::TempDir, std::sync::Arc<Lumenna>) {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
    (directory, lumenna)
}

fn duplicate(actions: &[Action]) -> Action {
    actions.iter().find(|a| a.kind == ActionKind::Duplicate).expect("Duplicate is offered").clone()
}

#[test]
fn a_task_duplicated_with_its_subtasks_is_said_with_how_many_and_undone_as_one() {
    let (_directory, lumenna) = open();
    let trip = lumenna.add_task("Pack for a trip tomorrow").unwrap().task.unwrap().id;
    for title in ["Coat", "Socks"] {
        let id = lumenna.add_task(title).unwrap().task.unwrap().id;
        lumenna.move_task(&id, lumenna_host::MoveTarget::Parent { id: trip.clone() }).unwrap();
        lumenna.complete_task(&id).unwrap();
    }
    let action = duplicate(&lumenna.show_task(&trip).unwrap().task.actions);
    let change = lumenna.act(action, Answer::Yes).unwrap();
    assert_eq!(change.announcement, "Duplicated Pack for a trip with 2 subtasks");
    let copy = change.task.expect("the copy is what is worked on next");
    assert_ne!(copy.id, trip);
    assert_eq!(copy.title, "Pack for a trip");
    let titles = || lumenna.list_tasks("").unwrap().rows.into_iter().map(|r| r.title).collect::<Vec<_>>();
    assert_eq!(titles(), ["Pack for a trip", "Pack for a trip", "Coat", "Socks"], "right after it, its subtasks to do");
    lumenna.undo().unwrap();
    assert_eq!(titles(), ["Pack for a trip"]);
}

#[test]
fn a_project_duplicated_is_another_of_its_name_and_the_inbox_is_not() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Trip", None).unwrap();
    lumenna.add_section("Trip", "Before").unwrap();
    lumenna.add_task("Book it #Trip /Before").unwrap();
    let change = lumenna.duplicate_project("Trip").unwrap();
    assert_eq!(change.announcement, "Duplicated project Trip with 1 task");
    let projects: Vec<String> = lumenna.list_projects().unwrap().rows.into_iter().map(|r| r.title).collect();
    assert_eq!(projects, ["Inbox", "Trip", "Trip"]);
    let inbox = lumenna.actions_of(Subject::Project, "Inbox").unwrap();
    assert!(!inbox.iter().any(|a| a.kind == ActionKind::Duplicate));
    assert!(lumenna.duplicate_project("Inbox").unwrap_err().message().contains("one Inbox"));
}

#[test]
fn a_day_a_block_that_happens_once_is_not_on_is_refused() {
    let (_directory, lumenna) = open();
    let new = NewBlock { title: "Call".to_owned(), at: "9am".to_owned(), minutes: 60, kind: "work".to_owned(), date: Some("tomorrow".to_owned()), ..NewBlock::default() };
    let block = lumenna.add_block(new).unwrap().affected.blocks[0].clone();
    assert!(lumenna.duplicate_block(&block, Some("in 3 days".to_owned())).is_err());
    assert!(lumenna.save_template(Subject::Block, &block, Some("in 3 days".to_owned()), None, false).is_err());
    lumenna.duplicate_block(&block, Some("tomorrow".to_owned())).unwrap();
}

#[test]
fn a_blocks_day_duplicated_happens_once_and_its_series_duplicated_repeats() {
    let (_directory, lumenna) = open();
    let block = lumenna
        .add_block(NewBlock {
            title: "Deep work".to_owned(),
            at: "9am".to_owned(),
            minutes: 60,
            kind: "work".to_owned(),
            date: Some("tomorrow".to_owned()),
            repeat: Some("every day".to_owned()),
            ..NewBlock::default()
        })
        .unwrap()
        .affected
        .blocks[0]
        .clone();
    let day = lumenna.plan(Some("tomorrow".to_owned())).unwrap().blocks[0].clone();
    let change = lumenna.act(duplicate(&day.actions), Answer::Yes).unwrap();
    assert_eq!(change.announcement, "Duplicated block Deep work");
    let tomorrow = lumenna.plan(Some("tomorrow".to_owned())).unwrap().blocks;
    assert_eq!(tomorrow.iter().map(|b| (b.start.as_deref(), b.repeats)).collect::<Vec<_>>(), [(Some("09:00"), true), (Some("10:00"), false)]);
    lumenna.undo().unwrap();

    lumenna.act(duplicate(&lumenna.actions_of(Subject::Series, &block).unwrap()), Answer::Yes).unwrap();
    let after = lumenna.plan(Some("in 3 days".to_owned())).unwrap().blocks;
    assert_eq!(after.iter().map(|b| (b.start.as_deref(), b.repeats)).collect::<Vec<_>>(), [(Some("09:00"), true), (Some("10:00"), true)]);
}
