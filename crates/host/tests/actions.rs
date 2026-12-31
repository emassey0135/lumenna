//! What can be done to each row, decided once for every client, and doing it.

use lumenna_host::{Action, ActionKind, Answer, Lumenna, NewBlock, Question, Subject, TaskEdit};

fn open() -> (tempfile::TempDir, Lumenna) {
    let directory = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(directory.path().to_str().unwrap()).unwrap();
    (directory, std::sync::Arc::try_unwrap(lumenna).ok().unwrap())
}

fn titles(actions: &[Action]) -> Vec<&str> {
    actions.iter().map(|a| a.title.as_str()).collect()
}

fn find(actions: &[Action], title: &str) -> Action {
    actions.iter().find(|a| a.title == title).unwrap_or_else(|| panic!("no {title} in {:?}", titles(actions))).clone()
}

fn task_actions(lumenna: &Lumenna, title: &str) -> Vec<Action> {
    let rows = lumenna.list_tasks("").unwrap().rows;
    rows.into_iter().find(|r| r.title == title).unwrap().actions
}

fn add(lumenna: &Lumenna, text: &str) -> String {
    lumenna.add_task(text).unwrap().affected.tasks[0].clone()
}

#[test]
fn a_tasks_actions_come_in_the_order_every_client_offers_them() {
    let (_directory, lumenna) = open();
    add(&lumenna, "write report");
    assert_eq!(
        titles(&task_actions(&lumenna, "write report")),
        ["Mark Done", "Edit Details", "Put in a Block", "Move to Project", "Make Subtask Of", "Wait For", "Energy", "Reminders", "Duplicate", "Save as Template", "Move to Trash"]
    );
}

#[test]
fn a_subtask_can_move_to_the_top_and_a_waiting_task_can_stop_waiting() {
    let (_directory, lumenna) = open();
    let parent = add(&lumenna, "write report");
    let child = add(&lumenna, "outline");
    let other = add(&lumenna, "gather figures");
    lumenna.move_task(&child, lumenna_host::MoveTarget::Parent { id: parent }).unwrap();
    lumenna.add_dependency(&child, &other).unwrap();
    let actions = task_actions(&lumenna, "outline");
    assert!(titles(&actions).contains(&"Move to Top Level"));
    let stop = find(&actions, "Stop Waiting for gather figures");
    assert!(lumenna.act(stop, Answer::Yes).unwrap().changed);
    assert!(lumenna.show_task(&child).unwrap().task.depends.is_empty());
}

#[test]
fn a_waiting_task_can_wait_some_days_after_what_it_waits_for_and_is_blocked_till_they_are_past() {
    let (_directory, lumenna) = open();
    let (fit, order) = (add(&lumenna, "fit it"), add(&lumenna, "order part"));
    lumenna.add_dependency(&fit, &order).unwrap();
    let days = |given: &str| {
        let asked = find(&task_actions(&lumenna, "fit it"), "Days to Wait After order part").clone();
        lumenna.act(asked, Answer::Text { text: given.to_owned() })
    };
    assert!(days("whenever").is_err());
    assert_eq!(days("5 days").unwrap().announcement, "fit it now waits until 5 days after order part is done");
    assert_eq!(lumenna.show_task(&fit).unwrap().task.depends[0].line, "5 days after order part");
    let blocked = || lumenna.show_task(&fit).unwrap().task.state.iter().any(|s| s == "blocked");
    lumenna.complete_task(&order).unwrap();
    assert!(blocked(), "the days are still to pass");
    lumenna.undo().unwrap();
    days("").unwrap();
    assert_eq!(lumenna.show_task(&fit).unwrap().task.depends[0].line, "order part");
    lumenna.complete_task(&order).unwrap();
    assert!(!blocked());
}

#[test]
fn a_task_is_never_offered_as_a_parent_of_itself_or_of_its_ancestors() {
    let (_directory, lumenna) = open();
    let top = add(&lumenna, "top");
    let middle = add(&lumenna, "middle");
    add(&lumenna, "elsewhere");
    lumenna.move_task(&middle, lumenna_host::MoveTarget::Parent { id: top }).unwrap();
    let offered = lumenna.choices(find(&task_actions(&lumenna, "top"), "Make Subtask Of")).unwrap();
    let names: Vec<&str> = offered.choices.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(names, ["elsewhere"], "not itself, and not what is already under it");
}

#[test]
fn waiting_is_never_offered_where_it_would_close_a_loop() {
    let (_directory, lumenna) = open();
    let a = add(&lumenna, "a");
    let b = add(&lumenna, "b");
    add(&lumenna, "c");
    lumenna.add_dependency(&b, &a).unwrap();
    let offered = lumenna.choices(find(&task_actions(&lumenna, "a"), "Wait For")).unwrap();
    let names: Vec<&str> = offered.choices.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(names, ["c"], "b already waits for a");
    let offered = lumenna.choices(find(&task_actions(&lumenna, "b"), "Wait For")).unwrap();
    let names: Vec<&str> = offered.choices.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(names, ["c"], "it already waits for a");
}

