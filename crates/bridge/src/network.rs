//! What reaches other devices, natively: the network middleware for a shell that runs the app in
//! a process of its own (Android, and the Apple and desktop apps at their turn).
//!
//! Each request runs on a thread of its own over the host's blocking sync, since a pairing
//! waits minutes on another device and on the person, and the answer about its words comes in
//! meanwhile as a request of its own. A browser runs the same requests on its event loop
//! instead (the web core's runner).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

use crux_core::middleware::{EffectMiddleware, EffectResolver};
use lumenna_app::{NetworkAnswer, NetworkRequest};
use lumenna_host::{Lumenna, PairingNote, PairingPrompt, Reach, SyncListener, SyncService};
use lumenna_records::words::spoken;

use crate::Store;

/// The network, answered on threads over the host's blocking sync.
pub struct Network(Arc<Inner>);

struct Inner {
    lumenna: Arc<Lumenna>,
    store: Store,
    reach: Reach,
    /// What this device says it runs, in pairing.
    platform: String,
    /// Held while the sync service, or the command surface over it, is started or stopped: one at a
    /// time.
    settling: Mutex<()>,
    /// The sync service while it runs.
    service: Mutex<Option<Arc<SyncService>>>,
    /// What this process says it is, when it serves the command surface while it holds the
    /// endpoint.
    #[cfg(feature = "rpc")]
    serving: Mutex<Option<Serving>>,
    /// The command surface, served while the sync service runs.
    #[cfg(feature = "rpc")]
    commands: Mutex<Option<Arc<lumenna_host::rpc::CommandServer>>>,
    /// Whether the app asked to keep in sync, which holds while it is away from the front.
    wanted: AtomicBool,
    /// Whether the app is in front, or goes on syncing behind the others: syncing runs only then.
    in_front: AtomicBool,
    /// The pairing's question about the words, while it waits for the person.
    confirm: Mutex<Option<mpsc::Sender<bool>>>,
    /// Whether the pairing under way has been given up.
    cancelled: Arc<AtomicBool>,
}

impl Network {
    /// The network for this store, reaching devices by `reach`, saying it runs `platform`.
    #[must_use]
    pub fn new(lumenna: Arc<Lumenna>, store: Store, reach: Reach, platform: String) -> Self {
        Self(Arc::new(Inner {
            lumenna,
            store,
            reach,
            platform,
            settling: Mutex::new(()),
            service: Mutex::new(None),
            #[cfg(feature = "rpc")]
            serving: Mutex::new(None),
            #[cfg(feature = "rpc")]
            commands: Mutex::new(None),
            wanted: AtomicBool::new(false),
            in_front: AtomicBool::new(true),
            confirm: Mutex::new(None),
            cancelled: Arc::new(AtomicBool::new(false)),
        }))
    }

    /// The same network, for the shell to tell when the app comes to the front or leaves it.
    #[must_use]
    pub fn handle(&self) -> NetworkHandle {
        NetworkHandle(Arc::clone(&self.0))
    }
}

/// What a process serving the command surface says of itself to its clients.
#[cfg(feature = "rpc")]
#[derive(Clone)]
pub struct Serving {
    /// What a client is told is answering, such as "Lumenna for Mac".
    pub app: String,
    /// What a pairing asked for over it says this device is called.
    pub device_name: String,
    /// The app, for a client that cannot link it and asks for it (Emacs).
    pub apps: Option<Arc<dyn lumenna_host::rpc::Apps>>,
}

/// What the shell tells the network itself: the platform's lifecycle, which the app does not know.
#[derive(Clone)]
pub struct NetworkHandle(Arc<Inner>);

impl NetworkHandle {
    /// The app came to the front, or left it: syncing stops while it is away, and starts again
    /// when it comes back if the app had asked for it. A shell whose app always runs, and syncs
    /// behind the others as its person chose, says it is in front still.
    pub fn in_front(&self, in_front: bool) {
        self.0.in_front.store(in_front, Ordering::Relaxed);
        let inner = Arc::clone(&self.0);
        std::thread::spawn(move || inner.settle());
    }

