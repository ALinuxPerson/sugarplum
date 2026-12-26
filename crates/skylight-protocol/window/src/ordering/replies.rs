//! The replies to the requests about the order of the windows.

mod impls;

use sugarplum_models::{WindowId, WindowLevel};
use sugarplum_skylight_protocol_base::reply;

use super::GetWindowLevel;

/// The reply to [`GetWindowOrderingGroup`](super::GetWindowOrderingGroup): the windows of the group.
///
/// - **Layout:** 56 bytes, complex: the window ids as an out-of-line array of `u32`s, then a word that is the array's
///   length in bytes.
/// - **Samples:** 88, and 12 in `goal27-mig-status-items`, which are all empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderingGroupReply {
    /// The whole group of the window, itself included, from the top one to the bottom one. Nothing for a window in no group.
    pub windows: Vec<WindowId>,
}

reply! {
    /// The reply to [`GetWindowLevel`](super::GetWindowLevel): the window's level.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the level as an `i32`.
    GetWindowLevelReply for GetWindowLevel, 40 bytes
    status body {
        /// The level.
        level: WindowLevel,
    }
}
