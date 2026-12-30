//! This device on the network: dialling its paired devices, and answering them.
//!
//! The endpoint's key is the device key, kept in the store (`Store::device_secret`), so
//! every process using the store is the same device. Only one of them runs the endpoint at a
//! time — whichever holds the sync lock — and the rest read and write the store as usual.
//!
//! **Trust is the `devices` document**. A connection from a key not listed there is
//! closed before a byte of data moves, and this device never dials one either. It is asked
//! again at every session, since a connection outlives one.
//!
//! **A connection is kept between sessions** while both devices are awake: each session is a
//! stream of its own on it, either side opening one, so a change goes across in a session's
//! round trips rather than after a new connection's handshake, which through a relay or a
//! hole being punched takes a second or more. Iroh's heartbeats keep it open, and say within
//! its idle timeout when the other device has gone; a kept connection that goes quiet for
//! [`KEPT_TIMEOUT`] is dropped and the device dialled afresh.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey};
use crate::discovery::{Announce, LocalLookup};
use lumenna_core::id::NodeId;

use crate::error::{Result, SyncError};
use crate::moving::{silent, while_moving};
use crate::session::{self, Summary};
use crate::framing::{read_frame_within, write_frame};
use crate::{ALPN_HAND, ALPN_SYNC, SharedStore, lock};

/// Which servers a device may lean on to find and reach its peers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    /// Iroh's relays and its address lookup service, plus the local network. Devices reach
    /// each other wherever they are; the relays forward traffic they cannot read.
    Internet,
    /// The local network only: no relay, no lookup service, nothing outside the building.
    /// Peers are found by mDNS or given an address. Also what tests use, offline.
    LocalOnly,
}

/// The mDNS service name paired devices advertise under, so they find each other on a local
/// network without any outside service.
const DEVICE_SERVICE: &str = "lumenna";

/// How long one peer gets to be reached, and then may go without a byte moving either way,
/// before a sync with it is given up for this round. A session that keeps moving takes as long
/// as it needs: a device catching up on months over a slow relay would otherwise begin again
/// every round and never finish.
pub const PEER_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a session on a kept connection may go without a byte moving before the connection
/// is taken for gone and the device dialled afresh. Short, since the two were in sync a round ago: a kept session
/// carries what changed since, and a device that went to sleep a moment ago leaves its
/// connection looking open until Iroh's idle timeout, longer than a round should wait.
pub const KEPT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long the other device may take over what it is handed: its keychain may ask its person first.
const HANDING: Duration = Duration::from_secs(120);

/// The most that is handed over at once, or said of it.
const MOST_HANDED: usize = 64 * 1024;

/// What takes in what a paired device hands over, or says why not: called on a thread that may wait.
pub type Taker = Arc<dyn Fn(NodeId, Vec<u8>) -> std::result::Result<(), String> + Send + Sync>;

/// What came of handing something over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handed {
    /// The other device has it.
    Taken,
    /// It did not take it, and says why.
    Refused(String),
}

pub(crate) async fn bind(
    secret: SecretKey,
    alpns: &[&[u8]],
    network: Network,
    service: &str,
    announce: Announce,
) -> Result<(Endpoint, LocalLookup)> {
    let builder = match network {
        Network::Internet => Endpoint::builder(iroh::endpoint::presets::N0),
        Network::LocalOnly => Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled),
    };
    let endpoint = builder
        .secret_key(secret)
        .alpns(alpns.iter().map(|alpn| alpn.to_vec()).collect())
        .bind()
        .await
        .map_err(|e| SyncError::Network(format!("could not open the network endpoint: {e}")))?;
    // The local network is the path that must always work, with no outside service.
    // Standard DNS-SD, so every platform's mDNS hears it; a network that forbids multicast
    // leaves it hearing nothing rather than refusing everything else.
    let local = LocalLookup::start(endpoint.id(), service, announce);
    // A browser hears no local network, so asking it only delays every first lookup.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    if let Ok(lookup) = endpoint.address_lookup() {
        lookup.add(local.clone());
    }
    Ok((endpoint, local))
}

/// The device key's public half, as the model writes it.
pub(crate) fn node_id(id: EndpointId) -> NodeId {
    NodeId::from_bytes(*id.as_bytes())
}

