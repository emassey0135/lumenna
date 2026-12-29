//! Opening a block's place in the platform's maps: the addresses that do it, and what is said where
//! a device has nothing for one. What a place and a link may be is `lumenna_core::outside`'s.

use serde::{Deserialize, Serialize};

/// The maps a device opens a place in.
#[boltffi::data]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Maps {
    /// Apple's Maps.
    Apple,
    /// Whichever map app the person chose on Android, asked by a `geo:` address.
    Android,
    /// GNOME Maps, else a browser.
    Gnome,
    /// A map in the browser, for a device with no maps of its own.
    #[default]
    Web,
}

/// The addresses that show `place` in `maps`, the best first: a device opens the first it has
/// something for.
#[must_use]
pub fn map_links(place: &str, maps: Maps) -> Vec<String> {
    let query = encoded(place);
    let web = format!("https://www.google.com/maps/search/?api=1&query={query}");
    match maps {
        Maps::Apple => vec![format!("maps://?q={query}"), format!("https://maps.apple.com/?q={query}")],
        Maps::Android => vec![format!("geo:0,0?q={query}"), web],
        Maps::Gnome => vec![format!("maps:q={query}"), web],
        Maps::Web => vec![web],
    }
}

/// `text` as a part of a web address: every byte but a letter, a digit and `-._~` as `%XX`.
fn encoded(text: &str) -> String {
    use std::fmt::Write as _;
    text.bytes().fold(String::with_capacity(text.len()), |mut out, byte| {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
        out
    })
}

/// Said where nothing on this device shows a place on a map.
#[must_use]
pub fn no_map(place: &str) -> String {
    format!("Nothing on this device can show {place} on a map.")
}

/// Said where nothing on this device opens a link.
#[must_use]
pub fn no_opener(link: &str) -> String {
    format!("Nothing on this device can open {link}.")
}

/// Refused of a link this build does not open: one from a newer build, or a calendar's of its own.
#[must_use]
pub fn unopened(link: &str) -> String {
    format!("Lumenna does not open links such as {link}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_encoded_whole_for_each_maps() {
        assert_eq!(map_links("Café & bar", Maps::Android)[0], "geo:0,0?q=Caf%C3%A9%20%26%20bar");
        assert!(map_links("a", Maps::Apple).iter().all(|link| link.contains("q=a")));
    }
}
