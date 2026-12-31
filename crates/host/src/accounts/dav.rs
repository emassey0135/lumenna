//! Asking a CalDAV server (RFC 4791) what calendars an account has and what is in one: iCloud's,
//! Fastmail's, Nextcloud's, a person's own.
//!
//! Three questions: where this person's calendars are, which there are, each with a tag that moves when
//! anything in it does, and what one holds. What it holds comes as iCalendar, which
//! `lumenna_import` reads as it reads a calendar followed by its address.
//!
//! **A password goes only over https, or to a server on the person's own network.** Where the server
//! itself says the calendars are elsewhere, as iCloud does, it goes there too: whoever says so has it
//! already.

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};

use jiff::Timestamp;
use lumenna_core::external::calendar_id;
use lumenna_core::id::CalendarId;
use lumenna_core::model::ExternalProvider;
use quick_xml::Reader;
use quick_xml::events::Event;
use reqwest::Method;
use url::Url;

use super::signin::{self, Redirects};
use crate::error::{LumennaError, Result};

/// How deep an answer may be nested: one is some eight deep.
const DEEPEST: usize = 64;

/// How often a server may send one question on.
const MOST_REDIRECTS: usize = 5;

/// An element of an answer: its name without what it is prefixed with, what it says, and what is in it.
#[derive(Debug, Clone, Default)]
struct Element {
    name: String,
    /// What it is about, where it says by an attribute: a component's kind.
    of: String,
    text: String,
    parts: Vec<Element>,
}

impl Element {
    /// Reads `bytes`; none where they are no whole XML.
    fn read(bytes: &[u8]) -> Option<Self> {
        // One character not UTF-8 is not worth a whole calendar.
        let text = String::from_utf8_lossy(bytes);
        let mut reader = Reader::from_str(&text);
        let mut open = vec![Self::default()];
        let begun = |start: &quick_xml::events::BytesStart<'_>| {
            let of = start.try_get_attribute("name").ok().flatten();
            Self {
                name: start.local_name().as_ref().to_lowercase(),
                of: of.map(|of| of.value.into_owned()).unwrap_or_default(),
                ..Self::default()
            }
        };
        loop {
            match reader.read_event().ok()? {
                Event::Start(start) if open.len() < DEEPEST => open.push(begun(&start)),
                Event::Start(_) => return None,
                Event::Empty(empty) => open.last_mut()?.parts.push(begun(&empty)),
                Event::End(_) => {
                    let done = open.pop()?;
                    open.last_mut()?.parts.push(done);
                }
                Event::Text(text) => open.last_mut()?.text += &text.xml10_content(),
                Event::CData(text) => open.last_mut()?.text += &text.xml10_content(),
                Event::GeneralRef(entity) => {
                    let said = match entity.resolve_char_ref().ok()? {
                        Some(char) => char.to_string(),
                        None => quick_xml::escape::resolve_xml_entity(&entity.xml10_content())?.to_owned(),
                    };
                    open.last_mut()?.text += &said;
                }
                Event::Eof => break,
                _ => {}
            }
        }
        // The one that holds the answer, which has ended.
        let root = open.pop().filter(|_| open.is_empty())?;
        root.parts.into_iter().next()
    }

    fn part(&self, name: &str) -> Option<&Self> {
        self.parts.iter().find(|part| part.name == name)
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Self> {
        self.parts.iter().filter(move |part| part.name == name)
    }

    /// What it says, on one line; none for nothing.
    fn line(&self) -> Option<String> {
        let text = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        (!text.is_empty()).then_some(text)
    }

    /// What the part `name` says.
    fn says(&self, name: &str) -> Option<String> {
        self.part(name)?.line()
    }
}

/// One thing an answer is about: where it is, how it went, and what is said of it.
struct About {
    at: Url,
    status: Option<u16>,
    /// Its properties that the server has.
    has: Vec<Element>,
    /// Whether something of it was not given, and not because there is none.
    failed: bool,
}

impl About {
    fn property(&self, name: &str) -> Option<&Element> {
        self.has.iter().find(|property| property.name == name)
    }

    fn says(&self, name: &str) -> Option<String> {
        self.property(name)?.line()
    }

