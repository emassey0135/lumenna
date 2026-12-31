//! Pairing and syncing: what the command line, the daemon and the apps share.
//!
//! The protocol is `lumenna-sync`'s. What is here is how a client drives it: pairing with a
//! person confirming the words, a round with every paired device, the device list, and a
//! [`SyncService`] that keeps a device in sync for as long as something stays running — the
//! daemon on a desktop, the app while it is open on a phone.
//!
//! # One endpoint per device
//!
//! Every process on a device is the same device — the key lives in the store — but only one
//! may answer for that key at a time. An advisory lock on `sync.lock` in the profile decides
//! which. A [`SyncService`] holds it while it runs; [`Lumenna::sync_now`] takes it for one
//! round, or hands the round to the service, or says another process holds it
//! ([`LumennaError::SyncElsewhere`]) so that a client which can reach that process — the CLI,
//! over the daemon's socket — can ask it instead.
//!
//! **Pairing needs no lock.** It runs on an endpoint of its own with a key minted for it, so a
//! person can pair while the service carries on syncing.
//!
//! # Async underneath, for the browser
//!
//! A browser cannot block, has no threads to block on, and no lock file. So the
//! pairing and the loop are async functions — [`Lumenna::pair_async`] and `keep_in_sync` —
//! that the blocking calls here run on a runtime of their own, and the web client runs on the
//! browser's event loop. There, one tab owns the store (a Web Lock), which is the lock file's
//! job; the blocking calls and [`SyncService`] are for everything else.

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
use std::fs::File;
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
use std::path::Path;
use std::sync::Arc;
use std::collections::BTreeSet;
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
use std::sync::{Mutex, Weak};
use std::time::Duration;

use lumenna_core::edit;
use lumenna_core::id::NodeId;
use lumenna_store::ChangeHash;
use lumenna_sync::invite::{Invitation, Nearby, identity};
use lumenna_sync::node::{Network, Node, PeerResult};
use lumenna_sync::pairing::{Code, Typed};
use lumenna_sync::{SharedStore, SyncError};
use n0_future::time::Instant;

use crate::accounts::uses::follow_handing;
use crate::devices::CONNECTED;
use crate::error::{LumennaError, Result};
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
use crate::types::LinkSynced;
use crate::types::{PairedWith, PeerSync, Reach, SyncReport, SyncStatus};
use crate::words::count_line;
use crate::{Lumenna, PairBy, PairingNote, repaired};

/// How often what calendars are due is looked at.
const LOOK_AT_CALENDARS: Duration = Duration::from_secs(60);

/// How long a pairing waits for the other device, and then for the answer given on it.
const PAIR_WAIT: Duration = Duration::from_secs(10 * 60);

/// How often a running service syncs with everyone even when nothing changed here, so that
/// an edit made on another device while this one was out of reach still arrives.
const FULL_ROUND: Duration = Duration::from_secs(5 * 60);

/// How often a running service looks for local changes to send on.
const TICK: Duration = Duration::from_secs(1);

/// How soon a round that missed a device is tried again, doubling each time it misses again
/// up to [`FULL_ROUND`]. A change sent while a device was briefly out of reach — asleep, or
/// not yet findable through the relay just after it started — otherwise waited minutes.
const FIRST_RETRY: Duration = Duration::from_secs(5);

/// How much further the wall clock must have moved than the time this ran for it to have slept:
/// more than a clock put right by the network moves it.
const SLEPT: Duration = Duration::from_secs(30);

/// Whether the device slept in a time in which this ran for `ran` and the wall clock moved on by
/// `passed`. The running clock stands still in a sleep on Linux, Android and Apple's systems, and
/// so did every wait counted by it; where it does not (Windows), those waits ran out by themselves.
fn slept(ran: Duration, passed: jiff::SignedDuration) -> bool {
    Duration::try_from(passed).is_ok_and(|passed| passed.saturating_sub(ran) > SLEPT)
}

/// What the local flag begins with that says a pairing token has served this device, its fingerprint
/// after ([`Lumenna::pair_by_token`]). Each is kept: one used before the last is no better.
const TOKEN_USED: &str = "pairing token used/";

fn read_token(token: &str) -> Result<Code> {
    match Code::read(token) {
        Some(Typed::Code(code)) if code.is_token() => Ok(code),
        _ => Err(LumennaError::new("that is not a pairing token")),
    }
}

fn paired_meanwhile() -> SyncError {
    SyncError::NotPaired("this device was paired meanwhile".to_owned())
}

#[expect(clippy::needless_pass_by_value, reason = "it is what an error is mapped with")]
fn local(error: LumennaError) -> SyncError {
    SyncError::Local(error.message().to_owned())
}

fn token_flag(token: &Code) -> String {
    let id: String = token.fingerprint().iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{TOKEN_USED}{id}")
}

/// How a pairing meets the other device.
enum Way {
    /// As a person chose.
    By(PairBy),
    /// Waiting for one with this token.
    #[cfg_attr(all(target_family = "wasm", target_os = "unknown"), expect(dead_code, reason = "somebody is always at a browser"))]
    Token(Code),
}

impl From<PairBy> for Way {
    fn from(by: PairBy) -> Self {
        Self::By(by)
    }
}

/// A new pairing token: put on a device with nobody at it before it is first started, and given to
/// another in place of a code.
///
/// # Errors
///
/// If there is no randomness to be had.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub fn pairing_token() -> Result<String> {
    Ok(Code::token()?.to_string())
}

/// The sync crate's network for a client's reach.
fn network(reach: Reach) -> Network {
    match reach {
        Reach::Internet => Network::Internet,
        Reach::LocalOnly => Network::LocalOnly,
    }
}

/// What a pairing tells its client as it goes, for whatever shows it: a terminal, a dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingStep {
    /// The code to give the other device, when this one waits with one.
    Code(String),
    /// The words to compare, to be answered with [`PairingAnswers::answer`]. A pairing that looks or
    /// waits asks again, of another device, once these no longer stand.
    Words {
        /// Which question this is, of all this process has asked: an answer names it.
        number: u32,
        /// The three words, in order.
        words: Vec<String>,
    },
    /// Something happened that ends nothing, to be said in `pairing_note`'s words. Words asked about
    /// before it are asked about no longer.
    Note(PairingNote),
}