#[test]
fn marking_done_through_an_action_offers_mark_not_done_after() {
    let (_directory, lumenna) = open();
    let id = add(&lumenna, "water plants");
    let done = find(&task_actions(&lumenna, "water plants"), "Mark Done");
    assert_eq!(done.question, Question::Immediate);
    lumenna.act(done, Answer::Yes).unwrap();
    let shown = lumenna.show_task(&id).unwrap().task;
    assert_eq!(shown.actions[0].title, "Mark Not Done");
    assert!(!titles(&shown.actions).contains(&"Edit Details"), "the task's own screen is its form");
}

#[test]
fn a_trashed_task_is_restored_or_deleted_from_the_trash_after_saying_what_that_means() {
    let (_directory, lumenna) = open();
    let id = add(&lumenna, "old idea");
    lumenna.trash_task(&id).unwrap();
    let rows = lumenna.list_tasks("deleted").unwrap().rows;
    let actions = &rows[0].actions;
    assert_eq!(titles(actions), ["Restore", "Delete from Trash", "Erase Permanently"]);
    let erase = find(actions, "Delete from Trash");
    let Question::Confirm { message, yes, .. } = &erase.question else { panic!("{:?}", erase.question) };
    assert!(message.starts_with("Undo can bring it back"));
    assert_eq!(yes, "Delete");
    assert!(erase.destructive);
    assert!(!lumenna.act(erase.clone(), Answer::Text { text: String::new() }).unwrap().changed, "only a yes erases");
    assert!(lumenna.act(erase, Answer::Yes).unwrap().changed);
}

#[test]
fn the_inbox_is_only_reordered_and_weighed_and_given_sections() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    let rows = lumenna.list_projects().unwrap().rows;
    let inbox = rows.iter().find(|r| r.title == "Inbox").unwrap();
    assert_eq!(titles(&inbox.actions), ["Move Down", "Weight", "New Section"]);
    let work = rows.iter().find(|r| r.title == "Work").unwrap();
    assert_eq!(
        titles(&work.actions),
        ["Rename", "New Project Inside", "New Section", "Move Under", "Move Up", "Weight", "Colour", "Emoji", "Fields", "Mark Reviewed", "Review Every", "Duplicate", "Save as Template", "Archive", "Delete"]
    );
}

#[test]
fn a_project_is_never_offered_a_place_inside_itself() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    lumenna.add_project("Reports", Some("Work".to_owned())).unwrap();
    lumenna.add_project("Home", None).unwrap();
    let rows = lumenna.list_projects().unwrap().rows;
    let work = rows.iter().find(|r| r.title == "Work").unwrap();
    let offered = lumenna.choices(find(&work.actions, "Move Under")).unwrap();
    let names: Vec<&str> = offered.choices.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(names, ["Home"]);
}

#[test]
fn renaming_and_deleting_a_project_keeping_its_tasks_go_through_the_answers() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    add(&lumenna, "call #Work");
    let work = |lumenna: &Lumenna| lumenna.list_projects().unwrap().rows.into_iter().find(|r| r.title.starts_with("Job") || r.title == "Work").unwrap();
    let rename = find(&work(&lumenna).actions, "Rename");
    let Question::Text { initial, .. } = &rename.question else { panic!() };
    assert_eq!(initial, "Work");
    lumenna.act(rename, Answer::Text { text: "Job ".to_owned() }).unwrap();
    let delete = find(&work(&lumenna).actions, "Delete");
    let Question::Choose { answers, .. } = &delete.question else { panic!() };
    assert_eq!(answers.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), ["Delete and Trash Its Tasks", "Delete and Keep Its Tasks"]);
    lumenna.act(delete, Answer::Picked { id: "keep".to_owned(), length: None }).unwrap();
    assert_eq!(lumenna.list_tasks("#Inbox").unwrap().count, 1, "its task moved to the Inbox");
}

#[test]
fn an_empty_name_is_refused_by_the_core_in_every_client() {
    let (_directory, lumenna) = open();
    lumenna.add_label("calls").unwrap();
    let rows = lumenna.list_labels().unwrap().rows;
    let rename = find(&rows[0].actions, "Rename");
    assert!(lumenna.act(rename, Answer::Text { text: "  ".to_owned() }).is_err());
}

#[test]
fn a_weight_starts_from_the_projects_own() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    lumenna.weigh_project("Work", lumenna_host::Weight::Value { value: 1.5 }).unwrap();
    let rows = lumenna.list_projects().unwrap().rows;
    let weight = find(&rows.iter().find(|r| r.title == "Work").unwrap().actions, "Weight");
    let Question::Text { initial, .. } = &weight.question else { panic!() };
    assert_eq!(initial, "1.5");
}

/// A block the whole of today, so it is under way whenever the test runs.
fn day_block(lumenna: &Lumenna, title: &str, repeat: Option<&str>) {
    lumenna
        .add_block(NewBlock {
            title: title.to_owned(),
            at: "00:00".to_owned(),
            minutes: 1440,
            date: Some("today".to_owned()),
            kind: "work".to_owned(),
            repeat: repeat.map(str::to_owned),
            ..NewBlock::default()
        })
        .unwrap();
}

