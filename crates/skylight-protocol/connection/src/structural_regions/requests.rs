//! The requests about structural regions.

use sugarplum_models::{EventMask, StructuralRegionId, WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::body::OutOfLine;
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::request;

use super::{ReserveStructuralRegionIDRangeReply, UndecodedWords};
use crate::PressureConfiguration;

request! {
    /// `ReserveStructuralRegionIDRange` (29645): reserve a range of structural region ids.
    ///
    /// - **Reply:** [`ReserveStructuralRegionIDRangeReply`](super::ReserveStructuralRegionIDRangeReply).
    /// - **Samples:** 12, each of 1000 ids (`0x3e8`).
    #[derive(Copy)]
    ReserveStructuralRegionIDRange = 29645 -> ReserveStructuralRegionIDRangeReply {
        /// How many ids to reserve.
        count: u32,
        /// Not understood: 0.
        zero: u32,
    }
}

request! {
    /// `StructuralRegionSetEventMask` (29598): set a structural region's event mask.
    ///
    /// - **Request:** the region's `u64` id (low, high) and a 32-bit mask.
    /// - **Reply:** none.
    /// - **Samples:** 1089, all with the mask `0x04400034`.
    #[derive(Copy)]
    StructuralRegionSetEventMask = 29598 -> () {
        /// The region.
        id: StructuralRegionId,
        /// The events it receives.
        mask: EventMask,
    }
}

request! {
    /// `StructuralRegionSetClippedByWindow` (29599): set the window that clips a structural region, by its name.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 169. The word after the id is 0 in all.
    #[derive(Copy)]
    StructuralRegionSetClippedByWindow = 29599 -> () {
        /// The region.
        id: StructuralRegionId,
        /// Presumably the window that clips it, 0 for none: 0 in every sample.
        window: WindowId,
    }
}

request! {
    /// `RemoveStructuralRegion` (29594): remove a structural region.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 1110.
    #[derive(Copy)]
    RemoveStructuralRegion = 29594 -> () {
        /// The region.
        id: StructuralRegionId,
    }
}

request! {
    /// `TrackingRegionSetIsEnabled` (29601): turn a tracking region on or off.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 1270. The flag is 1 in 750 and 0 in 520.
    #[derive(Copy)]
    TrackingRegionSetIsEnabled = 29601 -> () {
        /// The region.
        id: StructuralRegionId,
        /// Whether it is enabled.
        enabled: bool,
    }
}

request! {
    /// `TrackingRegionSetForceConfig` (29602): what a trackpad with pressure sensing does while the pointer is in a
    /// tracking region.
    ///
    /// - **Reply:** a status, which the client waits for without a time limit: 0, 1001 for a region that does not
    ///   exist, 1010 for one of another process and 1000 for a configuration that is not
    ///   [valid](PressureConfiguration::is_valid).
    /// - **Samples:** none; the layout is from the client and the stub.
    #[derive(Eq)]
    TrackingRegionSetForceConfig = 29602 -> () {
        /// The region.
        id: StructuralRegionId,
        /// The configuration. None removes the region's.
        configuration: PressureConfiguration as OutOfLine,
    }
}

request! {
    /// `AddStructuralRegionOfType` (29593): add a structural region (a hit-test or tracking area) to a window.
    ///
    /// - **Request:** complex, the shape is out of line: a kind, the window, a parent region's id (`u64`), a layer context's
    ///   id, the region's byte count, a word with a flag, and the region's id (`u64`, from
    ///   [`ReserveStructuralRegionIDRange`]).
    /// - **Reply:** none. The server has a status for each request that it refuses, but the client sends no reply port.
    /// - **Samples:** 1194. The kind is 1, and the parent and the word with the flag are 0 in all. The layer context is nonzero
    ///   in some requests of the open-and-save panel service, which also names window 0.
    ///
    /// At most one of the parent and the layer context may be set, and window 0 needs one of them.
    #[derive(Eq)]
    AddStructuralRegionOfType = 29593 -> () {
        /// The region type: 0 for a structural region and 1 for a tracking region. The server refuses a higher one.
        kind: u32,
        /// The window it belongs to.
        wid: WindowId,
        /// The three words after the window, carried and sent back unchanged: the first two are the id of the region this one
        /// goes inside, as a `u64`, and the third is the id of a layer context. Each is 0 for none.
        undecoded: UndecodedWords<3>,
        /// The shape in window coordinates: the recorded shapes include the title bar's buttons at 7 6 to 61 22 and boxes starting
        /// at -4, and extend to 330 in a window whose frame was 326 wide at x=171, so they are not desktop coordinates.
        shape: Region<WindowLocal> as OutOfLine,
        /// The word after the byte count, 0 in the samples. Its low byte says that the shape has its origin at the bottom; the
        /// rest is padding.
        after_count: u32,
        /// The id.
        id: StructuralRegionId,
    }
}

request! {
    /// `StructuralRegionSetShape` (29595): replace a structural region's shape.
    ///
    /// - **Request:** complex, the region is out of line: the id (`u64`) and the region's byte count.
    /// - **Reply:** none.
    /// - **Samples:** 89.
    #[derive(Eq)]
    StructuralRegionSetShape = 29595 -> () {
        /// The id.
        id: StructuralRegionId,
        /// The new shape, in window coordinates.
        shape: Region<WindowLocal> as OutOfLine,
    }
}