/// The person's side of one pairing: what they answer, and whether they give up. Made before the
/// pairing begins, so that nothing said early is lost, and used for no other.
#[derive(Debug)]
pub struct PairingAnswers(tokio::sync::watch::Sender<Answers>);

#[derive(Debug, Default)]
struct Answers {
    given_up: bool,
    /// The words asked about now, until they are answered or no longer stand.
    asked: Option<u32>,
    answer: Option<bool>,
}

/// The number of the last question about words asked in this process, so that no answer to one
/// pairing's is taken for another's.
static ASKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl Default for PairingAnswers {
    fn default() -> Self {
        Self(tokio::sync::watch::Sender::new(Answers::default()))
    }
}

impl PairingAnswers {
    /// Whether the words of question `number` show on the other device too. False, and nothing is
    /// done, if that is not what is asked now: answered already, or the other device has gone.
    pub fn answer(&self, number: u32, matched: bool) -> bool {
        self.0.send_if_modified(|now| {
            let stands = now.asked == Some(number);
            if stands {
                now.asked = None;
                now.answer = Some(matched);
            }
            stands
        })
    }

    /// Gives the pairing up, if both people have not said yes by now.
    pub fn give_up(&self) {
        self.0.send_modify(|now| now.given_up = true);
    }

    /// Whether it was given up.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    fn gave_up(&self) -> bool {
        self.0.borrow().given_up
    }

    /// Asks a new question, and says its number.
    fn ask(&self) -> u32 {
        let number = ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed).wrapping_add(1);
        self.0.send_modify(|now| (now.asked, now.answer) = (Some(number), None));
        number
    }

    /// What is asked no longer stands.
    fn take_back(&self) {
        self.0.send_modify(|now| now.asked = None);
    }

    async fn answered(&self) -> bool {
        let mut now = self.0.subscribe();
        // The sender is held here, so it cannot have closed.
        now.wait_for(|now| now.answer.is_some()).await.is_ok_and(|now| now.answer == Some(true))
    }

    async fn given_up(&self) {
        let mut now = self.0.subscribe();
        let _ = now.wait_for(|now| now.given_up).await;
    }
}

/// What a running [`SyncService`] tells its client.
pub trait SyncListener: Send + Sync {
    /// Something arrived from another device, or how syncing with one went has changed;
    /// whatever shows the store or the devices should read them again.
    fn changed(&self);
}

/// The sync state of one open store: the running service, if there is one.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
#[derive(Default)]
pub(crate) struct SyncState {
    service: Mutex<Weak<SyncService>>,
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub(crate) fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| LumennaError::new(format!("could not start the network runtime: {e}")))
}

/// A byte stream the app provides to another of this person's devices that the platform
/// already trusts: a Wear OS watch's Data Layer channel to its phone. Blocking calls, made off
/// the app's main thread.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub trait LinkStream: Send + Sync {
    /// Up to `max` bytes, waiting for some; empty once the stream has ended.
    fn read(&self, max: u32) -> Vec<u8>;
    /// Writes all of `bytes`; false if the stream has closed.
    fn write(&self, bytes: Vec<u8>) -> bool;
    /// Done writing. Not `close`: a generated Kotlin object already has one.
    fn finish(&self);
}

/// Takes the sync lock, or `None` if another process holds it.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn take_lock(profile: &Path) -> Result<Option<File>> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(profile.join("sync.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

impl Lumenna {
    /// Records this build's stored-format version in this device's entry in the device
    /// list, if it is listed and says another.
    pub(crate) fn note_own_version(&self) -> Result<()> {
        let snapshot = repaired(&mut self.store());
        if snapshot.devices.is_empty() {
            return Ok(());
        }
        let me = this_node(&self.shared())?;
        let edit = edit::note_own_version(&snapshot, me);
        if !edit.is_empty() {
            self.store().apply(&edit)?;
        }
        Ok(())
    }
}

impl Lumenna {
    /// The devices that can be reached now, or none while nothing here keeps this device in sync.
    pub(crate) fn connected_now(&self) -> Result<Option<BTreeSet<NodeId>>> {
        let Some(kept) = self.with(|store| Ok(store.local_value(CONNECTED)?))? else { return Ok(None) };
        #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
        if !self.endpoint_held()? {
            return Ok(None);
        }
        Ok(Some(String::from_utf8_lossy(&kept).lines().filter_map(|id| id.parse().ok()).collect()))
    }
}

pub(crate) fn this_node(store: &SharedStore) -> Result<NodeId> {
    let key = lumenna_sync::node::device_key(store)?;
    Ok(NodeId::from_bytes(*key.public().as_bytes()))
}

/// Says how a round went, device by device.
fn report(results: Vec<PeerResult>) -> SyncReport {
    let adopted = results.iter().any(|result| result.outcome.as_ref().is_ok_and(|summary| summary.adopted.is_some()));
    let peers: Vec<PeerSync> = results
        .into_iter()
        .map(|result| match result.outcome {
            Ok(summary) => PeerSync {
                name: result.name,
                node_id: result.node_id.to_string(),
                synced: true,
                changed: summary.changed.iter().map(|id| id.name()).collect(),
                error: None,
            },
            Err(error) => PeerSync {
                name: result.name,
                node_id: result.node_id.to_string(),
                synced: false,
                changed: Vec::new(),
                error: Some(error.to_string()),
            },
        })
        .collect();
    let reached = peers.iter().filter(|p| p.synced).count();
    let announcement = if peers.is_empty() {
        "This device is not paired with any other yet".to_owned()
    } else {
        format!("Synced with {reached} of {}", count_line(peers.len(), "device"))
    };
    let notices = if adopted { vec![lumenna_records::actions::ERASED_ELSEWHERE.to_owned()] } else { Vec::new() };
    SyncReport { announcement, notices, peers }
}

fn brought_anything(report: &SyncReport) -> bool {
    report.peers.iter().any(|peer| !peer.changed.is_empty())
}

/// How each device's round went: what a devices list shows, so a change in it is a change.
type Outcomes = Vec<(String, bool, Option<String>)>;

