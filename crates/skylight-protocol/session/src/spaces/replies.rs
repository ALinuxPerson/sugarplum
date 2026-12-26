//! The replies to the requests about Spaces.

use sugarplum_skylight_protocol_base::reply;

use super::GetSpaceManagementMode;

reply! {
    /// The reply to [`GetSpaceManagementMode`](super::GetSpaceManagementMode): the mode.
    ///
    /// - **Layout:** 44 bytes: a status and the mode as a `u64`.
    /// - **Samples:** 35, and the mode is 1 in all.
    GetSpaceManagementModeReply for GetSpaceManagementMode, 44 bytes
    status body {
        /// The mode.
        mode: u64,
    }
}
