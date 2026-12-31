//! What reaches other devices, natively: the network middleware for a shell that runs the app in
//! a process of its own (Android, and the Apple and desktop apps at their turn).
//!
//! Each request runs on a thread of its own over the host's blocking sync, since a pairing
//! waits minutes on another device and on the person, and the answer about its words comes in
//! meanwhile as a request of its own. A browser runs the same requests on its event loop
//! instead (the web core's runner).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crux_core::middleware::{EffectMiddleware, EffectResolver};
use lumenna_app::{NetworkAnswer, NetworkRequest};
use lumenna_host::{Lumenna, PairingAnswers, PairingStep, Reach, SyncListener, SyncService};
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
    /// The person's side of the last pairing asked for.
    pairing: Mutex<Arc<PairingAnswers>>,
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
            pairing: Mutex::default(),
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
        self.0.pairing().give_up();
        self.0.lumenna.give_up_signing_in();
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
        // What is said of a pairing is taken here, in the order it is said, and not on its thread:
        // one that gives a pairing up must not come before the one that begins it.
        // So is where a sign-in's page came to, which the page closing follows.
        let mut lost = None;
        match &request {
            NetworkRequest::CameBack(returned) => lost = inner.lumenna.came_back(returned.clone()).err(),
            NetworkRequest::Pair { .. } => {
                // One at a time: the last asked for.
                std::mem::take(&mut *inner.pairing()).give_up();
            }
            NetworkRequest::Confirm { number, matched } => {
                inner.pairing().answer(*number, *matched);
            }
            NetworkRequest::CancelPairing => inner.pairing().give_up(),
            _ => {}
        }
        let answers = Arc::clone(&inner.pairing());
        std::thread::spawn(move || inner.answer(request, lost.map(|lost| lost.message().to_owned()), resolver, &answers));
    }
}

/// What arrives from other devices is in the store already: the app takes it in.
struct Arrivals(Store);

impl SyncListener for Arrivals {
    fn changed(&self) {
        self.0.tick();
    }
}

