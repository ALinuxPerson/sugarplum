//! The replies to the requests about color spaces.

mod helpers;
mod impls;

use sugarplum_models::ColorSpaceId;
use sugarplum_skylight_protocol_base::reply;

use super::RegisterColorSpace;

pub use helpers::*;

reply! {
    /// The reply to [`RegisterColorSpace`](super::RegisterColorSpace): the color space's name.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the identifier.
    RegisterColorSpaceReply for RegisterColorSpace, 40 bytes
    status body {
        /// The identifier, which `CopyColorSpace` then takes from any client.
        id: ColorSpaceId,
    }
}