/// The half of today now is in, under way whenever the test runs and short enough to run longer.
fn half_day_block(lumenna: &Lumenna, title: &str, repeat: Option<&str>) {
    let at = if jiff::ZonedDateTime::now().hour() < 12 { "00:00" } else { "12:00" };
    block_at(lumenna, title, at, 720, "today", repeat);
}

#[test]
fn a_repeating_block_skips_a_day_and_the_skipped_day_comes_back() {
    let (_directory, lumenna) = open();
    half_day_block(&lumenna, "Deep work", Some("every day"));
    let plan = lumenna.plan(None).unwrap();
    let actions = &plan.blocks[0].actions;
    assert_eq!(titles(actions), ["Assign a Task", "Edit Block", "End Now", "Add 15 Minutes", "Cancel This Day", "Reminders", "Time Zone", "Duplicate", "Save as Template", "Delete Block"]);
    let Question::Confirm { message, .. } = &find(actions, "Delete Block").question else { panic!() };
    assert!(message.starts_with("Every occurrence goes"));
    lumenna.act(find(actions, "Cancel This Day"), Answer::Yes).unwrap();
    let plan = lumenna.plan(None).unwrap();
    assert!(plan.blocks.is_empty());
    lumenna.act(find(&plan.cancelled[0].actions, "Restore This Day"), Answer::Yes).unwrap();
    assert_eq!(lumenna.plan(None).unwrap().blocks.len(), 1);
}

#[test]
fn a_block_offers_only_tasks_not_already_in_it_and_asks_how_long() {
    let (_directory, lumenna) = open();
    day_block(&lumenna, "Deep work", None);
    let report = add(&lumenna, "write report");
    add(&lumenna, "call bank");
    let block = lumenna.plan(None).unwrap().blocks.remove(0);
    lumenna.assign(&report, &block.id, None, None).unwrap();
    let assign = find(&block.actions, "Assign a Task");
    let Question::Pick { length, .. } = &assign.question else { panic!() };
    assert!(length.is_some());
    let offered = lumenna.choices(assign.clone()).unwrap();
    assert_eq!(offered.choices.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["call bank"]);
    let id = offered.choices[0].id.clone();
    lumenna.act(assign, Answer::Picked { id, length: Some("45m".to_owned()) }).unwrap();
    let sittings = &lumenna.plan(None).unwrap().blocks[0].assignments;
    assert_eq!(sittings.iter().find(|s| s.title == "call bank").unwrap().planned_mins, Some(45));
}

#[test]
fn a_sitting_offers_pause_and_stop_once_its_timer_runs() {
    let (_directory, lumenna) = open();
    day_block(&lumenna, "Deep work", None);
    let report = add(&lumenna, "write report");
    let block = lumenna.plan(None).unwrap().blocks.remove(0);
    lumenna.assign(&report, &block.id, None, None).unwrap();
    let sitting = |lumenna: &Lumenna| lumenna.plan(None).unwrap().blocks.remove(0).assignments.remove(0);
    let actions = sitting(&lumenna).actions;
    assert_eq!(titles(&actions), ["Start Timer", "Planned Length", "Log Minutes", "Skip", "Edit Task Details", "Unassign"]);
    lumenna.act(find(&actions, "Start Timer"), Answer::Yes).unwrap();
    assert_eq!(&titles(&sitting(&lumenna).actions)[..2], ["Pause Timer", "Stop Timer"]);
    assert!(!titles(&sitting(&lumenna).actions).contains(&"Skip"), "a sitting under way happened");
    lumenna.act(find(&sitting(&lumenna).actions, "Log Minutes"), Answer::Text { text: "25".to_owned() }).unwrap();
    assert_eq!(sitting(&lumenna).minutes, 25);
}

#[test]
fn free_time_adds_a_block_through_the_clients_own_form() {
    let (_directory, lumenna) = open();
    let plan = lumenna.plan(None).unwrap();
    let free = plan.timeline.iter().find_map(|item| match item {
        lumenna_host::PlanItem::Free { actions, .. } => Some(actions.clone()),
        _ => None,
    });
    let actions = free.expect("an empty day is free time");
    assert_eq!(actions[0].kind, ActionKind::AddBlock);
    assert_eq!(actions[0].question, Question::Form);
    assert!(lumenna.act(actions[0].clone(), Answer::Yes).is_err(), "a form is the client's to show");
}

#[test]
fn the_sidebars_headings_add_and_its_places_carry_their_own_actions() {
    let (_directory, lumenna) = open();
    lumenna.add_label("calls").unwrap();
    lumenna.add_filter("Urgent", "p1").unwrap();
    let entries = lumenna.places().entries;
    let heading = entries.iter().find(|e| e.text == "Projects").unwrap();
    assert_eq!(titles(&heading.actions), ["New Project"]);
    lumenna.act(heading.actions[0].clone(), Answer::Text { text: "Garden".to_owned() }).unwrap();
    assert!(lumenna.places().entries.iter().any(|e| e.text.starts_with("Garden")));
    let urgent = entries.iter().find(|e| e.text.starts_with("Urgent")).unwrap();
    assert_eq!(titles(&urgent.actions), ["Rename", "Change Query", "Colour", "Delete"]);
    assert_eq!(urgent.actions[0].subject, Subject::Filter);
}

