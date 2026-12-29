//! Templates: saving one, making from it, and naming and deleting them, as a person is told of it.

use lumenna_host::{Action, ActionKind, Answer, Lumenna, NewBlock, Question, Subject};

fn open() -> (tempfile::TempDir, std::sync::Arc<Lumenna>) {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
    (directory, lumenna)
}

fn action(actions: &[Action], kind: ActionKind) -> Action {
    actions.iter().find(|a| a.kind == kind).unwrap_or_else(|| panic!("{kind:?} is offered")).clone()
}

fn text(text: &str) -> Answer {
    Answer::Text { text: text.to_owned() }
}

/// A task with a subtask two days after it, in Work.
fn trip(lumenna: &Lumenna) -> String {
    let trip = lumenna.add_task("Pack for a trip #Work tomorrow").unwrap().task.unwrap().id;
    let coat = lumenna.add_task("Coat in 3 days").unwrap().task.unwrap().id;
    lumenna.move_task(&coat, lumenna_host::MoveTarget::Parent { id: trip.clone() }).unwrap();
    trip
}

fn due(lumenna: &Lumenna, title: &str) -> Vec<String> {
    let mut rows = lumenna.search_tasks(title).unwrap().rows;
    rows.retain(|r| r.title == title);
    rows.into_iter().map(|r| r.due.unwrap_or_default()).collect()
}

#[test]
fn a_task_saved_as_a_template_is_made_again_from_the_day_chosen() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    lumenna.add_project("Home", None).unwrap();
    let task = trip(&lumenna);
    let save = action(&lumenna.show_task(&task).unwrap().task.actions, ActionKind::SaveAsTemplate);
    let Question::Text { initial, .. } = &save.question else { panic!("{:?}", save.question) };
    assert_eq!(initial, "Pack for a trip", "its title filled in");
    let saved = lumenna.act(save, text("Trip")).unwrap();
    assert_eq!(saved.announcement, "Saved Pack for a trip with 1 subtask as the template Trip");
    assert_eq!(saved.affected.templates.len(), 1);

    lumenna.trash_task(&task).unwrap();
    let made = lumenna.new_from_template("trip", Some("in 10 days"), None).unwrap();
    assert!(made.announcement.starts_with("Added Pack for a trip with 1 subtask from the template Trip, starting "), "{}", made.announcement);
    let made = made.task.expect("what was made is worked on next");
    assert_eq!((made.title.as_str(), made.project.as_deref()), ("Pack for a trip", Some("Work")), "where it was saved from");
    let plain = lumenna.add_task("Like it in 12 days").unwrap().task.unwrap().title;
    assert_eq!(due(&lumenna, "Coat"), due(&lumenna, &plain), "as far after it as it was");

    let made = lumenna.new_from_template("Trip", None, Some("Home")).unwrap().task.unwrap();
    assert_eq!((made.project.as_deref(), due(&lumenna, "Pack for a trip").contains(&"due today".to_owned())), (Some("Home"), true));
}

#[test]
fn a_name_in_use_is_replaced_only_when_said() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    let task = trip(&lumenna);
    lumenna.save_template(Subject::Task, &task, None, Some("Trip"), false).unwrap();
    let refused = lumenna.save_template(Subject::Project, "Work", None, Some("trip"), false).unwrap_err();
    assert!(refused.message().contains("a template called Trip already"), "{}", refused.message());

    let save = action(&lumenna.actions_of(Subject::Project, "Work").unwrap(), ActionKind::SaveAsTemplate);
    assert!(lumenna.act(save.clone(), Answer::Yes).is_err(), "a yes to what asks for a name replaces nothing");
    let replace = lumenna_records::templates::replacing(save, "Trip");
    assert!(lumenna.act(replace, Answer::Yes).unwrap().announcement.starts_with("Replaced the template Trip with project Work"));
    let listed = lumenna.list_templates().unwrap();
    assert_eq!(listed.announcement, "1 template");
    assert_eq!((listed.templates[0].name.as_str(), listed.templates[0].kind.as_str(), listed.templates[0].dated), ("Trip", "project", true));
    lumenna.undo().unwrap();
    assert_eq!(lumenna.list_templates().unwrap().templates[0].kind, "task");
}

