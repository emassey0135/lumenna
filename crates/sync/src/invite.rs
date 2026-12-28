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

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, PoisonError};

use iroh::endpoint::{Connection, ConnectionError, Incoming, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey};
use n0_future::boxed::BoxFuture;
use n0_future::time::{Duration, Instant, timeout};
use n0_future::{FuturesUnordered, StreamExt};
use tokio::sync::oneshot;

use crate::discovery::{Announce, Found, LocalLookup, Pairing};
use crate::error::{Result, SyncError};
use crate::framing::{read_frame_within, write_frame};
use crate::moving::while_moving;
use crate::node::{Network, PEER_TIMEOUT, finish};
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

/// How long the part of the exchange that waits for no person gets where a code is shown, perhaps over
/// a slow relay: only a device with the code gets that far to hold it up. And how long one that
/// dialled gets to show what it is there for, which holds up nobody ([`AT_ONCE`]).
const EXCHANGE_WAIT: Duration = Duration::from_secs(10);

/// The same between devices that look, on one network, where the one being answered or dialled holds
/// up the rest.
const LOOK_WAIT: Duration = Duration::from_secs(3);

/// How long a device that looks and was dialled may take to answer while there is nothing else to do:
/// past the longest it may be spacing its meetings ([`SPACED`]). Once [`LOOK_WAIT`] is over, another
/// to dial or to answer comes first.
const LOOK_ANSWER_WAIT: Duration = Duration::from_secs(12);

/// The seconds between one meeting that came to nothing and the next, as they add up; the last from
/// then on. A stranger knows the words of a meeting before they show, and can go unless they are the
/// ones it wants, so this is what each of its tries costs. It stops at eight, or a few would close a
/// session to everyone.
const SPACED: [u64; 4] = [1, 2, 4, 8];

/// How long a session that did not answer is left before it is dialled again.
const RETRY_AFTER: Duration = Duration::from_secs(5);

/// How long a device whose words were refused is left before it may be met again: long enough to
/// meet another first, and short enough that a no by mistake is put right by waiting.
const REFUSED_FOR: Duration = Duration::from_secs(30);

/// The most devices heard out at once before each has shown what it is there for. Another then takes
/// the place of the one that has been silent longest, so that silence shuts nobody out.
const AT_ONCE: usize = 64;

/// The most that have shown it and wait their turn, and the most older builds told at once.
const WAITING: usize = 16;
const TELLING: usize = 4;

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
    /// The first sync, run straight after over the same connection. One that failed undoes nothing:
    /// this device lists the other, and syncs with it as with any it is paired with.
    pub synced: Result<Summary>,
}

/// Something else on the network, worth telling the person while a session looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    /// What the person has been told of, once each.
    said: Mutex<HashSet<Nearby>>,
    /// Older builds told to update.
    told: Mutex<HashSet<EndpointId>>,
    /// The waits between meetings that come to nothing: those dialled and those answered apart, so
    /// that a stranger who dials does not keep this device from dialling the person's own.
    dialling: Mutex<Spacing>,
    answering: Mutex<Spacing>,
}

/// How meetings of one kind have gone, and so when there may be another.
#[derive(Debug, Default)]
struct Spacing {
    wasted: usize,
    due: Option<Instant>,
}

impl Spacing {
    /// One came to nothing, with nobody here having answered its words.
    fn waste(&mut self) {
        let wait = SPACED[self.wasted.min(SPACED.len() - 1)];
        self.wasted += 1;
        self.due = Some(Instant::now() + Duration::from_secs(wait));
    }

    fn is_due(&self) -> bool {
        self.due.is_none_or(|due| due <= Instant::now())
    }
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
    /// What it committed to, of the words.
    committed: Vec<u8>,
}

/// A device being dialled: since when, and how it comes out.
struct Dialling {
    since: Instant,
    them: EndpointId,
    met: BoxFuture<Option<Met>>,
}

