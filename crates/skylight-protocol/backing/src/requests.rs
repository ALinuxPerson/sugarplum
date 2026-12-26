//! The requests of a window's backing, and the enum that decodes them.

mod impls;

use sugarplum_models::{WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::{calls, request};

use crate::replies::{GetWindowBackingInfoReply, GetWindowBackingPortReply};

calls! {
    /// A decoded request of a window's backing.
    BackingCall -> BackingReply {
        Synchronize(SynchronizeWindowBackingStore),
        Info(GetWindowBackingInfo),
        Port(GetWindowBackingPort),
        Flush(FlushRegion),
    }
}

request! {
    /// `SynchronizeWindowBackingStore` (29286): wait until the client may draw into a window's backing again, which it
    /// may once it has the reply.
    ///
    /// - **Request:** 36 bytes.
    /// - **Reply:** a status that is always 0, for a window that does not exist too.
    /// - **Samples:** 960.
    #[derive(Copy)]
    SynchronizeWindowBackingStore = 29286 -> () {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `GetWindowBackingInfo` (29283): the info page of a window's backing.
    ///
    /// - **Request:** 36 bytes.
    /// - **Reply:** [`GetWindowBackingInfoReply`](super::GetWindowBackingInfoReply).
    /// - **Samples:** 48.
    #[derive(Copy)]
    GetWindowBackingInfo = 29283 -> GetWindowBackingInfoReply {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `GetWindowBackingPort` (29284): the pixels of a window's backing.
    ///
    /// - **Request:** 36 bytes.
    /// - **Reply:** [`GetWindowBackingPortReply`](super::GetWindowBackingPortReply).
    /// - **Samples:** 96.
    #[derive(Copy)]
    GetWindowBackingPort = 29284 -> GetWindowBackingPortReply {
        /// The window.
        wid: WindowId,
    }
}

/// `FlushRegion` (29281): the client drew into a window's backing.
///
/// - **Request:** 60 bytes, complex: one out-of-line region, the NDR record, the window and the region's byte count,
///   which must be the descriptor's size.
/// - **Reply:** none.
/// - **Samples:** 58, all of 36-byte regions.
#[derive(Clone, Debug, PartialEq)]
pub struct FlushRegion {
    /// The window.
    pub wid: WindowId,
    /// What was drawn, in the window's coordinates; `None` (no bytes) is the whole window. Whether the client has already
    /// scaled it by the window's resolution is not known.
    pub shape: Option<Region<WindowLocal>>,
}
