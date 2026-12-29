//! A widget on the Windows 11 Widgets board: the glance (`lumenna_records::glance`, worded by
//! `lumenna_app::glance`) as the data of an Adaptive Card, which the templates beside this file
//! draw in two sizes. Every word is the core's: the glance's lines, each task's among them, its
//! Mark Done's name, and a timer's time as the core says a length. What is decided here is only
//! which of them each size shows, and when the card must be drawn again.
//!
//! The text goes in the card's data, never its template: a title holding `${` is then shown
//! as typed rather than read as a binding.

use jiff::Timestamp;
use lumenna_app::glance::{GlanceEntry, logged};
use serde_json::{Value, json};

/// The small card: what is happening now, and the timer running.
pub const SMALL: &str = include_str!("widget/small.json");
/// The medium card: what is happening now, the timer running, the next block, the blocks with no time of day, what is due, each
/// with its Mark Done, how energy is today with Energy Today, and New Task.
pub const MEDIUM: &str = include_str!("widget/medium.json");

/// The verb a task's Mark Done sends back, with the task's `id` as its data.
pub const COMPLETE: &str = "complete";

/// The verb New Task and Energy Today send back (the glance's `NewTask` and `Energy` parts, Today's
/// alone), with the launch shortcut's `id` as its data: the app is started on it, as the Jump List starts it.
pub const LAUNCH: &str = "launch";

/// New Task's name on the card: its launch shortcut's, in Title Case, as Windows writes a button.
fn new_task() -> String {
    lumenna_records::launch::launch_shortcuts().into_iter().find(|s| s.id == "new-task").map(|s| s.title).unwrap_or_default()
}

/// The card's data at `now`, for either template: each task the glance names as it words it,
/// beside its Mark Done, named as the glance names it in Title Case, as Windows writes a button.
pub fn data(entry: &GlanceEntry, now: Timestamp) -> Value {
    // Counted down to its planned length where it has one, else up from its start.
    let timer = entry
        .moment
        .timer
        .as_ref()
        .and_then(|timer| lumenna_app::glance::countdown(timer, now).or_else(|| logged(&timer.counting_from, now)));
    let shown = |text: Option<&str>| json!({ "shown": text.is_some_and(|text| !text.is_empty()), "text": text.unwrap_or_default() });
    json!({
        "headline": {
            "title": entry.headline.title,
            "shown": !entry.headline.detail.is_empty(),
            "detail": entry.headline.detail,
        },
        "timer": shown(timer.as_deref()),
        "next": shown(entry.next.as_ref().map(|next| next.text.as_str())),
        "all_day": shown(entry.all_day.as_ref().map(|line| line.text.as_str())),
        "due": entry.due.text,
        "tasks": entry.moment.tasks.iter().zip(&entry.tasks).map(|(task, line)| json!({
            "id": task.id,
            "title": line.title,
            "shown": !line.detail.is_empty(),
            "detail": line.detail,
            "colour": if task.overdue { "Attention" } else { "Default" },
            "done": entry.mark_done,
        })).collect::<Vec<_>>(),
        "energy": entry.energy.text,
        "check_in": entry.check_in,
        "new_task": new_task(),
    })
}

/// The task a Mark Done names, from the verb and data the card sent back.
pub fn completing(verb: &str, data: &str) -> Option<String> {
    if verb != COMPLETE {
        return None;
    }
    let data: Value = serde_json::from_str(data).ok()?;
    data["id"].as_str().filter(|id| !id.is_empty()).map(str::to_owned)
}

