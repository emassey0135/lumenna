//! The short-lived endpoint a pairing runs on.
//!
//! **A pairing never uses the device key.** It runs on a fresh endpoint with a key minted for
//! this one pairing and thrown away after, for two reasons:
//!
//! - **It needs no daemon.** The device key's endpoint is held by whichever process has the
//!   sync lock — on a BTSpeak, the always-running daemon, which has no screen to show words on
//!   and no keyboard to answer. A pairing on its own endpoint runs from whatever terminal the
//!   person is at, beside a daemon that carries on syncing.
//! - **It changes nothing about trust.** The words authenticate this connection, and only once
//!   they have been confirmed on both sides does each device say which device key it is. A
//!   key learned that way is one a person vouched for; a key merely seen on the network never
//!   is.
//!
//! Finding each other is the *where* half of pairing, and a person chooses between two ways:
//!
//! - **Looking on this network** ([`Invitation::look`]): both devices look, and find each other by
//!   mDNS. Nothing to type, no outside service. Any other device looking there at that moment may
//!   be the one met, which is what comparing the words is for: a no goes back to looking.
//! - **By code** ([`Invitation::wait`] and [`Invitation::join`]): one shows its code and the other
//!   is given it, on this network or another. The one waiting meets only a device that proves it
//!   has the code, so nobody else can so much as put words on its screen.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use iroh::endpoint::{Connection, ConnectionError, Incoming, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey};
use n0_future::boxed::BoxFuture;
use n0_future::time::{Duration, Instant, timeout};
use n0_future::{FuturesUnordered, StreamExt};

use crate::discovery::{Announce, Found, LocalLookup, Pairing};
use crate::error::{Result, SyncError};
use crate::framing::{read_frame_within, write_frame};
use crate::node::{Network, finish};
use crate::pairing::{self, Code, Identity, Role};
use crate::session::{self, Summary};
use crate::{ALPN_PAIR, ALPN_PAIR_BEFORE, SharedStore};

/// The mDNS service name pairing sessions advertise under. Distinct from paired devices',
/// so a device going about its business never shows up as someone waiting to pair.
const PAIRING_SERVICE: &str = "lumenna-pair";

/// How long to listen on the local network for a session before dialling it anyway.
const LOCATE_WAIT: Duration = Duration::from_secs(10);

/// How long a dial to a session heard on the local network gets. Plenty on one network, and
/// short enough that a stale announcement costs seconds rather than the connection timeout.
const HEARD_DIAL_WAIT: Duration = Duration::from_secs(3);

/// How long the part of the exchange that waits for no person gets, each way.
const EXCHANGE_WAIT: Duration = Duration::from_secs(10);

/// How long a session that did not answer is left before it is dialled again.
const RETRY_AFTER: Duration = Duration::from_secs(5);

/// How long a device whose words were refused is left before it may be met again: long enough to
/// meet another first, and short enough that a no by mistake is put right by waiting.
const REFUSED_FOR: Duration = Duration::from_secs(30);

/// The most devices heard out at once before any has shown what it is there for.
const AT_ONCE: usize = 16;

/// The label for the TLS exporter secret the words come from.
const EXPORTER_LABEL: &[u8] = b"lumenna pairing v1";

/// A connection closed because the person said no to the words.
const REFUSED: u32 = 2;

/// A connection closed because the other side's build pairs another way.
const OUTDATED: u32 = 3;

/// What a session from a build before this exchange is told, which it shows as why pairing failed.
const UPDATE: &str = "the other device has a newer Lumenna. Update Lumenna on this one, then pair again";

/// Said where the code given is one an older build shows.
const OLDER_CODE: &str = "that code is from an older version of Lumenna. Update Lumenna on the other device, \
                          then pair again";

/// What a pairing achieved.
#[derive(Debug)]
pub struct Paired {
    /// The device now paired with this one.
    pub peer: Identity,
    /// The first sync, run straight after over the same connection.
    pub summary: Summary,
}

/// Something else on the network, worth telling the person while a session looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nearby {
    /// More than one other device is looking too, so the one met may not be the person's.
    Several,
    /// A device waits to pair with a build from before this exchange, which cannot meet this one.
    Older,
}

/// How a session meets the other device.
#[derive(Debug, Clone)]
enum Way {
    /// Any other that looks on this network.
    Look,
    /// One that has this session's code.
    Wait(Code),
    /// The session that shows this code, and where it is, if that is known.
    Join(Code, Option<EndpointAddr>),
}

/// A pairing session, open and findable.
#[derive(Debug)]
pub struct Invitation {
    endpoint: Endpoint,
    local: LocalLookup,
    way: Way,
    /// Sessions met or dialled to no end, and when each may be again.
    later: Mutex<HashMap<EndpointId, Instant>>,
    /// Older builds told already, and whether more than one device was looking.
    told: Mutex<(HashSet<EndpointId>, bool)>,
}

