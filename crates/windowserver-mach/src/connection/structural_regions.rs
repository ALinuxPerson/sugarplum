//! Structural regions: the hit-test and tracking areas clients add to their windows, and the ids they reserve for them.

use sugarplum_models::{ConnectionId, EventMask, Pid, ReturnCode, StructuralRegionId, WindowId};
use sugarplum_skylight_protocol::connection::{
    AddStructuralRegionOfType, RemoveStructuralRegion, ReserveStructuralRegionIDRange,
    TrackingRegionSetForceConfig,
};
use sugarplum_skylight_protocol::message::{MigError, status_reply};
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::window::done;
use sugarplum_windowserver_base::Backings;

use super::refuse;
use crate::MachWindowServer;
use crate::limits::{
    MAX_BLOB_BYTES, MAX_RESERVED_STRUCTURAL_IDS, MAX_STRUCTURAL_REGIONS_PER_CONNECTION,
};
use crate::request::{Answer, reply, words};

/// A structural region (a hit-test or tracking area) a client added to one of its windows. Stored for the events
/// increment; nothing routes events from them yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralRegion {
    /// The connection that added it.
    pub owner: sugarplum_models::ConnectionId,
    /// The window.
    pub wid: sugarplum_models::WindowId,
    /// The type word (1 in the samples).
    pub kind: u32,
    /// The shape in window coordinates.
    pub shape: sugarplum_skylight_protocol::formats::region::Region<sugarplum_models::WindowLocal>,
    /// `StructuralRegionSetEventMask`.
    pub event_mask: sugarplum_models::EventMask,
    /// `StructuralRegionSetClippedByWindow`: the window id, 0 for none.
    pub clipped_by: sugarplum_models::WindowId,
    /// `TrackingRegionSetIsEnabled`.
    pub enabled: bool,
}

impl<B: Backings> MachWindowServer<B> {
    /// `ReserveStructuralRegionIDRange`: a range of ids for this connection alone. Ranges never overlap, so an id names one
    /// connection's region.
    pub(super) fn reserve_structural_ids(
        &mut self,
        client: ConnectionId,
        request: &ReserveStructuralRegionIDRange,
    ) -> Answer {
        let Some(mach) = self.clients.mach_mut(client) else {
            return Err(MigError::BadArguments);
        };
        let count = u64::from(request.count.max(1));
        let reserved: u64 = mach
            .structural_ranges
            .iter()
            .map(|range| range.end.0 - range.start.0)
            .sum();
        let first = self.next_structural_id;
        let Some(end) = first.0.checked_add(count).map(StructuralRegionId) else {
            return refuse::<ReserveStructuralRegionIDRange>();
        };
        if reserved.saturating_add(count) > MAX_RESERVED_STRUCTURAL_IDS {
            return refuse::<ReserveStructuralRegionIDRange>();
        }
        mach.structural_ranges.push(first..end);
        self.next_structural_id = end;
        words::<ReserveStructuralRegionIDRange, _>([first.0 as u32, (first.0 >> 32) as u32])
    }

    /// `AddStructuralRegionOfType`. The id lies in a range this connection reserved, the window is the sender's (or 0,
    /// which is no window) and the connection holds a bounded number of regions. A refused request has no reply port:
    /// nothing is stored.
    pub(super) fn add_structural_region(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: AddStructuralRegionOfType,
    ) -> Answer {
        let Some(mach) = self.clients.mach(client) else {
            return Err(MigError::BadArguments);
        };
        let in_range = mach
            .structural_ranges
            .iter()
            .any(|range| range.contains(&request.id));
        let holds = self
            .structural
            .values()
            .filter(|region| region.owner == client)
            .count();
        let replaces = self.structural.contains_key(&request.id);
        let own_window =
            request.wid == WindowId::NONE || self.server.owns_window(client, pid, request.wid);
        if !in_range
            || !own_window
            || (!replaces && holds >= MAX_STRUCTURAL_REGIONS_PER_CONNECTION)
            || request.shape.encode().len() > MAX_BLOB_BYTES
        {
            peer_warn!(
                self,
                client,
                "structural region refused",
                cid = client.0,
                id = request.id.0,
                wid = request.wid.0,
                in_range,
                own_window,
                "AddStructuralRegionOfType refused"
            );
            return reply(done::<AddStructuralRegionOfType>());
        }
        self.structural.insert(
            request.id,
            StructuralRegion {
                owner: client,
                wid: request.wid,
                kind: request.kind,
                shape: request.shape,
                event_mask: EventMask::empty(),
                clipped_by: WindowId::NONE,
                enabled: false,
            },
        );
        reply(done::<AddStructuralRegionOfType>())
    }

    /// `RemoveStructuralRegion`: drop a region the client added.
    pub(super) fn remove_structural_region(
        &mut self,
        client: ConnectionId,
        id: StructuralRegionId,
    ) -> Answer {
        if self
            .structural
            .get(&id)
            .is_some_and(|region| region.owner == client)
        {
            self.structural.remove(&id);
        }
        reply(done::<RemoveStructuralRegion>())
    }

    /// `TrackingRegionSetForceConfig`. Checked as Big Sur checks it, which lets every connection of a region's process change
    /// the region, and then dropped: there is no trackpad that senses pressure.
    pub(super) fn set_force_config(
        &self,
        pid: Pid,
        request: &TrackingRegionSetForceConfig,
    ) -> Vec<u8> {
        let code = match self.structural.get(&request.id) {
            None => ReturnCode::CG_ILLEGAL_ARGUMENT,
            Some(region) if self.server.pid_of(region.owner) != Some(pid) => {
                ReturnCode::CG_INVALID_OPERATION
            }
            Some(_) if !request.configuration.is_valid() => ReturnCode::CG_FAILURE,
            Some(_) => ReturnCode::SUCCESS,
        };
        tracing::debug!(
            id = request.id.0,
            bytes = request.configuration.byte_len(),
            status = code.0,
            "TrackingRegionSetForceConfig: not acted on"
        );
        status_reply(TrackingRegionSetForceConfig::ID, code)
    }

    /// Change a structural region the client added.
    pub(super) fn structural_change(
        &mut self,
        client: ConnectionId,
        id: StructuralRegionId,
        change: impl FnOnce(&mut StructuralRegion),
    ) {
        match self.structural.get_mut(&id) {
            Some(region) if region.owner == client => change(region),
            _ => tracing::debug!(
                id = id.0,
                cid = client.0,
                "structural region change for no region of this connection"
            ),
        }
    }
}