/// The launch shortcut a press of New Task or Energy Today names, if `verb` is theirs and it names
/// one the core has: a card is drawn from data, so what comes back is checked rather than started on.
pub fn launching(verb: &str, data: &str) -> Option<String> {
    if verb != LAUNCH {
        return None;
    }
    let data: Value = serde_json::from_str(data).ok()?;
    let id = data["id"].as_str()?;
    lumenna_records::launch::launch_shortcuts().into_iter().map(|s| s.id).find(|known| known == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_app::speech::Clock;
    use lumenna_records::glance::{GlanceMoment, GlanceTask, GlanceTimer};

    struct TwentyFour;

    impl Clock for TwentyFour {
        fn time(&self, clock: &str) -> String {
            clock.to_owned()
        }

        fn day(&self, iso: &str) -> String {
            iso.to_owned()
        }
    }

    fn moment(at: &str) -> GlanceMoment {
        GlanceMoment {
            at: at.to_owned(),
            date: "2026-10-25".to_owned(),
            all_day: Vec::new(),
            current: None,
            next: None,
            timer: None,
            tasks: Vec::new(),
            due: 0,
            overdue: 0,
            blocks_left: 0,
            energy: String::new(),
        }
    }

    fn entry(moment: GlanceMoment) -> GlanceEntry {
        lumenna_app::glance::worded(moment, &TwentyFour)
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn both_templates_are_adaptive_cards() {
        for template in [SMALL, MEDIUM] {
            let card: Value = serde_json::from_str(template).unwrap();
            assert_eq!(card["type"], "AdaptiveCard");
        }
        assert!(MEDIUM.contains(&format!("\"verb\": \"{COMPLETE}\"")), "Mark Done sends the verb taken back");
    }

    #[test]
    fn a_running_timer_shows_what_it_has_logged_in_the_cores_words() {
        let timer = GlanceTimer {
            sitting: "s".to_owned(),
            task: "Write the report".to_owned(),
            block: "Deep work".to_owned(),
            counting_from: "2026-10-25T09:00:00Z".to_owned(),
            planned_mins: None,
            runs_out_at: None,
            emoji: None,
        };
        let shown = entry(GlanceMoment { timer: Some(timer), ..moment("2026-10-25T09:00:00Z") });
        let data = data(&shown, at("2026-10-25T10:25:30Z"));
        assert_eq!(data["headline"]["title"], "Write the report");
        assert_eq!(data["timer"]["text"], "1 hour 25 minutes");
        assert_eq!(data["timer"]["shown"], true);
    }

    #[test]
    fn a_running_timer_with_a_planned_length_shows_what_is_left_in_the_cores_words() {
        let timer = GlanceTimer {
            sitting: "s".to_owned(),
            task: "Write the report".to_owned(),
            block: "Deep work".to_owned(),
            counting_from: "2026-10-25T09:00:00Z".to_owned(),
            planned_mins: Some(25),
            runs_out_at: Some("2026-10-25T09:25:00Z".to_owned()),
            emoji: None,
        };
        let shown = entry(GlanceMoment { timer: Some(timer), ..moment("2026-10-25T09:00:00Z") });
        assert_eq!(data(&shown, at("2026-10-25T09:10:00Z"))["timer"]["text"], "15 minutes left");
    }

    #[test]
    fn nothing_running_shows_no_timer_and_no_next_block() {
        let data = data(&entry(moment("2026-10-25T09:00:00Z")), at("2026-10-25T09:00:00Z"));
        assert_eq!(data["timer"]["shown"], false);
        assert_eq!(data["next"]["shown"], false);
        assert_eq!(data["headline"]["shown"], false);
        assert_eq!(data["due"], "Nothing due");
    }

    #[test]
    fn each_task_is_the_glances_own_line_beside_the_glances_mark_done() {
        let task = GlanceTask {
            id: "t1".to_owned(),
            title: "Call the bank".to_owned(),
            due: Some("due today".to_owned()),
            due_time: Some("15:00".to_owned()),
            overdue: true,
            streak: None,
            emoji: None,
        };
        let shown = entry(GlanceMoment { tasks: vec![task], due: 1, overdue: 1, ..moment("2026-10-25T09:00:00Z") });
        let data = data(&shown, at("2026-10-25T16:00:00Z"));
        let card = &data["tasks"][0];
        assert_eq!(card["id"], "t1");
        assert_eq!(card["title"], shown.tasks[0].title);
        assert_eq!(card["detail"], shown.tasks[0].detail);
        assert_eq!(card["shown"], true);
        assert_eq!(card["colour"], "Attention");
        assert_eq!(card["done"], shown.mark_done);
        assert_eq!(card["done"], "Mark Done", "Title Case, as Windows writes a button");
    }

    #[test]
    fn every_part_of_today_is_on_the_medium_card() {
        use lumenna_records::glance::{GlancePart, widgets};
        let binding = |part: GlancePart| match part {
            GlancePart::Headline => &["${headline.title}", "${timer.text}"][..],
            GlancePart::Next => &["${next.text}"],
            GlancePart::AllDay => &["${all_day.text}"],
            GlancePart::Due => &["${due}"],
            GlancePart::Tasks => &["${tasks}"],
            GlancePart::Energy => &["${energy}", "${check_in}", "energy-today"],
            GlancePart::NewTask => &["${new_task}", "new-task"],
        };
        let today = widgets().into_iter().max_by_key(|widget| widget.parts.len()).unwrap();
        for part in today.parts {
            for text in binding(part) {
                assert!(MEDIUM.contains(text), "{part:?} is drawn from {text}");
            }
        }
        let shown = entry(GlanceMoment { energy: "low".to_owned(), ..moment("2026-10-25T09:00:00Z") });
        let data = data(&shown, at("2026-10-25T09:00:00Z"));
        assert_eq!(data["energy"], "Energy, Low today");
        assert_eq!(data["check_in"], "Energy Today");
        assert_eq!(launching(LAUNCH, r#"{"id":"energy-today"}"#).as_deref(), Some("energy-today"));
    }

    #[test]
    fn only_mark_done_with_a_task_completes_one() {
        assert_eq!(completing(COMPLETE, r#"{"id":"t1"}"#).as_deref(), Some("t1"));
        assert_eq!(completing("open", r#"{"id":"t1"}"#), None);
        assert_eq!(completing(COMPLETE, "{}"), None);
        assert_eq!(completing(COMPLETE, "not json"), None);
    }

    #[test]
    fn new_task_is_on_the_medium_card_named_as_the_core_names_it_and_starts_only_a_launch_shortcut() {
        assert!(MEDIUM.contains(&format!("\"verb\": \"{LAUNCH}\"")), "New Task sends the verb taken back");
        assert!(!SMALL.contains(LAUNCH), "Now has no New Task: its parts are the core's");
        let data = data(&entry(moment("2026-10-25T09:00:00Z")), at("2026-10-25T09:00:00Z"));
        assert_eq!(data["new_task"], "New Task");
        assert_eq!(launching(LAUNCH, r#"{"id":"new-task"}"#).as_deref(), Some("new-task"));
        assert_eq!(launching(LAUNCH, r#"{"id":"--profile"}"#), None, "only a way in the core has");
        assert_eq!(launching(COMPLETE, r#"{"id":"new-task"}"#), None);
    }
}
