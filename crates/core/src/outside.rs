//! What a block opens outside Lumenna: the place it is at, in the platform's maps, and the link
//! that joins a meeting held elsewhere.
//!
//! Opened and nothing more. Lumenna hosts no meeting, looks no address up, and sends neither
//! anywhere until the person presses the action; what is opened then sees it, as it would had they
//! typed it there.

/// What clears a place or a link, beside an empty line.
pub const NONE: &str = "none";

/// What a link that is not one is refused with.
pub const NOT_A_LINK: &str =
    "a link has to be a web address, such as https://example.com/meeting, or a phone number to call, such as tel:+15551234567";

/// The schemes a block may open. A link comes from other devices, and from invitations and
/// calendars, so nothing that could run a program or read a file on this one is opened.
const SCHEMES: [&str; 3] = ["https", "http", "tel"];

/// Reads what was given for a place: one line, trimmed; `None` for an empty one or "none".
#[must_use]
pub fn place(given: &str) -> Option<String> {
    let line = given.split_whitespace().collect::<Vec<_>>().join(" ");
    (!line.is_empty() && !line.eq_ignore_ascii_case(NONE)).then_some(line)
}

/// Reads what was given for a link: a web address, with or without its `https://`, or a `tel:`
/// number; `None` for an empty line or "none".
///
/// # Errors
///
/// [`NOT_A_LINK`] for anything else.
pub fn link(given: &str) -> Result<Option<String>, &'static str> {
    let given = given.trim();
    if given.is_empty() || given.eq_ignore_ascii_case(NONE) {
        return Ok(None);
    }
    let written = if given.contains("://") || scheme(given).is_some_and(|s| s == "tel") { given.to_owned() } else { format!("https://{given}") };
    if opens(&written) { Ok(Some(written)) } else { Err(NOT_A_LINK) }
}

/// Whether a stored link may be opened: what [`link`] takes. One a newer build or a calendar put
/// there that is not is kept and said, never opened.
#[must_use]
pub fn opens(link: &str) -> bool {
    if link.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some(scheme) = scheme(link).filter(|scheme| SCHEMES.contains(&scheme.as_str())) else { return false };
    let rest = &link[scheme.len() + 1..];
    if scheme == "tel" {
        return rest.chars().any(|c| c.is_ascii_digit()) && rest.chars().all(|c| c.is_ascii_alphanumeric() || "+-.()*#,;=".contains(c));
    }
    // Its host: what is between the slashes and what follows, without who signs in or the port.
    let Some(rest) = rest.strip_prefix("//") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default();
    if let Some(host) = host.strip_prefix('[') {
        return host.split_once(']').is_some_and(|(address, _)| address.parse::<std::net::Ipv6Addr>().is_ok());
    }
    let host = host.split(':').next().unwrap_or_default();
    host == "localhost" || (host.contains('.') && host.split('.').all(|part| !part.is_empty()))
}

/// `link` as a device is handed it to open, its scheme in lowercase as every platform compares it;
/// none for one that is not opened ([`opens`]).
#[must_use]
pub fn address(link: &str) -> Option<String> {
    let scheme = scheme(link).filter(|_| opens(link))?;
    Some(format!("{scheme}{}", &link[scheme.len()..]))
}

/// The scheme `text` begins with, in lowercase; none for a host and its port ("example.com:80").
fn scheme(text: &str) -> Option<String> {
    let (scheme, _) = text.split_once(':')?;
    (!scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphabetic())).then(|| scheme.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_a_web_address_with_or_without_its_scheme_or_a_number_to_call() {
        for (given, kept) in [
            ("https://meet.example.com/abc?x=1#y", "https://meet.example.com/abc?x=1#y"),
            (" meet.example.com/abc ", "https://meet.example.com/abc"),
            ("example.com:8443/room", "https://example.com:8443/room"),
            ("tel:+1-555-123-4567,,99#", "tel:+1-555-123-4567,,99#"),
            ("HTTPS://Example.com", "HTTPS://Example.com"),
            ("https://[2001:db8::1]:8443/room", "https://[2001:db8::1]:8443/room"),
        ] {
            assert_eq!(link(given), Ok(Some(kept.to_owned())), "{given}");
        }
        assert_eq!(link(""), Ok(None));
        assert_eq!(link(" None "), Ok(None));
    }

    #[test]
    fn nothing_that_could_run_or_read_something_here_is_a_link() {
        for given in ["https://[", "https://[]", "https://[room]/x", "https://[::1", "file:///etc/passwd", "javascript:alert(1)", "ms-settings://x", "https://", "https://a b.com", "my room", "tel:", "https://user@", "smb://host/x", "https:evil"] {
            assert_eq!(link(given), Err(NOT_A_LINK), "{given}");
        }
        assert_eq!(address("HTTPS://Example.com/Room").as_deref(), Some("https://Example.com/Room"));
        assert_eq!(address("file:///etc/passwd"), None);
        assert!(!opens("meet.example.com"), "stored without its scheme, it is nobody's to guess at");
    }

    #[test]
    fn a_place_is_one_line() {
        assert_eq!(place("  Smith Hall,\n room 2 "), Some("Smith Hall, room 2".to_owned()));
        assert_eq!(place("none"), None);
    }
}