fn outcomes(report: &SyncReport) -> Outcomes {
    report.peers.iter().map(|peer| (peer.node_id.clone(), peer.synced, peer.error.clone())).collect()
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl Lumenna {
    /// Pairs this device with another of the person's.
    ///
    /// `by` is how the two meet. [`PairBy::Find`] looks on the local network for another device
    /// that looks; [`PairBy::Wait`] shows a code ([`PairingStep::Code`]) and meets only a device
    /// that has it; [`PairBy::Join`] is that code. Both devices show the same three words, and only
    /// if the person says they match on both (`answers`) does either say who it is, and are the two
    /// written into each other's lists. A first sync follows over the same connection, so the
    /// new device has everything before this returns; one that fails is said in the notices, the
    /// two paired all the same.
    ///
    /// A no to the words, on either device, ends a pairing by a code typed here; one that looks or
    /// waits goes on, having said so ([`PairingStep::Note`]).
    ///
    /// `name` and `platform` describe this device to the other, unless it already has a name
    /// from an earlier pairing. Blocks for as long as the pairing takes: up to ten minutes for each
    /// thing it waits for, another device or an answer on either. One that goes on after an answer here
    /// has as long again, a person being there; one that goes on because the other device went does not.
    ///
    /// # Errors
    ///
    /// If the code does not read, nobody turns up, nobody answers here, a joined device's words are
    /// refused, it is given up, or the network or store fails before the two are paired.
    pub fn pair(
        &self,
        by: PairBy,
        reach: Reach,
        name: String,
        platform: String,
        answers: &PairingAnswers,
        tell: impl FnMut(PairingStep),
    ) -> Result<PairedWith> {
        runtime()?.block_on(self.pair_async(by, reach, name, platform, answers, tell))
    }

    /// Pairs this device, which nobody is at, with one that is given `token` ([`pairing_token`]) in
    /// place of a code, waiting until that happens: the token stands in place of the words, on both.
    /// `None` where it is not for this device any more: it has served it once, or the device is paired
    /// already, so that one unpaired since stays so, whoever reads the file the token is in. And `None`
    /// once given up ([`PairingAnswers::give_up`]).
    ///
    /// `failed` hears why each try came to nothing, where another comes after.
    ///
    /// # Errors
    ///
    /// If `token` is not one, or the store cannot be read or written.
    pub fn pair_by_token(
        &self,
        token: &str,
        reach: Reach,
        (name, platform): (String, String),
        answers: &PairingAnswers,
        mut failed: impl FnMut(&str),
    ) -> Result<Option<PairedWith>> {
        let code = read_token(token)?;
        let mut said = None;
        while self.is_token_good(&code)? {
            let way = Way::Token(code.clone());
            let me = (name.clone(), platform.clone());
            // Opened again each time, since the network may have changed under it.
            let paired = runtime()?.block_on(self.pair_waiting(PAIR_WAIT, way, network(reach), me, answers, |_| {}));
            match paired {
                Ok(paired) => return Ok(Some(paired)),
                Err(_) if answers.gave_up() => return Ok(None),
                Err(error) => {
                    let why = error.message().to_owned();
                    if said.as_ref() != Some(&why) {
                        failed(&why);
                        said = Some(why);
                    }
                    // One that failed at once, with no network, is not tried without end.
                    std::thread::sleep(FIRST_RETRY);
                }
            }
        }
        Ok(None)
    }

    /// Syncs with every paired device now.
    ///
    /// The round runs on this store's [`SyncService`] if one is running, and otherwise on an
    /// endpoint opened for it and closed after.
    ///
    /// # Errors
    ///
    /// [`LumennaError::SyncElsewhere`] if another process holds this device's endpoint and
    /// cannot be asked to run the round; otherwise if the endpoint cannot be opened, or is
    /// already open to the internet and `reach` is the local network alone. A device that
    /// cannot be reached is not an error: the report says so.
    pub fn sync_now(&self, reach: Reach) -> Result<SyncReport> {
        if let Some(service) = self.running_service() {
            return service.sync_now(reach);
        }
        let Some(_lock) = take_lock(&self.directory)? else {
            // Whoever holds the endpoint runs the round.
            return ask_holder(&self.directory, reach).unwrap_or_else(|| Err(elsewhere()));
        };
        let store = self.shared();
        let results = runtime()?.block_on(async {
            let node = Node::bind(store, network(reach)).await?;
            // Answer while dialling, so two devices syncing at once still meet.
            let serving = node.clone();
            let server = tokio::spawn(async move { serving.serve().await });
            let results = node.sync_all().await;
            node.close().await;
            server.abort();
            Ok::<_, SyncError>(results)
        })?;
        // An erasure the round took in, as the loop follows one.
        self.follow_erasure(&mut self.store());
        Ok(report(results))
    }

    /// How syncing is going, device by device, in words rather than an icon.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn sync_status(&self) -> Result<SyncStatus> {
        self.sync_status_with(self.endpoint_held()?)
    }

    /// Starts keeping this device in sync, for as long as the returned service lives.
    ///
    /// The service holds this device's endpoint: it answers other devices, sends local
    /// changes on within a second or so, and syncs with everyone every few minutes regardless.
    /// What arrives is announced through `listener`.
    ///
    /// # Errors
    ///
    /// If the endpoint cannot be opened. Another process holding it is not an error: the
    /// service waits its turn, and takes over when that process stops.
    pub fn start_sync(
        &self,
        reach: Reach,
        listener: Arc<dyn SyncListener>,
    ) -> Result<Arc<SyncService>> {
        if let Some(service) = self.running_service() {
            return Ok(service);
        }
        // Without the lock, the service waits its turn.
        let lock = take_lock(&self.directory)?;
        let service = SyncService::start(self.beside(), reach, listener, &self.directory, lock)?;
        *self.sync.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Arc::downgrade(&service);
        Ok(service)
    }
}

impl Lumenna {
    /// How syncing is going, given whether this device's endpoint is running — what
    /// [`sync_status`](Self::sync_status) asks the lock file, and a browser knows of its own
    /// loop.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn sync_status_with(&self, running: bool) -> Result<SyncStatus> {
        let me = this_node(&self.shared())?;
        let devices = self.device_views(Some(me))?;
        let others = devices.iter().filter(|d| !d.this_device).count();
        let announcement = match (running, others) {
            (_, 0) => "Not paired with any other device yet".to_owned(),
            (true, n) => format!("Sync is running, with {}", count_line(n, "other device")),
            (false, n) => format!(
                "Sync is not running; {} will catch up at the next sync",
                count_line(n, "other device")
            ),
        };
        Ok(SyncStatus {
            announcement,
            notices: Vec::new(),
            running,
            this_device: me.to_string(),
            devices,
        })
    }
}

