//! A listing as shown: folded, its level said where it changes, and which row is in hand.

use std::collections::BTreeSet;

use lumenna_records::{Action, ActionKind, Question, Subject, RowView, Rows};
pub use lumenna_records::{Asks, Offered};
use serde::{Deserialize, Serialize};

/// One row of a list.
#[boltffi::data]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// The row, `expanded` set when something is under it. In a view its `actions` are empty:
    /// they are `actions`, in short.
    pub row: RowView,
    /// What names this row in the list: its record's `row.id`, and where the list has the record
    /// again (a task that starts one day and is due another, in Upcoming) `<id>@<day>` for each
    /// after its first, `<day>` being the heading it is under. A list keys its rows by this and hands it back as the row in hand
    /// (`Event::Focus`, `ActingOn::Row`), which `ViewModel::focus` holds too; `row.id` is what the
    /// row is of.
    #[serde(default)]
    pub key: String,
    /// Folded away under a collapsed row. A tree control that folds by itself takes every row
    /// and the expanded states; a flat list shows only the rows not hidden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// "level 2", where the level differs from the row shown before; depth said as
    /// indentation says nothing in speech, and said on every row it says too much.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// The row's actions, in order, as places in the list's `offered`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<u32>,
    /// Whether it heads the rows beneath it (a project's section, a day of what is coming, a
    /// heading of the time report), for a screen reader to name it a heading: the core's, by
    /// its role, never a shell's test of the row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub heading: bool,
}

/// The actions `items` offer, each once, and each item's as places among them.
pub fn offer(items: &mut [Item]) -> Vec<Offered> {
    let mut offered: Vec<Offered> = Vec::new();
    let mut places: std::collections::HashMap<Offered, u32> = std::collections::HashMap::new();
    for item in items {
        item.actions = item
            .row
            .actions
            .iter()
            .map(|action| {
                let short = Offered::of(action);
                *places.entry(short.clone()).or_insert_with(|| {
                    offered.push(short);
                    u32::try_from(offered.len() - 1).unwrap_or(u32::MAX)
                })
            })
            .collect();
    }
    offered
}

/// Every row of `rows`, with what `folded` names folded away and marked hidden.
#[must_use]
pub fn items(rows: &Rows, folded: &BTreeSet<String>) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::with_capacity(rows.rows.len());
    let mut hidden_below: Option<u32> = None;
    let mut previous = 0;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut under = "";
    for (index, row) in rows.rows.iter().enumerate() {
        if row.depth == 0 {
            under = &row.id;
        }
        let key = if seen.insert(&row.id) { row.id.clone() } else { format!("{}@{under}", row.id) };
        if hidden_below.is_some_and(|depth| row.depth <= depth) {
            hidden_below = None;
        }
        let hidden = hidden_below.is_some();
        let parent = rows.rows.get(index + 1).is_some_and(|next| next.depth > row.depth);
        let collapsed = parent && folded.contains(&row.id);
        if collapsed && !hidden {
            hidden_below = Some(row.depth);
        }
        let mut row = row.clone();
        if parent {
            row.expanded = Some(!collapsed);
            let subject = row.actions.first().map_or(Subject::Task, |a| a.subject);
            row.actions.push(fold_action(subject, &row.id, collapsed));
        }
        let level = (!hidden && row.depth != previous).then(|| lumenna_records::words::level(row.depth));
        if !hidden {
            previous = row.depth;
        }
        let heading = is_heading(&row.role);
        items.push(Item { row, key, hidden, level, actions: Vec::new(), heading });
    }
    items
}

/// What the row `key` ([`Item::key`]) is of: its record's own identifier, whichever of its rows
/// in the list it is.
pub(crate) fn record_of(key: &str) -> &str {
    key.split_once('@').map_or(key, |(record, _)| record)
}

/// Whether a row of `role` heads the rows beneath it: a section or a group.
#[must_use]
pub fn is_heading(role: &str) -> bool {
    role == lumenna_records::types::role_name(lumenna_core::row::Role::Section) || role == lumenna_records::types::role_name(lumenna_core::row::Role::Group)
}

/// Expand or Collapse, for a row with something under it: what it is done to is the row `target`
/// names, a `subject`'s. The list's, the sidebar's and the day's rows fold alike.
pub(crate) fn fold_action(subject: Subject, target: &str, collapsed: bool) -> Action {
    let (kind, title) = if collapsed { (ActionKind::Expand, "Expand") } else { (ActionKind::Collapse, "Collapse") };
    let mut action = Action::new(kind, subject, title, target.to_owned());
    action.question = Question::Immediate;
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, depth: u32) -> RowView {
        RowView { id: id.to_owned(), depth, title: id.to_owned(), ..RowView::default() }
    }

    fn rows(list: &[(&str, u32)]) -> Rows {
        Rows { rows: list.iter().map(|(id, depth)| row(id, *depth)).collect(), ..Rows::default() }
    }

    #[test]
    fn a_folded_row_hides_everything_under_it_and_nothing_after() {
        let rows = rows(&[("a", 0), ("b", 1), ("c", 2), ("d", 0)]);
        let folded = BTreeSet::from(["a".to_owned()]);
        let shown: Vec<_> = items(&rows, &folded).into_iter().filter(|i| !i.hidden).map(|i| i.row.id).collect();
        assert_eq!(shown, ["a", "d"]);
    }

    #[test]
    fn the_level_is_said_only_where_it_changes_from_the_row_shown_before() {
        let rows = rows(&[("a", 0), ("b", 1), ("c", 1), ("d", 0)]);
        let levels: Vec<_> = items(&rows, &BTreeSet::new()).into_iter().map(|i| i.level).collect();
        assert_eq!(levels, [None, Some("level 2".to_owned()), None, Some("level 1".to_owned())]);
    }

    #[test]
    fn the_level_after_a_fold_is_said_against_the_row_shown_before() {
        let rows = rows(&[("a", 0), ("b", 1), ("c", 2), ("d", 1)]);
        let folded = BTreeSet::from(["b".to_owned()]);
        let items = items(&rows, &folded);
        assert!(items[2].hidden);
        assert_eq!(items[2].level, None);
        assert_eq!(items[3].level, None, "level 2, as b was");
    }

    #[test]
    fn a_row_with_something_under_it_offers_collapse_and_says_it_is_expanded() {
        let rows = rows(&[("a", 0), ("b", 1)]);
        let shown = items(&rows, &BTreeSet::new());
        assert_eq!(shown[0].row.expanded, Some(true));
        assert_eq!(shown[0].row.actions.last().map(|a| a.kind), Some(ActionKind::Collapse));
        assert_eq!(shown[1].row.expanded, None);
    }
}
