//! The replies to the requests about a window's owner and the rights to it.

use sugarplum_models::ConnectionId;
use sugarplum_skylight_protocol_base::reply;

use super::{GetWindowOwner, GetWindowRightHolder};

reply! {
    /// The reply to [`GetWindowRightHolder`](super::GetWindowRightHolder): who has the right.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the connection.
    GetWindowRightHolderReply for GetWindowRightHolder, 40 bytes
    status body {
        /// The connection that has it.
        holder: ConnectionId,
    }
}

reply! {
    /// The reply to [`GetWindowOwner`](super::GetWindowOwner): the window's owner.
    ///
    /// - **Layout:** 48 bytes: a status of 0, the owner, the access bits and the sharing state.
    /// - **Samples:** 810. The access bits are `0x10000` and the sharing state is 1 in all.
    GetWindowOwnerReply for GetWindowOwner, 48 bytes
    status body {
        /// The connection that owns it, 0 for WindowServer's own.
        owner: ConnectionId,
        /// What the caller may do with the window.
        access: u32,
        /// The window's sharing state.
        sharing: u32,
    }
}