/// The other device, met: the words to compare, and the connection they are of.
#[derive(Debug)]
pub struct Met {
    /// The words both devices show, if nobody is in the middle.
    pub words: Vec<String>,
    conn: Connection,
    role: Role,
    send: SendStream,
    recv: RecvStream,
}

/// A device that dialled this one and showed what it is there for.
struct Opened {
    conn: Connection,
    send: SendStream,
    recv: RecvStream,
}

/// How something under way while a session looks or waits came out.
enum Step {
    /// A device that dialled is one this session may meet, or was not.
    Opened(Option<Opened>),
    /// The device dialled was met, or was not.
    Dialled(EndpointId, Option<Met>),
    /// An older build was told.
    Told,
}

impl Invitation {
    /// Opens a session that looks for another looking on this network, and is found by it. Nothing
    /// outside the network is asked or told.
    ///
    /// # Errors
    ///
    /// If the endpoint cannot bind, or there is no network to look on: a browser hears none.
    pub async fn look() -> Result<Self> {
        if cfg!(all(target_family = "wasm", target_os = "unknown")) {
            return Err(SyncError::Local("a browser cannot look for devices; pair with a code instead".to_owned()));
        }
        Self::look_under(PAIRING_SERVICE).await
    }

    /// Looks among the sessions of one service name: a test's own, so that no other test looking on
    /// this network at the same moment is met.
    async fn look_under(service: &str) -> Result<Self> {
        Self::open(SecretKey::generate(), Network::LocalOnly, service, Announce::Session(Pairing::Look), Way::Look).await
    }

    /// Opens a session that waits for a device with its [`code`](Self::code).
    ///
    /// # Errors
    ///
    /// If the endpoint cannot bind.
    pub async fn wait(network: Network) -> Result<Self> {
        let code = Code::fresh()?;
        Self::open(code.key(), network, PAIRING_SERVICE, Announce::Session(Pairing::Code), Way::Wait(code)).await
    }

    /// Opens a session that goes to the one showing `code`. It announces nothing.
    ///
    /// # Errors
    ///
    /// If the endpoint cannot bind.
    pub async fn join(network: Network, code: Code) -> Result<Self> {
        Self::open(SecretKey::generate(), network, PAIRING_SERVICE, Announce::Nothing, Way::Join(code, None)).await
    }

    /// The session to join is at `addr`, for tests without a lookup service.
    #[must_use]
    pub fn at(mut self, addr: EndpointAddr) -> Self {
        if let Way::Join(_, at) = &mut self.way {
            *at = Some(addr);
        }
        self
    }

    /// Tells the session of an older build, whose code `id` is, that it has to be updated, as far as
    /// it can be reached, and says the same here: always the error.
    ///
    /// # Errors
    ///
    /// Always: such a session pairs a way this one no longer does.
    pub async fn older(network: Network, id: EndpointId) -> Result<std::convert::Infallible> {
        let code = Code::fresh()?;
        let session = Self::open(SecretKey::generate(), network, PAIRING_SERVICE, Announce::Nothing, Way::Join(code, None)).await?;
        let addr = session.locate(id, HEARD_DIAL_WAIT).await;
        tell_older(session.endpoint.clone(), addr).await;
        session.close().await;
        Err(SyncError::NotPaired(OLDER_CODE.to_owned()))
    }

    async fn open(key: SecretKey, network: Network, service: &str, announce: Announce, way: Way) -> Result<Self> {
        let (endpoint, local) = crate::node::bind(key, ALPN_PAIR, network, service, announce).await?;
        Ok(Self { endpoint, local, way, later: Mutex::default(), told: Mutex::default() })
    }

    /// The code, for a session that waits: for the other device to be given, and good for this
    /// session only.
    #[must_use]
    pub fn code(&self) -> Option<String> {
        match &self.way {
            Way::Wait(code) => Some(code.to_string()),
            Way::Look | Way::Join(..) => None,
        }
    }

    /// Where this session can be reached right now, for tests without a lookup service.
    #[must_use]
    pub fn addr(&self) -> EndpointAddr {
        self.endpoint.addr()
    }

    /// Meets the other device and works out the words, each session in its own way. Asked again
    /// after a refusal, a session that looks or waits goes on as it was, another device first.
    ///
    /// `nearby` hears once each what else is on the network while a session looks.
    ///
    /// # Errors
    ///
    /// If the endpoint closes first, or, for one that joins, if nothing answers its code.
    pub async fn meet(&self, mut nearby: impl FnMut(Nearby)) -> Result<Met> {
        match &self.way {
            Way::Join(code, at) => {
                let addr = match at {
                    Some(addr) => addr.clone(),
                    None => self.locate(code.key().public(), LOCATE_WAIT).await,
                };
                let conn = self.endpoint.connect(addr, ALPN_PAIR).await.map_err(|e| {
                    SyncError::Network(format!(
                        "no device answered that code. Check the code, and that the other device still shows it ({e})"
                    ))
                })?;
                timeout(EXCHANGE_WAIT, greet(&conn, Some(code))).await.map_err(|_| left())?.map_err(|e| ended(&conn, e))
            }
            Way::Wait(code) => self.found(Some(code), &mut nearby).await,
            Way::Look => self.found(None, &mut nearby).await,
        }
    }

