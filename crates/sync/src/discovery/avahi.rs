//! DNS-SD through Avahi, the system's own responder on most Linux systems — the BTSpeak's
//! included — over D-Bus.
//!
//! Where Avahi runs, a second responder beside it is no good: on the BTSpeak, `mdns-sd`
//! could announce but heard nothing at all while Avahi held port 5353, not even itself. So
//! where Avahi answers on the system bus it does the work, as `mDNSResponder` does on Apple
//! platforms, and `mdns-sd` is only for systems without one.
//!
//! The API is Avahi's `org.freedesktop.Avahi` interface, version 0.8: a service browser
//! whose `ItemNew` and `ItemRemove` signals report instances, `ResolveService` to read one,
//! and an entry group to announce this endpoint.
//!
//! zbus drives a connection on the runtime of the thread that made it, and only while that thread
//! is in `block_on`: so the watching thread makes the connection and stays in `block_on` watching
//! for as long as it lives, and every other call (a resolve, an announcement) waits on it from
//! its own thread with `block_on`, which that thread's connection-less runtime only polls.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};

use n0_future::{FutureExt, StreamExt};
use zbus::{Connection, MessageStream, OwnedObjectPath, block_on};

use super::txt::{Announcement, instance};
use super::{Heard, Hearing, read_while_announced};

const AVAHI: &str = "org.freedesktop.Avahi";
const SERVER: &str = "org.freedesktop.Avahi.Server";
const BROWSER: &str = "org.freedesktop.Avahi.ServiceBrowser";
const ENTRY_GROUP: &str = "org.freedesktop.Avahi.EntryGroup";
/// `AVAHI_IF_UNSPEC` and `AVAHI_PROTO_UNSPEC`: every interface, both IPv4 and IPv6.
const ANY: i32 = -1;

fn failed(error: zbus::Error) -> std::io::Error {
    std::io::Error::other(format!("Avahi: {error}"))
}

/// The interface and protocol an instance is heard on.
type Place = (i32, i32);

/// What `ResolveService` returns.
type Resolved = (i32, i32, String, String, String, String, i32, String, u16, Vec<Vec<u8>>, u32);

/// Reads one instance's TXT record and address through Avahi, on whichever network has it: the one it
/// was first heard on may go while it is still announced on another.
fn resolve(connection: &Connection, name: &str, service_type: &str, domain: &str) -> Option<Announcement> {
    let reply = block_on(connection.call_method(
        Some(AVAHI),
        "/",
        Some(SERVER),
        "ResolveService",
        &(ANY, ANY, name, service_type, domain, ANY, 0_u32),
    ))
    .ok()?;
    let resolved: Resolved = reply.body().deserialize().ok()?;
    let (address, port, txt) = (resolved.7, resolved.8, resolved.9);
    let entries: Vec<String> = txt.iter().map(|entry| String::from_utf8_lossy(entry).into_owned()).collect();
    let pairs = entries.iter().map(|entry| entry.split_once('=').unwrap_or((entry, "")));
    let mut announced = Announcement::from_properties(pairs)?;
    if announced.addrs.is_empty()
        && let Ok(ip) = address.parse::<std::net::IpAddr>()
    {
        announced.addrs.push((ip, port).into());
    }
    Some(announced)
}

/// Hears what the browser `mine` reports, until the connection closes, as the responder does on
/// drop.
async fn watch(watching: &Connection, mine: &OwnedObjectPath, messages: &mut MessageStream, heard: &Hearing) {
    // Avahi reports an instance once per interface and protocol; it is read once, when first
    // heard, and lost only when gone from all of them: what reads it stops then.
    let mut seen: HashMap<String, (HashSet<Place>, Sender<()>)> = HashMap::new();
    // Ends as the connection closes, whether or not its stream does.
    let closed = async {
        watching.closed().await;
        None
    };
    let mut closed = std::pin::pin!(closed);
    while let Some(message) = messages.next().or(closed.as_mut()).await {
        let Ok(message) = message else { break };
        let header = message.header();
        if header.path().is_none_or(|path| path.as_str() != mine.as_str()) {
            continue;
        }
        let Some(member) = header.member().map(|m| m.to_string()) else { continue };
        let Ok((interface, protocol, name, kind, domain, _flags)) =
            message.body().deserialize::<(i32, i32, String, String, String, u32)>()
        else {
            continue;
        };
        match member.as_str() {
            "ItemNew" => {
                let (places, _) = seen.entry(name.clone()).or_insert_with(|| {
                    // Avahi gives up on one that does not answer within a few seconds.
                    let connection = watching.clone();
                    let read = move |name: &str| resolve(&connection, name, &kind, &domain);
                    (HashSet::new(), read_while_announced(name, Arc::clone(heard), read))
                });
                places.insert((interface, protocol));
            }
            "ItemRemove" => {
                if let Some((places, _)) = seen.get_mut(&name) {
                    places.remove(&(interface, protocol));
                    if places.is_empty() {
                        seen.remove(&name);
                        heard(Heard::Lost(name));
                    }
                }
            }
            _ => {}
        }
    }
}