    /// The address in the property `name`.
    fn leads_to(&self, name: &str) -> Option<Url> {
        self.at.join(&self.property(name)?.says("href")?).ok()
    }

    fn is(&self, kind: &str) -> bool {
        self.property("resourcetype").is_some_and(|kinds| kinds.part(kind).is_some())
    }
}

/// A status line's number: "HTTP/1.1 404 Not Found".
fn status_of(line: &str) -> Option<u16> {
    line.split_whitespace().nth(1)?.parse().ok()
}

/// What an answer, from `at`, is about.
fn abouts(answer: &Element, at: &Url) -> Vec<About> {
    let one = |response: &Element| {
        let mut about = About {
            at: at.join(&response.says("href")?).ok()?,
            status: response.says("status").as_deref().and_then(status_of),
            has: Vec::new(),
            failed: false,
        };
        for found in response.all("propstat") {
            let status = found.says("status").as_deref().and_then(status_of).unwrap_or(200);
            if (200..300).contains(&status) {
                about.has.extend(found.part("prop").into_iter().flat_map(|prop| prop.parts.iter().cloned()));
            } else if status != 404 {
                about.failed = true;
            }
        }
        Some(about)
    };
    answer.all("response").filter_map(one).collect()
}

/// A calendar an account has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Listed {
    pub provider: ExternalProvider,
    /// Where it is: its address, or what the device calls it.
    pub at: String,
    pub name: String,
    /// Its colour there, `#RRGGBB`.
    pub colour: Option<String>,
    /// The time zone it is kept in.
    pub zone: Option<String>,
    /// What moves when anything in it does, for a server that keeps such a thing.
    pub tag: Option<String>,
    /// What it can hold, of [`KINDS`].
    pub kinds: Vec<&'static str>,
    /// Whether the person has it put away there, so that it starts out hidden here.
    pub hidden: bool,
}

impl Listed {
    /// What it is known by here.
    pub(super) fn id(&self) -> CalendarId {
        let space = match self.provider {
            ExternalProvider::Device => "device",
            ExternalProvider::CalDav => "caldav",
            ExternalProvider::Google => "google",
            ExternalProvider::Microsoft => "microsoft",
            ExternalProvider::IcsUrl => "ics",
        };
        calendar_id(space, &self.at)
    }
}

/// What is read of a calendar: its events, and what is to be done.
const KINDS: [&str; 2] = ["VEVENT", "VTODO"];

/// An account with a CalDAV server.
pub(super) struct Server {
    client: reqwest::Client,
    /// What the person calls it: "iCloud".
    title: String,
    address: Url,
    user: String,
    password: String,
    /// Whether it has answered over https, or its address says it does: no password goes there over http then,
    /// wherever an answer says to ask next.
    sealed: AtomicBool,
}

/// Why a question was not answered.
enum Not {
    /// There is nothing of that kind there.
    There,
    /// Anything else, in words.
    Answered(LumennaError),
}

impl From<LumennaError> for Not {
    fn from(error: LumennaError) -> Self {
        Self::Answered(error)
    }
}

/// Whether `url` is somewhere only the person's own network reaches, by what it is called.
fn is_near(url: &Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            // Those a provider or a private network such as Tailscale gives out (RFC 6598) too.
            let shared = ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]);
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || shared
        }
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        Err(_) => !host.contains('.') || [".local", ".lan", ".internal", ".home.arpa"].iter().any(|end| host.ends_with(end)),
    }
}

