//! The exports a settings screen offers, each with what it is for and what its file is called.

use crate::types::ExportFormat;

/// The exports Settings offers, with what each is for and the extension its file takes.
#[derive(Debug, Clone, Copy)]
pub struct Export {
    /// What it writes.
    pub format: ExportFormat,
    /// Its button's text, plain: each toolkit marks the mnemonic its own way (`marked`).
    pub label: &'static str,
    /// The letter that is its mnemonic.
    pub key: char,
    /// The extension its file takes.
    pub extension: &'static str,
}

/// The exports Settings offers, with what each is for.
pub const EXPORTS: [Export; 5] = [
    Export {
        format: ExportFormat::Json,
        label: "Export JSON, Complete, Can Be Imported...",
        key: 'J',
        extension: "json",
    },
    Export { format: ExportFormat::Markdown, label: "Export a Markdown Checklist...", key: 'M', extension: "md" },
    Export { format: ExportFormat::Org, label: "Export an Org Outline...", key: 'O', extension: "org" },
    Export { format: ExportFormat::Ics, label: "Export a Calendar File of Your Blocks...", key: 'C', extension: "ics" },
    Export { format: ExportFormat::TodoTxt, label: "Export a todo.txt List...", key: 'L', extension: "txt" },
];

/// The extension a backup's file takes, as the store names it, without its dot.
pub const BACKUP: &str = "lumbak";

/// The extensions of what can be read in: a complete export, a backup, and what other task managers
/// write (a CSV, a todo.txt, a ZIP), or a calendar. What a file is is told from what it holds, never from these.
pub const IMPORTABLE: [&str; 7] = ["json", BACKUP, "ics", "csv", "tsv", "txt", "zip"];

/// The name of the file an event is shared as: its title, without what some system's file names cannot
/// hold and no longer than one likes.
#[must_use]
pub fn event_name(title: &str) -> String {
    let kept: String = title.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { ' ' } else { c }).take(60).collect();
    let words = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    // A dot begins a hidden file, and ends none on Windows.
    let name = words.trim_matches(['.', ' ']);
    // And these name Windows' devices, whatever follows the dot.
    let device = ["CON", "PRN", "AUX", "NUL"].iter().any(|device| name.eq_ignore_ascii_case(device))
        || (name.len() == 4 && name.is_ascii() && ["COM", "LPT"].iter().any(|port| name[..3].eq_ignore_ascii_case(port)));
    if name.is_empty() || device { "Event.ics".to_owned() } else { format!("{name}.ics") }
}

/// The file name an export is offered under, dated: "Lumenna 2026-10-04.json".
pub fn export_name(format: ExportFormat, today: jiff::civil::Date) -> String {
    let extension = EXPORTS.iter().find(|e| e.format == format).map_or("txt", |e| e.extension);
    format!("Lumenna {today}.{extension}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_events_file_is_named_for_it_as_any_system_can_name_one() {
        assert_eq!(event_name("Dentist"), "Dentist.ics");
        assert_eq!(event_name("Q1/Q2: plan? \u{7}\n\"now\""), "Q1 Q2 plan now.ics");
        assert_eq!(event_name("..."), "Event.ics");
        assert_eq!(event_name("com1"), "Event.ics");
        assert_eq!(event_name(&"é".repeat(300)), format!("{}.ics", "é".repeat(60)));
    }
}
