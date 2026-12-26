//! The requests about color spaces.

use sugarplum_models::ColorSpaceId;
use sugarplum_skylight_protocol_base::body::OutOfLine;
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::request;

use super::{RegisterColorSpaceReply, SerializedColorSpace};

request! {
    /// `CopyColorSpace` (29854): the serialized color space the client registered under an identifier.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a binary plist.
    /// - **Samples:** 50, of two identifiers: `0x7ba06ee3` (3834 bytes) and `0xdf7d28d9` (61 bytes).
    #[derive(Copy)]
    CopyColorSpace = 29854 -> ArrayReply<Self> {
        /// The color space's identifier.
        id: ColorSpaceId,
    }
}

request! {
    /// `RegisterColorSpace` (29853): make the server know a serialized color space and name it.
    ///
    /// - **Request:** session port, 56 bytes, complex: one out-of-line descriptor, the NDR record and the byte count,
    ///   which must be the descriptor's size.
    /// - **Reply:** [`RegisterColorSpaceReply`](super::RegisterColorSpaceReply).
    /// - **Samples:** 8, of one payload: the 3834-byte binary plist of an ICC profile, the same bytes
    ///   [`recorded_color_space`](super::recorded_color_space) has for `0x7ba06ee3`.
    #[derive(Eq)]
    RegisterColorSpace = 29853 -> RegisterColorSpaceReply {
        /// The color space.
        color_space: SerializedColorSpace as OutOfLine,
    }
}