/// How something under way while a session looks or waits came out.
enum Step {
    /// A device that dialled is one this session may meet, or was not.
    Opened(u64, Option<Opened>),
    /// An older build was told, or could not be reached to be.
    Told(EndpointId),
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
        Self::older_under(PAIRING_SERVICE, network, id).await
    }

    async fn older_under(service: &str, network: Network, id: EndpointId) -> Result<std::convert::Infallible> {
        let code = Code::fresh()?;
        let session = Self::open(SecretKey::generate(), network, service, Announce::Nothing, Way::Join(code, None)).await?;
        let addr = session.locate(id, HEARD_DIAL_WAIT).await;
        tell_older(session.endpoint.clone(), addr).await;
        session.close().await;
        Err(SyncError::NotPaired(OLDER_CODE.to_owned()))
    }

    async fn open(key: SecretKey, network: Network, service: &str, announce: Announce, way: Way) -> Result<Self> {
        let (endpoint, local) = crate::node::bind(key, ALPN_PAIR, network, service, announce).await?;
        Ok(Self { endpoint, local, way, later: Mutex::default(), said: Mutex::default(), told: Mutex::default(), dialling: Mutex::default(), answering: Mutex::default() })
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
    /// `nearby` hears once each what else is on the network while a session looks or waits.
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
                // The other may first leave this one waiting, spacing its meetings.
                let spaced = Duration::from_secs(SPACED[SPACED.len() - 1]);
                timeout(EXCHANGE_WAIT + spaced, greet(&conn, Some(code))).await.map_err(|_| left())?.map_err(|e| ended(&conn, e))
            }
            Way::Wait(code) => self.found(Some(code), &mut nearby).await,
            Way::Look => self.found(None, &mut nearby).await,
        }
    }

    /// Waits to be dialled by a device with `code`, dialling nobody, or, without one, by another that
    /// looks, and looks for one to dial.
    ///
    /// When two sessions that look find each other, the one with the smaller key dials and the
    /// other waits, so they meet once rather than twice. One is dialled at a time, and nobody
    /// who dialled is met meanwhile, or the device dialled could show words for a meeting this one
    /// has left. A dial that goes unanswered is left first, when there is another to turn to.
    async fn found(&self, code: Option<&Code>, nearby: &mut impl FnMut(Nearby)) -> Result<Met> {
        let mut heard = self.local.subscribe().1;
        let mut under_way: FuturesUnordered<BoxFuture<Step>> = FuturesUnordered::new();
        let mut dialling: Option<Dialling> = None;
        let mut telling: HashSet<EndpointId> = HashSet::new();
        // Each being heard out, oldest first, let go of by dropping its sender.
        let mut opening: VecDeque<(u64, oneshot::Sender<()>)> = VecDeque::new();
        let mut opened: VecDeque<Opened> = VecDeque::new();
        let mut number = 0;
        loop {
            self.say_who_is_nearby(code.is_none(), nearby);
            let unanswered = dialling.as_ref().is_none_or(|dial| dial.since.elapsed() >= LOOK_WAIT);
            // Before another is dialled, so that dialling those who never answer leaves room for one that
            // dials. One heard to be looking comes first, as the person's own is, and the newest, which
            // is the likeliest to be there still.
            opened.retain(|one| one.conn.close_reason().is_none() && !self.is_for_later(one.conn.remote_id()));
            let next = if unanswered && lock(&self.answering).is_due() {
                let looking = self.looking();
                let best = opened.iter().rposition(|one| looking.contains(&one.conn.remote_id()));
                best.or(opened.len().checked_sub(1)).and_then(|at| opened.remove(at))
            } else {
                None
            };
            if let Some(next) = next {
                if let Some(dial) = dialling.take() {
                    self.leave(dial.them, RETRY_AFTER);
                }
                let conn = next.conn.clone();
                let limit = if code.is_some() { EXCHANGE_WAIT } else { LOOK_WAIT };
                if let Ok(Ok(met)) = timeout(limit, answered(next)).await {
                    return Ok(met);
                }
                // It had this side's nonce, and so may have known the words.
                lock(&self.answering).waste();
                conn.close(0u32.into(), b"no words");
                continue;
            }
            if code.is_none() {
                if telling.len() < TELLING
                    && let Some(older) = self.older_to_tell(&telling)
                {
                    telling.insert(older.id);
                    under_way.push(Box::pin(told(self.endpoint.clone(), older)));
                }
                if unanswered
                    && lock(&self.dialling).is_due()
                    && let Some(them) = self.next_to_dial(dialling.as_ref().map(|dial| dial.them))
                {
                    if let Some(dial) = dialling.take() {
                        self.leave(dial.them, RETRY_AFTER);
                    }
                    dialling = Some(Dialling {
                        since: Instant::now(),
                        them: them.id,
                        met: Box::pin(dialled(self.endpoint.clone(), them)),
                    });
                }
            }
            tokio::select! {
                incoming = self.endpoint.accept() => {
                    let incoming = incoming.ok_or_else(|| {
                        SyncError::Network("the pairing session closed".to_owned())
                    })?;
                    if opening.len() >= AT_ONCE {
                        opening.pop_front();
                    }
                    let (keep, let_go) = oneshot::channel();
                    number += 1;
                    opening.push_back((number, keep));
                    under_way.push(Box::pin(open(number, incoming, code.cloned(), let_go)));
                }
                Some(step) = under_way.next(), if !under_way.is_empty() => match step {
                    Step::Opened(which, one) => {
                        opening.retain(|(number, _)| *number != which);
                        if one.is_some() && opened.len() >= WAITING {
                            opened.pop_front();
                        }
                        opened.extend(one);
                    }
                    Step::Told(id) => {
                        telling.remove(&id);
                        lock(&self.told).insert(id);
                    }
                },
                met = async { dialling.as_mut().expect("one is being dialled").met.as_mut().await }, if dialling.is_some() => {
                    if let Some(met) = met {
                        return Ok(met);
                    }
                    if let Some(dial) = dialling.take() {
                        self.leave(dial.them, RETRY_AFTER);
                    }
                }
                _ = heard.recv() => {}
                // A session left for later is due again without anything being heard, as is the next
                // meeting after one that came to nothing.
                () = n0_future::time::sleep(Duration::from_millis(500)) => {}
            }
        }
    }

    /// Tells `nearby`, once each, what else is on this network that its person should know of.
    fn say_who_is_nearby(&self, looks: bool, nearby: &mut impl FnMut(Nearby)) {
        let heard = self.local.subscribe().0;
        let several = looks && heard.iter().filter(|found| found.pairing == Some(Pairing::Look)).count() > 1;
        let older = heard.iter().any(|found| found.pairing.is_none());
        for (there, what) in [(older, Nearby::Older), (several, Nearby::Several)] {
            if there && lock(&self.said).insert(what) {
                nearby(what);
            }
        }
    }

    /// A session of an older build that nobody here has told to update, or is `telling`. Only a
    /// session that looks tells one, since it ends that session, which would have met this one.
    fn older_to_tell(&self, telling: &HashSet<EndpointId>) -> Option<Found> {
        let told = lock(&self.told);
        self.local.subscribe().0.into_iter().find(|found| found.pairing.is_none() && !told.contains(&found.id) && !telling.contains(&found.id))
    }

    /// The sessions heard to be looking on this network.
    fn looking(&self) -> HashSet<EndpointId> {
        self.local.subscribe().0.into_iter().filter(|found| found.pairing == Some(Pairing::Look)).map(|found| found.id).collect()
    }

    /// The next session on this network to dial, one never dialled first, and not the one `dialling`.
    fn next_to_dial(&self, dialling: Option<EndpointId>) -> Option<Found> {
        let me = self.endpoint.id();
        let later = lock(&self.later);
        let now = Instant::now();
        self.local
            .subscribe()
            .0
            .into_iter()
            .filter(|them| them.pairing == Some(Pairing::Look) && me < them.id && dialling != Some(them.id) && later.get(&them.id).is_none_or(|due| *due <= now))
            .min_by_key(|them| later.get(&them.id).copied())
    }

    fn is_for_later(&self, id: EndpointId) -> bool {
        lock(&self.later).get(&id).is_some_and(|due| *due > Instant::now())
    }

    fn leave(&self, id: EndpointId, wait: Duration) {
        lock(&self.later).insert(id, Instant::now() + wait);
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

    /// Waits for the other device to end the meeting while the words are compared here, and says why:
    /// its person said no first, or it has gone. The words are then of no use, and a session that
    /// looks or waits can [`meet`](Self::meet) another.
    pub async fn ended(&self, met: &Met) -> SyncError {
        met.conn.closed().await;
        self.leave(met.conn.remote_id(), REFUSED_FOR);
        // Nobody here answered it, so it cost a stranger no more than one whose words never showed.
        match met.role {
            Role::Dialled => lock(&self.dialling).waste(),
            Role::Answered => lock(&self.answering).waste(),
        }
        ended(&met.conn, left())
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
    /// new device has everything before this returns. Once written they are paired here, however the
    /// sync then goes: it is given up as any session is, once nothing has moved for a while.
    ///
    /// # Errors
    ///
    /// If the devices cannot be written, and nothing is paired here.
    pub async fn complete(&self, met: Met, store: &SharedStore, me: &Identity, peer: Identity) -> Result<Paired> {
        self.complete_within(PEER_TIMEOUT, met, store, me, peer).await
    }

    async fn complete_within(&self, quiet: Duration, met: Met, store: &SharedStore, me: &Identity, peer: Identity) -> Result<Paired> {
        let Met { conn, role, mut send, mut recv, .. } = met;
        pairing::enroll(store, me, &peer)?;
        let synced = while_moving(quiet, |moved| async move {
            let summary = session::run(store, &mut moved.on(&mut recv), &mut moved.on(&mut send)).await?;
            finish(&mut send, &mut recv).await?;
            Ok(summary)
        })
        .await;
        if synced.is_ok() {
            close(&conn, role).await;
        }
        Ok(Paired { peer, synced })
    }

    /// Closes the session.
    pub async fn close(&self) {
        self.endpoint.close().await;
    }
}

fn lock<T>(held: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a session heard on the local network is.
fn address(found: &Found) -> EndpointAddr {
    EndpointAddr::from_parts(found.id, found.addrs.iter().copied().map(iroh::TransportAddr::Ip))
}

/// Dials a session that looks, as this one does. One that has gone without saying so (a closed
/// laptop, a phone off the network) can stay announced for a while, so the dial gives up quickly.
async fn dialled(endpoint: Endpoint, them: Found) -> Option<Met> {
    let conn = timeout(HEARD_DIAL_WAIT, endpoint.connect(address(&them), ALPN_PAIR)).await.ok()?.ok()?;
    timeout(LOOK_ANSWER_WAIT, greet(&conn, None)).await.ok()?.ok()
}

/// The dialler's side of meeting: shows it has `code`, where the other asks for one, then works
/// out the words.
async fn greet(conn: &Connection, code: Option<&Code>) -> Result<Met> {
    let (mut send, mut recv) = conn.open_bi().await.map_err(|e| SyncError::Network(e.to_string()))?;
    let secret = secret(conn)?;
    let proof = code.map(|code| code.proof(&secret).as_bytes().to_vec()).unwrap_or_default();
    write_frame(&mut send, &proof).await?;
    let words = pairing::dial(&mut recv, &mut send, &secret).await?;
    Ok(Met { words, conn: conn.clone(), role: Role::Dialled, send, recv })
}

/// The answerer's side of being dialled, up to where something has to be sent back: nothing is to a
/// device that does not show it has `code`, or, where any that looks will do, that does not say that
/// is what it is doing. Given up when `let_go` is.
async fn open(which: u64, incoming: Incoming, code: Option<Code>, let_go: oneshot::Receiver<()>) -> Step {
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
            return None;
        }
        let committed = read_frame_within(&mut recv, blake3::OUT_LEN).await.ok()?;
        Some(Opened { conn, send, recv, committed })
    };
    let opened = tokio::select! {
        opened = timeout(EXCHANGE_WAIT, opened) => opened.ok().flatten(),
        _ = let_go => None,
    };
    Step::Opened(which, opened)
}

