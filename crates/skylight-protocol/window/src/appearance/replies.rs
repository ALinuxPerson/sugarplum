//! The replies to the requests about the look of a window.

mod impls;

use sugarplum_models::{ColorSpaceId, PixelScale};
use sugarplum_skylight_protocol_base::reply;

use super::GetWindowColorProfile;

/// The reply to [`GetWindowResolution`](super::GetWindowResolution): the window's backing scale.
///
/// - **Layout:** 40 bytes: a status and the scale as an `f32`.
/// - **Samples:** 40, and the scale is 1.0 in all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolutionReply {
    /// Backing pixels per point.
    pub resolution: PixelScale,
}

reply! {
    /// The reply to [`GetWindowColorProfile`](super::GetWindowColorProfile): the window's color space.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the identifier.
    GetWindowColorProfileReply for GetWindowColorProfile, 40 bytes
    status body {
        /// The color space's identifier.
        color_space: ColorSpaceId,
    }
}