#[test]
fn a_blocks_day_saved_happens_once_and_its_series_saved_repeats() {
    let (_directory, lumenna) = open();
    let block = lumenna
        .add_block(NewBlock {
            title: "Class".to_owned(),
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
    lumenna.act(action(&day.actions, ActionKind::SaveAsTemplate), text("One class")).unwrap();
    lumenna.act(action(&lumenna.actions_of(Subject::Series, &block).unwrap(), ActionKind::SaveAsTemplate), text("Classes")).unwrap();
    lumenna.delete_block(&block).unwrap();

    lumenna.new_from_template("One class", Some("in 5 days"), None).unwrap();
    let on = |day: &str| lumenna.plan(Some(day.to_owned())).unwrap().blocks.iter().map(|b| b.repeats).collect::<Vec<_>>();
    assert_eq!((on("in 4 days"), on("in 5 days"), on("in 6 days")), (vec![], vec![false], vec![]));
    lumenna.undo().unwrap();
    lumenna.new_from_template("Classes", Some("in 5 days"), None).unwrap();
    assert_eq!((on("in 4 days"), on("in 5 days"), on("in 6 days")), (vec![], vec![true], vec![true]));
}

#[test]
fn a_template_is_renamed_and_deleted_and_what_was_made_from_it_stays() {
    let (_directory, lumenna) = open();
    let task = lumenna.add_task("Water plants").unwrap().task.unwrap().id;
    let saved = lumenna.save_template(Subject::Task, &task, None, None, false).unwrap();
    assert_eq!(saved.announcement, "Saved Water plants as the template Water plants");
    lumenna.save_template(Subject::Task, &task, None, Some("Other"), false).unwrap();
    let made = lumenna.new_from_template("Water plants", Some("tomorrow"), None).unwrap();
    assert_eq!(made.notices, ["Nothing in it has a day, so the day given changes nothing."]);

    let listed = lumenna.list_templates().unwrap();
    let plants = &listed.templates[1];
    assert_eq!((plants.name.as_str(), plants.dated), ("Water plants", false));
    let rename = action(&plants.actions, ActionKind::Rename);
    assert!(lumenna.act(rename.clone(), text("other")).unwrap_err().message().contains("already a template 'Other'"));
    assert!(lumenna.act(rename.clone(), text(" ")).unwrap_err().message().contains("needs a name"));
    assert_eq!(lumenna.act(rename, text("Plants")).unwrap().announcement, "Renamed the template Water plants to Plants");
    assert_eq!(lumenna.act(action(&plants.actions, ActionKind::Delete), Answer::Yes).unwrap().announcement, "Deleted the template Plants");
    assert_eq!(lumenna.list_templates().unwrap().count, 1);
    assert_eq!(due(&lumenna, "Water plants").len(), 2);
    assert!(lumenna.new_from_template("Plants", None, None).unwrap_err().message().contains("no template called 'Plants'"));
}

#[test]
fn a_project_with_an_at_in_its_name_is_saved_as_any_is() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work @ Home", None).unwrap();
    lumenna.save_template(Subject::Project, "Work @ Home", None, None, false).unwrap();
    assert_eq!(lumenna.list_templates().unwrap().templates[0].name, "Work @ Home");
}

#[test]
fn the_inbox_is_no_template() {
    let (_directory, lumenna) = open();
    let inbox = lumenna.actions_of(Subject::Project, "Inbox").unwrap();
    assert!(!inbox.iter().any(|a| a.kind == ActionKind::SaveAsTemplate));
    assert!(lumenna.save_template(Subject::Project, "Inbox", None, None, false).is_err());
}
