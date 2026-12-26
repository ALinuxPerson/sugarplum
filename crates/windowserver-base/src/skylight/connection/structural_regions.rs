//! Structural regions: the hit-test and tracking areas clients add to their windows, and the ids they reserve for them.

use sugarplum_models::{EventMask, ReturnCode, WindowId};
use sugarplum_skylight_protocol::connection::{
    AddStructuralRegionOfType, RemoveStructuralRegion, ReserveStructuralRegionIDRange,
    ReserveStructuralRegionIDRangeReply, StructuralRegionSetClippedByWindow,
    StructuralRegionSetEventMask, StructuralRegionSetShape, TrackingRegionSetForceConfig,
    TrackingRegionSetIsEnabled,
};

use crate::Backings;
use crate::limits::MAX_BLOB_BYTES;
use crate::skylight::connection::helpers::stored_on_region;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::{Reason, status};
use crate::structural_regions::{ReserveError, StructuralRegion};

/// A range of ids for this connection alone. Ranges never overlap, so an id names one connection's region.
impl Handler for ReserveStructuralRegionIDRange {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let reserved = cx.server.structural_regions.reserve(cx.client, self.count);
        let first = reserved.map_err(|error| {
            let limit = match error {
                ReserveError::Exhausted => "structural region ids",
                ReserveError::Limit => "structural region ids per connection",
            };
            Reason::Limit(limit).with(ReturnCode::CG_FAILURE)
        })?;
        Ok(ReserveStructuralRegionIDRangeReply { first })
    }
}

/// The checks and their statuses are Big Sur's, in its order, but for the two limits, which are ours and have its status for a
/// shape or a region it can't make. The client sends no reply port, so only the log says that a request is refused.
///
/// Big Sur checks more: the type, that an id is used once, and the parent region or layer context that a region without a
/// window needs. Here window 0 is always accepted, and an id that is used again replaces its region.
impl Handler for AddStructuralRegionOfType {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let (id, wid) = (self.id, self.wid);
        if !cx.server.structural_regions.has_reserved(cx.client, id) {
            let reason = Reason::UnreservedRegion { id, wid };
            return Err(reason.with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        }
        if wid != WindowId::NONE {
            if cx.server.find_window(wid).is_none() {
                let reason = Reason::RegionOfNoWindow { id, wid };
                return Err(reason.with(ReturnCode::CG_INVALID_OPERATION));
            }
            if !cx.server.owns_window(cx.client, cx.pid, wid) {
                let reason = Reason::RegionOfOtherWindow { id, wid };
                return Err(reason.with(ReturnCode::CG_ILLEGAL_ARGUMENT));
            }
        }
        let bytes = self.shape.encode().len();
        if bytes > MAX_BLOB_BYTES {
            return Err(Reason::RegionShape { id, bytes }.with(ReturnCode::CG_FAILURE));
        }
        let region = StructuralRegion {
            owner: cx.client,
            wid,
            kind: self.kind,
            shape: self.shape,
            event_mask: EventMask::empty(),
            clipped_by: WindowId::NONE,
            enabled: false,
        };
        let added = cx.server.structural_regions.insert(id, region);
        added.map_err(|held| Reason::RegionLimit { id, held }.with(ReturnCode::CG_FAILURE))
    }
}

/// Drop a region the client added.
impl Handler for RemoveStructuralRegion {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        cx.server.structural_regions.remove(cx.client, self.id);
        Ok(())
    }
}

/// Checked as Big Sur checks it, which lets every connection of a region's process change the region, and then dropped: there
/// is no trackpad that senses pressure.
impl Handler for TrackingRegionSetForceConfig {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let bytes = self.configuration.byte_len();
        let checked = match cx.server.structural_regions.get(self.id) {
            None => Err(Reason::NoRegion(self.id).with(ReturnCode::CG_ILLEGAL_ARGUMENT)),
            Some(region) if cx.server.pid_of(region.owner) != Some(cx.pid) => {
                Err(Reason::OtherRegion(self.id).with(ReturnCode::CG_INVALID_OPERATION))
            }
            Some(_) if !self.configuration.is_valid() => {
                Err(Reason::PressureConfiguration { bytes }.with(ReturnCode::CG_FAILURE))
            }
            Some(_) => Ok(()),
        };
        tracing::debug!(
            id = self.id.0,
            bytes,
            status = status(&checked).0,
            "TrackingRegionSetForceConfig: not acted on"
        );
        checked
    }
}

stored_on_region! {
    StructuralRegionSetEventMask => |region, sent| region.event_mask = sent.mask;
    StructuralRegionSetClippedByWindow => |region, sent| region.clipped_by = sent.window;
    StructuralRegionSetShape => |region, sent| region.shape = sent.shape;
    TrackingRegionSetIsEnabled => |region, sent| region.enabled = sent.enabled;
}