#[test]
fn every_setting_says_its_name_its_control_and_whether_it_syncs() {
    let (_directory, lumenna) = open();
    let settings = lumenna.settings(None).unwrap().settings;
    for setting in &settings {
        assert!(!setting.title.is_empty(), "{} has no name", setting.key);
    }
    let week = settings.iter().find(|s| s.key == "week-start").unwrap();
    assert_eq!(week.options.len(), 7);
    assert_eq!(week.options[0].title, "Monday");
    assert!(week.syncs);
    let every = settings.iter().find(|s| s.key == "backup-every").unwrap();
    assert!(!every.syncs, "backups are this device's alone");
    assert!(every.options.iter().any(|o| o.id == every.value), "{} is offered", every.value);
}

#[test]
fn a_changed_setting_is_said_by_its_name_and_an_options_own_words() {
    let (_directory, lumenna) = open();
    assert_eq!(lumenna.set_setting("day-end", "19:30").unwrap().announcement, "Day ends: 19:30");
    assert_eq!(
        lumenna.set_setting("cascade-complete-subtasks", "false").unwrap().announcement,
        "Completing a task completes its subtasks: Off"
    );
    assert_eq!(lumenna.set_setting("backup-every", "7d").unwrap().announcement, "Automatic backups: Every week, on this device only");
}

#[test]
fn an_interval_between_backups_longer_than_time_itself_is_refused_in_words() {
    let (_directory, lumenna) = open();
    for longer_than_time in ["9223372036854775807d", "9223372036854775807h"] {
        let refused = lumenna.set_setting("backup-every", longer_than_time).unwrap_err().to_string();
        assert!(refused.contains("is not an interval"), "refused in words: {refused}");
    }
}

#[test]
fn a_device_cannot_unpair_itself_and_says_so_when_asked() {
    assert!(lumenna_host::not_offered(ActionKind::Unpair, Subject::Device, true).starts_with("This is the device you are using"));
    let actions = lumenna_host::actions::device("Phone", "ab12", true, &[]);
    assert_eq!(titles(&actions), ["Rename"]);
}

#[test]
fn an_empty_day_says_it_is_that_day_that_has_no_work_blocks() {
    let none = lumenna_core::snapshot::Snapshot::default();
    let found = lumenna_records::choices::blocks_for(&none, None, Some("2027-01-04"), Some(1), &jiff::ZonedDateTime::now()).unwrap();
    // The year is said only when it is not this one.
    assert!(found.announcement.starts_with("There are no work blocks on Monday 4 January"), "{}", found.announcement);
}

#[test]
fn a_rows_primary_actions_are_few_and_every_action_says_itself_in_sentence_case() {
    let (_directory, lumenna) = open();
    add(&lumenna, "water plants");
    let actions = task_actions(&lumenna, "water plants");
    let primary: Vec<&str> = actions.iter().filter(|a| a.primary).map(|a| a.title.as_str()).collect();
    assert_eq!(primary, ["Mark Done", "Move to Trash"]);
    assert_eq!(find(&actions, "Put in a Block").sentence, "Put in a block");
}

#[test]
fn a_text_questions_button_says_what_answering_does() {
    let (_directory, lumenna) = open();
    lumenna.add_label("calls").unwrap();
    let rows = lumenna.list_labels().unwrap().rows;
    let Question::Text { yes, .. } = find(&rows[0].actions, "Rename").question else { panic!() };
    assert_eq!(yes, "Rename");
    let heading = lumenna.places().entries.into_iter().find(|e| e.text == "Labels").unwrap();
    let Question::Text { yes, .. } = &heading.actions[0].question else { panic!() };
    assert_eq!(yes, "Add");
}

#[test]
fn a_blocks_list_row_says_when_as_a_task_says_due_with_the_start_for_the_clients_clock() {
    let (_directory, lumenna) = open();
    day_block(&lumenna, "Deep work", Some("every day"));
    day_block(&lumenna, "Dentist", None);
    let rows = lumenna.list_blocks().unwrap().rows;
    let deep = rows.iter().find(|r| r.title == "Deep work").unwrap();
    assert_eq!(deep.due.as_deref(), Some("every day"));
    assert_eq!(deep.due_time.as_deref(), Some("00:00"));
    assert_eq!(deep.value.as_deref(), Some("24 hours"));
    let dentist = rows.iter().find(|r| r.title == "Dentist").unwrap();
    assert_eq!(dentist.due.as_deref(), Some("today"));
}

#[test]
fn an_empty_listing_says_what_is_empty() {
    let (_directory, lumenna) = open();
    assert_eq!(lumenna.list_tasks("deleted").unwrap().empty, "The trash is empty.");
    assert_eq!(lumenna.list_tasks("p1").unwrap().empty, "No tasks match this filter.");
    lumenna.add_project("Home Office", None).unwrap();
    assert_eq!(lumenna.list_tasks("#\"Home Office\"").unwrap().empty, "No open tasks in this project.");
}

