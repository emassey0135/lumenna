//! What the app leaves reaches the shell in the order the app left it, however quickly what it
//! asked for is answered.

use std::sync::{Arc, Mutex, PoisonError};

use crux_core::middleware::{EffectMiddleware, EffectResolver};
use lumenna_app::{DevicesEvent, Effect, Event, NetworkAnswer, NetworkRequest, PairEvent};
use lumenna_bridge::{Shell, Store, after_step, shell, stack, step, update};
use lumenna_host::Lumenna;
use lumenna_records::PairingNote;

/// A network so quick that its answer is in before whoever asked can do anything else: each is
/// given on a thread of its own, as a real one's is, and waited for.
#[derive(Clone, Default)]
struct Quick(Arc<Mutex<Option<EffectResolver<NetworkAnswer>>>>);

impl Quick {
    /// Answers the pairing under way, and waits until all that led to has been handed on.
    fn tell(&self, answer: NetworkAnswer) {
        let pairing = Arc::clone(&self.0);
        std::thread::spawn(move || {
            let mut resolver = pairing.lock().unwrap_or_else(PoisonError::into_inner).take().expect("a pairing is under way");
            step(|| resolver.resolve(answer));
            *pairing.lock().unwrap() = Some(resolver);
        })
        .join()
        .unwrap();
    }
}

impl EffectMiddleware for Quick {
    type Op = NetworkRequest;

    fn try_process_effect(&self, request: NetworkRequest, resolver: EffectResolver<NetworkAnswer>) {
        let network = self.clone();
        after_step(move || match request {
            NetworkRequest::Pair { .. } => *network.0.lock().unwrap() = Some(resolver),
            NetworkRequest::Confirm { matched: false, .. } => network.tell(NetworkAnswer::Note(PairingNote::Refused)),
            _ => {}
        });
    }
}

#[test]
fn what_is_said_as_the_person_answers_comes_before_what_the_network_says_to_it_however_quick_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(dir.path().join("profile").to_str().unwrap()).unwrap();
    let (store, worker) = Store::new(lumenna);
    std::thread::spawn(move || futures::executor::block_on(worker.run()));
    let network = Quick::default();
    let stack = stack(&store, network.clone());
    let left: Arc<Mutex<Vec<Effect>>> = Arc::default();
    let send = |event| {
        let left = Arc::clone(&left);
        update(&stack, event, move |effects| left.lock().unwrap().extend(effects));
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
    network.tell(NetworkAnswer::Words { number: 1, words: ["one", "two", "three"].map(str::to_owned).to_vec() });
    said();
    send(Event::Devices(DevicesEvent::Pair(PairEvent::Answer { number: 1, matched: false })));
    assert_eq!(said(), ["The words differ, so the devices are not paired.", "Still waiting, with the same code."]);
}
