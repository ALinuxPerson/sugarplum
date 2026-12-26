//! The replies to the requests about the Dock.

mod impls;

use euclid::Rect;
use sugarplum_models::{Desktop, DockOrientation, DockReason};

/// The reply to [`GetDockRectWithReason`](super::GetDockRectWithReason): where the Dock is and why.
///
/// - **Layout:** 60 bytes: a status, the rectangle as four `f32` (x, y, width, height), the reason and the orientation.
///   The client's `SLSGetDockRectWithOrientation` returns the last two in the same order.
/// - **Samples:** 34. The reason is 5 in all, and the orientation is 2 (the bottom) in the 17 that were decoded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetDockRectWithReasonReply {
    /// The Dock's bounds in points.
    pub rect: Rect<f32, Desktop>,
    /// Why it has them.
    pub reason: DockReason,
    /// Which edge it is on.
    pub orientation: DockOrientation,
}
