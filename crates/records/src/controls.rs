//! The controls a platform offers outside the app, each a press with no screen behind it:
//! Control Center's on the iPhone, the Mac and the Apple Watch, Android's Quick Settings tiles, a
//! watch's tile button and complication. Which there are, their words, and what the timer's
//! control shows and does are worked out here once, so no platform decides what a press starts.

use jiff::ZonedDateTime;
use lumenna_core::snapshot::Snapshot;
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::glance::GlanceTimer;

/// What kind of control a platform draws.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    /// On or off, as the store says: the timer.
    Toggle,
    /// A press that opens the app somewhere: its `id` is a launch shortcut's.
    Button,
}

/// A control every platform that has them offers, as its gallery lists it.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Control {
    /// What the platform knows it by: "timer", or a launch shortcut's id ("new-task").
    pub id: String,
    /// Its name, in Title Case: "Timer".
    pub name: String,
    /// The same in sentence case.
    pub sentence: String,
    /// What it does, for the gallery's second line.
    pub description: String,
    /// Whether it is a toggle or a button.
    pub kind: ControlKind,
}

/// Every control, in the order a gallery lists them: the timer, then New Task and Energy Today,
/// whose words are their launch shortcuts'.
#[must_use]
pub fn controls() -> Vec<Control> {
    let timer = Control {
        id: "timer".to_owned(),
        name: "Timer".to_owned(),
        sentence: "Timer".to_owned(),
        description: "Starts on what to work on now, or stops the timer running".to_owned(),
        kind: ControlKind::Toggle,
    };
    let buttons = crate::launch::launch_shortcuts().into_iter().filter(|s| s.id == "new-task" || s.id == "energy-today").map(|s| Control {
        id: s.id,
        name: s.title,
        sentence: s.sentence,
        description: s.description,
        kind: ControlKind::Button,
    });
    std::iter::once(timer).chain(buttons).collect()
}

/// What the timer's control shows now, and what a press does (`Lumenna::toggle_timer`): with a
/// timer running, it stops that one; else it starts on the first of What Should I Work On?'s
/// choices, as choosing it there would.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerControl {
    /// Whether a timer runs: the toggle's state.
    pub running: bool,
    /// What it says beside its name: the task whose timer runs; else what a press would start;
    /// else why nothing would be.
    pub detail: String,
    /// What a press does, in Title Case: "Stop Timer" or "Start Timer".
    pub action: String,
    /// The same in sentence case.
    pub action_sentence: String,
    /// Whether a press does anything: not when nothing runs and nothing can be started.
    pub enabled: bool,
    /// The timer running, as a glance has it (`GlanceTimer`): when it counts from, and when its
    /// planned length runs out, for a tray, a menu bar item, a Live Activity or an ongoing
    /// notification to count. None while nothing runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timer: Option<GlanceTimer>,
}

/// The sitting whose timer runs, if one does.
#[must_use]
pub fn running_sitting(snapshot: &Snapshot) -> Option<String> {
    snapshot.assignments.values().find(|a| a.running_since.is_some()).map(|a| a.id.to_string())
}

/// What is said when a timer was asked of that is not there: pausing or stopping "the timer"
/// with none running.
pub const NOTHING_RUNNING: &str = "No timer is running.";

/// The timer as it is at `now`, as an assistant asks of it: running, on which task, and how long
/// it has logged so far; else what pressing the timer's control would start, or why nothing
/// would. The sitting (`assignment`) is empty with none running.
///
/// # Errors
///
/// If the day cannot be worked out.
pub fn timer_now(snapshot: &Snapshot, now: &ZonedDateTime) -> Result<crate::Timer> {
    if let Some(sitting) = snapshot.assignments.values().find(|a| a.running_since.is_some()) {
        let task = snapshot.tasks.get(&sitting.task_id).map(|t| t.title.clone()).unwrap_or_default();
        let since = sitting.running_since.map_or(0, |since| now.timestamp().duration_since(since).as_mins().max(0));
        let minutes = sitting.accumulated_mins.saturating_add(u32::try_from(since).unwrap_or(u32::MAX));
        let left_secs = sitting.left_secs(now.timestamp());
        let so_far = crate::words::duration(minutes);
        let announcement = match (left_secs, sitting.planned_mins) {
            (Some(left), Some(planned)) => format!(
                "The timer is running on {task}: {so_far} so far, {} of {}.",
                crate::words::left(left),
                crate::words::duration(planned)
            ),
            _ => format!("The timer is running on {task}: {so_far} so far."),
        };
        return Ok(crate::Timer {
            announcement,
            notices: Vec::new(),
            changed: false,
            assignment: sitting.id.to_string(),
            minutes,
            capped: false,
            running: true,
            planned_mins: sitting.planned_mins,
            left_secs,
            runs_out_at: sitting.runs_out_at().map(|at| at.to_string()),
        });
    }
    let control = timer_control(snapshot, now)?;
    let announcement = if control.enabled {
        format!("{NOTHING_RUNNING} Starting it would start on {}.", control.detail)
    } else {
        format!("{NOTHING_RUNNING} Nothing would start: {}", control.detail)
    };
    Ok(crate::Timer {
        announcement,
        notices: Vec::new(),
        changed: false,
        assignment: String::new(),
        minutes: 0,
        capped: false,
        running: false,
        planned_mins: None,
        left_secs: None,
        runs_out_at: None,
    })
}

