//! The requests of a window's backing, and the enum that decodes them.

mod impls;

use sugarplum_models::{WindowId, WindowLocal};

use crate::formats::region::Region;
use crate::macros::{calls, request};

calls! {
    /// A decoded request of a window's backing.
    BackingCall {
        Synchronize(SynchronizeWindowBackingStore),
        Info(GetWindowBackingInfo),
        Port(GetWindowBackingPort),
        Flush(FlushRegion),
    }
}

request! {
    /// `SynchronizeWindowBackingStore` (29286): 36 bytes, the window (960 samples). Reply: a status that is always 0, for a
    /// window that does not exist too. The client may draw into the backing again once it has the reply.
    #[derive(Copy)]
    SynchronizeWindowBackingStore = 29286 {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `GetWindowBackingInfo` (29283): 36 bytes, the window (48 samples). Reply: [`GetWindowBackingInfoReply`](super::GetWindowBackingInfoReply).
    #[derive(Copy)]
    GetWindowBackingInfo = 29283 {
        /// The window.
        wid: WindowId,
    }
}
request! {
    /// `GetWindowBackingPort` (29284): 36 bytes, the window (96 samples). Reply: [`GetWindowBackingPortReply`](super::GetWindowBackingPortReply).
    #[derive(Copy)]
    GetWindowBackingPort = 29284 {
        /// The window.
        wid: WindowId,
    }
}

/// `FlushRegion` (29281): the client drew into a window's backing (58 samples, all 36-byte regions). Complex, 60 bytes and no
/// reply port: one out-of-line region, the NDR record, the window and the region's byte count, which must be the
/// descriptor's size.
#[derive(Clone, Debug, PartialEq)]
pub struct FlushRegion {
    /// The window.
    pub wid: WindowId,
    /// What was drawn, in the window's coordinates; `None` (no bytes) is the whole window. Whether the client has already
    /// scaled it by the window's resolution is not known.
    pub shape: Option<Region<WindowLocal>>,
}
