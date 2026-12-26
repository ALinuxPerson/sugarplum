//! The replies to the requests about cursors.

mod impls;

use sugarplum_skylight_protocol_base::reply;

use super::{CursorSeed, RegisterCursorImages};

/// The reply to [`GetCursorScale`](super::GetCursorScale): the size of the cursor.
///
/// - **Layout:** 40 bytes: a status of 0 and the scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetCursorScaleReply {
    /// The size of the cursor, where 1 is normal: 1 in the sample.
    pub scale: f32,
}

reply! {
    /// The reply to [`RegisterCursorImages`](super::RegisterCursorImages): the seed of the session's cursor.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the seed.
    RegisterCursorImagesReply for RegisterCursorImages, 40 bytes
    status body {
        /// The seed of the session's cursor, now that it is this one: 14, 16 and 18 in the samples. The stub writes none for
        /// a cursor that is not made current.
        seed: CursorSeed,
    }
}
