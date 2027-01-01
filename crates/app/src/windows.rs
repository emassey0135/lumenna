//! What a window beside this one is opened to show: New Window, as this one is, and a row's or a place's
//! Open in New Window.
//!
//! It goes to the shell as text (`Effect::Window`), which it opens a window with and hands back as that
//! window's first event (`Event::Window`): a platform that keeps what a window was asked for keeps text.
//! The first line is the place, as [`Place::id`] writes it, so a place's own text is one too; each line
//! after it is a word and what it says.

use crux_core::Command;
use crux_core::render::render;
use jiff::civil::Date;
use lumenna_core::period::Period;
use lumenna_records::places::{Place, SidebarEntry, SidebarKind};
use lumenna_records::{Action, ActionKind, Question, Subject};
use serde::{Deserialize, Serialize};

use crate::model::Screen;
use crate::{Effect, Event};

/// A window for the shell to open beside the one that asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewWindow {
    /// What it shows, to be handed back as its first event (`Event::Window`).
    pub shows: String,
    /// The screen that asked.
    pub screen: u32,
}

impl crux_core::capability::Operation for NewWindow {
    type Output = ();
}

/// What a window shows, apart from its text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Shows {
    /// The place, by its text.
    place: String,
    /// The day Today shows, or one in what Weeks and Months does; none follows the clock.
    day: Option<Date>,
    /// Which Weeks and Months shows.
    period: Option<Period>,
    /// The filter typed over the place.
    filter: Option<String>,
    /// The row in hand.
    row: Option<String>,
}

impl Shows {
    fn text(&self) -> String {
        let said = [
            ("day", self.day.map(|day| day.to_string())),
            ("period", self.period.map(|period| period.as_str().to_owned())),
            // One line, whatever was pasted into it, and otherwise as typed: spaces count inside quotation marks.
            ("filter", self.filter.as_ref().map(|filter| filter.replace(['\n', '\r'], " "))),
            ("row", self.row.clone()),
        ];
        let lines = said.into_iter().filter_map(|(word, says)| Some(format!("\n{word} {}", says?)));
        std::iter::once(self.place.clone()).chain(lines).collect()
    }

    fn read(text: &str) -> Self {
        let mut lines = text.lines();
        let mut shows = Self { place: lines.next().unwrap_or_default().to_owned(), ..Self::default() };
        for (word, says) in lines.filter_map(|line| line.split_once(' ')) {
            match word {
                "day" => shows.day = says.parse().ok(),
                "period" => shows.period = Period::read(says),
                "filter" => shows.filter = Some(says.to_owned()),
                "row" => shows.row = Some(says.to_owned()),
                _ => {}
            }
        }
        shows
    }

    /// The day, the week or the month a row's Show the Day opens, by its target.
    fn of_day(target: &str) -> Option<Self> {
        Some(match lumenna_records::period::opened(target) {
            Some((period, day)) => Self { place: Place::Weeks.id(), day: Some(day), period: Some(period), ..Self::default() },
            None => Self { place: Place::Today.id(), day: Some(target.parse().ok()?), ..Self::default() },
        })
    }
}

/// Whether a window opened to show `shows` keeps a row in hand: where that is a task's
/// (`ViewModel::details`), a shell that shows its details only once they are opened opens them too.
#[must_use]
pub fn keeps_row(shows: &str) -> bool {
    Shows::read(shows).row.is_some()
}

/// Open in New Window, of what `shows` says.
fn open(shows: &Shows) -> Action {
    let mut action = Action::new(ActionKind::OpenWindow, Subject::Place, "Open in New Window", shows.text());
    action.question = Question::Immediate;
    action
}