impl Lumenna {
    /// Whether this device may still be paired by `token`: it is paired with none, and never was by
    /// this one. Once paired, the token is spent, whichever way that came about.
    fn is_token_good(&self, token: &Code) -> Result<bool> {
        let paired = self.devices()?.devices.iter().any(|device| !device.this_device);
        let mut store = self.store();
        if paired {
            store.set_local_flag(&token_flag(token))?;
        }
        Ok(!paired && !store.local_flag(&token_flag(token))?)
    }

    /// Whether `token` may still pair this device, as [`Lumenna::pair_by_token`] asks first; one read
    /// by a device already paired is spent by it.
    ///
    /// # Errors
    ///
    /// If `token` is not one, or the store cannot be read or written.
    pub fn is_pairing_token_good(&self, token: &str) -> Result<bool> {
        self.is_token_good(&read_token(token)?)
    }

    /// Spends `token` for the one device it lets in: in one step, so of two processes that each have
    /// another device to let in one does, and before that device is told, so stopping in the middle
    /// never leaves it good.
    fn spend(&self, token: &Code) -> std::result::Result<(), SyncError> {
        let good = self.is_token_good(token).map_err(local)?;
        if good && self.store().set_local_flag(&token_flag(token))? { Ok(()) } else { Err(paired_meanwhile()) }
    }

    /// Pairing as async code, for a client that runs its own executor — the browser — and
    /// underneath [`Lumenna::pair`] for everyone else, which says what it does.
    ///
    /// # Errors
    ///
    /// As [`Lumenna::pair`].
    pub async fn pair_async(
        &self,
        by: PairBy,
        reach: Reach,
        name: String,
        platform: String,
        answers: &PairingAnswers,
        tell: impl FnMut(PairingStep),
    ) -> Result<PairedWith> {
        self.pair_waiting(PAIR_WAIT, by.into(), network(reach), (name, platform), answers, tell).await
    }

    /// [`pair_async`](Self::pair_async), each thing waited for given up after `wait`: ten minutes, but
    /// in a test.
    async fn pair_waiting(
        &self,
        wait: Duration,
        by: Way,
        network: Network,
        (name, platform): (String, String),
        answers: &PairingAnswers,
        mut tell: impl FnMut(PairingStep),
    ) -> Result<PairedWith> {
        let cancelled = || SyncError::NotPaired("pairing was cancelled".to_owned());
        let code = match &by {
            Way::By(PairBy::Join(typed)) => match Code::read(typed) {
                Some(Typed::Code(code)) => Some(code),
                Some(Typed::Older(id)) => tokio::select! {
                    never = Invitation::older(network, id) => match never? {},
                    () = answers.given_up() => return Err(cancelled().into()),
                },
                None => {
                    return Err(LumennaError::new(format!(
                        "'{typed}' is not a pairing code; it is the letters the other device shows while it waits"
                    )));
                }
            },
            Way::Token(code) => Some(code.clone()),
            Way::By(PairBy::Find | PairBy::Wait) => None,
        };
        let joins = matches!(by, Way::By(PairBy::Join(_)));
        let store = self.shared();
        let me = this_node(&store)?;
        let known = repaired(&mut self.store()).devices.get(&me).map(|d| d.name.clone());
        let me = identity(&store, &known.unwrap_or(name), &platform)?;

        let session = match (&by, code) {
            (Way::Token(_), Some(token)) => Invitation::wait_with(network, token).await?,
            (_, Some(code)) => Invitation::join(network, code).await?,
            (Way::By(PairBy::Find), None) => Invitation::look().await?,
            _ => Invitation::wait(network).await?,
        };
        if let Some(code) = session.code()
            && !session.by_token()
        {
            tell(PairingStep::Code(code));
        }
        let late = |what: &str| SyncError::NotPaired(format!("{what} in ten minutes"));
        let agreed = async {
            // Put off by each answer given here, and by nothing another device does: one that comes and
            // goes must not keep a session open that its person has left.
            let mut until = Instant::now() + wait;
            loop {
                let meeting = session.meet(|nearby| {
                    tell(PairingStep::Note(match nearby {
                        Nearby::Several => PairingNote::Several,
                        Nearby::Older => PairingNote::Older,
                    }));
                });
                let met = n0_future::time::timeout(until.saturating_duration_since(Instant::now()), meeting).await;
                let mut met = met.map_err(|_| late("no other device turned up"))??;
                let answer = if let Way::Token(token) = &by {
                    // Paired another way while it waited, or this token would be a second way in.
                    if !self.is_token_good(token).map_err(local)? {
                        return Err(paired_meanwhile());
                    }
                    Ok(true)
                } else if session.by_token() {
                    Ok(true)
                } else {
                    let number = answers.ask();
                    tell(PairingStep::Words { number, words: met.words.clone() });
                    let answer = tokio::select! {
                        matched = answers.answered() => Ok(matched),
                        // Said no there first, or gone: nothing is left to compare with.
                        why = session.ended(&met) => Err(why),
                        () = n0_future::time::sleep(wait) => return Err(late("nobody said here whether the words match")),
                    };
                    answers.take_back();
                    answer
                };
                if answer.is_ok() {
                    until = Instant::now() + wait;
                }
                let agreed = match answer {
                    Ok(true) => {
                        let agree = async {
                            match &by {
                                Way::Token(token) => session.agree_once(&mut met, &me, || self.spend(token)).await,
                                Way::By(_) => session.agree(&mut met, &me).await,
                            }
                        };
                        n0_future::time::timeout(wait, agree).await.map_err(|_| late("the other device did not answer"))?
                    }
                    Ok(false) => {
                        session.refuse(met);
                        if joins {
                            return Err(SyncError::NotPaired("you said the words did not match, so nothing was paired".to_owned()));
                        }
                        tell(PairingStep::Note(PairingNote::Refused));
                        continue;
                    }
                    Err(why) => Err(why),
                };
                // One that looks or waits goes on, its code still good: a stranger met on the way
                // costs the person's own device nothing.
                match agreed {
                    Ok(peer) => return Ok((met, peer)),
                    // Spent, or this device paired meanwhile: nobody else can be let in either.
                    Err(error) if matches!(&by, Way::Token(token) if !self.is_token_good(token).map_err(local)?) => return Err(error),
                    Err(error @ (SyncError::NotPaired(_) | SyncError::Protocol(_))) if !joins => {
                        tell(PairingStep::Note(PairingNote::Again(error.to_string())));
                    }
                    Err(error) => return Err(error),
                }
            }
        };
        let agreed = tokio::select! {
            biased;
            () = answers.given_up() => Err(cancelled()),
            agreed = agreed => agreed,
        };
        // Agreed on both, so it is no more to be given up.
        let paired = match agreed {
            Ok((met, peer)) => session.complete(met, &store, &me, peer).await,
            Err(error) => Err(error),
        };
        session.close().await;
        let paired = paired?;
        // Listed only now, so nothing said yet what this device signs in with.
        let _ = self.note_own_accounts();

        let name = paired.peer.name;
        let (announcement, notices) = match paired.synced {
            Ok(summary) => (
                format!(
                    "Paired with {name}. Synced {}, {} brought in changes.",
                    count_line(summary.documents, "document"),
                    summary.changed.len()
                ),
                Vec::new(),
            ),
            Err(why) => (format!("Paired with {name}."), vec![crate::words::first_sync_unfinished(&why.to_string())]),
        };
        Ok(PairedWith { announcement, notices, name, platform: paired.peer.platform, node_id: paired.peer.node_id })
    }

