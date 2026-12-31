//! Links into Lumenna (`lumenna://`, `web+lumenna:` in a browser), from any app that can open one: a
//! launcher, a script, a shortcut, a widget. A platform hands the address over whole
//! as it does a launch (`Event::Launch`) and decides nothing.
//!
//! - `open/<launch>` opens what a launch shortcut or a search result does ([`crate::launch`],
//!   `task:<id>`, `project:<id>`); `open/new-task?text=…` fills the quick-add line, for the person to
//!   read back and add.
//! - `add?text=…` adds a task from each line, as quick add reads it. In a browser, where any page can
//!   open Lumenna's address with nothing asked, one without the token opens quick add on its line.
//! - `run/<operation>?<parameter>=…&token=…` runs an operation of the assistants' table
//!   ([`crate::automation`]: any but one that asks first). It needs this device's token, which the
//!   person turns on in the settings and gives to the app they set up.
//!
//! The token may be given with `add` too, and is then checked. x-callback-url's names work with each
//! (`x-callback-url/add?…`): of a link with the token, `x-success` is opened once it is done, with what
//! was answered for `run`, and `x-error` with why it was not. Of one without it neither is, `open`'s
//! among them, on every platform.
//!
//! **Nobody says who opened a link**, on any platform: a web page can, so what needs no token is what
//! a page could do no harm with, and a token is the only way to tell one app from another.

use serde::{Deserialize, Serialize};

use crate::automation::{Automated, AutomationGiven};
use crate::{LumennaError, Result};

/// Lumenna's scheme.
pub const SCHEME: &str = "lumenna";

/// The scheme a web app may take, all of whose begin so.
pub const WEB_SCHEME: &str = "web+lumenna";

/// The fewest letters a token has: one no page could come upon.
pub const SHORTEST_TOKEN: usize = 16;

/// Said where nothing on the device opens the address a link asked to be answered on.
pub const NOT_ANSWERED: &str = "The app that sent the link could not be opened";

/// The name the token goes by in a link.
const TOKEN: &str = "token";

/// What a link asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Linked {
    /// Open something: `Event::Launch`'s id.
    Open {
        /// What to open.
        launch: String,
        /// The quick-add line to start from, opening quick add.
        text: Option<String>,
    },
    /// Add a task from each line.
    Add {
        /// The lines.
        lines: Vec<String>,
        /// The token given with it, if any.
        token: String,
    },
    /// Run an operation of the assistants' table.
    Run {
        /// Its id.
        operation: String,
        /// Its parameters, as text.
        given: Vec<AutomationGiven>,
        /// The token given with it.
        token: String,
    },
}

/// A link, read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// What it asks for.
    pub what: Linked,
    /// What is opened once it is done.
    success: Option<String>,
    /// What is opened if it fails.
    error: Option<String>,
}

/// Whether `text` is a link into Lumenna, whatever it asks for, rather than a launch's id.
#[must_use]
pub fn is_link(text: &str) -> bool {
    text.trim().split_once(':').is_some_and(|(scheme, _)| [SCHEME, WEB_SCHEME].iter().any(|ours| scheme.eq_ignore_ascii_case(ours)))
}

/// Whether `text` is where the page a service is signed in to on came back to: an address of the app's own
/// name, as a platform that opens links hands it over.
#[must_use]
pub fn is_signed_in(text: &str) -> bool {
    text.trim().split_once(':').is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(crate::words::PACKAGE_ID))
}

/// Reads a link handed over by the platform.
///
/// # Errors
///
/// If it is not one of Lumenna's, or asks for nothing there is.
pub fn read(link: &str) -> Result<Link> {
    let not_ours = || LumennaError::new("That link is not one Lumenna can follow.");
    let (_, rest) = link.trim().split_once(':').filter(|_| is_link(link)).ok_or_else(not_ours)?;
    let rest = rest.split('#').next().unwrap_or_default().trim_start_matches('/');
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut parts = path.split('/').filter(|part| !part.is_empty()).map(decoded);
    let mut verb = parts.next().unwrap_or_default().to_lowercase();
    if verb == "x-callback-url" {
        verb = parts.next().unwrap_or_default().to_lowercase();
    }
    let named = parts.next();

    let mut given: Vec<AutomationGiven> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, text) = pair.split_once('=').unwrap_or((pair, ""));
            AutomationGiven { name: decoded(name), text: decoded(text) }
        })
        .collect();
    let mut take = |name: &str| given.iter().position(|one| one.name.eq_ignore_ascii_case(name)).map(|at| given.remove(at).text);
    let (success, error) = (take("x-success"), take("x-error"));
    // Said by x-callback-url's callers, and of no use here.
    let _ = (take("x-source"), take("x-cancel"));
    let token = take(TOKEN).unwrap_or_default();
    let what = match (verb.as_str(), named) {
        ("open", Some(launch)) => Linked::Open { launch, text: take("text").filter(|text| !text.trim().is_empty()) },
        ("add", None) => {
            let text = take("text").unwrap_or_default();
            let lines: Vec<String> = text.lines().map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()).collect();
            if lines.is_empty() {
                return Err(LumennaError::new("That link has no text to add."));
            }
            Linked::Add { lines, token }
        }
        ("run", Some(operation)) => Linked::Run { operation, token, given },
        _ => return Err(not_ours()),
    };
    Ok(Link { what, success, error })
}

