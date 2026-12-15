//! The virtual display and its pixel format.

use crate::geometry::DesktopSize;
use crate::id::newtype;

/// Bytes in one window pixel.
pub const BYTES_PER_PIXEL: u32 = 4;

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
    pub fn window_scale(self, resolution: f64) -> f64 {
        let display = f64::from(self.scale_factor());
        if resolution.is_finite() {
            resolution.max(display)
        } else {
            display
        }
    }

    /// Backing pixel width for this mode.
    #[inline]
    pub const fn pixel_width(self) -> u32 {
        self.width.saturating_mul(self.scale_factor())
    }

    /// Backing pixel height for this mode.
    #[inline]
    pub const fn pixel_height(self) -> u32 {
        self.height.saturating_mul(self.scale_factor())
    }
}

/// Pixel dimensions for a window or surface given its logical `logical` size in
/// points and backing `resolution`. Returns an empty size for empty inputs.
pub fn backing_size(logical: DesktopSize, resolution: f64) -> DesktopSize {
    if logical.is_empty() {
        return DesktopSize::default();
    }
    let scale = if resolution.is_finite() && resolution > 0.0 {
        resolution
    } else {
        1.0
    };
    let axis = |points: u32| {
        ((f64::from(points) * scale).round() as u64).clamp(1, u64::from(MAX_BACKING_SIDE)) as u32
    };
    DesktopSize::new(axis(logical.width), axis(logical.height))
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
        assert_eq!((default.pixel_width(), default.pixel_height()), (0, 0));

        let zero_scale = DisplayConfig {
            width: 1280,
            height: 800,
            refresh_hz: 60,
            scale: 0,
        };
        assert_eq!(zero_scale.scale_factor(), 1);
        assert_eq!(
            (zero_scale.pixel_width(), zero_scale.pixel_height()),
            (1280, 800)
        );

        let retina = DisplayConfig {
            width: 1280,
            height: 800,
            refresh_hz: 60,
            scale: 2,
        };
        assert_eq!(retina.scale_factor(), 2);
        assert_eq!((retina.pixel_width(), retina.pixel_height()), (2560, 1600));
    }

    #[test]
    fn backing_size_scales_and_clamps() {
        assert_eq!(
            backing_size(DesktopSize::new(0, 100), 2.0),
            DesktopSize::default()
        );
        assert_eq!(
            backing_size(DesktopSize::new(100, 0), 2.0),
            DesktopSize::default()
        );
        assert_eq!(
            backing_size(DesktopSize::new(232, 321), 1.0),
            DesktopSize::new(232, 321)
        );
        assert_eq!(
            backing_size(DesktopSize::new(232, 321), 2.0),
            DesktopSize::new(464, 642)
        );
        assert_eq!(
            backing_size(DesktopSize::new(100, 101), 1.5),
            DesktopSize::new(150, 152)
        );
        assert_eq!(
            backing_size(DesktopSize::new(5000, 100), 2.0),
            DesktopSize::new(MAX_BACKING_SIDE, 200)
        );
        for bad in [0.0, -2.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                backing_size(DesktopSize::new(120, 80), bad),
                DesktopSize::new(120, 80)
            );
        }
    }
}