    /// Waits to be dialled by a device with `code`, or, without one, by another that looks, and
    /// looks for one to dial.
    ///
    /// When two sessions that look find each other, the one with the smaller key dials and the
    /// other waits, so they meet once rather than twice. One is dialled at a time, and nobody
    /// who dialled is met while a dial is out, or the device dialled could show words for a
    /// meeting this one has left.
    async fn found(&self, code: Option<&Code>, nearby: &mut impl FnMut(Nearby)) -> Result<Met> {
        let mut heard = self.local.subscribe().1;
        let mut under_way: FuturesUnordered<BoxFuture<Step>> = FuturesUnordered::new();
        let mut dialling = false;
        let mut opened: Vec<Opened> = Vec::new();
        loop {
            if code.is_none()
                && !dialling
                && let Some(them) = self.next_to_dial(&mut under_way, nearby)
            {
                dialling = true;
                under_way.push(Box::pin(dialled(self.endpoint.clone(), them)));
            }
            if !dialling && let Some(next) = opened.pop() {
                if self.is_for_later(next.conn.remote_id()) {
                    continue;
                }
                let conn = next.conn.clone();
                if let Ok(Ok(met)) = timeout(EXCHANGE_WAIT, exchange(next, Role::Answered)).await {
                    return Ok(met);
                }
                conn.close(0u32.into(), b"no words");
                continue;
            }
            tokio::select! {
                incoming = self.endpoint.accept() => {
                    let incoming = incoming.ok_or_else(|| {
                        SyncError::Network("the pairing session closed".to_owned())
                    })?;
                    if under_way.len() < AT_ONCE {
                        under_way.push(Box::pin(open(incoming, code.cloned())));
                    } else {
                        incoming.refuse();
                    }
                }
                Some(step) = under_way.next(), if !under_way.is_empty() => match step {
                    Step::Opened(one) => opened.extend(one),
                    Step::Dialled(_, Some(met)) => return Ok(met),
                    Step::Dialled(id, None) => {
                        dialling = false;
                        self.leave(id, RETRY_AFTER);
                    }
                    Step::Told => {}
                },
                _ = heard.recv() => {}
                // A session left for later is due again without anything being heard.
                () = n0_future::time::sleep(Duration::from_secs(1)) => {}
            }
        }
    }

    /// The next session on this network to dial, one never dialled first, having said to `nearby`
    /// what else is there.
    fn next_to_dial(&self, under_way: &mut FuturesUnordered<BoxFuture<Step>>, nearby: &mut impl FnMut(Nearby)) -> Option<Found> {
        let me = self.endpoint.id();
        let heard = self.local.subscribe().0;
        let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        for older in heard.iter().filter(|found| found.pairing.is_none()) {
            if told.0.insert(older.id) {
                nearby(Nearby::Older);
                let (endpoint, addr) = (self.endpoint.clone(), address(older));
                under_way.push(Box::pin(async move {
                    tell_older(endpoint, addr).await;
                    Step::Told
                }));
            }
        }
        let looking: Vec<Found> = heard.into_iter().filter(|found| found.pairing == Some(Pairing::Look)).collect();
        if looking.len() > 1 && !std::mem::replace(&mut told.1, true) {
            nearby(Nearby::Several);
        }
        let later = self.later.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        looking
            .into_iter()
            .filter(|them| me < them.id && later.get(&them.id).is_none_or(|due| *due <= now))
            .min_by_key(|them| later.get(&them.id).copied())
    }

    fn is_for_later(&self, id: EndpointId) -> bool {
        self.later.lock().unwrap_or_else(PoisonError::into_inner).get(&id).is_some_and(|due| *due > Instant::now())
    }

    fn leave(&self, id: EndpointId, wait: Duration) {
        self.later.lock().unwrap_or_else(PoisonError::into_inner).insert(id, Instant::now() + wait);
    }

    /// Where the session with this key is on the local network, when mDNS can say.
    ///
    /// A code gives a key with no address. With relays and the lookup service that is
    /// enough, but on the local network only mDNS knows, and it takes a moment to hear from
    /// a session that has just opened — longer than a dial waits. So this listens for that
    /// one key for a few seconds first, and dials with whatever it heard. If nothing answers
    /// the dial still goes ahead, and the lookup services get their turn.
    async fn locate(&self, id: EndpointId, wait: Duration) -> EndpointAddr {
        let addr = move |addrs: Vec<std::net::SocketAddr>| {
            EndpointAddr::from_parts(id, addrs.into_iter().map(iroh::TransportAddr::Ip))
        };
        // Heard already, or heard from now on — taken together, so a session heard in between
        // is in one or the other rather than neither.
        let (already, mut events) = self.local.subscribe();
        if let Some(found) = already.into_iter().find(|found| found.id == id) {
            return addr(found.addrs);
        }
        let heard = n0_future::time::timeout(wait, async {
            loop {
                match events.recv().await {
                    Ok(found) if found.id == id => return Some(found.addrs),
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                }
            }
        })
        .await;
        heard.ok().flatten().map_or_else(|| id.into(), addr)
    }

