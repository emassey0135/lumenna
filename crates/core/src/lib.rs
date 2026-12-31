//! Lumenna's domain core: the model, the queries over it, and the scheduling that reads it.
//!
//! Everything here is pure. There is no filesystem, no network, no database, and no
//! Automerge — `store` hydrates documents into [`Snapshot`](snapshot::Snapshot) and
//! translates edits back, `sync` moves changes between devices, and this crate is what both
//! of them are about. Keeping the boundary there is what makes the interesting logic
//! testable headlessly and shippable to eleven UI targets, one of which is a watch and one of
//! which is a browser.
//!
//! Where a decision looks arbitrary, the reasoning is recorded next to the code.

pub mod calendars;
pub mod colour;
pub mod copy;
pub mod custom;
pub mod edit;
pub mod energy;
pub mod emoji;
pub mod external;
pub mod filter;
pub mod forecast;
pub mod history;
pub mod hooks;
pub mod id;
pub mod lived;
pub mod model;
pub mod order;
pub mod outside;
pub mod period;
pub mod recur;
pub mod dayplan;
pub mod reflow;
pub mod report;
pub mod remind;
pub mod repair;
pub mod review;
pub mod row;
pub mod snapshot;
pub mod suggest;
pub mod suggestions;
pub mod state;
pub mod streak;
pub mod template;
pub mod time;
pub mod urgency;
pub mod when;
pub mod words;

pub use id::{
    AssignmentId, CompletionId, FilterId, LabelId, NodeId, ProjectId, ReminderId, SectionId, SeriesId,
    TaskId, TemplateId,
};
pub use order::OrderKey;
pub use snapshot::{Repairs, Snapshot};
pub use row::{Role, Row, RowId};
pub use state::State;
