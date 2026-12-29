//! What the app leaves, handed on in the order it left it.
//!
//! One step of the app, an event or an answer taken in, leaves things for the shell (to draw, to
//! say) and asks things of the store and the network, and the middleware meets what is asked before
//! the caller has what was left. Begun there and then, on a thread of its own, it could be answered,
//! and what its answer led to be handed on, before what the step itself had left: a person was told
//! what came of their answer first, and then that they had given it. So what a step asks for begins
//! once the step is over, everything it left on its way.

use std::cell::RefCell;
use std::sync::Arc;

use crux_core::middleware::{EffectMiddleware, Layer};
use lumenna_app::{Effect, Event, NetworkRequest};

use crate::Stack;

type Work = Box<dyn FnOnce()>;

thread_local! {
    /// What the step under way on this thread has asked for so far; none outside a step.
    static ASKED: RefCell<Option<Vec<Work>>> = const { RefCell::new(None) };
}

/// Ends the step, however it ends: one that panicked begins nothing.
struct Under;

impl Drop for Under {
    fn drop(&mut self) {
        ASKED.take();
    }
}

/// Runs one step of the app, handing on what it leaves included, and then begins what it asked for
/// ([`after_step`]), in order. Every event sent and every answer resolved off the event loop goes
/// through here. A step within another is part of it.
pub fn step<T>(run: impl FnOnce() -> T) -> T {
    if ASKED.with_borrow(Option::is_some) {
        return run();
    }
    ASKED.set(Some(Vec::new()));
    let under = Under;
    let done = run();
    let asked = ASKED.take().unwrap_or_default();
    drop(under);
    for work in asked {
        work();
    }
    done
}

/// Begins `work` once the step under way on this thread is over, or now if none is: how a
/// middleware hands on what it was asked, where that is answered on another thread.
pub fn after_step(work: impl FnOnce() + 'static) {
    let now = ASKED.with_borrow_mut(|asked| match asked {
        Some(asked) => {
            asked.push(Box::new(work));
            None
        }
        None => Some(work),
    });
    if let Some(work) = now {
        work();
    }
}

/// Runs `event`, and hands on what the app leaves, now and later, in the order it left it.
pub fn update<N>(stack: &Stack<N>, event: Event, hand: impl Fn(Vec<Effect>) + Send + Sync + 'static)
where
    N: EffectMiddleware<Op = NetworkRequest> + 'static,
{
    let hand = Arc::new(hand);
    let later = Arc::clone(&hand);
    step(|| hand(stack.update(event, move |effects| later(effects))));
}