/// The launch `link` opens, if that is all it asks: the platform's screens follow where that goes.
#[must_use]
pub fn launched(link: &str) -> Option<String> {
    match read(link).ok()?.what {
        Linked::Open { launch, text: None } => Some(launch),
        _ => None,
    }
}

impl Link {
    /// The address to open now that this was done (`done`: what to say of it, a name and a text
    /// each) or was not (its reason), if the link gave one.
    ///
    /// Asked only of a link that had this device's token: any page could have made another, and would
    /// have Lumenna open whatever app and file it likes, which no browser asked about.
    #[must_use]
    pub fn answer(&self, done: &Result<Vec<(String, String)>>) -> Option<String> {
        match done {
            Ok(said) => with(self.success.as_deref()?, said),
            Err(error) => with(
                self.error.as_deref()?,
                &[("errorCode".to_owned(), "1".to_owned()), ("errorMessage".to_owned(), error.message().to_owned())],
            ),
        }
    }
}

/// What a `run` link's operation answered, as its `x-success` is given it: a variable that holds
/// several has each on a line of its own.
#[must_use]
pub fn answered(automated: &Automated) -> Vec<(String, String)> {
    automated.values.iter().map(|value| (value.name.clone(), value.values.join("\n"))).collect()
}

/// The link that opens what `launch` does: a widget's, which has no other way to say it.
#[must_use]
pub fn opening(launch: &str) -> String {
    format!("{SCHEME}://open/{}", encoded(launch))
}

/// The link that opens quick add on what another app shared ([`captured_line`]), read back and added once the
/// person says so: every platform's share menu hands Lumenna this, as it does any link.
#[must_use]
pub fn capture_link(title: &str, text: &str, address: &str) -> String {
    format!("{}?text={}", opening("new-task"), encoded(&captured_line(title, text, address)))
}

/// The quick-add line made of what another app shared: its title, or else the first line of its text,
/// then its address, the rest of the text its notes. Empty for nothing shared.
#[must_use]
pub fn captured_line(title: &str, text: &str, address: &str) -> String {
    let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (title, address) = (one_line(title), one_line(address));
    let mut lines: Vec<String> = text.lines().map(one_line).filter(|line| !line.is_empty()).collect();
    // Browsers share an address as the text, some with the title before it.
    let address = if address.is_empty() && lines.len() == 1 && is_address(&lines[0]) { lines.remove(0) } else { address };
    // Said again at the top or the end of the text, as browsers do; the same words within it are its own.
    let again = |line: Option<&String>| line.is_some_and(|line| *line == title || *line == address);
    while again(lines.last()) {
        lines.pop();
    }
    let said = lines.iter().take_while(|line| again(Some(line))).count();
    lines.drain(..said);
    let first = if title.is_empty() && !lines.is_empty() { lines.remove(0) } else { title };
    let first = if first.contains(&address) { first } else { format!("{first} {address}") };
    std::iter::once(first.trim().to_owned()).chain(lines).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" // ")
}

fn is_address(text: &str) -> bool {
    !text.contains(' ') && lumenna_core::outside::opens(text)
}

/// `address` with `said` added to what it asks, where it is one that may be opened: any app's, but
/// never a file, a script, or Lumenna's own, which would come back here.
fn with(address: &str, said: &[(String, String)]) -> Option<String> {
    const NEVER: [&str; 9] = ["file", "javascript", "vbscript", "data", "blob", "about", "intent", SCHEME, WEB_SCHEME];
    let (scheme, rest) = address.split_once(':')?;
    let is_scheme = scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    // One letter is a drive, and what follows it a file.
    if !is_scheme || scheme.len() < 2 || rest.is_empty() || NEVER.iter().any(|never| scheme.eq_ignore_ascii_case(never)) || address.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (address, fragment) = address.split_once('#').map_or((address, None), |(before, after)| (before, Some(after)));
    let mut whole = address.to_owned();
    for (name, text) in said {
        whole.push(if whole.contains('?') { '&' } else { '?' });
        whole.push_str(&format!("{}={}", encoded(name), encoded(text)));
    }
    if let Some(fragment) = fragment {
        whole.push('#');
        whole.push_str(fragment);
    }
    Some(whole)
}

