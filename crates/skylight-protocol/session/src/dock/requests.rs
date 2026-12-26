//! The requests about the Dock.

use euclid::Rect;
use sugarplum_models::{Desktop, DockOrientation, DockReason};
use sugarplum_skylight_protocol_base::request;

use super::GetDockRectWithReasonReply;

request! {
    /// `SetDockRectWithReason` (29446): where the Dock is and why, which [`GetDockRectWithReason`] returns.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 4 in `goal27-mig-dock`.
    #[derive(Copy)]
    SetDockRectWithReason = 29446 -> () {
        /// The Dock's bounds in points: (46, 727, 1188, 73) in a sample.
        rect: Rect<f32, Desktop>,
        /// Why it has them: 5 in every sample.
        reason: DockReason,
        /// Which edge it is on: the bottom in every sample.
        orientation: DockOrientation,
    }
}

request! {
    /// `GetDockRectWithReason` (29447): where the Dock is and why.
    ///
    /// - **Client:** `SLSGetDockRectWithOrientation`.
    /// - **Reply:** [`GetDockRectWithReasonReply`](super::GetDockRectWithReasonReply).
    /// - **Samples:** 34.
    GetDockRectWithReason = 29447 -> GetDockRectWithReasonReply
}
