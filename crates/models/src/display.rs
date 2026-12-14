//! The virtual display and its pixel format.

use crate::id::newtype;

/// Bytes in one window pixel.
pub const BYTES_PER_PIXEL: u32 = 4;

/// The `CGBitmapInfo` of window pixels: premultiplied alpha first, 32-bit
/// little-endian, which is Wayland's ARGB8888.
pub const BITMAP_INFO_ARGB8888: u32 = 0x2002;

/// The fixed logical desktop mode for a WindowServer session. Output scaling
/// and letterboxing are compositor details and do not change this mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayConfig {
    /// Width in desktop pixels.
    pub width: u32,
    /// Height in desktop pixels.
    pub height: u32,
    /// Refresh rate in hertz.
    pub refresh_hz: u32,
}

newtype! {
    /// The screen edge the Dock is on, as `SLSGetDockRectWithOrientation` reports it.
    DockOrientation(i32)
}
newtype! {
    /// Why the Dock has its bounds, as `SLSGetDockRectWithOrientation` reports it.
    DockReason(i32)
}

impl DockOrientation {
    /// The bottom edge.
    pub const BOTTOM: Self = Self(2);
}

impl DockReason {
    /// No special reason.
    pub const NONE: Self = Self(0);
}
