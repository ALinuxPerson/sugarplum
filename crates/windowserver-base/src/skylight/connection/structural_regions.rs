//! Structural regions: the hit-test and tracking areas clients add to their windows, and the ids they reserve for them.

use sugarplum_models::{EventMask, ReturnCode, StructuralRegionId, WindowId};
use sugarplum_skylight_protocol::connection::{
    AddStructuralRegionOfType, RemoveStructuralRegion, ReserveStructuralRegionIDRange,
    ReserveStructuralRegionIDRangeReply, TrackingRegionSetForceConfig,
};

use crate::Backings;
use crate::limits::{
    MAX_BLOB_BYTES, MAX_RESERVED_STRUCTURAL_IDS, MAX_STRUCTURAL_REGIONS_PER_CONNECTION,
};
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::{Reason, status};
use crate::structural_regions::StructuralRegion;

/// A range of ids for this connection alone. Ranges never overlap, so an id names one connection's region.
impl Handler for ReserveStructuralRegionIDRange {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.app()?;
        let count = u64::from(self.count.max(1));
        let reserved: u64 = app
            .structural_ranges
            .iter()
            .map(|range| range.end.0 - range.start.0)
            .sum();
        let first = cx.server.next_structural_id;
        let end = first.0.checked_add(count).map(StructuralRegionId);
        let end = end.ok_or(Reason::Limit("structural region ids").with(ReturnCode::CG_FAILURE))?;
        if reserved.saturating_add(count) > MAX_RESERVED_STRUCTURAL_IDS {
            let reason = Reason::Limit("structural region ids per connection");
            return Err(reason.with(ReturnCode::CG_FAILURE));
        }
        cx.app()?.structural_ranges.push(first..end);
        cx.server.next_structural_id = end;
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
        let app = cx.app()?;
        let (id, wid) = (self.id, self.wid);
        if !app
            .structural_ranges
            .iter()
            .any(|range| range.contains(&id))
        {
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
        let regions = &cx.server.structural;
        let own = regions.values().filter(|region| region.owner == cx.client);
        let held = own.count();
        if held >= MAX_STRUCTURAL_REGIONS_PER_CONNECTION && !regions.contains_key(&id) {
            return Err(Reason::RegionLimit { id, held }.with(ReturnCode::CG_FAILURE));
        }
        cx.server.structural.insert(
            self.id,
            StructuralRegion {
                owner: cx.client,
                wid: self.wid,
                kind: self.kind,
                shape: self.shape,
                event_mask: EventMask::empty(),
                clipped_by: WindowId::NONE,
                enabled: false,
            },
        );
        Ok(())
    }
}

/// Drop a region the client added.
impl Handler for RemoveStructuralRegion {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let structural = &mut cx.server.structural;
        if structural
            .get(&self.id)
            .is_some_and(|region| region.owner == cx.client)
        {
            structural.remove(&self.id);
        }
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
        let checked = match cx.server.structural.get(&self.id) {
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
