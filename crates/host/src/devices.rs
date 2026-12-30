//! The paired devices: the list, renaming one, unpairing one.
//!
//! Built with or without Iroh: the Apple Watch, which syncs through its iPhone and is in no
//! device list, still holds the synced list, and can name and unpair the devices in it as
//! any of them can. Without Iroh nothing is "this device", and a device's status says only
//! its version, since the watch has never synced with it directly.

use lumenna_core::edit;
use lumenna_core::id::NodeId;
use lumenna_core::model::Device;

use crate::error::{LumennaError, Result};
use crate::words::count_line;
use crate::{Lumenna, named, repaired};
use crate::tasks::record_or;
use crate::types::{Announced, Change, DeviceList, DeviceView};

/// What the device list says with nothing paired yet.
pub(crate) const NO_DEVICES: &str = "No devices are paired yet. Pair one to sync with it.";

/// The local value naming the devices connected now, a line each: whoever holds the endpoint keeps
/// it there for every process that lists them. It is taken away as syncing stops; one a crash left is
/// told by nobody holding the endpoint.
#[cfg(feature = "sync")]
pub(crate) const CONNECTED: &str = "connected";

/// How syncing with the other devices stands, to be compared with how it stood before.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncStands {
    connected: Option<std::collections::BTreeSet<NodeId>>,
    /// Each device synced with, when that last went through, and why it has not since.
    peers: Vec<(String, Option<i64>, Option<String>)>,
    /// Which sign-ins are still to be handed over, and to whom.
    handing: std::collections::BTreeSet<(String, NodeId)>,
}

impl Lumenna {
    /// The paired devices, this one first.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn devices(&self) -> Result<DeviceList> {
        let devices = self.device_views(self.this_device()?)?;
        Ok(DeviceList {
            announcement: count_line(devices.len(), "paired device"),
            notices: Vec::new(),
            devices,
            empty: NO_DEVICES.to_owned(),
        })
    }

    /// Renames a device, found by name or the start of its identifier.
    ///
    /// # Errors
    ///
    /// If no device, or more than one, matches, or the name is blank.
    pub fn rename_device(&self, device: &str, name: &str) -> Result<Change> {
        named("device", "a name", name)?;
        let found = self.find_device(device)?;
        self.told(|store| {
            let change = edit::rename_device(&repaired(store), found.node_id, name)?;
            record_or(store, &change, "it already has that name")
        })
    }

    /// The actions of the device `device` names, found as [`rename_device`](Self::rename_device)
    /// and [`unpair_device`](Self::unpair_device) find it.
    ///
    /// # Errors
    ///
    /// If no device, or more than one, matches.
    pub(crate) fn device_actions(&self, device: &str) -> Result<Vec<crate::actions::Action>> {
        let found = self.find_device(device)?;
        let this = Some(found.node_id) == self.this_device()?;
        Ok(crate::actions::device(&found.name, &found.node_id.to_string(), this, &found.accounts))
    }

    /// Stops syncing with a device. It keeps what it already has.
    ///
    /// # Errors
    ///
    /// If no device, or more than one, matches; or it is this device.
    pub fn unpair_device(&self, device: &str) -> Result<Change> {
        let found = self.find_device(device)?;
        if Some(found.node_id) == self.this_device()? {
            return Err(LumennaError::new(
                "this device cannot unpair itself; unpair it from one of your other devices",
            ));
        }
        let change = self.told(|store| {
            let change = edit::unpair_device(&repaired(store), found.node_id)?;
            store.apply_recorded(&change)?;
            Ok(Change::of(&change))
        })?;
        // Paired again, it would be handed them with nobody asked.
        #[cfg(feature = "sync")]
        self.forget_handing(|_, device| device == found.node_id)?;
        // Say plainly what unpairing does not do.
        let change = match lumenna_records::accounts::kept_by_unpaired(&found.accounts) {
            says if says.is_empty() => change,
            says => change.note(says),
        };
        Ok(change.note(format!(
            "{} keeps everything it already has. Unpairing is for a device you replaced; if it \
             was lost or stolen, unpairing alone does not take your data back from it",
            found.name
        )))
    }
}

