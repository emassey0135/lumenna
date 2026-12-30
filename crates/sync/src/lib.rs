//! Sync between one person's devices: Automerge documents over Iroh, and pairing.
//!
//! **No server ever sees the data**. Devices dial each other by public key; Iroh finds a
//! path — the local network, a hole punched through a NAT, or a relay that forwards traffic it
//! cannot read — and authenticates both ends. Over that connection each document is reconciled
//! with Automerge's own sync protocol, which sends only what the other side lacks.
//!
//! - [`session`] — the document sync protocol itself, over any byte stream.
//! - [`exchange`] — the same, over a link that carries messages and replies, such as the
//!   watch's to its phone. The only part built without the `network` feature.
//! - [`pairing`] — confirming a new device by comparing words, and the handshake behind it.
//! - [`node`] — this device on the network: dialling and answering its paired devices.
//! - [`invite`] — the short-lived endpoint a pairing runs on.
//! - [`introduce`] — pairing and syncing over a link the platform already trusts: a Wear OS
//!   watch's to its phone.
//!
//! **Membership in the `devices` document is the trust boundary**. A peer that is not
//! listed there is refused on the sync protocol, however it was found. The only way into the
//! list is a pairing whose words a person compared and confirmed on both devices.

#[cfg(feature = "network")]
pub mod discovery;
mod error;
pub mod exchange;
#[cfg(feature = "network")]
mod framing;
#[cfg(feature = "network")]
pub mod introduce;
#[cfg(feature = "network")]
pub mod invite;
#[cfg(feature = "network")]
mod moving;
#[cfg(feature = "network")]
pub mod node;
#[cfg(feature = "network")]
pub mod pairing;
mod rounds;
#[cfg(feature = "network")]
pub mod session;

pub use error::{Result, SyncError};

/// The protocol a device speaks to its paired devices.
#[cfg(feature = "network")]
pub const ALPN_SYNC: &[u8] = b"lumenna/sync/0";

/// The protocol one paired device hands another a sign-in by ([`node::Node::hand`]): one message, and
/// what came of it. Apart from [`ALPN_SYNC`]'s, so that a build from before it refuses the connection
/// and nothing is said to it.
#[cfg(feature = "network")]
pub const ALPN_HAND: &[u8] = b"lumenna/hand/0";

/// The protocol a pairing session speaks ([`pairing`]).
#[cfg(feature = "network")]
pub const ALPN_PAIR: &[u8] = b"lumenna/pair/1";

/// The one before it, where a device said who it was before the other person had confirmed the
/// words, and one with a code met whichever device came first. Never spoken now: only to tell a
/// session that still does to be updated.
#[cfg(feature = "network")]
const ALPN_PAIR_BEFORE: &[u8] = b"lumenna/pair/0";

/// The store, shared between the tasks of one process.
///
/// A plain mutex, never held across an `.await`: every use locks, does one synchronous thing
/// against SQLite and Automerge, and lets go before touching the network.
pub type SharedStore = std::sync::Arc<std::sync::Mutex<lumenna_store::Store>>;

/// Locks the shared store, turning a poisoned lock into an error rather than a panic.
#[cfg(feature = "network")]
pub(crate) fn lock(store: &SharedStore) -> Result<std::sync::MutexGuard<'_, lumenna_store::Store>> {
    store.lock().map_err(|_| SyncError::Local("the store is wedged after an earlier failure".to_owned()))
}