    /// The person says the words differ: the other device is told so, and nothing else.
    pub fn refuse(&self, met: Met) {
        self.leave(met.conn.remote_id(), REFUSED_FOR);
        met.conn.close(REFUSED.into(), b"the words differ");
    }

    /// The person says the words match: waits for the other device's person to say so too, then
    /// swaps who each device is.
    ///
    /// # Errors
    ///
    /// [`SyncError::NotPaired`] if the other side said no or went; nothing has been written then,
    /// and a session that looks or waits can [`meet`](Self::meet) another.
    pub async fn agree(&self, met: &mut Met, me: &Identity) -> Result<Identity> {
        let agreed = pairing::agree(&mut met.recv, &mut met.send, me).await;
        agreed.map_err(|error| {
            self.leave(met.conn.remote_id(), REFUSED_FOR);
            let error = ended(&met.conn, error);
            met.conn.close(0u32.into(), b"not paired");
            error
        })
    }

    /// Writes both devices into `devices` and runs the first sync over the same connection, so the
    /// new device has everything before this returns.
    ///
    /// # Errors
    ///
    /// A network, protocol or store failure.
    pub async fn complete(&self, met: Met, store: &SharedStore, me: &Identity, peer: Identity) -> Result<Paired> {
        let Met { conn, role, mut send, mut recv, .. } = met;
        pairing::enroll(store, me, &peer)?;
        let summary = session::run(store, &mut recv, &mut send).await?;
        finish(&mut send, &mut recv).await?;
        close(&conn, role).await;
        Ok(Paired { peer, summary })
    }

    /// Closes the session.
    pub async fn close(&self) {
        self.endpoint.close().await;
    }
}

/// Where a session heard on the local network is.
fn address(found: &Found) -> EndpointAddr {
    EndpointAddr::from_parts(found.id, found.addrs.iter().copied().map(iroh::TransportAddr::Ip))
}

/// Dials a session that looks, as this one does. One that has gone without saying so (a closed
/// laptop, a phone off the network) can stay announced for a while, so the dial gives up quickly.
async fn dialled(endpoint: Endpoint, them: Found) -> Step {
    let met = async {
        let conn = timeout(HEARD_DIAL_WAIT, endpoint.connect(address(&them), ALPN_PAIR)).await.ok()?.ok()?;
        timeout(EXCHANGE_WAIT, greet(&conn, None)).await.ok()?.ok()
    };
    let met = met.await;
    Step::Dialled(them.id, met)
}

/// The dialler's side of meeting: shows it has `code`, where the other asks for one, then works
/// out the words.
async fn greet(conn: &Connection, code: Option<&Code>) -> Result<Met> {
    let (mut send, recv) = conn.open_bi().await.map_err(|e| SyncError::Network(e.to_string()))?;
    let proof = match code {
        Some(code) => code.proof(&secret(conn)?).as_bytes().to_vec(),
        None => Vec::new(),
    };
    write_frame(&mut send, &proof).await?;
    exchange(Opened { conn: conn.clone(), send, recv }, Role::Dialled).await
}

/// The answerer's side of being dialled: nothing is sent back to a device that does not show it has
/// `code`, or, where any that looks will do, that does not say that is what it is doing.
async fn open(incoming: Incoming, code: Option<Code>) -> Step {
    let opened = async {
        let conn = incoming.accept().ok()?.await.ok()?;
        let (send, mut recv) = conn.accept_bi().await.ok()?;
        let shown = read_frame_within(&mut recv, blake3::OUT_LEN).await.ok()?;
        let right = match &code {
            // Compared in constant time, as `blake3::Hash` is.
            Some(code) => blake3::Hash::from_slice(&shown).is_ok_and(|shown| secret(&conn).is_ok_and(|secret| code.proof(&secret) == shown)),
            None => shown.is_empty(),
        };
        if !right {
            conn.close(0u32.into(), b"");
        }
        right.then_some(Opened { conn, send, recv })
    };
    Step::Opened(timeout(EXCHANGE_WAIT, opened).await.ok().flatten())
}

/// Works out the words with a device that may be met.
async fn exchange(opened: Opened, role: Role) -> Result<Met> {
    let Opened { conn, mut send, mut recv } = opened;
    let words = pairing::compare(role, &mut recv, &mut send, &secret(&conn)?).await?;
    Ok(Met { words, conn, role, send, recv })
}

/// What only the two ends of this one connection have.
fn secret(conn: &Connection) -> Result<[u8; 32]> {
    let mut secret = [0u8; 32];
    conn.export_keying_material(&mut secret, EXPORTER_LABEL, b"")
        .map_err(|_| SyncError::Local("the connection gave no secret to compare".to_owned()))?;
    Ok(secret)
}