    /// Opens this device's endpoint and returns the loop that keeps it in sync — see
    /// [`keep_in_sync`]. The caller makes sure nothing else on the device holds the endpoint.
    ///
    /// # Errors
    ///
    /// If the endpoint cannot be opened.
    pub async fn keep_in_sync<F: Fn()>(
        &self,
        reach: Reach,
        changed: F,
    ) -> Result<(SyncLoop, impl Future<Output = ()> + use<F>)> {
        keep_in_sync(self.beside(), reach, changed).await
    }
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl Lumenna {
    /// Syncs over `stream`, a link to the paired phone or watch that the platform already
    /// trusts (`lumenna_sync::introduce`): the first time, pairs the two without words, which
    /// takes the watch into every device's list; after that, syncs them if both are still
    /// paired. Blocks until done; call it off the main thread, on both sides.
    ///
    /// # Errors
    ///
    /// If the link fails, or the other device was unpaired since it was introduced.
    pub fn sync_over_link(&self, stream: Arc<dyn LinkStream>, device_name: &str, platform: &str) -> Result<LinkSynced> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let store = self.shared();
        let me = identity(&store, device_name, platform)?;
        let introduced = runtime()?.block_on(async move {
            let (ours, theirs) = tokio::io::duplex(1 << 16);
            let (mut theirs_read, mut theirs_write) = tokio::io::split(theirs);
            // What arrives over the link, into the session's side.
            let incoming = Arc::clone(&stream);
            tokio::spawn(async move {
                loop {
                    let reading = Arc::clone(&incoming);
                    let Ok(bytes) = tokio::task::spawn_blocking(move || reading.read(1 << 14)).await else { break };
                    if bytes.is_empty() || theirs_write.write_all(&bytes).await.is_err() {
                        break;
                    }
                }
                let _ = theirs_write.shutdown().await;
            });
            // What the session writes, out over the link, then closed once it is done.
            let outgoing = Arc::clone(&stream);
            let sending = tokio::spawn(async move {
                let mut buffer = vec![0u8; 1 << 14];
                loop {
                    match theirs_read.read(&mut buffer).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let writing = Arc::clone(&outgoing);
                            let bytes = buffer[..n].to_vec();
                            if !tokio::task::spawn_blocking(move || writing.write(bytes)).await.unwrap_or(false) {
                                break;
                            }
                        }
                    }
                }
                let closing = Arc::clone(&outgoing);
                let _ = tokio::task::spawn_blocking(move || closing.finish()).await;
            });
            let (mut reader, mut writer) = tokio::io::split(ours);
            let result = lumenna_sync::introduce::introduce_and_sync(&store, &me, &mut reader, &mut writer).await;
            let _ = writer.shutdown().await;
            drop(writer);
            let _ = sending.await;
            result
        })?;
        let changed = !introduced.summary.changed.is_empty();
        if changed || introduced.enrolled {
            self.merged();
        }
        if introduced.enrolled {
            // Said into the device list this device is now in, for the other to have by the next sync.
            let _ = self.note_own_accounts();
        }
        Ok(LinkSynced {
            announcement: if introduced.enrolled {
                format!("Paired with {} through the watch's own link, and with every device it syncs with", introduced.peer.name)
            } else {
                format!("Synced with {}", introduced.peer.name)
            },
            notices: Vec::new(),
            name: introduced.peer.name,
            node_id: introduced.peer.node_id,
            paired: introduced.enrolled,
            changed,
        })
    }
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl Lumenna {
    /// Whether anything on this device holds the sync endpoint — this store's own service,
    /// or another process. Taking the lock to find out and letting go at once changes
    /// nothing.
    ///
    /// # Errors
    ///
    /// If the lock file cannot be opened.
    pub fn endpoint_held(&self) -> Result<bool> {
        Ok(self.running_service().is_some() || take_lock(&self.directory)?.is_none())
    }

    fn running_service(&self) -> Option<Arc<SyncService>> {
        self.sync
            .service
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade()
            .filter(|service| service.is_running())
    }
}


/// A sync loop's handle: asks it for a round, or stops it. Dropping every handle stops it too.
#[derive(Clone)]
pub struct SyncLoop {
    /// What its endpoint is open to, for a request kept to less: a browser makes none.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    reach: Reach,
    requests: tokio::sync::mpsc::Sender<tokio::sync::oneshot::Sender<SyncReport>>,
    stop: Arc<tokio::sync::watch::Sender<bool>>,
}