/// `text` with each `%41` as what it stands for. A `+` is a plus, as an address outside a web form has
/// it: "C++", a phone number.
#[must_use]
pub fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = text.get(at + 1..at + 3).filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()));
        match (bytes[at], hex.and_then(|hex| u8::from_str_radix(hex, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn what(link: &str) -> Linked {
        read(link).unwrap().what
    }

    #[test]
    fn a_link_is_read_however_its_app_writes_it() {
        let today = Linked::Open { launch: "today".to_owned(), text: None };
        for link in ["lumenna://open/today", "LUMENNA:open/today", "lumenna:///open/today/", "web+lumenna://open/today", "lumenna://x-callback-url/open/today?x-source=Drafts"] {
            assert_eq!(what(link), today, "{link}");
        }
        assert_eq!(what(&opening("project:0192-a b")), Linked::Open { launch: "project:0192-a b".to_owned(), text: None });
        assert_eq!(launched("lumenna://open/task:12").as_deref(), Some("task:12"));
        assert!(launched("lumenna://open/new-task?text=a").is_none() && launched("lumenna://add?text=a").is_none());
        assert_eq!(
            what(&capture_link("", "Read C++ & #work 100%\n", "")),
            Linked::Open { launch: "new-task".to_owned(), text: Some("Read C++ & #work 100%".to_owned()) }
        );
        assert_eq!(
            what("lumenna://add?text=Buy%20milk%0A%0A%20Caf%C3%A9%20tomorrow%0D%0A"),
            Linked::Add { lines: vec!["Buy milk".to_owned(), "Café tomorrow".to_owned()], token: String::new() }
        );
        for link in ["https://example.com", "lumenna://", "lumenna://open", "lumenna://erase/everything", "lumenna://add?text=%20", "lumenna"] {
            assert!(read(link).is_err(), "{link}");
        }
    }

    #[test]
    fn a_run_link_hands_on_every_parameter_but_what_is_the_links_own() {
        let link = "lumenna://run/add_task?text=Call&token=secret&x-success=drafts://x&x-error=drafts://y&X-Source=Drafts";
        let given = vec![AutomationGiven { name: "text".to_owned(), text: "Call".to_owned() }];
        assert_eq!(what(link), Linked::Run { operation: "add_task".to_owned(), given, token: "secret".to_owned() });
        for op in crate::automation::operations() {
            assert!(op.parameters.iter().all(|p| p.name != TOKEN && !p.name.starts_with("x-")), "{} takes a name of the link's own", op.id);
        }
    }

    #[test]
    fn what_was_answered_goes_back_on_the_address_given_and_never_to_a_file_or_a_script() {
        let done = Ok(vec![("announcement".to_owned(), "Added Buy milk & eggs".to_owned())]);
        let back = |success: &str| read(&format!("lumenna://add?text=a&x-success={}", encoded(success))).unwrap().answer(&done);
        assert_eq!(back("drafts://x-callback-url/open?uuid=1#top").unwrap(), "drafts://x-callback-url/open?uuid=1&announcement=Added%20Buy%20milk%20%26%20eggs#top");
        assert_eq!(back("https://example.com/done").unwrap(), "https://example.com/done?announcement=Added%20Buy%20milk%20%26%20eggs");
        for never in ["file:///etc/passwd", "JavaScript:alert(1)", "intent://x#Intent;end", "lumenna://add?text=again", "nothing", "a b:c", ""] {
            assert_eq!(back(never), None, "{never}");
        }
        let failed = read("lumenna://run/x?x-success=a:b&x-error=drafts:oops").unwrap().answer(&Err(LumennaError::new("No.")));
        assert_eq!(failed.unwrap(), "drafts:oops?errorCode=1&errorMessage=No.");
        assert_eq!(read("lumenna://add?text=a").unwrap().answer(&done), None, "asked for none");
    }

    #[test]
    fn what_an_app_shares_becomes_one_line_with_nothing_lost() {
        assert_eq!(captured_line("An article", "", "https://example.com/a"), "An article https://example.com/a");
        assert_eq!(captured_line("An article", "https://example.com/a", ""), "An article https://example.com/a", "as Android's browsers share");
        assert_eq!(captured_line("", "https://example.com/a", ""), "https://example.com/a");
        assert_eq!(captured_line("", "First  line\n\nSecond line\nThird", ""), "First line // Second line // Third");
        assert_eq!(captured_line("Page", "a passage\nchosen", "https://example.com/a"), "Page https://example.com/a // a passage // chosen");
        assert_eq!(captured_line("See https://example.com/a", "", "https://example.com/a"), "See https://example.com/a", "said once");
        assert_eq!(captured_line("Page", "Page", ""), "Page");
        assert_eq!(captured_line("Meeting", "Meeting\nAgenda\nMeeting\nMinutes", ""), "Meeting // Agenda // Meeting // Minutes", "only what repeats the title is left out");
        assert_eq!(captured_line(" ", "\n", ""), "");
    }
}