/// The other way round.
pub(crate) fn endpoint_id(id: NodeId) -> Result<EndpointId> {
    EndpointId::from_bytes(id.as_bytes())
        .map_err(|_| SyncError::Local(format!("a paired device's key, {}, is not a valid one", short(&id.to_string()))))
}

/// This device's key, minted into the store the first time anything asks.
///
/// # Errors
///
/// If the store cannot be read or written.
pub fn device_key(store: &SharedStore) -> Result<SecretKey> {
    let bytes = lock(store)?.device_secret(|| SecretKey::generate().to_bytes())?;
    Ok(SecretKey::from_bytes(&bytes))
}

/// How one peer went in a [`Node::sync_all`].
#[derive(Debug)]
pub struct PeerResult {
    /// The peer.
    pub node_id: NodeId,
    /// What its device record calls it.
    pub name: String,
    /// The session's summary, or why there was none.
    pub outcome: Result<Summary>,
}

/// This device's endpoint.
#[derive(Clone)]
pub struct Node {
    endpoint: Endpoint,
    store: SharedStore,
    _local: LocalLookup,
    arrived: Arc<tokio::sync::Notify>,
    /// The connection kept to each device, whichever side dialled it.
    kept: Arc<Mutex<HashMap<EndpointId, Connection>>>,
    taker: Arc<Mutex<Option<Taker>>>,
}

impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Node").field("id", &self.endpoint.id()).finish_non_exhaustive()
    }
}

impl Node {
    /// Opens the endpoint under this device's key.
    ///
    /// # Errors
    ///
    /// If the key cannot be read or the endpoint cannot bind.
    pub async fn bind(store: SharedStore, network: Network) -> Result<Self> {
        let secret = device_key(&store)?;
        let (endpoint, local) = bind(secret, &[ALPN_SYNC, ALPN_HAND], network, DEVICE_SERVICE, Announce::Device).await?;
        Ok(Self { endpoint, store, _local: local, arrived: Arc::default(), kept: Arc::default(), taker: Arc::default() })
    }

    /// This device's identifier.
    #[must_use]
    pub fn id(&self) -> NodeId {
        node_id(self.endpoint.id())
    }

    /// Where this endpoint can be reached right now — for tests, which have no lookup service.
    #[must_use]
    pub fn addr(&self) -> EndpointAddr {
        self.endpoint.addr()
    }

    /// Syncs every document with one paired device.
    ///
    /// # Errors
    ///
    /// If the peer is not in `devices`, cannot be reached, or the session fails.
    pub async fn sync_with(&self, peer: impl Into<EndpointAddr>) -> Result<Summary> {
        let addr = peer.into();
        let id = addr.id;
        if let Err(refused) = self.require_trusted(id) {
            // Unpaired since: what was kept for it goes too.
            if let Some(conn) = self.kept_conn(id) {
                self.forget(id, &conn);
                conn.close(1u32.into(), b"not paired");
            }
            return Err(refused);
        }
        let started = n0_future::time::Instant::now();
        if let Some(conn) = self.kept_conn(id) {
            match self.dial_session(&conn, KEPT_TIMEOUT).await {
                Ok(summary) => return Ok(summary),
                // Gone quiet or broken: dialled afresh below.
                Err(_) => self.forget(id, &conn),
            }
        }
        // A kept connection that did not answer is part of not reaching it.
        let left = PEER_TIMEOUT.saturating_sub(started.elapsed()).max(KEPT_TIMEOUT);
        let conn = n0_future::time::timeout(left, self.endpoint.connect(addr, ALPN_SYNC))
            .await
            .map_err(|_| silent())?
            // The common reasons are the ordinary ones — the device is off, asleep, or not
            // running sync — so say that, and keep Iroh's own words for whoever is debugging.
            .map_err(|e| {
                SyncError::Network(format!(
                    "could not reach it; it may be off, asleep, or not running sync ({e})"
                ))
            })?;
        // Dialling took a while, in which the device may have been unpaired.
        if let Err(refused) = self.require_trusted(id) {
            conn.close(1u32.into(), b"not paired");
            return Err(refused);
        }
        self.keep(id, &conn);
        // The other side may open its own sessions on it from now on.
        let (node, answering) = (self.clone(), conn.clone());
        n0_future::task::spawn(async move { node.answer_streams(&answering).await });
        let outcome = self.dial_session(&conn, PEER_TIMEOUT).await;
        if outcome.is_err() {
            self.forget(id, &conn);
        }
        outcome
    }

