//! What is kept for each hit-test and tracking area that a client added to a window.

use sugarplum_models::{ConnectionId, EventMask, WindowId, WindowLocal};
use sugarplum_skylight_protocol::formats::region::Region;

/// A structural region (a hit-test or tracking area) a client added to one of its windows. Stored for the events
/// increment; nothing routes events from them yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralRegion {
    /// The connection that added it.
    pub owner: ConnectionId,
    /// The window.
    pub wid: WindowId,
    /// The type word (1 in the samples).
    pub kind: u32,
    /// The shape in window coordinates.
    pub shape: Region<WindowLocal>,
    /// `StructuralRegionSetEventMask`.
    pub event_mask: EventMask,
    /// `StructuralRegionSetClippedByWindow`: the window id, 0 for none.
    pub clipped_by: WindowId,
    /// `TrackingRegionSetIsEnabled`.
    pub enabled: bool,
}
