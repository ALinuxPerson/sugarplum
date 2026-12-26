//! The replies to the requests about a window's tags and properties.

use sugarplum_models::WindowTags;
use sugarplum_skylight_protocol_base::reply;

use super::GetWindowTags;

reply! {
    /// The reply to [`GetWindowTags`](super::GetWindowTags): the window's tags.
    ///
    /// - **Layout:** 44 bytes: a status of 0 and the low 64 tag bits, low word first.
    GetWindowTagsReply for GetWindowTags, 44 bytes
    status body {
        /// The tags. Only the low 64 are sent, as in every message.
        tags: WindowTags,
    }
}