impl SyncLoop {
    /// Refuses a round kept to the local network where the loop's endpoint is open to the
    /// internet too: a relay is the endpoint's, so no round on it can be kept from one.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    fn honours(&self, reach: Reach) -> Result<()> {
        if (self.reach, reach) == (Reach::Internet, Reach::LocalOnly) {
            return Err(LumennaError::new(
                "syncing is already running over the internet as well as the local network, so it cannot \
                 be kept to the local network for this sync alone; nothing was synced",
            ));
        }
        Ok(())
    }

    /// Syncs with every paired device now, on the loop's endpoint.
    ///
    /// # Errors
    ///
    /// If the loop has stopped.
    pub async fn sync_now(&self) -> Result<SyncReport> {
        let (reply, answer) = tokio::sync::oneshot::channel();
        self.requests.send(reply).await.map_err(|_| LumennaError::new("syncing has stopped"))?;
        answer.await.map_err(|_| LumennaError::new("syncing stopped mid-round"))
    }

    /// [`sync_now`](Self::sync_now), from a thread outside the loop's runtime.
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    fn blocking_sync_now(&self, reach: Reach) -> Result<SyncReport> {
        self.honours(reach)?;
        let (reply, answer) = tokio::sync::oneshot::channel();
        self.requests.blocking_send(reply).map_err(|_| LumennaError::new("syncing has stopped"))?;
        answer.blocking_recv().map_err(|_| LumennaError::new("syncing stopped mid-round"))
    }

    /// Stops the loop, which closes the endpoint.
    pub fn stop(&self) {
        let _ = self.stop.send(true);
    }

    /// Whether it is still running.
    #[must_use]
    pub fn is_running(&self) -> bool {
        !*self.stop.borrow() && !self.requests.is_closed()
    }
}

/// Opens this device's endpoint on `store` and returns the loop that keeps it in sync, ready to
/// run on whatever executor the caller has, with its handle.
///
/// The loop answers other devices, sends local changes on within a second or so, syncs with
/// everyone every few minutes regardless, and runs a round whenever the handle asks. It calls
/// `changed` when something arrives from another device. It ends when stopped, or when every
/// handle is gone.
///
/// # Errors
///
/// If the endpoint cannot be opened.
async fn keep_in_sync<F: Fn()>(
    lumenna: Lumenna,
    reach: Reach,
    changed: F,
) -> Result<(SyncLoop, impl Future<Output = ()> + use<F>)> {
    let node = Node::bind(lumenna.shared(), network(reach)).await?;
    let (requests, asked) = tokio::sync::mpsc::channel(8);
    let (stop, stopping) = tokio::sync::watch::channel(false);
    let handle = SyncLoop {
        #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
        reach,
        requests,
        stop: Arc::new(stop),
    };
    Ok((handle, run(node, Arc::new(lumenna), changed, asked, stopping)))
}

/// How often a service waiting its turn tries for the endpoint again.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
const STANDBY: Duration = Duration::from_secs(5);

/// Keeps a device in sync while it runs: the daemon's loop, and the app's while it is open.
///
/// One process per device holds the endpoint. A service started while another holds it waits
/// its turn, trying again every few seconds, and takes over when that process stops — so an
/// app opened while the daemon ran still syncs once the daemon is gone. Until then its
/// rounds are asked of the holder.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub struct SyncService {
    /// The loop's handle, once this service holds the endpoint.
    handle: Arc<Mutex<Option<SyncLoop>>>,
    stopping: Arc<std::sync::atomic::AtomicBool>,
    directory: std::path::PathBuf,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl SyncService {
    /// Syncs with every paired device now: on this service's endpoint, or, while another
    /// process holds it, by asking that process.
    ///
    /// # Errors
    ///
    /// If the service has stopped, if another process holds the endpoint and cannot be asked, or
    /// if `reach` is the local network alone and the endpoint is open to the internet.
    pub fn sync_now(&self, reach: Reach) -> Result<SyncReport> {
        if let Some(handle) = self.handle() {
            return handle.blocking_sync_now(reach);
        }
        ask_holder(&self.directory, reach).unwrap_or_else(|| Err(elsewhere()))
    }

    /// Stops: closes the endpoint and lets go of the lock, or stops waiting for it. Waits for
    /// that to finish, so a service started straight afterwards can take the lock.
    pub fn stop(&self) {
        self.stopping.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(handle) = self.handle() {
            handle.stop();
        }
        let thread = self.thread.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }

    /// Whether it holds this device's endpoint and is syncing. A service waiting its turn is
    /// not running yet.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.handle().is_some_and(|handle| handle.is_running())
            && self
                .thread
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .is_some_and(|thread| !thread.is_finished())
    }
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl Drop for SyncService {
    fn drop(&mut self) {
        self.stopping.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(handle) = self.handle() {
            handle.stop();
        }
    }
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl SyncService {
    fn handle(&self) -> Option<SyncLoop> {
        self.handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Starts the service. With `lock`, it opens the endpoint now and says if it cannot;
    /// without, it waits for the lock in the background.
    fn start(
        lumenna: Lumenna,
        reach: Reach,
        listener: Arc<dyn SyncListener>,
        directory: &Path,
        lock: Option<File>,
    ) -> Result<Arc<Self>> {
        let handle: Arc<Mutex<Option<SyncLoop>>> = Arc::new(Mutex::new(None));
        let stopping = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let waiting = lock.is_none();
        let (bound, started) = std::sync::mpsc::channel();
        let thread = {
            let (handle, stopping, directory) = (Arc::clone(&handle), Arc::clone(&stopping), directory.to_path_buf());
            std::thread::Builder::new()
                .name("lumenna-sync".to_owned())
                .spawn(move || {
                    let lock = match lock {
                        Some(lock) => lock,
                        None => match wait_for_lock(&directory, &stopping) {
                            Some(lock) => lock,
                            None => return,
                        },
                    };
                    // Held for as long as the endpoint is open, and dropped with it.
                    let _lock = lock;
                    let runtime = match runtime() {
                        Ok(runtime) => runtime,
                        Err(error) => {
                            let _ = bound.send(Err(error));
                            return;
                        }
                    };
                    runtime.block_on(async move {
                        match keep_in_sync(lumenna, reach, move || listener.changed()).await {
                            Ok((running, looping)) => {
                                *handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                                    Some(running.clone());
                                // Stopped while it was opening: close at once.
                                if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                                    running.stop();
                                }
                                let _ = bound.send(Ok(()));
                                looping.await;
                            }
                            Err(error) => {
                                let _ = bound.send(Err(error));
                            }
                        }
                    });
                })
                .map_err(|e| LumennaError::new(format!("could not start syncing: {e}")))?
        };
        // Opening the endpoint is the part that can fail; wait for it, so the caller hears.
        // A service waiting its turn has nothing to say yet.
        if !waiting {
            started.recv().map_err(|_| LumennaError::new("syncing stopped before it started"))??;
        }
        Ok(Arc::new(Self { handle, stopping, directory: directory.to_path_buf(), thread: Mutex::new(Some(thread)) }))
    }
}

/// Tries for the sync lock every [`STANDBY`] until it is free, or `stopping` is set.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn wait_for_lock(directory: &Path, stopping: &std::sync::atomic::AtomicBool) -> Option<File> {
    let step = Duration::from_millis(200);
    loop {
        if let Ok(Some(lock)) = take_lock(directory) {
            return Some(lock);
        }
        let mut waited = Duration::ZERO;
        while waited < STANDBY {
            if stopping.load(std::sync::atomic::Ordering::Relaxed) {
                return None;
            }
            std::thread::sleep(step);
            waited += step;
        }
    }
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn elsewhere() -> LumennaError {
    LumennaError::SyncElsewhere { reason: "another process is syncing this device already".to_owned() }
}

/// How long a round asked of the holder is waited for: a device out of reach is waited for.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
const HOLDER_WAIT: Duration = Duration::from_secs(120);

/// Asks the process holding the endpoint for a round of `reach`, over the command surface it
/// serves, or `None` if none answers. One whose endpoint is open wider refuses.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn ask_holder(directory: &Path, reach: Reach) -> Option<Result<SyncReport>> {
    use std::io::{BufRead, BufReader, Write};
    let mut connection = crate::endpoint::connect(directory)?;
    // A round with a device out of reach waits for it; give it time.
    connection.set_read_timeout(Some(HOLDER_WAIT)).ok()?;
    let request = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "sync", "params": { "local_only": reach == Reach::LocalOnly },
    });
    connection.write_all(format!("{request}\n").as_bytes()).ok()?;
    let mut reader = BufReader::new(connection);
    // Anything before the reply is a notification, pushed while the round ran.
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return None,
            Ok(_) => {}
            // The holder answered, and then not in time: said so, not taken for a round under
            // way elsewhere, which is what nothing answering means.
            Err(error) if matches!(error.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {
                return Some(Err(LumennaError::new(format!(
                    "the process syncing this device did not finish the round within {} seconds; \
                     it goes on syncing, and the next round may reach what this one did not",
                    HOLDER_WAIT.as_secs()
                ))));
            }
            Err(_) => return None,
        }
        let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        if message.get("id").is_none() {
            continue;
        }
        if let Some(error) = message.pointer("/error/message").and_then(|m| m.as_str()) {
            return Some(Err(LumennaError::new(error.to_owned())));
        }
        return Some(serde_json::from_value(message.get("result")?.clone()).map_err(|error| {
            LumennaError::new(format!("the process syncing this device gave an answer this one cannot read: {error}"))
        }));
    }
}


