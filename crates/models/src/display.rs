//! The virtual display and its pixel format.

use crate::geometry::{DesktopSize, PixelScale, PixelSize};
use crate::id::newtype;

/// Bytes in one window pixel.
pub const BYTES_PER_PIXEL: u32 = 4;

/// The largest row alignment a frame may be padded to: a bound chosen above the largest padding in the existing tests (a
/// 20 pixel row padded to 96 bytes), not a measured CoreGraphics value. A stride may be the row's bytes rounded up to it, and
/// no more.
pub const ROW_ALIGNMENT: u32 = 64;

/// The largest stride a frame of `width` pixels may declare: its row of pixels rounded up to [`ROW_ALIGNMENT`].
#[must_use]
pub const fn max_stride(width: u32) -> u32 {
    width
        .saturating_mul(BYTES_PER_PIXEL)
        .saturating_add(ROW_ALIGNMENT - 1)
        / ROW_ALIGNMENT
        * ROW_ALIGNMENT
}

/// Maximum pixel width or height of one window backing buffer.
pub const MAX_BACKING_SIDE: u32 = 8192;

/// The `CGBitmapInfo` of window pixels: premultiplied alpha first, 32-bit
/// little-endian, which is Wayland's ARGB8888.
pub const BITMAP_INFO_ARGB8888: u32 = 0x2002;

/// The fixed logical desktop mode for a WindowServer session. Output scaling
/// and letterboxing are compositor details and do not change this mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayConfig {
    /// Width in desktop points.
    pub width: u32,
    /// Height in desktop points.
    pub height: u32,
    /// Refresh rate in hertz.
    pub refresh_hz: u32,
    /// Backing pixels per desktop point (1 or 2).
    pub scale: u32,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            refresh_hz: 0,
            scale: 1,
        }
    }
}

impl DisplayConfig {
    /// Positive backing pixels per desktop point, treating 0 as 1.
    #[inline]
    pub const fn scale_factor(self) -> u32 {
        if self.scale == 0 { 1 } else { self.scale }
    }

    /// WindowServer's backing contract. A layer's source density does not
    /// change the destination bitmap used by all drawing paths.
    pub fn window_scale(self, resolution: f64) -> PixelScale {
        let display = f64::from(self.scale_factor());
        PixelScale::new(if resolution.is_finite() {
            resolution.max(display)
        } else {
            display
        })
    }

    /// The mode's size in desktop points.
    #[inline]
    pub const fn size(self) -> DesktopSize {
        DesktopSize::new(self.width, self.height)
    }

    /// The mode's size in backing pixels.
    #[inline]
    pub const fn pixel_size(self) -> PixelSize {
        PixelSize::new(
            self.width.saturating_mul(self.scale_factor()),
            self.height.saturating_mul(self.scale_factor()),
        )
    }

    /// Backing pixels per point as a typed scale.
    #[inline]
    pub fn scale(self) -> PixelScale {
        PixelScale::new(f64::from(self.scale_factor()))
    }
}

/// Pixel dimensions for a window or surface given its `logical` size in
/// points and backing `scale`. Returns an empty size for empty inputs and
/// treats a non-positive or non-finite scale as 1.
pub fn backing_size(logical: DesktopSize, scale: PixelScale) -> PixelSize {
    if logical.is_empty() {
        return PixelSize::default();
    }
    let scale = if scale.get().is_finite() && scale.get() > 0.0 {
        scale.get()
    } else {
        1.0
    };
    let axis = |points: u32| {
        ((f64::from(points) * scale).round() as u64).clamp(1, u64::from(MAX_BACKING_SIDE)) as u32
    };
    PixelSize::new(axis(logical.width), axis(logical.height))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_config_defaults_and_pixel_dimensions() {
        let default = DisplayConfig::default();
        assert_eq!(default.scale, 1);
        assert_eq!(default.scale_factor(), 1);
        assert_eq!(default.pixel_size(), PixelSize::new(0, 0));

        let zero_scale = DisplayConfig {
            width: 1280,
            height: 800,
            refresh_hz: 60,
            scale: 0,
        };
        assert_eq!(zero_scale.scale_factor(), 1);
        assert_eq!(zero_scale.pixel_size(), PixelSize::new(1280, 800));

        let retina = DisplayConfig {
            width: 1280,
            height: 800,
            refresh_hz: 60,
            scale: 2,
        };
        assert_eq!(retina.scale_factor(), 2);
        assert_eq!(retina.scale().get(), 2.0);
        assert_eq!(retina.size(), DesktopSize::new(1280, 800));
        assert_eq!(retina.pixel_size(), PixelSize::new(2560, 1600));
    }

    #[test]
    fn backing_size_scales_and_clamps() {
        assert_eq!(
            backing_size(DesktopSize::new(0, 100), PixelScale::new(2.0)),
            PixelSize::default()
        );
        assert_eq!(
            backing_size(DesktopSize::new(100, 0), PixelScale::new(2.0)),
            PixelSize::default()
        );
        assert_eq!(
            backing_size(DesktopSize::new(232, 321), PixelScale::new(1.0)),
            PixelSize::new(232, 321)
        );
        assert_eq!(
            backing_size(DesktopSize::new(232, 321), PixelScale::new(2.0)),
            PixelSize::new(464, 642)
        );
        assert_eq!(
            backing_size(DesktopSize::new(100, 101), PixelScale::new(1.5)),
            PixelSize::new(150, 152)
        );
        assert_eq!(
            backing_size(DesktopSize::new(5000, 100), PixelScale::new(2.0)),
            PixelSize::new(MAX_BACKING_SIDE, 200)
        );
        for bad in [0.0, -2.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                backing_size(DesktopSize::new(120, 80), PixelScale::new(bad)),
                PixelSize::new(120, 80)
            );
        }
    }
}
