//! The virtual display and its pixel format.

use serde::{Deserialize, Serialize};

use crate::geometry::{DesktopSize, PixelScale, PixelSize, Stride};
use crate::id::newtype;

/// Bytes in one window pixel.
pub const BYTES_PER_PIXEL: u32 = 4;

/// The largest row alignment, in bytes, a frame may be padded to: a bound chosen above the largest padding in the existing
/// tests (a 20 pixel row padded to 96 bytes), not a measured CoreGraphics value. A stride may be the row's bytes rounded up
/// to it, and no more.
pub const ROW_ALIGNMENT: u32 = 64;

/// The largest stride a frame of `width` pixels may declare: its row of pixels rounded up to [`ROW_ALIGNMENT`].
#[must_use]
pub const fn max_stride(width: u32) -> Stride {
    Stride(
        width
            .saturating_mul(BYTES_PER_PIXEL)
            .saturating_add(ROW_ALIGNMENT - 1)
            / ROW_ALIGNMENT
            * ROW_ALIGNMENT,
    )
}

/// Maximum pixel width or height of one window backing buffer.
pub const MAX_BACKING_SIDE: u32 = 8192;

/// The `CGBitmapInfo` of window pixels: premultiplied alpha first, 32-bit
/// little-endian, which is Wayland's ARGB8888.
pub const BITMAP_INFO_ARGB8888: u32 = 0x2002;

newtype! {
    /// A display's refresh rate, in hertz.
    RefreshRate(u32)
}

/// The whole number of backing pixels per desktop point a display has (1 or 2), never 0. The only place it becomes a
/// [`PixelScale`] is [`DisplayScale::pixel_scale`].
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    derive_more::Into,
    Serialize,
    Deserialize,
)]
#[serde(from = "u32", into = "u32")]
pub struct DisplayScale(u32);

impl From<u32> for DisplayScale {
    fn from(factor: u32) -> Self {
        Self::new(factor)
    }
}

impl Default for DisplayScale {
    fn default() -> Self {
        Self(1)
    }
}

impl DisplayScale {
    /// The scale of `factor` pixels per point; 0 is treated as 1.
    #[must_use]
    pub const fn new(factor: u32) -> Self {
        Self(if factor == 0 { 1 } else { factor })
    }

    /// The whole number of pixels per point, at least 1.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// The same scale as the fractional factor window backings use.
    #[must_use]
    pub fn pixel_scale(self) -> PixelScale {
        PixelScale::new(f64::from(self.0))
    }
}

/// The fixed logical desktop mode for a WindowServer session. Output scaling
/// and letterboxing are compositor details and do not change this mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayConfig {
    /// The size in desktop points.
    pub size: DesktopSize,
    /// The refresh rate.
    pub refresh: RefreshRate,
    /// Backing pixels per desktop point.
    pub scale: DisplayScale,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            size: DesktopSize::new(0, 0),
            refresh: RefreshRate(0),
            scale: DisplayScale::default(),
        }
    }
}

impl DisplayConfig {
    /// Positive whole backing pixels per desktop point.
    #[inline]
    pub const fn scale_factor(self) -> u32 {
        self.scale.get()
    }

    /// WindowServer's backing contract. A layer's source density does not
    /// change the destination bitmap used by all drawing paths.
    pub fn window_scale(self, resolution: PixelScale) -> PixelScale {
        let display = self.scale().get();
        PixelScale::new(if resolution.get().is_finite() {
            resolution.get().max(display)
        } else {
            display
        })
    }

    /// The mode's size in backing pixels.
    #[inline]
    pub const fn pixel_size(self) -> PixelSize {
        PixelSize::new(
            self.size.width.saturating_mul(self.scale_factor()),
            self.size.height.saturating_mul(self.scale_factor()),
        )
    }

    /// Backing pixels per point as a typed scale.
    #[inline]
    pub fn scale(self) -> PixelScale {
        self.scale.pixel_scale()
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
        assert_eq!(default.scale, DisplayScale::new(1));
        assert_eq!(default.scale_factor(), 1);
        assert_eq!(default.pixel_size(), PixelSize::new(0, 0));

        let zero_scale = DisplayConfig {
            size: DesktopSize::new(1280, 800),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(0),
        };
        assert_eq!(zero_scale.scale_factor(), 1);
        assert_eq!(zero_scale.pixel_size(), PixelSize::new(1280, 800));

        let retina = DisplayConfig {
            size: DesktopSize::new(1280, 800),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(2),
        };
        assert_eq!(retina.scale_factor(), 2);
        assert_eq!(retina.scale().get(), 2.0);
        assert_eq!(retina.size, DesktopSize::new(1280, 800));
        assert_eq!(retina.pixel_size(), PixelSize::new(2560, 1600));
        // A window's backing is at least the display's scale, whatever its own resolution says.
        assert_eq!(retina.window_scale(PixelScale::new(1.0)).get(), 2.0);
        assert_eq!(retina.window_scale(PixelScale::new(3.0)).get(), 3.0);
        assert_eq!(retina.window_scale(PixelScale::new(f64::NAN)).get(), 2.0);
    }

    #[test]
    fn a_stride_is_the_row_in_bytes_and_at_most_the_row_padded_to_the_alignment() {
        assert_eq!(Stride::packed(100), Stride(400));
        assert_eq!(Stride::packed(100).bytes(), 400);
        assert_eq!(Stride::packed(u32::MAX), Stride(u32::MAX));
        // 100 pixels are 400 bytes, which rounds up to 448 (7 x 64); an exact multiple stays.
        assert_eq!(max_stride(100), Stride(448));
        assert_eq!(max_stride(16), Stride(64));
        assert_eq!(max_stride(0), Stride(0));
        assert_eq!(max_stride(u32::MAX).0 % ROW_ALIGNMENT, 0);
    }

    #[test]
    fn a_display_scale_is_never_zero_and_becomes_a_pixel_scale_in_one_place() {
        assert_eq!(DisplayScale::new(0), DisplayScale::new(1));
        assert_eq!(DisplayScale::default().get(), 1);
        assert_eq!(DisplayScale::new(2).pixel_scale().get(), 2.0);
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
