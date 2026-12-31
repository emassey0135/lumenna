//! How paired devices and exports are named and described.

use lumenna_records::DeviceView;

/// A paired device, as its line in the list reads: "Kitchen Mac, macos, last synced 5 minutes
/// ago" — its name, then its platform and the status the core words for every app.
pub fn parts(device: &DeviceView) -> crate::speech::Line {
    crate::speech::Line::of(device.name.clone(), std::iter::once(device.platform.clone()).chain(device.status.iter().cloned()).collect())
}

/// How long ago a timestamp was, as a person says it — the core's wording.
pub fn ago(timestamp: &str, now: jiff::Timestamp) -> String {
    lumenna_records::words::ago(timestamp, now)
}

pub use lumenna_records::exports::{EXPORTS, Export};

/// `text` with its mnemonic marked the way a toolkit marks one: `&` for Win32, `_` for GTK.
/// The marker goes before the first `key`; a marker already in the text is doubled, so it
/// shows as itself.
pub fn marked(text: &str, key: char, marker: char) -> String {
    let mut out = String::with_capacity(text.len() + 1);
    let mut placed = false;
    for c in text.chars() {
        if c == marker {
            out.push(marker);
        } else if c == key && !placed {
            out.push(marker);
            placed = true;
        }
        out.push(c);
    }
    out
}

/// The mnemonic of the command `id` where it is called `title`, `letters` a toolkit's own by id. A
/// command renamed as it goes (Go to Now, called This Week) may have no such letter left: then the
/// first of its name that is no other's in its menu.
pub fn mnemonic(id: &str, title: &str, letters: &[(&str, char)]) -> Option<char> {
    let of = |id: &str| letters.iter().find(|(key, _)| *key == id).map(|(_, letter)| *letter);
    let own = of(id)?;
    if title.contains(own) {
        return Some(own);
    }
    let menu = crate::keys::MENUS.iter().find(|menu| menu.items.contains(&id));
    let taken: Vec<char> = menu.iter().flat_map(|menu| menu.items).filter(|other| **other != id).filter_map(|other| of(other)).map(|c| c.to_ascii_lowercase()).collect();
    title.chars().find(|c| c.is_ascii_alphanumeric() && !taken.contains(&c.to_ascii_lowercase()))
}

pub use lumenna_records::exports::export_name;

#[cfg(test)]
mod tests {
    use super::*;
    use lumenna_records::ExportFormat;

    #[test]
    fn a_command_renamed_as_it_goes_has_a_mnemonic_of_its_own_in_its_menu() {
        let letters = [("previous-day", 'P'), ("go-to-now", 'o'), ("go-to-day", 'G'), ("what-now", 'W'), ("time-left", 'T'), ("energy-today", 'y'), ("go-today", 'h')];
        for title in ["Go to Now", "This Month"] {
            assert_eq!(mnemonic("go-to-now", title, &letters), Some('o'), "{title}");
        }
        for title in ["This Week", "This Quarter", "This Year"] {
            // The T is Time Left's; the h is another menu's.
            assert_eq!(mnemonic("go-to-now", title, &letters), Some('h'), "{title}");
        }
        assert_eq!(mnemonic("replan", "Replan from Now", &letters), None, "one the toolkit gives none has none");
    }

    fn device(this: bool, success: Option<&str>, error: Option<&str>) -> DeviceView {
        let mut view = DeviceView {
            name: "Kitchen Mac".to_owned(),
            platform: "macos".to_owned(),
            node_id: "ab12".to_owned(),
            this_device: this,
            paired_at: "2026-10-01T09:00:00Z".to_owned(),
            last_attempt: None,
            last_success: success.map(str::to_owned),
            last_error: error.map(str::to_owned),
            connected: None,
            schema_version: lumenna_core::model::SCHEMA_VERSION,
            status: Vec::new(),
            actions: Vec::new(),
            offered: Vec::new(),
        };
        view.status = lumenna_records::words::device_status(&view, now(), true);
        view
    }

    fn now() -> jiff::Timestamp {
        "2026-10-04T12:00:00Z".parse().unwrap()
    }

    #[test]
    fn a_device_says_when_it_last_synced() {
        let synced = device(false, Some("2026-10-04T11:55:00Z"), None);
        assert_eq!(parts(&synced).text, "Kitchen Mac, macos, last synced 5 minutes ago");
        assert_eq!(parts(&device(false, None, None)).text, "Kitchen Mac, macos, not synced yet");
        assert_eq!(parts(&device(true, None, None)).text, "Kitchen Mac, macos, this device");
    }

    #[test]
    fn a_failure_is_said_before_the_last_success() {
        let failed = device(false, Some("2026-10-03T12:00:00Z"), Some("timed out"));
        assert_eq!(parts(&failed).text, "Kitchen Mac, macos, last attempt failed: timed out, last synced 1 day ago");
    }

    #[test]
    fn time_ago_is_said_in_the_largest_whole_unit() {
        assert_eq!(ago("2026-10-04T11:59:30Z", now()), "just now");
        assert_eq!(ago("2026-10-04T11:59:00Z", now()), "1 minute ago");
        assert_eq!(ago("2026-10-04T09:00:00Z", now()), "3 hours ago");
        assert_eq!(ago("not a time", now()), "not a time");
    }

    #[test]
    fn an_export_is_named_by_its_day_and_format() {
        let today = "2026-10-04".parse().unwrap();
        assert_eq!(export_name(ExportFormat::Markdown, today), "Lumenna 2026-10-04.md");
        assert_eq!(export_name(ExportFormat::Ics, today), "Lumenna 2026-10-04.ics");
    }

    #[test]
    fn each_toolkit_marks_the_mnemonic_its_own_way() {
        assert_eq!(marked("Export a Markdown Checklist...", 'M', '&'), "Export a &Markdown Checklist...");
        assert_eq!(marked("Export a Markdown Checklist...", 'M', '_'), "Export a _Markdown Checklist...");
        assert_eq!(marked("Save_as & Close", 'C', '&'), "Save_as && &Close", "a marker in the text shows as itself");
    }

    #[test]
    fn every_export_has_its_mnemonic_letter_in_its_label() {
        for export in EXPORTS {
            assert!(export.label.contains(export.key), "{}", export.label);
        }
    }
}
