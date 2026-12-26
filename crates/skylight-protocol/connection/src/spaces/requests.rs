//! The requests about Spaces.

use sugarplum_models::{SpaceMask, WindowId};
use sugarplum_skylight_protocol_base::body::OutOfLineList;
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::request;

request! {
    /// `EnsureSpaceSwitchToActiveProcess` (29650): not understood beyond the name.
    ///
    /// - **Request:** 24 bytes, no arguments.
    /// - **Reply:** none.
    /// - **Samples:** 8.
    EnsureSpaceSwitchToActiveProcess = 29650 -> ()
}

request! {
    /// `CopySpaces` (29524): the Space ids a mask selects.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of `u64` ids, whose count is the
    ///   number of ids.
    /// - **Samples:** 50, all with the mask `0x80007`. The reply is the one Space `1` on the reference VM.
    #[derive(Copy)]
    CopySpaces = 29524 -> ArrayReply<Self> {
        /// Which Spaces to report.
        mask: SpaceMask,
    }
}

request! {
    /// `CopySpacesForWindows` (29525): the Spaces that hold windows.
    ///
    /// - **Request:** complex, one out-of-line array of `u32` window ids: a mask and the number of windows, which must
    ///   equal the array's size over four, rounded down, else `MIG_TYPE_ERROR`.
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of `u64` Space ids, whose count is
    ///   the number of ids.
    /// - **Samples:** 42, each of one window, with the masks `0x10007` and `0x40007`.
    #[derive(Eq)]
    CopySpacesForWindows = 29525 -> ArrayReply<Self> {
        /// Which Spaces to report.
        mask: SpaceMask,
        /// The windows.
        windows: Vec<WindowId> as OutOfLineList,
    }
}
