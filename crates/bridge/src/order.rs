//! What the app leaves, handed on in the order it left it.
//!
//! One step of the app, an event or an answer taken in, leaves things for the shell (to draw, to
//! say) and asks things of the store and the network, and the middleware meets what is asked before
//! the caller has what was left. A quick answer, taken in on another thread meanwhile, was handed on
//! before what the step itself had left: a person was told what came of their answer first, and then
//! that they had given it. So one step runs at a time, what it leaves handed on before the next.

use std::sync::{Arc, Mutex, PoisonError};

use crux_core::middleware::{EffectMiddleware, Layer};
use lumenna_app::{Effect, Event, NetworkRequest};

use crate::{Stack, Store};

/// One app's steps, taken one at a time ([`Store::steps`]).
#[derive(Clone, Default)]
pub struct Steps(Arc<Mutex<()>>);

impl Steps {
    /// Runs one step, once the one under way is over and what it left is on its way. Every event
    /// sent and every answer resolved off the event loop goes through here, and nothing else does:
    /// a step never waits for another thread's, nor runs within another.
    pub fn step<T>(&self, run: impl FnOnce() -> T) -> T {
        let _one = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        run()
    }
}

/// Runs `event` on the app over `store`, and hands on what it leaves, now and later, in the order it
/// left it. `hand` only passes it on, and never waits.
pub fn update<N>(store: &Store, stack: &Stack<N>, event: Event, hand: impl Fn(Vec<Effect>) + Send + Sync + 'static)
where
    N: EffectMiddleware<Op = NetworkRequest> + 'static,
{
    let hand = Arc::new(hand);
    let later = Arc::clone(&hand);
    store.steps().step(|| hand(stack.update(event, move |effects| later(effects))));
}