/// The timer's control at `now`.
///
/// # Errors
///
/// If the day cannot be worked out.
pub fn timer_control(snapshot: &Snapshot, now: &ZonedDateTime) -> Result<TimerControl> {
    let control = |running: bool, detail: String, action: &str, enabled: bool| TimerControl {
        running,
        detail,
        action: action.to_owned(),
        action_sentence: crate::fields::sentence_case(action.to_owned()),
        enabled,
        timer: None,
    };
    let running = snapshot.assignments.values().find(|a| a.running_since.is_some());
    if let Some(sitting) = running {
        let task = snapshot.tasks.get(&sitting.task_id).map(|t| t.title.clone()).unwrap_or_default();
        let timer = crate::glance::timeline(snapshot, now, now.timestamp())?.into_iter().next().and_then(|moment| moment.timer);
        return Ok(TimerControl { timer, ..control(true, task, "Stop Timer", true) });
    }
    let choices = crate::choices::what_now(snapshot, now)?;
    Ok(match choices.choices.first() {
        Some(first) => control(false, first.title.clone(), "Start Timer", true),
        None => control(false, choices.announcement, "Start Timer", false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_controls_are_the_timer_then_new_task_in_its_launch_shortcuts_words() {
        let controls = controls();
        let ids: Vec<&str> = controls.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["timer", "new-task", "energy-today"]);
        let new_task = crate::launch::launch_shortcuts().into_iter().find(|s| s.id == "new-task").unwrap();
        assert_eq!((controls[1].name.as_str(), controls[1].kind), (new_task.title.as_str(), ControlKind::Button));
    }

    /// The text of `<string name="{name}">` in the Android resources file at `path`.
    fn android_string(path: &str, name: &str) -> String {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
        let strings = std::fs::read_to_string(&file).unwrap();
        let element = format!("<string name=\"{name}\">");
        let start = strings.find(&element).unwrap_or_else(|| panic!("no {name} in {path}")) + element.len();
        strings[start..start + strings[start..].find("</string>").unwrap()].replace(r"\'", "'")
    }

    #[test]
    fn android_names_its_controls_ahead_as_the_core_words_them() {
        // The Quick Settings tiles' manifest labels, before a tile is first drawn, and the watch's
        // complications as the complication picker lists them: sentence case, as Android's.
        for control in controls() {
            let name = format!("control_{}", control.id.replace('-', "_"));
            assert_eq!(android_string("apps/android/app/src/main/res/values/strings.xml", &name), control.sentence);
            if control.kind == ControlKind::Button {
                let name = format!("complication_{}", control.id.replace('-', "_"));
                assert_eq!(android_string("apps/android/wear/src/main/res/values/strings.xml", &name), control.sentence);
            }
        }
    }

    #[test]
    fn the_timer_with_nothing_running_and_nothing_to_start_says_so_and_names_no_sitting() {
        let snapshot = Snapshot::default();
        let now = jiff::civil::date(2026, 10, 25).at(10, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap();
        let timer = timer_now(&snapshot, &now).unwrap();
        assert!(!timer.running && timer.assignment.is_empty(), "{timer:?}");
        assert!(timer.announcement.starts_with("No timer is running. Nothing would start"), "{}", timer.announcement);
    }

    #[test]
    fn with_nothing_running_and_nothing_to_start_the_timer_says_why_and_does_nothing() {
        let snapshot = Snapshot::default();
        let now = jiff::civil::date(2026, 10, 25).at(10, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap();
        let control = timer_control(&snapshot, &now).unwrap();
        assert!(!control.running && !control.enabled, "{control:?}");
        assert_eq!(control.action, "Start Timer");
        assert!(!control.detail.is_empty(), "the reason nothing would start");
    }
}
