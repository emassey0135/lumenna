//! Lumenna's persistence layer: Automerge documents, and the SQLite file they live in.
//!
//! `core` holds the model and knows nothing about CRDTs; this crate is the translation.
//! It hydrates Automerge documents into [`Snapshot`](lumenna_core::snapshot::Snapshot) and
//! turns edits back into Automerge operations, so that an optional SQLite read model
//! can arrive later without any interface changing — both paths produce the same structs.
//!
//! Two invariants run through everything here:
//!
//! - **Automerge is the truth.** SQLite stores change chunks as opaque blobs and, later, a
//!   projection; it is never a source of truth for anything, and the projection is strictly
//!   one-directional.
//! - **Merge produces states nobody wrote.** Cycles, dangling references, records from a
//!   version this build has never seen. Loading has to survive all of it.

pub mod backup;
pub mod db;
pub mod doc;
pub mod error;
pub mod export;
mod generation;
mod postponed;
mod records;
mod seen;
pub mod store;
mod texts;
pub mod undo;
mod value;
mod words;

pub use automerge::ChangeHash;
pub use automerge::sync::State as SyncState;
pub use db::{Db, History, PeerStatus};
pub use doc::{Doc, DocId, Documents, HydrationReport, Skipped, SyncName, heads_from_text, heads_to_text};
pub use store::{Adopted, Adoption, Erasure, Imports, Restored, Store};
pub use texts::edited_over;
pub use error::{Result, StoreError};