/// This endpoint's entry group, and what it last announced.
struct Group {
    path: OwnedObjectPath,
    name: String,
    port: u16,
}

/// Browses one service type and announces this endpoint under it, through Avahi.
pub(crate) struct Responder {
    connection: Connection,
    service_type: String,
    browser: OwnedObjectPath,
    group: Mutex<Option<Group>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Responder {
    /// Starts browsing `service_type` through Avahi, or fails if Avahi is not running.
    pub(crate) fn start(service_type: &str, heard: Hearing) -> std::io::Result<Self> {
        // The connection and the browser, made on the watching thread, which drives the
        // connection from then on.
        let (started, made) = std::sync::mpsc::channel::<zbus::Result<(Connection, OwnedObjectPath)>>();
        let browsing = service_type.to_owned();
        let thread = std::thread::Builder::new().name("lumenna-avahi".to_owned()).spawn(move || {
            block_on(async move {
                let opened = async {
                    let connection = Connection::system().await?;
                    connection.call_method(Some(AVAHI), "/", Some(SERVER), "GetVersionString", &()).await?;
                    // Subscribed before the browser exists: Avahi reports what it already knows
                    // the moment the browser is made, and a subscription made after would miss it.
                    let rule = zbus::MatchRule::builder()
                        .msg_type(zbus::message::Type::Signal)
                        .sender(AVAHI)
                        .interface(BROWSER)
                        .build()?;
                    let messages = MessageStream::for_match_rule(rule, &connection, std::num::NonZeroUsize::new(256)).await?;
                    let browser: OwnedObjectPath = connection
                        .call_method(Some(AVAHI), "/", Some(SERVER), "ServiceBrowserNew", &(ANY, ANY, browsing.as_str(), "", 0_u32))
                        .await?
                        .body()
                        .deserialize()?;
                    zbus::Result::Ok((connection, browser, messages))
                };
                let (watching, mine, mut messages) = match opened.await {
                    Ok(opened) => opened,
                    Err(error) => {
                        let _ = started.send(Err(error));
                        return;
                    }
                };
                if started.send(Ok((watching.clone(), mine.clone()))).is_err() {
                    return;
                }
                watch(&watching, &mine, &mut messages, &heard).await;
            });
        })?;
        let (connection, browser) = made
            .recv()
            .map_err(|_| std::io::Error::other("Avahi: the watching thread ended"))?
            .map_err(failed)?;
        Ok(Self {
            connection,
            service_type: service_type.to_owned(),
            browser,
            group: Mutex::new(None),
            thread: Some(thread),
        })
    }

    /// Announces `announced`, replacing any earlier announcement.
    pub(crate) fn announce(&self, announced: &Announcement) -> std::io::Result<()> {
        let Some(port) = announced.addrs.first().map(std::net::SocketAddr::port) else {
            return Ok(());
        };
        let txt: Vec<Vec<u8>> = announced
            .properties()
            .into_iter()
            .map(|(key, value)| format!("{key}={value}").into_bytes())
            .collect();
        let mut group = self.group.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(current) = group.as_ref().filter(|g| g.port == port) {
            // Same port, new addresses: only the TXT record changes.
            block_on(self.connection.call_method(
                Some(AVAHI),
                current.path.as_str(),
                Some(ENTRY_GROUP),
                "UpdateServiceTxt",
                &(ANY, ANY, 0_u32, current.name.as_str(), self.service_type.as_str(), "", txt),
            ))
            .map_err(failed)?;
            return Ok(());
        }
        let path: OwnedObjectPath = match group.take() {
            Some(old) => {
                block_on(self.connection.call_method(Some(AVAHI), old.path.as_str(), Some(ENTRY_GROUP), "Reset", &()))
                    .map_err(failed)?;
                old.path
            }
            None => block_on(self.connection.call_method(Some(AVAHI), "/", Some(SERVER), "EntryGroupNew", &()))
                .map_err(failed)?
                .body()
                .deserialize()
                .map_err(failed)?,
        };
        let name = instance(&announced.id);
        block_on(self.connection.call_method(
            Some(AVAHI),
            path.as_str(),
            Some(ENTRY_GROUP),
            "AddService",
            &(ANY, ANY, 0_u32, name.as_str(), self.service_type.as_str(), "", "", port, txt),
        ))
        .map_err(failed)?;
        block_on(self.connection.call_method(Some(AVAHI), path.as_str(), Some(ENTRY_GROUP), "Commit", &()))
            .map_err(failed)?;
        *group = Some(Group { path, name, port });
        Ok(())
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        // Withdrawing the announcement and the browser; then closing the connection ends the
        // watching thread's message stream.
        if let Some(group) = self.group.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = block_on(self.connection.call_method(Some(AVAHI), group.path.as_str(), Some(ENTRY_GROUP), "Free", &()));
        }
        let _ = block_on(self.connection.call_method(Some(AVAHI), self.browser.as_str(), Some(BROWSER), "Free", &()));
        let _ = block_on(self.connection.clone().close());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Against the Avahi that is running, where one is: each passes over a system without.
#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    use super::*;

    /// How long Avahi gives a resolve before it says that nothing answered, and a little more.
    const ONE_LOOK: Duration = Duration::from_secs(7);
    /// Longer than anything that is to be heard takes.
    const SOON: Duration = Duration::from_secs(20);

    /// A responder that looks among `service_type`, with what it hears; none where Avahi is not running.
    fn looks(service_type: &str) -> Option<(Responder, Receiver<Heard>)> {
        let (tell, heard) = channel();
        let tell = Mutex::new(tell);
        let hearing: Hearing = Arc::new(move |what| {
            let _ = tell.lock().unwrap().send(what);
        });
        Responder::start(service_type, hearing).ok().map(|responder| (responder, heard))
    }

    /// A service of one test's own, `invite`'s among those it is not.
    fn service_type(test: &str) -> String {
        format!("_lumt-{test}{:x}._udp", std::process::id() & 0xffff)
    }

    fn announcement() -> Announcement {
        let id = iroh::SecretKey::generate().public();
        Announcement { id, addrs: vec!["127.0.0.1:4433".parse().unwrap()], pairing: None }
    }

    /// Has the network told through `by` that `name` is one of `service_type`'s instances, and nothing
    /// of what it announces, until the group this returns is freed.
    fn named_alone(by: &Responder, name: &str, service_type: &str) -> OwnedObjectPath {
        let mut to = Vec::new();
        for label in std::iter::once(name).chain(service_type.split('.')).chain(["local"]) {
            to.push(u8::try_from(label.len()).unwrap());
            to.extend_from_slice(label.as_bytes());
        }
        to.push(0);
        let call = |path: &str, on: &str, method: &str| {
            block_on(by.connection.call_method(Some(AVAHI), path, Some(on), method, &())).unwrap()
        };
        let group: OwnedObjectPath = call("/", SERVER, "EntryGroupNew").body().deserialize().unwrap();
        // A PTR record of the internet class.
        let record = (ANY, ANY, 0_u32, format!("{service_type}.local"), 1_u16, 12_u16, 120_u32, to);
        block_on(by.connection.call_method(Some(AVAHI), group.as_str(), Some(ENTRY_GROUP), "AddRecord", &record)).unwrap();
        call(group.as_str(), ENTRY_GROUP, "Commit");
        group
    }

    #[test]
    fn an_instance_is_found_once_however_many_networks_it_is_heard_on_and_lost_once() {
        let service_type = service_type("v1");
        let Some((_looks, heard)) = looks(&service_type) else { return };
        let (answers, _) = looks(&service_type).unwrap();
        let announced = announcement();
        answers.announce(&announced).unwrap();
        let Ok(Heard::Found(name, found)) = heard.recv_timeout(SOON) else { panic!("it was not found") };
        assert_eq!((name.as_str(), found.id, &found.addrs), (instance(&announced.id).as_str(), announced.id, &announced.addrs));
        assert!(heard.recv_timeout(Duration::from_secs(3)).is_err(), "once");
        drop(answers);
        assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Lost(lost)) if lost == name));
        assert!(heard.recv_timeout(Duration::from_secs(3)).is_err(), "and lost once");
    }

    #[test]
    fn an_instance_that_takes_longer_to_answer_than_one_look_is_found_when_it_does() {
        let service_type = service_type("v2");
        let Some((_looks, heard)) = looks(&service_type) else { return };
        let (answers, _) = looks(&service_type).unwrap();
        let announced = announcement();
        named_alone(&answers, &instance(&announced.id), &service_type);
        assert!(heard.recv_timeout(ONE_LOOK).is_err(), "there is nothing to read yet");
        answers.announce(&announced).unwrap();
        let Ok(Heard::Found(_, found)) = heard.recv_timeout(SOON) else { panic!("it was never read") };
        assert_eq!(found.id, announced.id);
    }

    #[test]
    fn an_instance_lost_before_it_answers_is_never_found() {
        let service_type = service_type("v3");
        let Some((_looks, heard)) = looks(&service_type) else { return };
        let (answers, _) = looks(&service_type).unwrap();
        let name = instance(&announcement().id);
        let group = named_alone(&answers, &name, &service_type);
        assert!(heard.recv_timeout(Duration::from_secs(2)).is_err(), "there is nothing to read yet");
        block_on(answers.connection.call_method(Some(AVAHI), group.as_str(), Some(ENTRY_GROUP), "Free", &())).unwrap();
        assert!(matches!(heard.recv_timeout(SOON), Ok(Heard::Lost(lost)) if lost == name));
        assert!(heard.recv_timeout(ONE_LOOK).is_err(), "and nothing more is said of it");
    }
}