/// Keeps which devices are connected now where every process of this device reads it, and says when
/// that changes. Apart from the rounds, one of which can wait half a minute on a device that is off.
async fn follow_connections(node: &Node, lumenna: &Lumenna, changed: &impl Fn()) {
    let mut said = None;
    let mut tick = n0_future::time::interval(TICK);
    loop {
        tick.tick().await;
        let now = Some(node.connected());
        if now != said {
            let lines: Vec<String> = now.iter().flatten().map(ToString::to_string).collect();
            if lumenna.store().set_local_value(CONNECTED, lines.join("\n").as_bytes()).is_ok() {
                said = now;
                changed();
            }
        }
    }
}

/// The loop: answer, send local changes on, catch up periodically, and do rounds on request.
/// Reads the calendars whose address this device has as each falls due, for as long as it syncs.
async fn follow_calendars(lumenna: &Arc<Lumenna>, changed: &impl Fn()) {
    let mut tick = n0_future::time::interval(LOOK_AT_CALENDARS);
    loop {
        tick.tick().await;
        // On a task of its own: the keychain may wait on the person, which no round does.
        let reading = Arc::clone(lumenna);
        let read = n0_future::task::AbortOnDropHandle::new(n0_future::task::spawn(async move { reading.update_calendars().await }));
        if matches!(read.await, Ok(Ok(true))) {
            changed();
        }
    }
}

async fn run(
    node: Node,
    lumenna: Arc<Lumenna>,
    changed: impl Fn(),
    asked: tokio::sync::mpsc::Receiver<tokio::sync::oneshot::Sender<SyncReport>>,
    stopping: tokio::sync::watch::Receiver<bool>,
) {
    tokio::select! {
        () = rounds(&node, &lumenna, &changed, asked, stopping) => {}
        () = follow_connections(&node, &lumenna, &changed) => {}
        () = follow_handing(&node, &lumenna, &changed) => {}
        () = follow_calendars(&lumenna, &changed) => {}
    }
    let _ = lumenna.store().remove_local_value(CONNECTED);
    node.close().await;
}

