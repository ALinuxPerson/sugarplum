//! The replies to the requests of a window's backing.

use sugarplum_models::Stride;
use sugarplum_skylight_protocol_base::reply;

use super::requests::{GetWindowBackingInfo, GetWindowBackingPort};

reply! {
    /// The reply to [`GetWindowBackingInfo`](super::GetWindowBackingInfo): the info page.
    ///
    /// - **Layout:** 40 bytes, complex: one port (`MOVE_SEND`) to the page and nothing else.
    GetWindowBackingInfoReply for GetWindowBackingInfo, 40 bytes
    ports {
        /// The memory object the client maps read-only; its first word is the backing's generation.
        info: MoveSend,
    }
}

reply! {
    /// The reply to [`GetWindowBackingPort`](super::GetWindowBackingPort): the pixels and how they are laid out.
    ///
    /// - **Layout:** 64 bytes, complex: one port (`MOVE_SEND`) to the pixels, then the NDR record, the size, the bytes
    ///   per row and whether the window has alpha.
    GetWindowBackingPortReply for GetWindowBackingPort, 64 bytes
    ports {
        /// The memory object the client maps read-write.
        pixels: MoveSend,
    }
    body {
        /// How many bytes the client maps.
        size: u64,
        /// Bytes per row of the pixels.
        row_bytes: Stride,
        /// Whether the window has an alpha channel: what `SetWindowHasAlpha` sets and `GetWindowHasAlpha` returns. It was 1
        /// in 96 of 96 recorded replies; its meaning is read from WindowServer, where `__XGetWindowBackingPort` returns bit 0
        /// of the same byte of the backing that `_WSWindowSetHasAlpha` sets and `__XGetWindowHasAlpha` returns.
        has_alpha: bool,
    }
}