impl Inner {
    fn pairing(&self) -> std::sync::MutexGuard<'_, Arc<PairingAnswers>> {
        self.pairing.lock().unwrap_or_else(PoisonError::into_inner)
    }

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

    /// Answers one request, `answers` the person's side of the pairing if it asks for one.
    fn answer(&self, request: NetworkRequest, lost: Option<String>, mut resolver: EffectResolver<NetworkAnswer>, answers: &PairingAnswers) {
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
                let tell = |said| {
                    let answer = match said {
                        PairingStep::Code(code) => NetworkAnswer::Code(code),
                        PairingStep::Words { number, words } => NetworkAnswer::Words { number, words },
                        PairingStep::Note(note) => NetworkAnswer::Note(note),
                    };
                    self.store.steps().step(|| resolver.resolve(answer));
                };
                NetworkAnswer::Paired(match self.lumenna.pair(by, self.reach, name, self.platform.clone(), answers, tell) {
                    Ok(paired) => Ok(spoken(&paired.announcement, &paired.notices)),
                    Err(error) => Err(error.message().to_owned()),
                })
            }
            NetworkRequest::Act { action, answer } => {
                let done = self.lumenna.act_online_now(*action, answer);
                return self.store.answer(resolver, NetworkAnswer::Acted(Box::new(done.map_err(|error| error.message().to_owned()))));
            }
            NetworkRequest::SignIn(signing) => {
                let browse = {
                    let resolver = std::cell::RefCell::new(&mut resolver);
                    move |address, back| self.store.steps().step(|| resolver.borrow_mut().resolve(NetworkAnswer::Browse { address, back }))
                };
                let done = self.lumenna.sign_in_calendars_now(*signing, Some(&browse));
                return self.store.answer(resolver, NetworkAnswer::Acted(Box::new(done.map_err(|error| error.message().to_owned()))));
            }
            NetworkRequest::ReadCalendars => {
                // Why one could not be read is said where the calendars are listed.
                if self.lumenna.update_calendars_now().unwrap_or_default() {
                    self.store.tick();
                }
                NetworkAnswer::Done
            }
            // Taken as they were asked.
            NetworkRequest::CameBack(_) => lost.map_or(NetworkAnswer::Done, NetworkAnswer::Said),
            NetworkRequest::Confirm { .. } | NetworkRequest::CancelPairing => NetworkAnswer::Done,
        };
        self.store.steps().step(|| resolver.resolve(answer));
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use lumenna_app::{DevicesEvent, Event, PairEvent};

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

    #[test]
    fn a_pairing_cancelled_as_soon_as_it_is_asked_for_never_waits() {
        use crux_core::middleware::Layer;
        let dir = tempfile::tempdir().unwrap();
        let lumenna = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
        let (store, worker) = Store::new(Arc::clone(&lumenna));
        std::thread::spawn(move || futures::executor::block_on(worker.run()));
        let network = Network::new(lumenna, store.clone(), Reach::LocalOnly, "test".to_owned());
        let stack = crate::stack(&store, network);
        let send = |event| {
            stack.update(event, |_| {});
            store.busy().wait();
        };
        let pair = |event| stack.update(Event::Devices(DevicesEvent::Pair(event)), |_| {});
        let pairing = || stack.view().screen(0).devices.unwrap().pairing.expect("the screen stays open");
        send(Event::Start);
        send(Event::Devices(DevicesEvent::Show));
        pair(PairEvent::Open("test".to_owned()));
        // Often enough for the thread that waits to have started after the one that cancels.
        for _ in 0..30 {
            pair(PairEvent::Wait);
            pair(PairEvent::Cancel);
            until("it was cancelled", || !pairing().running);
        }
    }

    /// A profile with the app and the network over it, as a shell runs them.
    struct Device {
        stack: crate::Stack<Network>,
        lumenna: Arc<Lumenna>,
        _dir: tempfile::TempDir,
    }

    impl Device {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let lumenna = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
            let (store, worker) = Store::new(Arc::clone(&lumenna));
            std::thread::spawn(move || futures::executor::block_on(worker.run()));
            let network = Network::new(Arc::clone(&lumenna), store.clone(), Reach::LocalOnly, "test".to_owned());
            let device = Self { stack: crate::stack(&store, network), lumenna, _dir: dir };
            device.send(0, Event::Start);
            store.busy().wait();
            device
        }

        fn send(&self, screen: u32, event: Event) {
            use crux_core::middleware::Layer;
            self.stack.update(Event::On(screen, Box::new(event)), |_| {});
        }

        fn pair(&self, screen: u32, event: PairEvent) {
            self.send(screen, Event::Devices(DevicesEvent::Pair(event)));
        }

        fn shown(&self, screen: u32) -> Option<lumenna_app::network::PairingView> {
            use crux_core::middleware::Layer;
            self.stack.view().screen(screen).devices.and_then(|devices| devices.pairing)
        }

        /// Opens the devices on `screen` and waits with a code, which it gives.
        fn wait_with_a_code(&self, screen: u32) -> String {
            self.send(screen, Event::Devices(DevicesEvent::Show));
            self.pair(screen, PairEvent::Open("mine".to_owned()));
            self.pair(screen, PairEvent::Wait);
            until("it shows its code", || self.shown(screen).is_some_and(|pairing| pairing.mine.is_some()));
            self.shown(screen).unwrap().mine.unwrap()
        }
    }

    /// Another device that goes to `code`, its person saying yes to whatever it shows.
    fn joins(name: &'static str, code: String) -> std::thread::JoinHandle<Result<String, String>> {
        std::thread::spawn(move || {
            let dir = tempfile::tempdir().unwrap();
            let lumenna = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
            let answers = PairingAnswers::default();
            let paired = lumenna.pair(lumenna_records::PairBy::Join(code), Reach::LocalOnly, name.to_owned(), "test".to_owned(), &answers, |step| {
                if let PairingStep::Words { number, .. } = step {
                    answers.answer(number, true);
                }
            });
            paired.map(|paired| paired.announcement).map_err(|error| error.message().to_owned())
        })
    }

    #[test]
    fn a_yes_never_reaches_a_pairing_left_behind() {
        // Left as its screen closed, and by a shell that says nothing and opens the devices again.
        for (first, second) in [(1, 2), (0, 0)] {
            let mine = Device::new();
            let left = mine.wait_with_a_code(first);
            if first != second {
                mine.send(first, Event::CloseScreen(first));
            }
            let code = mine.wait_with_a_code(second);
            assert_ne!(code, left);
            let own = joins("my own", code);
            until("the words show", || mine.shown(second).is_some_and(|pairing| pairing.words.is_some()));
            let stranger = joins("stranger", left);
            // Long enough for it to be met, were anything still waiting for it.
            std::thread::sleep(Duration::from_secs(2));
            let number = mine.shown(second).unwrap().number;
            mine.pair(second, PairEvent::Answer { number, matched: true });
            assert!(own.join().unwrap().unwrap().starts_with("Paired with mine."));
            assert!(stranger.join().unwrap().is_err());
            let names: Vec<String> = mine.lumenna.devices().unwrap().devices.into_iter().map(|device| device.name).collect();
            assert!(!names.contains(&"stranger".to_owned()), "{names:?}");
        }
    }
}
