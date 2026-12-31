//! A calendar whose events come from somewhere else.

use std::collections::BTreeSet;

use jiff::Timestamp;

use super::{ExternalProvider, TzName};
use crate::id::CalendarId;

/// A calendar followed: what the person calls it and how they have it shown. Its events are blocks
/// whose [`ExternalRef::source`](super::ExternalRef::source) is its identifier; where it is fetched
/// from is never here, since that can be a secret ([`crate::calendars`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Calendar {
    /// Identity, worked out from what it is fetched from, so that two devices following one
    /// calendar have one ([`crate::external::calendar_id`]).
    pub id: CalendarId,
    /// The system it is.
    pub provider: ExternalProvider,
    /// What it is called: as it calls itself, until the person renames it.
    pub name: String,
    /// The zone it is kept in: whose clock a time that names no place is by, and what a moment is
    /// shown in where the calendar does not say. Every device reads it by this one, or two would go
    /// on changing what the other wrote.
    pub zone: Option<TzName>,
    /// The colour its events are drawn in, but for one with a colour of its own.
    pub color: Option<String>,
    /// Whether its events are left out of everything shown and planned.
    pub hidden: bool,
    /// The sets it is in, by name, to be shown together.
    pub sets: BTreeSet<String>,
    /// When the person removed it, for undo. Following it again brings it back.
    pub deleted_at: Option<Timestamp>,
}
