//! What the library decides about a frame, apart from drawing it: the buffer's size, and whether to send it again.

use std::time::{Duration, Instant};

use euclid::Size2D;
use sugarplum_ipc::ClientMessage;
use sugarplum_models::display::backing_size;
use sugarplum_models::{
    BufferGeneration, Desktop, DesktopSize, DisplayConfig, FrameNumber, PixelScale, PixelSize,
    Stride, WindowId,
};

/// How long a frame the compositor has not acknowledged waits before it is sent again.
pub const RESEND_AFTER: Duration = Duration::from_millis(250);

/// The buffer of a window: its scale, the window's size in points and the size in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// The backing scale: `display.window_scale(contentsScale)`, the compositor's own rule for a window's backing.
    pub scale: PixelScale,
    /// The root layer's bounds in whole points.
    pub logical: DesktopSize,
    /// The buffer's size: `backing_size(logical, scale)`, the compositor's own helper.
    pub pixels: PixelSize,
}

/// A layer's size in fractional points as the whole points of a window: each side rounded to the nearest point, and a side
/// that is negative or not a number is 0.
#[must_use]
pub fn whole_points(size: Size2D<f64, Desktop>) -> DesktopSize {
    let side = |points: f64| -> u32 {
        let rounded = points.round();
        if rounded.is_nan() || rounded <= 0.0 {
            0
        } else if rounded >= f64::from(u32::MAX) {
            u32::MAX
        } else {
            // In range and whole: the conversion is exact.
            rounded as u32
        }
    };
    DesktopSize::new(side(size.width), side(size.height))
}

/// The buffer for a layer of `size` points and `contents_scale`, once the display is known: nothing before, and nothing for a
/// layer smaller than a point.
#[must_use]
pub fn plan(
    display: Option<DisplayConfig>,
    size: Size2D<f64, Desktop>,
    contents_scale: PixelScale,
) -> Option<Plan> {
    let display = display?;
    if size.width < 1.0 || size.height < 1.0 {
        return None;
    }
    let scale = display.window_scale(contents_scale);
    let logical = whole_points(size);
    Some(Plan {
        scale,
        logical,
        pixels: backing_size(logical, scale),
    })
}

/// A frame of a window, as sent in a `Flush`.
#[derive(Clone, Copy, Debug)]
pub struct Sent {
    /// The window.
    pub wid: WindowId,
    /// The frame's pixel size.
    pub size: PixelSize,
    /// Bytes per row.
    pub stride: Stride,
    /// The buffer generation.
    pub generation: BufferGeneration,
    /// The frame counter.
    pub frame: FrameNumber,
    /// When it was sent.
    pub at: Instant,
}

impl Sent {
    /// The `Flush` for this frame.
    #[must_use]
    pub const fn message(&self) -> ClientMessage {
        ClientMessage::Flush {
            wid: self.wid,
            size: self.size,
            stride: self.stride,
            generation: self.generation,
            frame: self.frame,
        }
    }

    /// Whether the frame should be sent again at `now`: the compositor has not taken it (or a later one of the same
    /// buffer), which `acknowledged` says, and [`RESEND_AFTER`] has passed since it was last sent.
    #[must_use]
    pub fn due(&self, acknowledged: bool, now: Instant) -> bool {
        !acknowledged && now.duration_since(self.at) >= RESEND_AFTER
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::{DisplayScale, RefreshRate};

    #[test]
    fn fractional_points_round_to_whole_points() {
        let whole = |width: f64, height: f64| whole_points(Size2D::new(width, height));
        assert_eq!(whole(232.0, 321.0), DesktopSize::new(232, 321));
        assert_eq!(whole(231.5, 320.49), DesktopSize::new(232, 320));
        assert_eq!(whole(-3.0, f64::NAN), DesktopSize::new(0, 0));
        assert_eq!(whole(1e20, 0.4), DesktopSize::new(u32::MAX, 0));
    }

    #[test]
    fn a_plan_uses_the_displays_scale_rule_and_the_backing_size_helper() {
        let display = DisplayConfig {
            size: DesktopSize::new(1280, 800),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(2),
        };
        let layer = Size2D::new(232.0, 321.0);
        let planned = plan(Some(display), layer, PixelScale::new(1.0)).unwrap();
        assert_eq!(planned.scale, display.window_scale(PixelScale::new(1.0)));
        assert_eq!(
            planned.pixels,
            backing_size(DesktopSize::new(232, 321), planned.scale)
        );
        assert_eq!(planned.pixels, PixelSize::new(464, 642));
        assert_eq!(plan(None, layer, PixelScale::new(1.0)), None);
        assert_eq!(
            plan(Some(display), Size2D::new(0.5, 321.0), PixelScale::new(1.0)),
            None
        );
    }
}