    /// One session on `conn`, on a stream this side opens, given up once nothing has moved on
    /// it for `quiet`.
    async fn dial_session(&self, conn: &Connection, quiet: Duration) -> Result<Summary> {
        while_moving(quiet, |moved| async move {
            let (mut send, mut recv) = conn.open_bi().await.map_err(|e| SyncError::Network(e.to_string()))?;
            let summary = session::run(&self.store, &mut moved.on(&mut recv), &mut moved.on(&mut send)).await?;
            // Said as soon as the changes are in the store, not after the goodbyes below, which can
            // take seconds — a view showing the store should redraw when the data is there.
            if !summary.changed.is_empty() {
                self.arrived.notify_one();
            }
            finish(&mut send, &mut recv).await?;
            Ok(summary)
        })
        .await
    }

    /// The connection kept to `peer`, if it is still open.
    fn kept_conn(&self, peer: EndpointId) -> Option<Connection> {
        let mut kept = self.kept.lock().ok()?;
        match kept.get(&peer) {
            Some(conn) if conn.close_reason().is_none() => Some(conn.clone()),
            Some(_) => {
                kept.remove(&peer);
                None
            }
            None => None,
        }
    }

    /// Keeps `conn` as the connection to `peer`. One it replaces closes once its last session
    /// lets go of it, Iroh closing a connection nothing holds.
    fn keep(&self, peer: EndpointId, conn: &Connection) {
        if let Ok(mut kept) = self.kept.lock() {
            kept.insert(peer, conn.clone());
        }
    }

    /// Lets go of `conn` as the connection to `peer`, unless another has replaced it since.
    fn forget(&self, peer: EndpointId, conn: &Connection) {
        if let Ok(mut kept) = self.kept.lock()
            && kept.get(&peer).is_some_and(|kept| kept.stable_id() == conn.stable_id())
        {
            kept.remove(&peer);
        }
    }

    /// The devices a connection is kept open to now: those that can be reached. Iroh's heartbeats say
    /// within its idle timeout, half a minute or so, when one has gone.
    #[must_use]
    pub fn connected(&self) -> BTreeSet<NodeId> {
        let Ok(mut kept) = self.kept.lock() else { return BTreeSet::new() };
        kept.retain(|_, conn| conn.close_reason().is_none());
        kept.keys().map(|id| node_id(*id)).collect()
    }

    /// Syncs with every paired device that answers, each with its own time limits
    /// ([`PEER_TIMEOUT`]), and records how each went for `lum sync status`.
    pub async fn sync_all(&self) -> Vec<PeerResult> {
        // A device the direct link (a watch's to its phone) synced, with nothing changed here
        // since, has nothing to be sent: it counts as synced without a connection.
        let (peers, linked): (Vec<Peer>, Vec<Peer>) = match lock(&self.store) {
            Ok(mut store) => {
                // The list as another process may have changed it. Where it cannot be read,
                // each device is refused below, which says so.
                let _ = store.refresh();
                let devices: Vec<Peer> = store
                    .snapshot()
                    .0
                    .devices
                    .values()
                    .filter(|d| d.node_id != self.id())
                    .map(|d| (d.node_id, d.name.clone()))
                    .collect();
                devices.into_iter().partition(|(id, _)| !store.linked_and_unchanged(&id.to_string()))
            }
            Err(_) => (Vec::new(), Vec::new()),
        };
        let mut results: Vec<PeerResult> = linked
            .into_iter()
            .map(|(node_id, name)| PeerResult { node_id, name, outcome: Ok(Summary::default()) })
            .collect();
        let mut tasks = Vec::new();
        for (node_id, name) in peers {
            let node = self.clone();
            tasks.push(n0_future::task::spawn(async move {
                let outcome = match endpoint_id(node_id) {
                    Ok(id) => node.sync_with(id).await,
                    Err(error) => Err(error),
                };
                node.record(node_id, &outcome);
                PeerResult { node_id, name, outcome }
            }));
        }
        for task in tasks {
            if let Ok(result) = task.await {
                results.push(result);
            }
        }
        results
    }