#[test]
fn the_project_field_offers_every_project_not_archived_in_tree_order() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    lumenna.add_project("Reports", Some("Work".to_owned())).unwrap();
    lumenna.add_project("Old", None).unwrap();
    lumenna.archive_project("Old").unwrap();
    let names: Vec<(String, u32)> = lumenna.project_options().unwrap().into_iter().map(|c| (c.title, c.depth)).collect();
    assert!(names.contains(&("Reports".to_owned(), 1)));
    assert!(!names.iter().any(|(n, _)| n == "Old"));
    let form = lumenna_host::task_form();
    assert_eq!(form.iter().find(|f| f.key == "project").unwrap().kind, lumenna_host::FieldKind::Choice);
    assert_eq!(form.iter().find(|f| f.key == "title").unwrap().kind, lumenna_host::FieldKind::Line);
}

#[test]
fn a_new_block_starts_at_the_next_hour_today_and_when_the_day_starts_on_another_day() {
    let (_directory, lumenna) = open();
    assert_eq!(lumenna.new_block_start(Some("tomorrow".to_owned())).unwrap(), "08:00");
    let today = lumenna.new_block_start(None).unwrap();
    let hour: i8 = today[..2].parse().unwrap();
    let now = jiff::ZonedDateTime::now().hour();
    assert!(hour == (now + 1).min(23) || (hour == 8 && now + 1 < 8), "{today} at {now}");
    assert!(today.ends_with(":00"));
}

#[test]
fn a_day_or_a_time_typed_is_what_the_picker_beside_its_line_shows_and_one_that_reads_as_none_is_none() {
    let (_directory, lumenna) = open();
    let tomorrow = jiff::ZonedDateTime::now().date().tomorrow().unwrap().to_string();
    assert_eq!(lumenna.day_typed("tomorrow").unwrap(), Some(tomorrow.clone()));
    assert_eq!(lumenna.day_typed(&tomorrow).unwrap(), Some(tomorrow));
    assert_eq!(["", " ", "someday soon"].map(|text| lumenna.day_typed(text).unwrap()), [None, None, None]);
    let time = lumenna_records::fields::time_typed;
    assert_eq!(["9am", "14:30", "3pm"].map(time), ["09:00", "14:30", "15:00"].map(|t| Some(t.to_owned())));
    assert_eq!(["", "later"].map(time), [None, None]);
}

#[test]
fn a_tasks_history_and_urgency_say_why_it_ranks_where_it_does() {
    let (_directory, lumenna) = open();
    let report = add(&lumenna, "write report tomorrow p1");
    let figures = add(&lumenna, "gather figures");
    lumenna.add_dependency(&report, &figures).unwrap();
    let found = lumenna.task_history(&report).unwrap();
    let words: Vec<&str> = found.terms.iter().map(|t| t.words.as_str()).collect();
    assert_eq!(words, ["due tomorrow", "priority 1", "waits on another task"]);
    assert_eq!(found.history, ["made today"]);
    let waited_on = lumenna.task_history(&figures).unwrap();
    assert_eq!(waited_on.terms[0].words, "1 task waits on it");
    assert_eq!(lumenna.show_task(&report).unwrap().task.history, ["made today"], "on its own screen too");
}

#[test]
fn a_due_date_moved_later_by_hand_is_counted_in_its_history() {
    let (_directory, lumenna) = open();
    let task = add(&lumenna, "write report tomorrow");
    let due = |words: &str| lumenna.edit_task(&task, TaskEdit { due: Some(words.to_owned()), ..TaskEdit::default() }).unwrap();
    due("in 3 days");
    due("in 5 days");
    due("in 4 days");
    assert_eq!(lumenna.task_history(&task).unwrap().history, ["due date moved later twice", "made today"]);
    assert_eq!(lumenna.show_task(&task).unwrap().task.history[0], "due date moved later twice", "on its own screen too");
}

#[test]
fn completing_a_repeating_task_moves_its_date_on_without_counting_it_put_off() {
    let (_directory, lumenna) = open();
    let task = add(&lumenna, "water the plants every day");
    lumenna.complete_task(&task).unwrap();
    lumenna.complete_task(&task).unwrap();
    let history = lumenna.task_history(&task).unwrap().history;
    assert!(!history.iter().any(|part| part.starts_with("due date moved")), "{history:?}");
}

#[test]
fn a_block_offers_its_tasks_most_urgent_first_each_saying_why() {
    let (_directory, lumenna) = open();
    day_block(&lumenna, "Deep work", None);
    add(&lumenna, "someday");
    add(&lumenna, "write report yesterday p1 30m");
    add(&lumenna, "call the bank tomorrow");
    let block = lumenna.plan(None).unwrap().blocks.remove(0);
    let offered = lumenna.choices(find(&block.actions, "Assign a Task")).unwrap().choices;
    let titles: Vec<&str> = offered.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, ["write report", "call the bank", "someday"]);
    assert_eq!(
        offered[0].reason.as_deref(),
        Some("Suggested because overdue by 1 day, priority 1, and its estimate of 30 minutes fits the 24 hours left.")
    );
    assert_eq!(offered[1].reason.as_deref(), Some("Suggested because due tomorrow."));
    assert_eq!(offered[2].reason, None, "nothing to say for it");
}