/// Why pairing over `conn` ended with `error`: the other person's no, where that is what closed it.
fn ended(conn: &Connection, error: SyncError) -> SyncError {
    match (conn.close_reason(), error) {
        (Some(ConnectionError::ApplicationClosed(closed)), _) if closed.error_code == REFUSED.into() => SyncError::NotPaired(
            "the other device said the words did not match, so nothing was paired".to_owned(),
        ),
        (_, SyncError::Network(_)) => left(),
        (_, error) => error,
    }
}

fn left() -> SyncError {
    SyncError::NotPaired("the other device stopped pairing, so nothing was paired".to_owned())
}

/// Tells a session of a build from before this exchange to be updated, as it can show: it takes the
/// connection for one to pair over, and says why that closed.
async fn tell_older(endpoint: Endpoint, addr: EndpointAddr) {
    let telling = async {
        let Ok(conn) = endpoint.connect(addr, ALPN_PAIR_BEFORE).await else { return };
        // Closed at once, it could go before that session had taken the connection up, which it
        // then passes over without a word.
        n0_future::time::sleep(Duration::from_millis(500)).await;
        conn.close(OUTDATED.into(), UPDATE.as_bytes());
        conn.closed().await;
    };
    let _ = timeout(Duration::from_secs(6), telling).await;
}

/// The dialler closes once it has everything; the answerer waits for that, so neither tears
/// down data the other has not read yet.
async fn close(conn: &Connection, role: Role) {
    match role {
        Role::Dialled => conn.close(0u32.into(), b"done"),
        Role::Answered => {
            let _ = timeout(Duration::from_secs(5), conn.closed()).await;
        }
    }
}