    /// Whether syncing may run now, as the shell last said.
    #[must_use]
    pub fn may_sync(&self) -> bool {
        self.0.in_front.load(Ordering::Relaxed)
    }

    /// The app has gone: syncing stops for good, and a pairing under way is given up, so nothing here
    /// keeps the store open.
    pub fn close(&self) {
        self.0.wanted.store(false, Ordering::Relaxed);
        self.0.give_up_pairing();
        let inner = Arc::clone(&self.0);
        std::thread::spawn(move || inner.settle());
    }

    /// Serves the command surface at the profile's address whenever the sync service runs, as
    /// `serving` says: the resident app is then the device's daemon.
    #[cfg(feature = "rpc")]
    pub fn serve(&self, serving: Serving) {
        *self.0.serving.lock().unwrap_or_else(PoisonError::into_inner) = Some(serving);
        let inner = Arc::clone(&self.0);
        std::thread::spawn(move || {
            let _settling = inner.settling.lock().unwrap_or_else(PoisonError::into_inner);
            inner.serve();
        });
    }
}

impl EffectMiddleware for Network {
    type Op = NetworkRequest;

    fn try_process_effect(&self, request: NetworkRequest, resolver: EffectResolver<NetworkAnswer>) {
        let inner = Arc::clone(&self.0);
        std::thread::spawn(move || inner.answer(request, resolver));
    }
}

/// What arrives from other devices is in the store already: the app takes it in.
struct Arrivals(Store);

impl SyncListener for Arrivals {
    fn changed(&self) {
        self.0.tick();
    }
}

/// A pairing's prompt, answering the app's request as the pairing goes: its code, its words.
struct Prompt {
    resolver: Arc<Mutex<EffectResolver<NetworkAnswer>>>,
    inner: Arc<Inner>,
}

impl PairingPrompt for Prompt {
    fn show_code(&self, code: String) {
        self.resolver.lock().unwrap_or_else(PoisonError::into_inner).resolve(NetworkAnswer::Code(code));
    }

    fn confirm(&self, words: Vec<String>) -> bool {
        let (answer, answered) = mpsc::channel();
        *self.inner.confirm.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
        self.resolver.lock().unwrap_or_else(PoisonError::into_inner).resolve(NetworkAnswer::Words(words));
        answered.recv().unwrap_or(false)
    }

    fn note(&self, note: PairingNote) {
        // Given up, which answers no to words shown: it goes on no more.
        if self.is_cancelled() {
            return;
        }
        self.resolver.lock().unwrap_or_else(PoisonError::into_inner).resolve(NetworkAnswer::Note(note));
    }

    fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Relaxed)
    }
}