#[test]
fn put_in_a_block_offers_only_the_blocks_whose_filter_admits_the_task() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    for (title, filter) in [("Deep work", Some("#Work")), ("Anything", None)] {
        lumenna
            .add_block(NewBlock {
                title: title.to_owned(),
                at: "23:00".to_owned(),
                minutes: 60,
                date: Some("today".to_owned()),
                kind: "work".to_owned(),
                task_filter: filter.map(str::to_owned),
                ..NewBlock::default()
            })
            .unwrap();
    }
    add(&lumenna, "call mum");
    add(&lumenna, "file the report #Work");
    let offered = |title: &str| -> Vec<String> {
        let put = find(&task_actions(&lumenna, title), "Put in a Block");
        lumenna.choices(put).unwrap().choices.into_iter().map(|c| c.title).collect()
    };
    assert_eq!(offered("call mum"), ["Anything"], "Deep work takes #Work tasks");
    let mut both = offered("file the report");
    both.sort();
    assert_eq!(both, ["Anything", "Deep work"]);
}

fn block_at(lumenna: &Lumenna, title: &str, at: &str, minutes: u32, date: &str, repeat: Option<&str>) {
    lumenna
        .add_block(NewBlock {
            title: title.to_owned(),
            at: at.to_owned(),
            minutes,
            date: Some(date.to_owned()),
            kind: "work".to_owned(),
            repeat: repeat.map(str::to_owned),
            ..NewBlock::default()
        })
        .unwrap();
}

#[test]
fn the_block_under_way_ends_now_or_runs_longer_on_this_day_alone() {
    let (_directory, lumenna) = open();
    half_day_block(&lumenna, "Half the day", Some("every day"));
    let block = lumenna.plan(None).unwrap().blocks.remove(0);
    let longer = find(&block.actions, "Add 15 Minutes");
    lumenna.act(longer, Answer::Yes).unwrap();
    assert_eq!(lumenna.plan(None).unwrap().blocks[0].duration_mins, 720 + 15);
    let block = lumenna.plan(None).unwrap().blocks.remove(0);
    lumenna.act(find(&block.actions, "End Now"), Answer::Yes).unwrap();
    let ended = lumenna.plan(None).unwrap().blocks.remove(0);
    assert!(ended.duration_mins <= 720, "as long as it has run");
    assert!(ended.changed_for_this_day);
    assert_eq!(lumenna.plan(Some("tomorrow".to_owned())).unwrap().blocks[0].duration_mins, 720, "other days untouched");
}