/// A server's address as typed.
///
/// # Errors
///
/// If it is none, or a password sent there could be read on the way.
pub(super) fn server_address(typed: &str) -> Result<Url> {
    let typed = typed.trim();
    let given = if typed.contains("://") { typed.to_owned() } else { format!("https://{typed}") };
    let url = Url::parse(&given).ok().filter(|url| ["https", "http"].contains(&url.scheme()) && url.host_str().is_some_and(|host| !host.is_empty()));
    let mut url = url.ok_or_else(|| LumennaError::new(format!("'{typed}' is not a server's address, such as dav.example.com")))?;
    if !is_private_or_sealed(&url) {
        return Err(LumennaError::new("A password is sent over https alone: a server that is not on your own network needs an address that begins with https"));
    }
    // Who signs in is asked by itself.
    let _ = url.set_password(None);
    let _ = url.set_username("");
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

/// Whether what is sent to `url` is read by nobody on the way.
pub(super) fn is_private_or_sealed(url: &Url) -> bool {
    url.scheme() == "https" || (url.scheme() == "http" && is_near(url))
}

/// The first line of `text`, a time zone as iCalendar has it, that names it.
fn zone_of(text: &str) -> Option<String> {
    let line = text.lines().find_map(|line| line.trim().strip_prefix("TZID"))?;
    let name = line.rsplit_once(':')?.1.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

impl Server {
    pub(super) fn new(title: &str, address: &str, user: &str, password: &str) -> Result<Self> {
        let address = server_address(address)?;
        Ok(Self {
            client: signin::client(Redirects::Refused)?,
            title: title.to_owned(),
            sealed: AtomicBool::new(address.scheme() == "https"),
            address,
            user: user.to_owned(),
            password: password.to_owned(),
        })
    }

    /// The same, where the password `went` over https before: it goes on to no http.
    pub(super) fn sealed_before(mut self, went: bool) -> Self {
        *self.sealed.get_mut() |= went;
        self
    }

    /// Whether the password has gone to it over https.
    pub(super) fn is_sealed(&self) -> bool {
        self.sealed.load(Ordering::Relaxed)
    }

    fn unreached(&self) -> LumennaError {
        if cfg!(all(target_family = "wasm", target_os = "unknown")) {
            return LumennaError::new(format!(
                "{} could not be reached: most calendar servers answer no browser. Sign in on another of your devices, and its calendars come here as it syncs.",
                self.title
            ));
        }
        signin::unreached(&self.title)
    }

    /// Whether the password may be sent to `url`, wherever the server says that is: never over http once it
    /// has gone to it over https (`sealed`).
    fn may_go(sealed: bool, url: &Url) -> bool {
        is_private_or_sealed(url) && (url.scheme() == "https" || !sealed)
    }

    /// Asks `at` with `method`, of itself or, at a depth of one, of what is in it too, and gives what is
    /// answered of each.
    async fn ask(&self, method: &str, at: &Url, depth: &str, body: &str) -> std::result::Result<Vec<About>, Not> {
        let mut at = at.clone();
        let mut sealed = self.sealed.load(Ordering::Relaxed);
        for _ in 0..=MOST_REDIRECTS {
            if !Self::may_go(sealed, &at) {
                return Err(Not::Answered(LumennaError::new(format!("{} keeps it where a password could be read on the way there", self.title))));
            }
            sealed |= at.scheme() == "https";
            let method = Method::from_bytes(method.as_bytes()).map_err(|_| self.unreached())?;
            let request = self
                .client
                .request(method, at.clone())
                .basic_auth(&self.user, Some(&self.password))
                .header("depth", depth)
                .header("content-type", "application/xml; charset=utf-8")
                .body(format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>{body}"));
            let sent = request.send().await;
            // It has gone there, whether or not an answer comes whole, unless there was no reaching it.
            if sent.as_ref().err().is_none_or(may_have_gone) {
                self.sealed.store(sealed, Ordering::Relaxed);
            }
            let sent = sent.map_err(|_| self.unreached())?;
            let answer = signin::read_whole(sent, &self.title, lumenna_import::LARGEST).await?;
            match answer.status {
                207 => {
                    let read = Element::read(&answer.body).filter(|read| read.name == "multistatus");
                    let read = read.ok_or_else(|| LumennaError::new(format!("{} answered with something Lumenna does not read. Try again.", self.title)))?;
                    return Ok(abouts(&read, &at));
                }
                301 | 302 | 307 | 308 => {
                    let to = answer.headers.get("location").and_then(|to| to.to_str().ok());
                    let to = to.and_then(|to| at.join(to).ok()).ok_or(Not::There)?;
                    at = to;
                }
                401 => return Err(Not::Answered(self.wrong())),
                429 | 500.. => return Err(Not::Answered(self.unreached())),
                _ => return Err(Not::There),
            }
        }
        Err(Not::There)
    }

    fn wrong(&self) -> LumennaError {
        LumennaError::new(format!("{} did not take that name and password. Many services want an app password, which their settings make, and not the one you sign in with.", self.title))
    }

    fn no_calendars(&self) -> LumennaError {
        LumennaError::new(format!("{} answered, but keeps no calendars at that address. Look in its settings for the one it gives for CalDAV.", self.title))
    }

    /// Where this person's calendars are listed.
    pub(super) async fn home(&self) -> Result<Url> {
        const WHO: &str = r#"<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:current-user-principal/><c:calendar-home-set/><d:resourcetype/></d:prop></d:propfind>"#;
        // The address as it was typed, then where a server says its calendars are (RFC 6764), then
        // Nextcloud's own place under wherever it is.
        let mut within = self.address.clone();
        if !within.path().ends_with('/') {
            within.set_path(&format!("{}/", within.path()));
        }
        let places = [Ok(self.address.clone()), self.address.join("/.well-known/caldav"), within.join("remote.php/dav/")];
        for place in places.into_iter().flatten() {
            let mut next = Some(place);
            // The place says who the person is, and that where their calendars are.
            for _ in 0..2 {
                let Some(at) = next.take() else { break };
                let found = match self.ask("PROPFIND", &at, "0", WHO).await {
                    Ok(found) => found,
                    Err(Not::There) => break,
                    Err(Not::Answered(error)) => return Err(error),
                };
                let Some(about) = found.into_iter().next() else { break };
                if let Some(home) = about.leads_to("calendar-home-set") {
                    return Ok(home);
                }
                if about.is("calendar") {
                    return Ok(about.at);
                }
                next = about.leads_to("current-user-principal");
            }
        }
        Err(self.no_calendars())
    }

    /// The calendars listed at `home`.
    pub(super) async fn calendars(&self, home: &Url) -> Result<Vec<Listed>> {
        const WHICH: &str = r#"<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:s="http://calendarserver.org/ns/" xmlns:a="http://apple.com/ns/ical/"><d:prop><d:resourcetype/><d:displayname/><c:supported-calendar-component-set/><c:calendar-timezone/><a:calendar-color/><s:getctag/><d:sync-token/></d:prop></d:propfind>"#;
        let found = match self.ask("PROPFIND", home, "1", WHICH).await {
            Ok(found) => found,
            Err(Not::There) => return Err(self.no_calendars()),
            Err(Not::Answered(error)) => return Err(error),
        };
        // One another app subscribes to elsewhere is only its address here, and one in the server's own trash
        // is none.
        let listed = found.into_iter().filter(|about| about.is("calendar") && !about.is("subscribed") && !about.is("deleted-calendar"));
        Ok(listed
            .filter_map(|about| {
                // One that says nothing of what it holds can hold anything (RFC 4791, 5.2.3).
                let set = about.property("supported-calendar-component-set");
                let can_hold = |kind: &&str| set.is_none_or(|set| set.parts.iter().any(|part| part.of.eq_ignore_ascii_case(kind)));
                let kinds: Vec<&str> = KINDS.into_iter().filter(can_hold).collect();
                if kinds.is_empty() {
                    return None;
                }
                let last = about.at.path().trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_owned();
                Some(Listed {
                    kinds,
                    name: about.says("displayname").unwrap_or(last),
                    colour: about.says("calendar-color"),
                    zone: about.property("calendar-timezone").and_then(|zone| zone_of(&zone.text)),
                    tag: about.says("getctag").or_else(|| about.says("sync-token")),
                    at: about.at.into(),
                    provider: ExternalProvider::CalDav,
                    hidden: false,
                })
            })
            .collect())
    }

    /// What `calendar` holds, as iCalendar: its events between `from` and `to`, and all there is to do.
    pub(super) async fn holds(&self, calendar: &Listed, from: Timestamp, to: Timestamp) -> Result<Vec<u8>> {
        let when = |moment: Timestamp| moment.strftime("%Y%m%dT%H%M%SZ").to_string();
        let between = format!(r#"<c:time-range start="{}" end="{}"/>"#, when(from), when(to));
        let at = Url::parse(&calendar.at).map_err(|_| self.no_calendars())?;
        let mut text = String::new();
        for kind in &calendar.kinds {
            let within = if *kind == "VEVENT" { between.as_str() } else { "" };
            let asked = format!(
                r#"<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><c:calendar-data/></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="{kind}">{within}</c:comp-filter></c:comp-filter></c:filter></c:calendar-query>"#
            );
            let found = match self.ask("REPORT", &at, "1", &asked).await {
                Ok(found) => found,
                Err(Not::There) => return Err(LumennaError::new(format!("{} did not say what it holds", self.title))),
                Err(Not::Answered(error)) => return Err(error),
            };
            for about in found {
                // Gone since the server looked.
                if about.status == Some(404) {
                    continue;
                }
                // What is missing from a whole answer is gone from there: one not whole is no answer.
                let data = about.property("calendar-data").map(|data| data.text.trim()).filter(|data| !data.is_empty() && !about.failed);
                text += data.ok_or_else(|| LumennaError::new(format!("{} sent only part of it", self.title)))?;
                text += "\r\n";
                if text.len() > lumenna_import::LARGEST {
                    return Err(LumennaError::new("it holds more than Lumenna reads of a calendar at once"));
                }
            }
        }
        if text.is_empty() {
            text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n".to_owned();
        }
        Ok(text.into_bytes())
    }
}

/// Whether what was sent may have arrived, though this went wrong: not where no connection was made. A
/// browser does not say which, and asks from no page that is not sealed itself.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn may_have_gone(error: &reqwest::Error) -> bool {
    !error.is_connect() && !error.is_builder()
}
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn may_have_gone(_: &reqwest::Error) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_goes_only_over_https_or_to_the_persons_own_network() {
        let taken = |typed: &str| server_address(typed).map(|url| url.to_string());
        assert_eq!(taken(" dav.example.com ").unwrap(), "https://dav.example.com/");
        assert_eq!(taken("https://kim:x@cloud.example.com/nextcloud?a#b").unwrap(), "https://cloud.example.com/nextcloud");
        for near in ["http://192.168.1.5:5232/", "http://localhost:5232/", "http://nas.local/", "http://nas/", "http://100.100.1.2/", "http://[fd00::1]/"] {
            assert!(taken(near).is_ok(), "{near}");
        }
        for far in ["http://dav.example.com", "http://8.8.8.8/", "http://100.128.0.1/", "ftp://nas.local", "", "https://"] {
            assert!(taken(far).is_err(), "{far}");
        }
    }

    #[test]
    fn one_sent_on_from_https_goes_to_no_http() {
        let [near, far] = ["http://nas.local/", "https://nas.local/"].map(|at| Url::parse(at).unwrap());
        assert!(Server::may_go(false, &near) && Server::may_go(false, &far) && Server::may_go(true, &far));
        assert!(!Server::may_go(true, &near), "a password that went sealed is not then sent in the open");
        let sealed = |at: &Url| Server::new("CalDAV", at.as_str(), "kim", "secret").unwrap().sealed.into_inner();
        assert!(sealed(&far) && !sealed(&near));
    }

    #[test]
    fn an_answer_is_read_whatever_its_prefixes_and_a_broken_one_is_none() {
        let answer = r#"<?xml version="1.0"?><D:multistatus xmlns:D="DAV:"><D:response><D:href>/a%20b/</D:href><D:propstat><D:prop><D:displayname>Kim &amp; Sam&#x2019;s <![CDATA[<days>]]></D:displayname><x:resourcetype xmlns:x="DAV:"><calendar xmlns="urn:x"/></x:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat><D:propstat><D:prop><D:getctag/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat></D:response></D:multistatus>"#;
        let at = Url::parse("https://dav.example.com/home/").unwrap();
        let found = abouts(&Element::read(answer.as_bytes()).unwrap(), &at);
        assert_eq!((found.len(), found[0].at.as_str(), found[0].failed), (1, "https://dav.example.com/a%20b/", false));
        assert_eq!(found[0].says("displayname").as_deref(), Some("Kim & Sam\u{2019}s <days>"));
        assert!(found[0].is("calendar") && found[0].property("getctag").is_none());
        for broken in [&answer[..answer.len() - 20], "", "no", &"<a>".repeat(100_000)] {
            assert!(Element::read(broken.as_bytes()).is_none());
        }
    }
}