/// Works out the words with a device that dialled, and may be met.
async fn answered(opened: Opened) -> Result<Met> {
    let Opened { conn, mut send, mut recv, committed } = opened;
    let words = pairing::answer(&committed, &mut recv, &mut send, &secret(&conn)?).await?;
    Ok(Met { words, conn, role: Role::Answered, send, recv })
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
    // Not that nothing was paired: past both yeses it may list this device, which does not list it.
    SyncError::NotPaired("the other device stopped pairing before it was done".to_owned())
}

/// Tells the session of an older build heard on this network.
async fn told(endpoint: Endpoint, older: Found) -> Step {
    tell_older(endpoint, address(&older)).await;
    Step::Told(older.id)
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

    /// Whether the session answered with nothing at all, not even part of a frame.
    async fn nothing_came_back(recv: &mut RecvStream) -> bool {
        !matches!(recv.read(&mut [0]).await, Ok(Some(_)))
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
                assert!(nothing_came_back(&mut recv).await, "not a byte came back");
            }
            let joining = Invitation::join(Network::LocalOnly, code).await.unwrap().at(address.clone());
            let met = joining.meet(|_| {}).await.unwrap();
            (joining, met)
        };
        let (here, (_joining, there)) = soon(async { tokio::join!(waiting.meet(|_| {}), strangers) }).await;
        assert_eq!(here.unwrap().words, there.words);
    }

    #[tokio::test]
    async fn strangers_who_stay_silent_hold_up_nobody_however_many() {
        let waiting = Invitation::wait(Network::LocalOnly).await.unwrap();
        let (stranger, address, code) = (stranger(ALPN_PAIR).await, waiting.addr(), code_of(&waiting));
        let joining = async {
            let mut silent = Vec::new();
            for _ in 0..=AT_ONCE {
                silent.push(stranger.connect(address.clone(), ALPN_PAIR).await.unwrap());
            }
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
            let words = pairing::dial(&mut recv, &mut Kept(&mut send, &mut sent), &secret(&conn).unwrap()).await;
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
            // As one write, so that it is all sent before the first of it is refused.
            let mut whole = Vec::new();
            write_frame(&mut whole, &proof).await.unwrap();
            whole.extend_from_slice(&sent);
            send.write_all(&whole).await.unwrap();
            nothing_came_back(&mut recv).await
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
        let (reached, mut dialled) = tokio::sync::mpsc::unbounded_channel();
        let answering = tokio::spawn({
            let impostor = impostor.clone();
            async move {
                while let Some(incoming) = impostor.accept().await {
                    let _ = reached.send(());
                    let _ = incoming.accept().unwrap().await;
                }
            }
        });
        let there = EndpointAddr::from_parts(code.key().public(), impostor.addr().addrs);
        let joining = Invitation::join(Network::LocalOnly, code).await.unwrap().at(there);
        let failed = timeout(SOON * 2, joining.meet(|_| {})).await.expect("it hung").unwrap_err();
        assert!(failed.to_string().contains("no device answered that code"), "{failed}");
        assert!(dialled.try_recv().is_ok(), "the stranger was there to be met");
        answering.abort();
    }

    #[tokio::test]
    async fn a_wrong_code_meets_nobody_and_the_right_one_then_does() {
        let waiting = Invitation::wait(Network::LocalOnly).await.unwrap();
        let (wrong, right) = (Code::fresh().unwrap(), code_of(&waiting));
        // Where the right one is, as someone who misheard a letter would have it at best.
        let there = EndpointAddr::from_parts(wrong.key().public(), waiting.addr().addrs);
        let joining = async {
            let joining = Invitation::join(Network::LocalOnly, wrong).await.unwrap().at(there);
            let failed = joining.meet(|_| {}).await.unwrap_err();
            assert!(failed.to_string().contains("Check the code"), "{failed}");
            let joining = Invitation::join(Network::LocalOnly, right).await.unwrap().at(waiting.addr());
            let met = joining.meet(|_| {}).await.unwrap();
            (joining, met)
        };
        let both = async { tokio::join!(waiting.meet(|_| {}), joining) };
        let (here, (_joining, there)) = timeout(SOON * 2, both).await.expect("it hung");
        assert_eq!(here.unwrap().words, there.words);
    }

    #[tokio::test]
    async fn a_no_on_either_device_is_all_the_other_is_told_and_the_code_is_good_for_another_try() {
        let me = identity("laptop", 1);
        let (waiting, mut here, joining, there) = met().await;
        // Yes here, no there.
        let (refused, ()) = soon(async { tokio::join!(waiting.agree(&mut here, &me), async { joining.refuse(there) }) }).await;
        assert!(matches!(&refused, Err(SyncError::NotPaired(why)) if why.contains("said the words did not match")), "{refused:?}");
        // No here, where nobody there has answered yet.
        let other = Invitation::join(Network::LocalOnly, code_of(&waiting)).await.unwrap().at(waiting.addr());
        let (here, there) = soon(async { tokio::join!(waiting.meet(|_| {}), other.meet(|_| {})) }).await;
        waiting.refuse(here.unwrap());
        let why = soon(other.ended(&there.unwrap())).await.to_string();
        assert!(why.contains("said the words did not match"), "{why}");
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
            (nothing_came_back(&mut met.recv).await, conn.close_reason())
        };
        let refusing = async {
            let met = waiting.meet(|_| {}).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            waiting.refuse(met);
        };
        let ((nothing, ended), ()) = soon(async { tokio::join!(eager, refusing) }).await;
        assert!(nothing, "not a byte came back");
        assert!(matches!(ended, Some(ConnectionError::ApplicationClosed(closed)) if closed.error_code == REFUSED.into()));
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
            let (_keep, let_go) = oneshot::channel();
            let Step::Opened(_, Some(opened)) = open(0, between.accept().await.unwrap(), Some(code.clone()), let_go).await else { panic!("it was not dialled") };
            let there = answered(opened).await.unwrap();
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

    /// A code whose key is above or below `than`, which decides who would dial.
    fn code_whose_key_is(above: bool, than: EndpointId) -> Code {
        std::iter::repeat_with(|| Code::fresh().unwrap()).find(|code| (code.key().public() > than) == above).unwrap()
    }

    #[tokio::test]
    async fn a_session_waiting_with_a_code_is_never_met_by_one_that_looks_whichever_would_dial() {
        for (test, above) in [("d", true), ("f", false)] {
            let service = service(test);
            let looks = looking(&service).await;
            let code = code_whose_key_is(above, looks.endpoint.id());
            let waiting = Invitation::open(code.key(), Network::LocalOnly, &service, Announce::Session(Pairing::Code), Way::Wait(code)).await.unwrap();
            soon(async {
                while looks.local.subscribe().0.is_empty() || waiting.local.subscribe().0.is_empty() {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await;
            let heard = Mutex::new(Vec::new());
            tokio::select! {
                met = waiting.meet(|nearby| heard.lock().unwrap().push(nearby)) => panic!("it met {met:?}"),
                met = looks.meet(|nearby| heard.lock().unwrap().push(nearby)) => panic!("it met {met:?}"),
                () = tokio::time::sleep(Duration::from_secs(4)) => {}
            }
            assert!(heard.lock().unwrap().is_empty(), "nor is either an older build's, or one of several looking");
        }
    }

    /// One try of a stranger's at a device that looks: it says it looks too, commits, reads the
    /// other's nonce, from which it knows the words, and goes. Whether it was answered.
    async fn a_try(from: &Endpoint, to: &EndpointAddr) -> bool {
        let Ok(conn) = from.connect(to.clone(), ALPN_PAIR).await else { return false };
        let Ok((mut send, mut recv)) = conn.open_bi().await else { return false };
        let _ = write_frame(&mut send, &[]).await;
        let _ = write_frame(&mut send, &[7; 32]).await;
        matches!(timeout(Duration::from_secs(20), read_frame(&mut recv)).await, Ok(Ok(_)))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_stranger_who_goes_from_each_words_it_does_not_want_is_answered_more_and_more_seldom() {
        let looks = looking(&service("g")).await;
        let answered = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let tries: Vec<_> = (0..8)
            .map(|_| {
                let (to, answered) = (looks.addr(), std::sync::Arc::clone(&answered));
                tokio::spawn(async move {
                    // Each from a key of its own, as many at once as it likes.
                    let from = stranger(ALPN_PAIR).await;
                    loop {
                        if a_try(&from, &to).await {
                            answered.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                })
            })
            .collect();
        // At once, then a second, two, and four after: the next is eight later.
        let met = timeout(Duration::from_secs(12), looks.meet(|_| {})).await;
        assert!(met.is_err(), "it met {met:?}");
        tries.iter().for_each(tokio::task::JoinHandle::abort);
        let answered = answered.load(std::sync::atomic::Ordering::Relaxed);
        assert!((3..=4).contains(&answered), "{answered} tries in twelve seconds");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn strangers_who_go_quiet_do_not_keep_two_that_look_from_meeting() {
        // Whichever of the two dials.
        for test in ["h", "i"] {
            let service = service(test);
            let here = looking(&service).await;
            let quiet: Vec<_> = (0..6)
                .map(|_| {
                    let to = here.addr();
                    tokio::spawn(async move {
                        let from = stranger(ALPN_PAIR).await;
                        loop {
                            let Ok(conn) = from.connect(to.clone(), ALPN_PAIR).await else { continue };
                            let Ok((mut send, _recv)) = conn.open_bi().await else { continue };
                            let _ = write_frame(&mut send, &[]).await;
                            let _ = write_frame(&mut send, &[7; 32]).await;
                            conn.closed().await;
                        }
                    })
                })
                .collect();
            let there = async {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let there = looking(&service).await;
                let met = there.meet(|_| {}).await.unwrap();
                (there, met)
            };
            let started = Instant::now();
            let (met, (_there, too)) = soon(async { tokio::join!(here.meet(|_| {}), there) }).await;
            let took = started.elapsed();
            assert!(took < Duration::from_secs(9), "it took {took:?}");
            quiet.iter().for_each(tokio::task::JoinHandle::abort);
            assert_eq!(met.unwrap().words, too.words);
        }
    }

    #[tokio::test]
    async fn a_device_refused_that_dials_again_at_once_is_not_answered() {
        let looks = looking(&service("j")).await;
        let (from, to) = (stranger(ALPN_PAIR).await, looks.addr());
        let first = async {
            let conn = from.connect(to.clone(), ALPN_PAIR).await.unwrap();
            greet(&conn, None).await.unwrap()
        };
        let (met, _theirs) = soon(async { tokio::join!(looks.meet(|_| {}), first) }).await;
        looks.refuse(met.unwrap());
        tokio::select! {
            met = looks.meet(|_| {}) => panic!("it met {met:?}"),
            answered = a_try(&from, &to) => assert!(!answered, "it was answered"),
        }
    }

    #[tokio::test]
    async fn a_first_sync_that_stalls_is_given_up_and_the_devices_are_paired() {
        let (waiting, mut here, joining, mut there) = met().await;
        let (me, you) = (identity("laptop", 1), identity("phone", 2));
        let (peer, _) = soon(async { tokio::join!(waiting.agree(&mut here, &me), joining.agree(&mut there, &you)) }).await;
        let store = std::sync::Arc::new(Mutex::new(lumenna_store::Store::open_in_memory().unwrap()));
        // The other stays, and says nothing more.
        let paired = soon(waiting.complete_within(Duration::from_millis(500), here, &store, &real(&me), real(&peer.unwrap()))).await.unwrap();
        assert!(paired.synced.is_err());
        assert_eq!(store.lock().unwrap().snapshot().0.devices.len(), 2, "both are listed");
        drop(there);
    }

    /// `of` with a key that is one.
    fn real(of: &Identity) -> Identity {
        Identity { node_id: SecretKey::generate().public().to_string(), ..of.clone() }
    }

    /// What a build from before shows, waiting to be dialled as it did.
    async fn an_older_build_shows(endpoint: &Endpoint) -> String {
        let incoming = endpoint.accept().await.unwrap();
        let conn = incoming.accept().unwrap().await.unwrap();
        conn.accept_bi().await.unwrap_err().to_string()
    }

    #[tokio::test]
    async fn the_code_of_an_older_build_is_refused_and_both_sides_say_to_update() {
        let service = service("k");
        let (older, _heard) =
            crate::node::bind(SecretKey::generate(), ALPN_PAIR_BEFORE, Network::LocalOnly, &service, Announce::Device).await.unwrap();
        let telling = Invitation::older_under(&service, Network::LocalOnly, older.id());
        let (shows, refused) = soon(async { tokio::join!(an_older_build_shows(&older), telling) }).await;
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

    #[tokio::test]
    async fn a_session_waiting_with_a_code_says_an_older_build_is_there_and_leaves_it_be() {
        let service = service("l");
        let (older, _heard) = crate::node::bind(SecretKey::generate(), ALPN_PAIR_BEFORE, Network::LocalOnly, &service, Announce::Device).await.unwrap();
        let code = Code::fresh().unwrap();
        let waiting = Invitation::open(code.key(), Network::LocalOnly, &service, Announce::Session(Pairing::Code), Way::Wait(code)).await.unwrap();
        let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
        let said = async {
            assert_eq!(soon(told.recv()).await, Some(Nearby::Older));
            // It would have been dialled by now.
            tokio::time::sleep(Duration::from_secs(2)).await;
        };
        tokio::select! {
            shows = an_older_build_shows(&older) => panic!("its session was ended: {shows}"),
            met = waiting.meet(|nearby| tell.send(nearby).unwrap()) => panic!("it met {met:?}"),
            () = said => {}
        }
        assert!(told.try_recv().is_err(), "said once");
    }
}