#[test]
fn ending_the_day_ends_what_is_under_way_and_clears_the_rest_in_one_undoable_change() {
    // A block still to come today needs a minute of today left after now.
    while jiff::ZonedDateTime::now().time() >= jiff::civil::time(23, 58, 0, 0) {
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
    let (_directory, lumenna) = open();
    day_block(&lumenna, "All day", Some("every day"));
    block_at(&lumenna, "Late call", "23:59", 1, "today", None);
    let plan = lumenna.plan(None).unwrap();
    let end = find(&plan.actions, "End the Day");
    let lumenna_host::Question::Confirm { message, .. } = &end.question else { panic!() };
    assert_eq!(message, "All day ends now. The block after it is cleared for today. Undo brings it back.");
    let said = lumenna.act(end, Answer::Yes).unwrap();
    assert_eq!(said.announcement, "Ended All day and cleared 1 block");
    let after = lumenna.plan(None).unwrap();
    assert_eq!(after.blocks.len(), 1, "the late call is in the trash");
    assert!(after.blocks[0].duration_mins < 1440);
    lumenna.undo().unwrap();
    let back = lumenna.plan(None).unwrap();
    assert_eq!(back.blocks.len(), 2, "one undo brings it all back");
    assert_eq!(back.blocks[0].duration_mins, 1440);
}

#[test]
fn ending_the_day_ends_a_meeting_its_source_set_the_length_of_and_clears_the_rest() {
    use lumenna_core::external::{Fetched, Source, Told};
    use lumenna_core::model::{BlockKind, BlockSeries, ExternalProvider};
    // A block still to come today needs a minute of today left after now.
    while jiff::ZonedDateTime::now().time() >= jiff::civil::time(23, 58, 0, 0) {
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
    let (_directory, lumenna) = open();
    let today = jiff::ZonedDateTime::now().date();
    let exam = BlockSeries::one_off("Exam", BlockKind::Event, today, jiff::civil::Time::midnight(), 1440).unwrap();
    let says = &["title", "start_time", "duration_mins", "start_date"];
    let fetched = Fetched {
        source: Source { provider: ExternalProvider::IcsUrl, id: "canvas".to_owned(), read_only: true },
        projects: Vec::new(),
        sections: Vec::new(),
        tasks: Vec::new(),
        blocks: vec![Told { external_id: "exam".to_owned(), record: exam, says, days: std::collections::BTreeMap::new() }],
        whole: None,
    };
    lumenna.store().take_in(&fetched, jiff::Timestamp::now()).unwrap();
    block_at(&lumenna, "Late call", "23:59", 1, "today", None);
    let ended = lumenna.end_day(true).unwrap();
    assert_eq!(ended.announcement, "Ended Exam and cleared 1 block");
    let left = lumenna.plan(None).unwrap().blocks;
    assert!(left.len() == 1 && left[0].duration_mins < 1440);
}

#[test]
fn a_sitting_left_short_carries_its_remaining_time_to_another_block() {
    let (_directory, lumenna) = open();
    let yesterday = jiff::ZonedDateTime::now().date().yesterday().unwrap().to_string();
    block_at(&lumenna, "Deep work", "09:00", 120, &yesterday, Some("every day"));
    let essay = add(&lumenna, "essay draft");
    lumenna.assign(&essay, &lumenna.plan(Some(yesterday.clone())).unwrap().blocks[0].id, None, Some(90)).unwrap();
    let sitting = lumenna.plan(Some(yesterday.clone())).unwrap().blocks[0].assignments[0].id.clone();
    lumenna.stop_timer(&sitting, Some(40)).unwrap();
    let plan = lumenna.plan(Some(yesterday.clone())).unwrap();
    let carry = find(&plan.blocks[0].assignments[0].actions, "Carry Forward");
    let lumenna_host::Question::Pick { title, .. } = &carry.question else { panic!() };
    assert_eq!(title, "Carry the remaining 50 minutes of essay draft to");
    let to = lumenna.choices(carry.clone()).unwrap().choices.remove(0);
    let said = lumenna.act(carry, Answer::Picked { id: to.id.clone(), length: None }).unwrap();
    assert_eq!(said.announcement, "Carried the remaining 50 minutes of essay draft to Deep work");
    let carried = lumenna
        .plan(to.date.clone())
        .unwrap()
        .blocks
        .into_iter()
        .flat_map(|b| b.assignments)
        .find(|s| s.title == "essay draft")
        .unwrap();
    assert_eq!(carried.planned_mins, Some(50));
    let again = lumenna.plan(Some(yesterday)).unwrap();
    assert!(!titles(&again.blocks[0].assignments[0].actions).contains(&"Carry Forward"), "moved on, so carried once");
}

#[test]
fn an_emoji_is_drawn_beside_a_project_task_and_block_and_said_nowhere() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Home", None).unwrap();
    let project = lumenna.list_projects().unwrap().rows.into_iter().find(|r| r.title == "Home").unwrap();
    let given = lumenna.act(find(&project.actions, "Emoji"), Answer::Text { text: " 🏡 ".to_owned() }).unwrap();
    assert_eq!(given.announcement, "Gave project Home an emoji", "the change is said, the emoji is not");
    let project = lumenna.list_projects().unwrap().rows.into_iter().find(|r| r.title == "Home").unwrap();
    assert_eq!(project.emoji.as_deref(), Some("🏡"));
    assert!(!project.title.contains('🏡') && !project.value.unwrap_or_default().contains('🏡'));
    let entry = lumenna.places().entries.into_iter().find(|e| e.title == "Home").unwrap();
    assert_eq!(entry.emoji.as_deref(), Some("🏡"));
    assert!(!entry.text.contains('🏡'), "{}", entry.text);

    let refused = lumenna.act(find(&project.actions, "Emoji"), Answer::Text { text: "home".to_owned() }).unwrap_err();
    assert_eq!(refused.message(), lumenna_core::emoji::REFUSED);
    let cleared = lumenna.act(find(&project.actions, "Emoji"), Answer::Text { text: String::new() }).unwrap();
    assert_eq!(cleared.announcement, "Took the emoji off project Home");

    let task = lumenna.add_task("Water the plants").unwrap().task.unwrap();
    let edit = TaskEdit { emoji: Some("🪴".to_owned()), ..Default::default() };
    assert_eq!(lumenna.edit_task(&task.id, edit).unwrap().announcement, "Gave Water the plants an emoji");
    let row = lumenna.list_tasks("").unwrap().rows.into_iter().find(|r| r.title == "Water the plants").unwrap();
    assert_eq!(row.emoji.as_deref(), Some("🪴"));
    assert_eq!(lumenna.show_task(&task.id).unwrap().task.emoji.as_deref(), Some("🪴"));
    let two = TaskEdit { emoji: Some("🪴🪴".to_owned()), ..Default::default() };
    assert_eq!(lumenna.edit_task(&task.id, two).unwrap_err().message(), lumenna_core::emoji::REFUSED);
}

#[test]
fn a_project_and_a_saved_filter_take_a_colour_as_a_label_does_said_in_words() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Home", None).unwrap();
    lumenna.add_filter("Urgent", "p1").unwrap();
    let project = lumenna.list_projects().unwrap().rows.into_iter().find(|r| r.title == "Home").unwrap();
    lumenna.act(find(&project.actions, "Colour"), Answer::Text { text: "Teal".to_owned() }).unwrap();
    let project = lumenna.list_projects().unwrap().rows.into_iter().find(|r| r.title == "Home").unwrap();
    assert!(project.value.as_deref().unwrap().ends_with(", teal"), "{:?}", project.value);
    let filter = lumenna.list_filters().unwrap().filters.remove(0);
    lumenna.act(find(&filter.actions, "Colour"), Answer::Text { text: "red".to_owned() }).unwrap();
    let places = lumenna.places();
    let urgent = places.entries.iter().find(|e| e.title == "Urgent").unwrap();
    assert_eq!(urgent.detail, "p1, red");
    let filter = lumenna.list_filters().unwrap().filters.remove(0);
    lumenna.act(find(&filter.actions, "Colour"), Answer::Text { text: "none".to_owned() }).unwrap();
    assert_eq!(lumenna.list_filters().unwrap().filters[0].colour, None);
}

