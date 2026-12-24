//! The replies to the requests of a window's backing.

mod impls;
mod raw;

use sugarplum_models::{PortHandle, Stride};

/// The reply to [`GetWindowBackingInfo`](super::GetWindowBackingInfo): complex, 40 bytes, one port (`MOVE_SEND`) to the info page and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetWindowBackingInfoReply {
    /// The memory object the client maps read-only; its first word is the backing's generation.
    pub info: PortHandle,
}

/// The reply to [`GetWindowBackingPort`](super::GetWindowBackingPort): complex, 64 bytes, one port (`MOVE_SEND`) to the pixels, then the NDR record,
/// the size, the bytes per row and whether the window has alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetWindowBackingPortReply {
    /// The memory object the client maps read-write.
    pub pixels: PortHandle,
    /// How many bytes the client maps.
    pub size: u64,
    /// Bytes per row of the pixels.
    pub row_bytes: Stride,
    /// Whether the window has an alpha channel: what `SetWindowHasAlpha` sets and `GetWindowHasAlpha` returns. It was 1
    /// in 96 of 96 recorded replies; its meaning is read from WindowServer, where `__XGetWindowBackingPort` returns bit 0
    /// of the same byte of the backing that `_WSWindowSetHasAlpha` sets and `__XGetWindowHasAlpha` returns.
    pub has_alpha: bool,
}