impl Lumenna {
    /// What a device's row says beside the documents, which whichever process holds the endpoint
    /// writes: one that shows the devices looks for a change of it, since no document moves with it.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn syncing_stands(&self) -> Result<SyncStands> {
        let connected = self.connected()?;
        let peers = self.store().peers()?.into_iter().map(|peer| (peer.node_id, peer.last_success, peer.last_error)).collect();
        #[cfg(feature = "sync")]
        let handing = self.handing()?;
        #[cfg(not(feature = "sync"))]
        let handing = Default::default();
        Ok(SyncStands { connected, peers, handing })
    }

    /// This device's identity among the paired, or none where there is no Iroh endpoint.
    fn this_device(&self) -> Result<Option<NodeId>> {
        #[cfg(feature = "sync")]
        {
            Ok(Some(crate::sync::this_node(&self.shared())?))
        }
        #[cfg(not(feature = "sync"))]
        {
            Ok(None)
        }
    }

    /// The devices that can be reached now, while something here keeps this device in sync.
    fn connected(&self) -> Result<Option<std::collections::BTreeSet<NodeId>>> {
        #[cfg(feature = "sync")]
        {
            self.connected_now()
        }
        #[cfg(not(feature = "sync"))]
        {
            Ok(None)
        }
    }

    /// Every paired device as a view, this one (`me`) first, then by name.
    pub(crate) fn device_views(&self, me: Option<NodeId>) -> Result<Vec<DeviceView>> {
        let (snapshot, peers) = self.with(|store| Ok((repaired(store), store.peers()?)))?;
        let connected = self.connected()?;
        let when = |millis: i64| {
            jiff::Timestamp::from_millisecond(millis).map_or_else(|_| String::new(), |t| t.to_string())
        };
        let mut views: Vec<DeviceView> = snapshot
            .devices
            .values()
            .map(|device| {
                let status = peers.iter().find(|p| p.node_id == device.node_id.to_string());
                let mut view = DeviceView {
                    name: device.name.clone(),
                    platform: device.platform.clone(),
                    node_id: device.node_id.to_string(),
                    this_device: Some(device.node_id) == me,
                    paired_at: device.paired_at.to_string(),
                    last_attempt: status.and_then(|s| s.last_attempt).map(when),
                    last_success: status.and_then(|s| s.last_success).map(when),
                    last_error: status.and_then(|s| s.last_error.clone()),
                    connected: connected.as_ref().filter(|_| Some(device.node_id) != me).map(|now| now.contains(&device.node_id)),
                    schema_version: device.schema,
                    status: Vec::new(),
                    actions: Vec::new(),
                    offered: Vec::new(),
                };
                view.status = crate::words::device_status(&view, jiff::Timestamp::now(), me.is_some());
                view.actions = crate::actions::device(&view.name, &view.node_id, view.this_device, &device.accounts);
                view
            })
            .collect();
        views.sort_by(|a, b| b.this_device.cmp(&a.this_device).then(a.name.cmp(&b.name)));
        Ok(views)
    }

    pub(crate) fn find_device(&self, input: &str) -> Result<Device> {
        let snapshot = self.with(|store| Ok(repaired(store)))?;
        let lowered = input.to_lowercase();
        let matches: Vec<&Device> = snapshot
            .devices
            .values()
            .filter(|d| d.name.to_lowercase() == lowered || d.node_id.to_string().starts_with(&lowered))
            .collect();
        match matches.as_slice() {
            [one] => Ok((*one).clone()),
            [] => Err(LumennaError::new(format!("no paired device called '{input}'"))),
            _ => Err(LumennaError::new(format!(
                "'{input}' matches more than one device; give more of its identifier"
            ))),
        }
    }
}