impl Inner {
    fn lock_service(&self) -> std::sync::MutexGuard<'_, Option<Arc<SyncService>>> {
        self.service.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts the sync service or stops it, as the app now wants it: running while it is in front
    /// and has asked for it. Each request does this on a thread of its own, one at a time, and what
    /// is wanted is looked at again after each start or stop, so the last said holds whichever
    /// thread comes to it first.
    fn settle(&self) -> Result<(), String> {
        let _settling = self.settling.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let wanted = self.in_front.load(Ordering::Relaxed) && self.wanted.load(Ordering::Relaxed);
            let running = self.lock_service().is_some();
            match (wanted, running) {
                (true, false) => self.start()?,
                (false, true) => self.stop(),
                _ => return Ok(()),
            }
        }
    }

    /// Starts the sync service. Only [`settle`](Self::settle)'s to call.
    fn start(&self) -> Result<(), String> {
        let service = self
            .lumenna
            .start_sync(self.reach, Arc::new(Arrivals(self.store.clone())))
            .map_err(|error| error.message().to_owned())?;
        *self.lock_service() = Some(service);
        #[cfg(feature = "rpc")]
        self.serve();
        Ok(())
    }

    /// Stops the sync service, after the command surface it was serving. Only
    /// [`settle`](Self::settle)'s to call.
    fn stop(&self) {
        #[cfg(feature = "rpc")]
        if let Some(commands) = self.commands.lock().unwrap_or_else(PoisonError::into_inner).take() {
            commands.stop();
        }
        if let Some(service) = self.lock_service().take() {
            service.stop();
        }
    }

    /// Serves the command surface over the sync service, if both are asked for and it is not
    /// served already.
    #[cfg(feature = "rpc")]
    fn serve(&self) {
        let Some(serving) = self.serving.lock().unwrap_or_else(PoisonError::into_inner).clone() else { return };
        let Some(service) = self.lock_service().clone() else { return };
        let mut commands = self.commands.lock().unwrap_or_else(PoisonError::into_inner);
        if commands.is_none() {
            *commands = Some(self.lumenna.serve_commands(service, serving.app, serving.device_name, self.platform.clone(), serving.apps));
        }
    }

    /// Gives up the pairing under way, one waiting on the words too.
    fn give_up_pairing(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Some(answer) = self.confirm.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = answer.send(false);
        }
    }

    fn answer(self: Arc<Self>, request: NetworkRequest, mut resolver: EffectResolver<NetworkAnswer>) {
        let answer = match request {
            NetworkRequest::StartSync => {
                self.wanted.store(true, Ordering::Relaxed);
                match self.settle() {
                    Ok(()) => NetworkAnswer::Done,
                    Err(why) => NetworkAnswer::Said(why),
                }
            }
            NetworkRequest::SyncNow => {
                let service = self.lock_service().clone();
                let report = match service {
                    Some(service) => service.sync_now(self.reach),
                    None => self.lumenna.sync_now(self.reach),
                };
                match report {
                    Ok(report) => NetworkAnswer::Said(report.spoken()),
                    Err(error) => NetworkAnswer::Said(error.message().to_owned()),
                }
            }
            NetworkRequest::Status => match self.lumenna.sync_status() {
                Ok(status) => NetworkAnswer::Said(spoken(&status.announcement, &status.notices)),
                Err(error) => NetworkAnswer::Said(error.message().to_owned()),
            },
            NetworkRequest::Pair { by, name } => {
                // A pairing answers more than once: its code, its words, how it ended.
                self.cancelled.store(false, Ordering::Relaxed);
                let resolver = Arc::new(Mutex::new(resolver));
                let prompt = Arc::new(Prompt { resolver: Arc::clone(&resolver), inner: Arc::clone(&self) });
                let paired = self.lumenna.pair(by, self.reach, name, self.platform.clone(), prompt);
                let ended = NetworkAnswer::Paired(match paired {
                    Ok(paired) => Ok(spoken(&paired.announcement, &paired.notices)),
                    Err(error) => Err(error.message().to_owned()),
                });
                resolver.lock().unwrap_or_else(PoisonError::into_inner).resolve(ended);
                return;
            }
            NetworkRequest::Confirm(matched) => {
                if let Some(answer) = self.confirm.lock().unwrap_or_else(PoisonError::into_inner).take() {
                    let _ = answer.send(matched);
                }
                NetworkAnswer::Done
            }
            NetworkRequest::CancelPairing => {
                self.give_up_pairing();
                NetworkAnswer::Done
            }
        };
        resolver.resolve(answer);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// Waits for `done`, for as long as an endpoint could take to open or close.
    fn until(what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn syncing_runs_or_not_as_the_app_was_last_said_to_be_however_quickly_that_changed() {
        let dir = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
        let (store, _worker) = Store::new(Arc::clone(&lumenna));
        let network = Network::new(lumenna, store, Reach::LocalOnly, "test".to_owned());
        let handle = network.handle();
        let inner = Arc::clone(&network.0);
        inner.wanted.store(true, Ordering::Relaxed);
        let running = || inner.lock_service().is_some();
        // Each round leaves while the start of the one before is under way, or comes back while a
        // stop is.
        for last in [false, true, false, true, false] {
            for step in [Duration::ZERO, Duration::from_millis(2)] {
                handle.in_front(!last);
                std::thread::sleep(step);
                handle.in_front(last);
            }
            until("its threads end", || Arc::strong_count(&inner) == 3);
            assert_eq!(running(), last, "in front: {last}");
        }
    }
}