/// Adds Open in New Window to a row whose `actions` open something with a list of its own, a project or a
/// day, after the one that opens it here. A task's or a block's details are beside it in New Window, which
/// keeps the row in hand.
pub(crate) fn offer(actions: &mut Vec<Action>) {
    let found = actions.iter().enumerate().find_map(|(at, action)| {
        let shows = match (action.kind, action.subject) {
            (ActionKind::OpenProject, _) => Shows { place: format!("project:{}", action.target), ..Shows::default() },
            (ActionKind::ShowDay, Subject::Day) => Shows::of_day(&action.target)?,
            _ => return None,
        };
        Some((at, shows))
    });
    if let Some((at, shows)) = found {
        actions.insert(at + 1, open(&shows));
    }
}

/// Adds it to each place of the sidebar, after the place's own.
pub(crate) fn offer_places(entries: &mut [SidebarEntry]) {
    for entry in entries {
        if let SidebarKind::Place(place) = &entry.kind {
            entry.actions.push(open(&Shows { place: place.id(), ..Shows::default() }));
        }
    }
}

/// Has the shell open a window that `shows` what it says.
pub(crate) fn ask(shows: String) -> Command<Effect, Event> {
    Command::notify_shell(NewWindow { shows, screen: 0 }).into()
}

impl Screen {
    /// What New Window opens: the place shown as it is, its row in hand with it.
    pub(crate) fn as_window(&self) -> String {
        let place = self.place();
        let (day, period) = match place {
            Place::Today => (self.day, None),
            Place::Weeks => (self.weeks.day, Some(self.period())),
            _ => (None, None),
        };
        Shows { place: place.id(), day, period, filter: self.filter.clone(), row: self.focus.clone() }.text()
    }

    /// Shows what the window drawing this screen was opened for: today, where its place has gone. Nothing is
    /// said, since a window says its own name as it opens.
    pub(crate) fn show_window(&mut self, text: &str) -> Command<Effect, Event> {
        let shows = Shows::read(text);
        self.open = None;
        let place = Place::of_id(&shows.place).and_then(|place| match &self.store {
            Some(store) => place.found(&store.snapshot).ok(),
            None => Some(place),
        });
        let Some(place) = place else {
            self.go(Place::Today);
            return render();
        };
        let today = self.store.as_ref().map(|store| store.now.date());
        self.go(place.clone());
        match place {
            Place::Today if shows.day.is_some() && shows.day != today => drop(self.show_day(shows.day)),
            Place::Weeks => drop(self.show_period(shows.period.unwrap_or(self.period()), shows.day)),
            _ => {}
        }
        if shows.filter.is_some() {
            self.filter = shows.filter;
            self.read_filter();
            self.settle();
        }
        if let Some(row) = &shows.row {
            self.hold(row);
        }
        render()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_window_shows_reads_back_from_its_text() {
        let whole = Shows {
            place: "weeks".to_owned(),
            day: Some(jiff::civil::date(2026, 12, 31)),
            period: Some(Period::Quarter),
            filter: Some("p1 & #\"Home Office\"".to_owned()),
            row: Some("week:2026-12-28".to_owned()),
        };
        assert_eq!(Shows::read(&whole.text()), whole);
        let place = Shows { place: "project:x".to_owned(), ..Shows::default() };
        assert_eq!(place.text(), "project:x", "a place's own text");
        assert_eq!(Shows::read("project:x"), place);
        assert!(keeps_row(&whole.text()) && !keeps_row("project:x"));
    }

    #[test]
    fn a_filter_of_several_lines_is_kept_as_one() {
        let shows = Shows { place: "tasks".to_owned(), filter: Some("p1\nrow x".to_owned()), ..Shows::default() };
        assert_eq!(Shows::read(&shows.text()).filter.as_deref(), Some("p1 row x"));
        assert_eq!(Shows::read(&shows.text()).row, None);
        let spaced = Shows { place: "tasks".to_owned(), filter: Some("search:\"buy  milk\" ".to_owned()), ..Shows::default() };
        assert_eq!(Shows::read(&spaced.text()), spaced, "spaces as typed");
    }
}