#[test]
fn what_a_projects_row_does_is_said_by_its_name_never_its_identifier() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    lumenna.add_project("Reports", Some("Work".to_owned())).unwrap();
    let on = |name: &str, title: &str| {
        let rows = lumenna.list_projects().unwrap().rows;
        find(&rows.into_iter().find(|r| r.title == name).unwrap().actions, title)
    };
    let said = |name: &str, title: &str, answer: Answer| lumenna.act(on(name, title), answer).unwrap().announcement;
    let text = |text: &str| Answer::Text { text: text.to_owned() };
    assert_eq!(said("Work", "Rename", text("Job")), "Renamed Work to Job");
    assert_eq!(said("Job", "Weight", text("2")), "Job now weighs 2");
    assert_eq!(said("Reports", "Weight", text("3")), "Reports now weighs 3");
    assert_eq!(said("Reports", "Weight", text("inherit")), "Reports now inherits its weight, which is 2");
    assert_eq!(said("Job", "Archive", Answer::Yes), "Archived Job");
    assert_eq!(said("Job", "Unarchive", Answer::Yes), "Unarchived Job");
}

#[test]
fn the_inbox_keeps_its_name_and_place_whichever_way_it_is_asked() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    let refused = |done: lumenna_host::Result<lumenna_host::Change>| done.unwrap_err().to_string();
    assert_eq!(refused(lumenna.rename_project("Inbox", "Everything")), "the Inbox cannot be renamed");
    assert_eq!(refused(lumenna.edit_project("Inbox", Some("Everything"), None, None, None)), "the Inbox cannot be renamed");
    assert_eq!(refused(lumenna.archive_project("Inbox")), "the Inbox cannot be archived");
    assert_eq!(refused(lumenna.move_project("Inbox", Some("Work".to_owned()))), "the Inbox cannot be moved");
}

#[test]
fn deleting_the_project_an_older_build_put_the_inbox_under_leaves_the_inbox_and_its_tasks() {
    let (_directory, lumenna) = open();
    lumenna.add_project("Work", None).unwrap();
    lumenna.add_task("Buy milk").unwrap();
    lumenna.add_task("Essay #Work").unwrap();
    lumenna
        .store()
        .write(|docs| {
            let snapshot = docs.snapshot().0;
            let inbox = snapshot.inbox().unwrap().clone();
            let work = snapshot.projects.values().find(|p| p.name == "Work").unwrap().id;
            docs.put_project(&lumenna_core::model::Project { parent_id: Some(work), ..inbox.clone() }, Some(&inbox))
        })
        .unwrap();
    lumenna.delete_project("Work", false).unwrap();
    let left: Vec<_> = lumenna.list_tasks("").unwrap().rows.into_iter().map(|r| r.title).collect();
    assert_eq!(left, ["Buy milk"]);
    lumenna.add_task("Call Sam").unwrap();
}

#[test]
fn completing_a_repeating_task_twice_moves_it_on_twice_so_neither_promises_to_be_idempotent() {
    use lumenna_records::assistant::{Argument, ArgumentValue, Assisted, operations};
    let (_directory, lumenna) = open();
    let id = lumenna.add_task("Stretch every day").unwrap().task.unwrap().id;
    let due = || lumenna.show_task(&id).unwrap().task.due.unwrap();
    let run = |operation: &str| {
        let Assisted::Change(done) = lumenna
            .assist(operation, vec![Argument { name: "id".to_owned(), value: ArgumentValue::Text(id.clone()) }])
            .unwrap()
        else {
            panic!("not a change")
        };
        done
    };
    let mut seen = vec![due()];
    for operation in ["complete_task", "complete_task", "uncomplete_task", "uncomplete_task"] {
        run(operation);
        assert_ne!(seen.last(), Some(&due()), "{operation} again does more");
        seen.push(due());
        assert!(!operations().into_iter().find(|op| op.id == operation).unwrap().idempotent, "{operation}");
    }
    assert_eq!(seen[0], seen[4], "both taken back");
}
