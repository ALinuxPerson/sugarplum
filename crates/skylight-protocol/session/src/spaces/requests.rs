//! The requests about Spaces.

use sugarplum_skylight_protocol_base::request;

use super::GetSpaceManagementModeReply;

request! {
    /// `GetSpaceManagementMode` (29555): whether Spaces are managed per display.
    ///
    /// - **Client:** `SLSGetSpaceManagementMode`.
    /// - **Reply:** [`GetSpaceManagementModeReply`](super::GetSpaceManagementModeReply).
    /// - **Samples:** 35.
    GetSpaceManagementMode = 29555 -> GetSpaceManagementModeReply
}