    /// Answers paired devices until the endpoint closes. Each connection is handled on its own
    /// task, so a slow peer holds up nobody else, and kept for this side's own sessions too.
    pub async fn serve(&self) {
        while let Some(incoming) = self.endpoint.accept().await {
            let node = self.clone();
            n0_future::task::spawn(async move {
                let Ok(accepting) = incoming.accept() else { return };
                let Ok(conn) = accepting.await else { return };
                node.answer(&conn).await;
            });
        }
    }

    /// Takes a connection the other side dialled, if it is a paired device's, and answers it.
    async fn answer(&self, conn: &Connection) {
        if self.require_trusted(conn.remote_id()).is_err() {
            conn.close(1u32.into(), b"not paired");
            return;
        }
        if conn.alpn() == ALPN_HAND {
            let _ = n0_future::time::timeout(HANDING, self.take(conn)).await;
            return;
        }
        self.keep(conn.remote_id(), conn);
        self.answer_streams(conn).await;
    }

    /// Answers every session the other side opens on `conn`, until it closes, whichever side
    /// dialled it.
    async fn answer_streams(&self, conn: &Connection) {
        let id = conn.remote_id();
        while let Ok((mut send, mut recv)) = conn.accept_bi().await {
            // Asked again at each session: the device may have been unpaired since the last.
            let outcome = match self.require_trusted(id) {
                Ok(()) => self.answer_session(&mut send, &mut recv).await,
                Err(refused) => {
                    conn.close(1u32.into(), b"not paired");
                    Err(refused)
                }
            };
            // A device unpaired since is no longer one to keep a record of.
            if matches!(outcome, Err(SyncError::Refused(_))) {
                break;
            }
            self.record(node_id(id), &outcome);
        }
        self.forget(id, conn);
    }

    /// Hands `bytes`, a sign-in, to the paired device `peer`, encrypted to it alone and never in a
    /// document, and says what came of it.
    ///
    /// # Errors
    ///
    /// If it is not paired, cannot be reached, or runs a build that takes none.
    pub async fn hand(&self, peer: impl Into<EndpointAddr>, bytes: &[u8]) -> Result<Handed> {
        let addr = peer.into();
        let id = addr.id;
        self.require_trusted(id)?;
        let lost = |e: &dyn std::fmt::Display| SyncError::Network(e.to_string());
        let connecting = self.endpoint.connect(addr, ALPN_HAND);
        let conn = n0_future::time::timeout(PEER_TIMEOUT, connecting).await.map_err(|_| silent())?.map_err(|e| lost(&e))?;
        // Dialling took a while, in which it may have been unpaired.
        if let Err(refused) = self.require_trusted(id) {
            conn.close(1u32.into(), b"not paired");
            return Err(refused);
        }
        let handing = async {
            let (mut send, mut recv) = conn.open_bi().await.map_err(|e| lost(&e))?;
            write_frame(&mut send, bytes).await?;
            let said = read_frame_within(&mut recv, MOST_HANDED).await?;
            finish(&mut send, &mut recv).await?;
            Ok(if said.is_empty() { Handed::Taken } else { Handed::Refused(String::from_utf8_lossy(&said).into_owned()) })
        };
        n0_future::time::timeout(HANDING, handing).await.map_err(|_| silent())?
    }

    /// [`hand`](Self::hand), to the device whose identifier is `peer`.
    ///
    /// # Errors
    ///
    /// As it.
    pub async fn hand_to(&self, peer: NodeId, bytes: &[u8]) -> Result<Handed> {
        self.hand(endpoint_id(peer)?, bytes).await
    }

    /// Says what takes in what a paired device hands over. A device with none refuses it.
    pub fn take_with(&self, taker: Taker) {
        if let Ok(mut held) = self.taker.lock() {
            *held = Some(taker);
        }
    }

