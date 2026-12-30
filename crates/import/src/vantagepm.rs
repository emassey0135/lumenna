//! VantagePM's CSV, as its own code writes it
//! (<https://github.com/blindgeek1989/Vantage-PM>, `exportCSV`).
//!
//! It is any CSV ([`columns`](crate::columns)), but for columns that hold something else than their names
//! say anywhere else: its hours are those worked and not an estimate, and of its comments and
//! dependencies there is only how many.

use crate::table::Table;

const HEADER: [&str; 13] = ["ID", "Name", "Project", "Assignee", "Priority", "Status", "Due", "Progress", "Recurring", "Color", "Hours", "Comments", "Dependencies"];

/// Whether `row` is the header of one: the whole of it, since any list may have a few of these.
pub(crate) fn is_header(row: &[String]) -> bool {
    row.iter().map(|name| name.trim()).eq(HEADER)
}

/// `table` with what says nothing left empty (no progress, or all of a task done; no hours), and what its
/// columns are where their names do not say, as the person would answer.
pub(crate) fn told(mut table: Table) -> (Table, Vec<String>) {
    let at = |name: &str| HEADER.iter().position(|held| *held == name).unwrap_or_default();
    let (status, progress, hours) = (at("Status"), at("Progress"), at("Hours"));
    for row in &mut table.rows {
        match row[progress].trim() {
            "" | "0" => row[progress].clear(),
            "100" if row[status].trim() == "Done" => row[progress].clear(),
            done => row[progress] = format!("{done}%"),
        }
        if row[hours].trim() == "0" {
            row[hours].clear();
        }
    }
    table.header[hours] = "Hours Worked".to_owned();
    let answers = ["Assignee=own", "Progress=own", "Hours Worked=own", "Color=leave", "Comments=leave", "Dependencies=leave"];
    (table, answers.map(str::to_owned).to_vec())
}
