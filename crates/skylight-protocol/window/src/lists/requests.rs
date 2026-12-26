//! The requests about a connection's windows.

use sugarplum_models::{ConnectionId, WindowTags};
use sugarplum_skylight_protocol_base::replies::WordsReply;
use sugarplum_skylight_protocol_base::request;

use super::GetWindowListWithTagsReply;

request! {
    /// `GetOnScreenWindowCount` (29268): how many of a connection's windows are on screen.
    ///
    /// - **Request:** 36 bytes.
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word, the count.
    /// - **Samples:** 96.
    ///
    /// Connection id 0 asks for all windows, and any client may ask about any connection.
    #[derive(Copy)]
    GetOnScreenWindowCount = 29268 -> WordsReply<Self, 1> {
        /// The connection, or 0 for all windows.
        cid: ConnectionId,
    }
}

request! {
    /// `GetWindowListWithTags` (29266): a connection's windows by their tags, front to back.
    ///
    /// - **Request:** 60 bytes.
    /// - **Reply:** [`GetWindowListWithTagsReply`](super::GetWindowListWithTagsReply).
    /// - **Samples:** 44. Both masks are 0 and the on-screen flag is 1 in all.
    ///
    /// Connection id 0 asks for all windows, and any client may ask about any connection. A window is listed if any one
    /// bit of `any_set` is set in its first 64 tags and any one bit of `any_clear` is clear in them; a mask of 0 takes
    /// every window.
    #[derive(Copy)]
    GetWindowListWithTags = 29266 -> GetWindowListWithTagsReply {
        /// The connection, or 0 for all windows.
        cid: ConnectionId,
        /// The most windows to list.
        max: u32,
        /// Whether to list only the windows that are on screen.
        on_screen: bool,
        /// Tags of which a listed window has at least one set, or none for any window.
        any_set: WindowTags,
        /// Tags of which a listed window has at least one clear, or none for any window.
        any_clear: WindowTags,
    }
}