    /// Takes what the paired device at the other end of `conn` hands over.
    async fn take(&self, conn: &Connection) -> Result<()> {
        let (mut send, mut recv) = conn.accept_bi().await.map_err(|e| SyncError::Network(e.to_string()))?;
        let bytes = read_frame_within(&mut recv, MOST_HANDED).await?;
        let (from, taker) = (node_id(conn.remote_id()), self.taker.lock().ok().and_then(|taker| taker.clone()));
        let took = match taker {
            None => Err("it takes no sign-ins".to_owned()),
            #[cfg(all(target_family = "wasm", target_os = "unknown"))]
            Some(take) => take(from, bytes),
            #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
            Some(take) => tokio::task::spawn_blocking(move || take(from, bytes)).await.unwrap_or_else(|_| Err("it failed as it took it".to_owned())),
        };
        // Nothing at all is that it was taken.
        let why = took.err().map(|why| if why.is_empty() { "it did not say why".to_owned() } else { why });
        write_frame(&mut send, why.unwrap_or_default().as_bytes()).await?;
        finish(&mut send, &mut recv).await
    }

    async fn answer_session(&self, send: &mut SendStream, recv: &mut RecvStream) -> Result<Summary> {
        let summary = session::run(&self.store, recv, send).await?;
        // Said as soon as the changes are in the store, not after the goodbyes below, which can
        // take seconds — a view showing the store should redraw when the data is there.
        if !summary.changed.is_empty() {
            self.arrived.notify_one();
        }
        finish(send, recv).await?;
        Ok(summary)
    }

    /// Refuses a device not in the list as it is on disk now: another process may have
    /// unpaired it since this one last looked. A list that cannot be read trusts nobody.
    fn require_trusted(&self, peer: EndpointId) -> Result<()> {
        let peer = node_id(peer);
        let mut store = lock(&self.store)?;
        store.refresh()?;
        if peer != self.id() && store.snapshot().0.devices.contains_key(&peer) {
            Ok(())
        } else {
            Err(SyncError::Refused(format!(
                "the device whose key begins {} is not one of your paired devices, so nothing was synced with it",
                short(&peer.to_string())
            )))
        }
    }

    fn record(&self, peer: NodeId, outcome: &Result<Summary>) {
        if let Ok(mut store) = lock(&self.store) {
            let error = outcome.as_ref().err().map(ToString::to_string);
            let _ = store.record_peer(&peer.to_string(), error.as_deref());
        }
    }

    /// Signalled whenever a peer that dialled in brought changes, so whatever is driving this
    /// node can pass them on to the other devices — this is how an edit made on the phone
    /// reaches the laptop through the Pi without either being awake at the same time.
    #[must_use]
    pub fn arrivals(&self) -> Arc<tokio::sync::Notify> {
        Arc::clone(&self.arrived)
    }

    /// The device was asleep and is awake: has Iroh look again at the network it is on, which it
    /// notices by itself only where the wait it counts by goes on in a sleep.
    pub async fn woke(&self) {
        self.endpoint.network_change().await;
    }

    /// Closes the endpoint, letting peers know rather than leaving them to time out.
    pub async fn close(&self) {
        if let Ok(mut kept) = self.kept.lock() {
            kept.clear();
        }
        self.endpoint.close().await;
    }
}

/// Ends a session cleanly on either side: finish sending, then read the other side to its
/// end, so nothing either side wrote is discarded by a close that comes too soon.
pub(crate) async fn finish(send: &mut SendStream, recv: &mut RecvStream) -> Result<()> {
    send.finish().map_err(|e| SyncError::Network(e.to_string()))?;
    recv.read_to_end(1024).await.map_err(|e| SyncError::Network(e.to_string()))?;
    // Having the peer's end does not mean the peer has ours: it may still be in flight, and
    // closing the connection now would drop it, so the peer reads a lost connection where it
    // should read a finished one. Over a relay that gap is long enough to lose every time.
    // `stopped` resolves once the peer has read this stream to its end.
    let _ = n0_future::time::timeout(Duration::from_secs(5), send.stopped()).await;
    Ok(())
}

/// The first few digits of a device key: enough to tell devices apart when said, where all 64
/// are a minute of reading aloud.
pub(crate) fn short(key: &str) -> &str {
    key.get(..8).unwrap_or(key)
}

/// A paired device, by its key and what it is called.
type Peer = (NodeId, String);
