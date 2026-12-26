//! The requests about a window's owner and the rights to it.

use sugarplum_models::WindowId;
use sugarplum_skylight_protocol_base::request;

use super::{GetWindowOwnerReply, GetWindowRightHolderReply, WindowRight};

request! {
    /// `GetWindowRightHolder` (29216): the connection that has a right to a window.
    ///
    /// - **Reply:** [`GetWindowRightHolderReply`](super::GetWindowRightHolderReply), or status 1000 for a window that does not
    ///   exist or a right that is not known.
    /// - **Samples:** 81: 64 for right 4 and 17 for right 1.
    #[derive(Copy)]
    GetWindowRightHolder = 29216 -> GetWindowRightHolderReply {
        /// The window.
        wid: WindowId,
        /// Which right.
        right: WindowRight,
    }
}

request! {
    /// `GetWindowOwner` (29270): the connection that owns a window.
    ///
    /// - **Reply:** [`GetWindowOwnerReply`](super::GetWindowOwnerReply), or status 1000 for an unknown window.
    /// - **Samples:** 812. The window is unknown (`0xffffffff`) in 2.
    ///
    /// The connection id is understood: it is the id `NewConnectionPort` gave, `0x3333` for Calculator, and 0 for
    /// WindowServer's own windows, the menu bar among them.
    #[derive(Copy)]
    GetWindowOwner = 29270 -> GetWindowOwnerReply {
        /// The window.
        wid: WindowId,
    }
}
