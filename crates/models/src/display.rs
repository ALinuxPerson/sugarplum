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

/// The screen edge the Dock is on, as `SLSGetDockRectWithOrientation` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockOrientation {
    /// The bottom edge.
    Bottom,
    /// Another orientation code reported by WindowServer.
    Other(i32),
}

newtype! {
    /// Why the Dock has its bounds, as `SLSGetDockRectWithOrientation` reports it.
    DockReason(i32)
}

impl From<i32> for DockOrientation {
    fn from(code: i32) -> Self {
        match code {
            2 => Self::Bottom,
            code => Self::Other(code),
        }
    }
}

impl From<DockOrientation> for i32 {
    fn from(orientation: DockOrientation) -> Self {
        match orientation {
            DockOrientation::Bottom => 2,
            DockOrientation::Other(code) => code,
        }
    }
}

impl DockReason {
    /// No special reason.
    pub const NONE: Self = Self(0);
}