/// The rounds, and answering, until stopped.
async fn rounds(
    node: &Node,
    lumenna: &Lumenna,
    changed: &impl Fn(),
    mut asked: tokio::sync::mpsc::Receiver<tokio::sync::oneshot::Sender<SyncReport>>,
    mut stopping: tokio::sync::watch::Receiver<bool>,
) {
    let serving = node.clone();
    let server = n0_future::task::spawn(async move { serving.serve().await });
    let arrivals = node.arrivals();

    // What the documents held as the last round began. Anything different — written here, by
    // this app or another process, during that round or since, or brought in by it — is sent on
    // at the next tick. Not as it ended: a round waits for a device that is off, long after the
    // others had what there was to send, and an edit made meanwhile would count as sent.
    let version = || -> Option<Vec<ChangeHash>> {
        let mut store = lumenna.store.lock().ok()?;
        // Takes in what other processes wrote; this connection's own writes are already in.
        store.refresh().ok()?;
        // An erasure taken in from another device, by this loop or answering one, has its
        // backups to remove here, and nothing else may ask anything of the store for days.
        lumenna.follow_erasure(&mut store);
        Some(store.version())
    };
    let mut synced = None;
    let mut dirty = true;
    let mut last_round = Instant::now();
    // After a round that missed a device: when to try again, and how long the wait was.
    let mut retry: Option<(Instant, Duration)> = None;
    let missed = |round: &SyncReport, retry: Option<(Instant, Duration)>| {
        round.peers.iter().any(|peer| !peer.synced).then(|| {
            let wait = retry.map_or(FIRST_RETRY, |(_, wait)| (wait * 2).min(FULL_ROUND));
            (Instant::now() + wait, wait)
        })
    };
    // A round that brings nothing in still changes what the devices list says — a device
    // just paired goes from "not synced yet" to synced — so that is a change to tell too.
    let mut last_outcomes: Option<Outcomes> = None;
    let mut told = |round: &SyncReport| {
        let now = outcomes(round);
        let news = brought_anything(round) || last_outcomes.as_ref() != Some(&now);
        last_outcomes = Some(now);
        news
    };
    let mut tick = n0_future::time::interval(TICK);
    // When the last tick was, by both clocks.
    let mut ticked = (Instant::now(), lumenna_core::time::now());
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let (ran, at) = (Instant::now(), lumenna_core::time::now());
                if slept(ran.duration_since(ticked.0), at.duration_since(ticked.1)) {
                    // Awake again: what the others did meanwhile is asked for now, not when the
                    // wait the sleep stopped is over, and a round missed as the network comes back
                    // is tried again soon.
                    node.woke().await;
                    dirty = true;
                    retry = None;
                }
                ticked = (ran, at);
                let now = version();
                let due = retry.is_some_and(|(at, _)| Instant::now() >= at);
                if dirty || now != synced || due || last_round.elapsed() >= FULL_ROUND {
                    let round = report(node.sync_all().await);
                    retry = missed(&round, retry);
                    // What arrived from one peer goes on to the others next round; a round
                    // that brings nothing in ends the chain.
                    dirty = brought_anything(&round);
                    if told(&round) {
                        changed();
                    }
                    synced = now;
                    last_round = Instant::now();
                }
            }
            () = arrivals.notified() => {
                dirty = true;
                changed();
            }
            Some(reply) = asked.recv() => {
                let now = version();
                let round = report(node.sync_all().await);
                retry = missed(&round, retry);
                if told(&round) {
                    changed();
                }
                synced = now;
                last_round = Instant::now();
                let _ = reply.send(round);
            }
            // Stopped, or every handle dropped.
            _ = stopping.changed() => break,
        }
    }
    server.abort();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_slept_when_the_wall_clock_moved_on_without_it() {
        let (second, minute) = (Duration::from_secs(1), jiff::SignedDuration::from_mins(1));
        assert!(slept(second, minute));
        assert!(!slept(second, jiff::SignedDuration::from_secs(1)));
        assert!(!slept(Duration::from_secs(60), minute), "a round that took the minute is no sleep");
        assert!(!slept(second, jiff::SignedDuration::from_hours(-1)), "nor is a clock put back");
    }

    #[test]
    fn a_loop_open_to_the_internet_refuses_a_round_kept_to_the_local_network() {
        for (running, asked, honoured) in [
            (Reach::Internet, Reach::LocalOnly, false),
            (Reach::Internet, Reach::Internet, true),
            (Reach::LocalOnly, Reach::LocalOnly, true),
            // Open to less than was asked: the round it can run is still worth running.
            (Reach::LocalOnly, Reach::Internet, true),
        ] {
            let (requests, _asked) = tokio::sync::mpsc::channel(1);
            let (stop, _stopping) = tokio::sync::watch::channel(false);
            let running = SyncLoop { reach: running, requests, stop: Arc::new(stop) };
            assert_eq!(running.honours(asked).is_ok(), honoured, "{:?} {asked:?}", running.reach);
        }
    }

    /// How long a pairing that may wait ten seconds goes on once it shows its code, where a device
    /// comes with that, stays for `stays`, and goes; `answered` is whether its words are refused here
    /// first.
    async fn goes_on_for(answered: bool, stays: Duration) -> Duration {
        use lumenna_sync::invite::Invitation;
        let dir = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open_at(&dir.path().join("mine")).unwrap();
        let answers = PairingAnswers::default();
        let (shows, code) = tokio::sync::oneshot::channel();
        let mut shows = Some(shows);
        let (tell, mut asked) = tokio::sync::mpsc::unbounded_channel();
        let pairing = lumenna.pair_waiting(
            Duration::from_secs(10),
            Way::By(PairBy::Wait),
            Network::LocalOnly,
            ("mine".to_owned(), "test".to_owned()),
            &answers,
            |step| match step {
                PairingStep::Code(code) => shows.take().unwrap().send(code).unwrap(),
                PairingStep::Words { number, .. } => tell.send(number).unwrap(),
                PairingStep::Note(_) => {}
            },
        );
        let other = async {
            let code = code.await.unwrap();
            let started = Instant::now();
            let Some(Typed::Code(code)) = Code::read(&code) else { panic!("its code reads back") };
            let phone = Invitation::join(Network::LocalOnly, code).await.unwrap();
            let met = phone.meet(|_| {}).await.unwrap();
            let number = asked.recv().await.unwrap();
            tokio::time::sleep(stays.saturating_sub(started.elapsed())).await;
            if answered {
                assert!(answers.answer(number, false));
                phone.ended(&met).await;
            }
            phone.close().await;
            started
        };
        let (ended, started) = tokio::join!(pairing, other);
        let ended = ended.unwrap_err();
        assert!(ended.message().contains("no other device turned up"), "{}", ended.message());
        started.elapsed()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_pairing_waits_as_long_again_for_an_answer_given_here_and_not_for_a_device_that_goes() {
        let stays = Duration::from_secs(6);
        let (gone, answered) = tokio::join!(goes_on_for(false, stays), goes_on_for(true, stays));
        // Waiting as long again from when it went would be this and the ten seconds more.
        assert!(gone < stays + Duration::from_secs(10), "a device that came and went kept it open: {gone:?}");
        assert!(answered > Duration::from_secs(15), "a person was there: {answered:?}");
    }
}