/// This device's identity for a pairing: its device key, and what to call it.
///
/// # Errors
///
/// If the device key cannot be read or minted.
pub fn identity(store: &SharedStore, name: &str, platform: &str) -> Result<Identity> {
    let key = crate::node::device_key(store)?;
    Ok(Identity {
        node_id: key.public().to_string(),
        name: name.to_owned(),
        platform: platform.to_owned(),
        schema: lumenna_core::model::SCHEMA_VERSION,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framing::read_frame;

    /// Longer than anything here takes, and short enough to say what hung.
    const SOON: Duration = Duration::from_secs(30);

    /// An endpoint of no session: a stranger's, saying what it likes over `alpn`.
    async fn stranger(alpn: &[u8]) -> Endpoint {
        crate::node::bind(SecretKey::generate(), alpn, Network::LocalOnly, "lumt-none", Announce::Nothing).await.unwrap().0
    }

    fn code_of(session: &Invitation) -> Code {
        let Way::Wait(code) = &session.way else { panic!("it shows no code") };
        code.clone()
    }

    fn identity(name: &str, key: u8) -> Identity {
        Identity { node_id: format!("{key:02x}").repeat(32), name: name.to_owned(), platform: "linux".to_owned(), schema: 1 }
    }

    async fn soon<T>(what: impl Future<Output = T>) -> T {
        timeout(SOON, what).await.expect("it hung")
    }

    /// A waiting session, and one joined to it with its code.
    async fn met() -> (Invitation, Met, Invitation, Met) {
        let waiting = Invitation::wait(Network::LocalOnly).await.unwrap();
        let joining = Invitation::join(Network::LocalOnly, code_of(&waiting)).await.unwrap().at(waiting.addr());
        let (here, there) = soon(async { tokio::join!(waiting.meet(|_| {}), joining.meet(|_| {})) }).await;
        (waiting, here.unwrap(), joining, there.unwrap())
    }

    #[tokio::test]
    async fn a_stranger_without_the_code_is_told_nothing_and_the_device_with_it_is_still_met() {
        let waiting = Invitation::wait(Network::LocalOnly).await.unwrap();
        let (stranger, address, code) = (stranger(ALPN_PAIR).await, waiting.addr(), code_of(&waiting));
        let strangers = async {
            // What anyone on the network can hear is the session's key and where it is. Nothing, a
            // guess, and the proof of another code each end the same.
            let of_another = Code::fresh().unwrap();
            for shown in [Some(Vec::new()), Some(vec![0; 32]), None] {
                let conn = stranger.connect(address.clone(), ALPN_PAIR).await.unwrap();
                let shown = shown.unwrap_or_else(|| of_another.proof(&secret(&conn).unwrap()).as_bytes().to_vec());
                let (mut send, mut recv) = conn.open_bi().await.unwrap();
                write_frame(&mut send, &shown).await.unwrap();
                write_frame(&mut send, &[0; 32]).await.unwrap();
                assert!(read_frame(&mut recv).await.is_err(), "not a byte came back");
            }
            let joining = Invitation::join(Network::LocalOnly, code).await.unwrap().at(address.clone());
            let met = joining.meet(|_| {}).await.unwrap();
            (joining, met)
        };
        let (here, (_joining, there)) = soon(async { tokio::join!(waiting.meet(|_| {}), strangers) }).await;
        assert_eq!(here.unwrap().words, there.words);
    }

    #[tokio::test]
    async fn a_stranger_who_stays_silent_holds_up_nobody() {
        let waiting = Invitation::wait(Network::LocalOnly).await.unwrap();
        let (stranger, address, code) = (stranger(ALPN_PAIR).await, waiting.addr(), code_of(&waiting));
        let joining = async {
            let _silent = stranger.connect(address.clone(), ALPN_PAIR).await.unwrap();
            let started = Instant::now();
            let joining = Invitation::join(Network::LocalOnly, code).await.unwrap().at(address.clone());
            let met = joining.meet(|_| {}).await.unwrap();
            (started.elapsed(), joining, met)
        };
        let (here, (took, ..)) = soon(async { tokio::join!(waiting.meet(|_| {}), joining) }).await;
        here.unwrap();
        assert!(took < EXCHANGE_WAIT, "it waited for the silent one: {took:?}");
    }

    #[tokio::test]
    async fn an_exchange_recorded_whole_is_refused_when_it_is_said_again() {
        let waiting = Invitation::wait(Network::LocalOnly).await.unwrap();
        let (dialler, address, code) = (stranger(ALPN_PAIR).await, waiting.addr(), code_of(&waiting));
        let recording = async {
            // Everything a device with the code sends, up to showing the words.
            let conn = dialler.connect(address.clone(), ALPN_PAIR).await.unwrap();
            let (mut send, mut recv) = conn.open_bi().await.unwrap();
            let proof = code.proof(&secret(&conn).unwrap()).as_bytes().to_vec();
            write_frame(&mut send, &proof).await.unwrap();
            let mut sent = Vec::new();
            let words = pairing::compare(Role::Dialled, &mut recv, &mut Kept(&mut send, &mut sent), &secret(&conn).unwrap()).await;
            (proof, sent, words.unwrap(), conn)
        };
        let (here, (proof, sent, words, _conn)) = soon(async { tokio::join!(waiting.meet(|_| {}), recording) }).await;
        let here = here.unwrap();
        assert_eq!(here.words, words, "the exchange recorded was a good one");
        waiting.refuse(here);

        let replaying = async {
            let again = stranger(ALPN_PAIR).await;
            let conn = again.connect(address.clone(), ALPN_PAIR).await.unwrap();
            let (mut send, mut recv) = conn.open_bi().await.unwrap();
            write_frame(&mut send, &proof).await.unwrap();
            let _ = tokio::io::AsyncWriteExt::write_all(&mut send, &sent).await;
            read_frame(&mut recv).await.is_err()
        };
        let nobody = async { timeout(Duration::from_secs(3), waiting.meet(|_| {})).await.is_err() };
        let (nobody, refused) = soon(async { tokio::join!(nobody, replaying) }).await;
        assert!(refused, "not a byte came back");
        assert!(nobody, "and nobody was met");
    }

    /// A writer that keeps a copy of what goes through it.
    struct Kept<'a>(&'a mut SendStream, &'a mut Vec<u8>);

    impl tokio::io::AsyncWrite for Kept<'_> {
        fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, bytes: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
            let Self(to, kept) = self.get_mut();
            let wrote = tokio::io::AsyncWrite::poll_write(std::pin::Pin::new(&mut **to), cx, bytes);
            if let std::task::Poll::Ready(Ok(n)) = &wrote {
                kept.extend_from_slice(&bytes[..*n]);
            }
            wrote
        }
        fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            tokio::io::AsyncWrite::poll_flush(std::pin::Pin::new(&mut *self.get_mut().0), cx)
        }
        fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            tokio::io::AsyncWrite::poll_shutdown(std::pin::Pin::new(&mut *self.get_mut().0), cx)
        }
    }

    #[tokio::test]
    async fn a_stranger_answering_in_the_place_of_the_device_with_the_code_is_not_met() {
        let code = Code::fresh().unwrap();
        let impostor = stranger(ALPN_PAIR).await;
        let answering = tokio::spawn({
            let impostor = impostor.clone();
            async move { while let Some(incoming) = impostor.accept().await { let _ = incoming.accept().unwrap().await; } }
        });
        let there = EndpointAddr::from_parts(code.key().public(), impostor.addr().addrs);
        let joining = Invitation::join(Network::LocalOnly, code).await.unwrap().at(there);
        let failed = timeout(SOON * 2, joining.meet(|_| {})).await.expect("it hung").unwrap_err();
        assert!(failed.to_string().contains("no device answered that code"), "{failed}");
        answering.abort();
    }

    #[tokio::test]
    async fn a_wrong_code_meets_nobody_and_the_session_waiting_never_hears_of_it() {
        let waiting = Invitation::wait(Network::LocalOnly).await.unwrap();
        let wrong = Code::fresh().unwrap();
        // Where the right one is, as someone who misheard a letter would have it at best.
        let there = EndpointAddr::from_parts(wrong.key().public(), waiting.addr().addrs);
        let joining = Invitation::join(Network::LocalOnly, wrong).await.unwrap().at(there);
        let joining = timeout(SOON * 2, joining.meet(|_| {}));
        tokio::select! {
            failed = joining => assert!(failed.expect("it hung").unwrap_err().to_string().contains("Check the code")),
            met = waiting.meet(|_| {}) => panic!("it met {met:?}"),
        }
    }

    #[tokio::test]
    async fn a_no_tells_neither_who_the_other_is_and_the_code_is_good_for_another_try() {
        let (waiting, mut here, joining, there) = met().await;
        // Yes here, no there.
        let me = identity("laptop", 1);
        let (refused, ()) = soon(async {
            tokio::join!(waiting.agree(&mut here, &me), async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                joining.refuse(there);
            })
        })
        .await;
        assert!(matches!(&refused, Err(SyncError::NotPaired(why)) if why.contains("said the words did not match")), "{refused:?}");
        // The same code, on both, as the person tries again.
        let again = Invitation::join(Network::LocalOnly, code_of(&waiting)).await.unwrap().at(waiting.addr());
        let (here, there) = soon(async { tokio::join!(waiting.meet(|_| {}), again.meet(|_| {})) }).await;
        let (mut here, mut there) = (here.unwrap(), there.unwrap());
        let you = identity("phone", 2);
        let (at_here, at_there) = soon(async { tokio::join!(waiting.agree(&mut here, &me), again.agree(&mut there, &you)) }).await;
        assert_eq!((at_here.unwrap().name.as_str(), at_there.unwrap().name.as_str()), ("phone", "laptop"));
    }

    #[tokio::test]
    async fn a_device_that_says_yes_is_told_nothing_until_this_one_does() {
        let waiting = Invitation::wait(Network::LocalOnly).await.unwrap();
        let (dialler, code) = (stranger(ALPN_PAIR).await, code_of(&waiting));
        let eager = async {
            let conn = dialler.connect(waiting.addr(), ALPN_PAIR).await.unwrap();
            let mut met = greet(&conn, Some(&code)).await.unwrap();
            // Yes, and who it is, before being asked.
            write_frame(&mut met.send, b"yes").await.unwrap();
            write_frame(&mut met.send, &serde_json::to_vec(&identity("eager", 3)).unwrap()).await.unwrap();
            let heard = read_frame(&mut met.recv).await;
            (heard.is_err(), conn.close_reason())
        };
        let refusing = async {
            let met = waiting.meet(|_| {}).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            waiting.refuse(met);
        };
        let ((nothing, _), ()) = soon(async { tokio::join!(eager, refusing) }).await;
        assert!(nothing, "not even whether the words matched, but that it ended");
    }

    #[tokio::test]
    async fn someone_between_two_devices_shows_each_other_words() {
        // It has the code, from overhearing it, and so gets as far as anyone can: words on each side
        // that come of two connections.
        let victim = Invitation::wait(Network::LocalOnly).await.unwrap();
        let code = code_of(&victim);
        let between = Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled)
            .secret_key(code.key())
            .alpns(vec![ALPN_PAIR.to_vec()])
            .bind()
            .await
            .unwrap();
        let other = Invitation::join(Network::LocalOnly, code.clone()).await.unwrap().at(between.addr());
        let onward = stranger(ALPN_PAIR).await;
        let middle = async {
            let Step::Opened(Some(opened)) = open(between.accept().await.unwrap(), Some(code.clone())).await else { panic!("it was not dialled") };
            let there = exchange(opened, Role::Answered).await.unwrap();
            let conn = onward.connect(victim.addr(), ALPN_PAIR).await.unwrap();
            (there, greet(&conn, Some(&code)).await.unwrap())
        };
        let (here, there, _) = soon(async { tokio::join!(victim.meet(|_| {}), other.meet(|_| {}), middle) }).await;
        assert_ne!(here.unwrap().words, there.unwrap().words, "a person comparing them says no");
    }

    /// Two sessions looking under a service of this test's own.
    async fn looking(service: &str) -> Invitation {
        Invitation::look_under(service).await.unwrap()
    }

    fn service(test: &str) -> String {
        format!("lumt-{test}{:x}", std::process::id() & 0xffff)
    }

    #[tokio::test]
    async fn two_devices_that_look_find_each_other_with_nothing_typed() {
        let service = service("a");
        let (a, b) = (looking(&service).await, looking(&service).await);
        let (here, there) = soon(async { tokio::join!(a.meet(|_| {}), b.meet(|_| {})) }).await;
        assert_eq!(here.unwrap().words, there.unwrap().words);
        assert_eq!((a.code(), b.code()), (None, None));
    }

    #[tokio::test]
    async fn a_no_to_a_stranger_who_looks_too_goes_on_to_the_persons_own_device() {
        let service = service("b");
        let mine = looking(&service).await;
        let stranger = looking(&service).await;
        // The stranger is met first, its own device not looking yet.
        let (met, theirs) = soon(async { tokio::join!(mine.meet(|_| {}), stranger.meet(|_| {})) }).await;
        let mut theirs = theirs.unwrap();
        let own = looking(&service).await;
        let eager = identity("stranger", 4);
        let strangers = async {
            let refused = stranger.agree(&mut theirs, &eager).await;
            assert!(matches!(refused, Err(SyncError::NotPaired(_))), "{refused:?}");
            // It goes on looking, and may meet nobody again, or be refused again.
            std::future::pending::<()>().await;
        };
        let person = async {
            mine.refuse(met.unwrap());
            let (here, there) = tokio::join!(mine.meet(|_| {}), own.meet(|_| {}));
            assert_eq!(here.unwrap().words, there.unwrap().words, "the two of the person's");
        };
        soon(async {
            tokio::select! { () = person => {}, () = strangers => {} }
        })
        .await;
    }

    #[tokio::test]
    async fn three_devices_looking_at_once_are_said_and_two_of_them_meet() {
        let service = service("c");
        let sessions = [looking(&service).await, looking(&service).await, looking(&service).await];
        // Each has heard both of the others before any looks for one to meet.
        soon(async {
            while sessions.iter().any(|session| session.local.subscribe().0.len() < 2) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
        let meetings: Vec<_> = sessions
            .into_iter()
            .map(|session| {
                let tell = tell.clone();
                tokio::spawn(async move {
                    let mut several = 0;
                    let met = session.meet(|nearby| several += i32::from(nearby == Nearby::Several)).await.unwrap();
                    tell.send((met.words.clone(), several)).unwrap();
                    // Kept open, as while its person compares the words.
                    std::future::pending::<()>().await;
                    drop(met);
                })
            })
            .collect();
        let (one, other) = soon(async { (told.recv().await.unwrap(), told.recv().await.unwrap()) }).await;
        assert_eq!(one.0, other.0, "the first two to be met are met with each other");
        assert_eq!((one.1, other.1), (1, 1), "and each had said that there were more");
        assert!(timeout(Duration::from_secs(2), told.recv()).await.is_err(), "the third looks on");
        meetings.iter().for_each(tokio::task::JoinHandle::abort);
    }

    #[tokio::test]
    async fn a_session_waiting_with_a_code_is_never_met_by_one_that_looks() {
        let service = service("d");
        let code = Code::fresh().unwrap();
        let waiting = Invitation::open(code.key(), Network::LocalOnly, &service, Announce::Session(Pairing::Code), Way::Wait(code)).await.unwrap();
        let looks = looking(&service).await;
        soon(async {
            while looks.local.subscribe().0.is_empty() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        let heard = Mutex::new(Vec::new());
        tokio::select! {
            met = waiting.meet(|_| {}) => panic!("it met {met:?}"),
            met = looks.meet(|nearby| heard.lock().unwrap().push(nearby)) => panic!("it met {met:?}"),
            () = tokio::time::sleep(Duration::from_secs(4)) => {}
        }
        assert!(heard.lock().unwrap().is_empty(), "nor is it an older build's");
    }

    /// What a build from before shows, waiting to be dialled as it did.
    async fn an_older_build_shows(endpoint: &Endpoint) -> String {
        let incoming = endpoint.accept().await.unwrap();
        let conn = incoming.accept().unwrap().await.unwrap();
        conn.accept_bi().await.unwrap_err().to_string()
    }

    #[tokio::test]
    async fn the_code_of_an_older_build_is_refused_and_both_sides_say_to_update() {
        let (older, _heard) =
            crate::node::bind(SecretKey::generate(), ALPN_PAIR_BEFORE, Network::LocalOnly, PAIRING_SERVICE, Announce::Device).await.unwrap();
        let (shows, refused) =
            soon(async { tokio::join!(an_older_build_shows(&older), Invitation::older(Network::LocalOnly, older.id())) }).await;
        assert!(shows.contains(UPDATE), "{shows}");
        let Err(refused) = refused;
        assert!(refused.to_string().contains("Update Lumenna on the other device"), "{refused}");
    }

    #[tokio::test]
    async fn an_older_build_waiting_on_the_network_is_said_to_be_there_and_told() {
        let service = service("e");
        let (older, _heard) = crate::node::bind(SecretKey::generate(), ALPN_PAIR_BEFORE, Network::LocalOnly, &service, Announce::Device).await.unwrap();
        let looks = looking(&service).await;
        let heard = Mutex::new(Vec::new());
        let shows = soon(async {
            tokio::select! {
                shows = an_older_build_shows(&older) => shows,
                met = looks.meet(|nearby| heard.lock().unwrap().push(nearby)) => panic!("it met {met:?}"),
            }
        })
        .await;
        assert!(shows.contains(UPDATE), "{shows}");
        assert_eq!(*heard.lock().unwrap(), [Nearby::Older]);
    }
}
