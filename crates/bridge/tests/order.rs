//! What the app leaves reaches the shell in the order the app left it, however quickly what it
//! asked for is answered.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crux_core::middleware::{EffectMiddleware, EffectResolver};
use lumenna_app::{DevicesEvent, Effect, Event, NetworkAnswer, NetworkRequest, PairEvent};
use lumenna_bridge::{Shell, Steps, Store, shell, stack, update};
use lumenna_host::Lumenna;
use lumenna_records::PairingNote;

/// A network that answers before whoever asked can do anything else, if it is let: each answer is
/// given on a thread of its own, as a real one's is, and given time to be taken in.
#[derive(Clone)]
struct Quick {
    steps: Steps,
    pairing: Arc<Mutex<Option<EffectResolver<NetworkAnswer>>>>,
    /// Hears once the answer that waited its turn has been taken in.
    waiting: Arc<Mutex<Option<Receiver<()>>>>,
}

impl Quick {
    /// Answers the pairing under way; what is given back hears once all that led to is handed on.
    fn tell(&self, answer: NetworkAnswer) -> Receiver<()> {
        let network = self.clone();
        let (done, told) = channel();
        std::thread::spawn(move || {
            let mut resolver = network.pairing.lock().unwrap().take().expect("a pairing is under way");
            network.steps.step(|| resolver.resolve(answer));
            *network.pairing.lock().unwrap() = Some(resolver);
            let _ = done.send(());
        });
        told
    }
}

impl EffectMiddleware for Quick {
    type Op = NetworkRequest;

    fn try_process_effect(&self, request: NetworkRequest, resolver: EffectResolver<NetworkAnswer>) {
        match request {
            NetworkRequest::Pair { .. } => *self.pairing.lock().unwrap() = Some(resolver),
            NetworkRequest::Confirm { matched: false, .. } => {
                let told = self.tell(NetworkAnswer::Note(PairingNote::Refused));
                if told.recv_timeout(Duration::from_millis(500)).is_err() {
                    *self.waiting.lock().unwrap() = Some(told);
                }
            }
            _ => {}
        }
    }
}

#[test]
fn what_is_said_as_the_person_answers_comes_before_what_the_network_says_to_it_however_quick_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
    let (store, worker) = Store::new(lumenna);
    std::thread::spawn(move || futures::executor::block_on(worker.run()));
    let network = Quick { steps: store.steps().clone(), pairing: Arc::default(), waiting: Arc::default() };
    let stack = stack(&store, network.clone());
    let left: Arc<Mutex<Vec<Effect>>> = Arc::default();
    let send = |event| {
        let left = Arc::clone(&left);
        update(&store, &stack, event, move |effects| left.lock().unwrap().extend(effects));
        store.busy().wait();
    };
    let said = || -> Vec<String> {
        let heard = |left| if let Shell::Announce(text) = left { Some(text) } else { None };
        shell(std::mem::take(&mut *left.lock().unwrap())).into_iter().filter_map(heard).collect()
    };
    send(Event::Start);
    for event in [DevicesEvent::Show, DevicesEvent::Pair(PairEvent::Open("mine".to_owned())), DevicesEvent::Pair(PairEvent::Wait)] {
        send(Event::Devices(event));
    }
    network.tell(NetworkAnswer::Words { number: 1, words: ["one", "two", "three"].map(str::to_owned).to_vec() }).recv().unwrap();
    said();
    send(Event::Devices(DevicesEvent::Pair(PairEvent::Answer { number: 1, matched: false })));
    if let Some(told) = network.waiting.lock().unwrap().take() {
        told.recv_timeout(Duration::from_secs(20)).expect("the answer is taken in once the step is over");
    }
    assert_eq!(said(), ["The words differ, so the devices are not paired.", "Still waiting, with the same code."]);
}
