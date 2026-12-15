//! Integer geometry with the origin at the top left, in two units the type
//! system keeps apart: desktop points and backing pixels.

/// The unit of top-left desktop coordinates: logical points. A window's
/// geometry, stacking and input are all in points.
#[derive(Clone, Copy, Debug)]
pub enum Desktop {}

/// The unit of backing pixels: the dots in a window bitmap or on the output.
/// Convert from points with a [`PixelScale`].
#[derive(Clone, Copy, Debug)]
pub enum Pixel {}

/// Backing pixels per desktop point.
pub type PixelScale = euclid::Scale<f64, Desktop, Pixel>;

/// A size in backing pixels.
pub type PixelSize = euclid::Size2D<u32, Pixel>;

/// A point on the desktop.
pub type DesktopPoint = euclid::Point2D<i32, Desktop>;

/// A size in desktop points.
pub type DesktopSize = euclid::Size2D<u32, Desktop>;

/// A fractional movement across the desktop, in points.
pub type DesktopVector = euclid::Vector2D<f64, Desktop>;

/// A rectangle on the desktop. The origin may be off screen, so it is signed
/// while the size is not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DesktopRect {
    /// The top left corner.
    pub origin: DesktopPoint,
    /// The extent to the right and down.
    pub size: DesktopSize,
}

impl DesktopRect {
    /// A rectangle from its top left corner and extent.
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            origin: DesktopPoint::new(x, y),
            size: DesktopSize::new(width, height),
        }
    }
}

/// An offset in desktop points, wide enough for arithmetic that goes off screen.
pub type DesktopOffset = euclid::Vector2D<i64, Desktop>;

/// An offset in backing pixels.
pub type PixelOffset = euclid::Vector2D<i64, Pixel>;

/// A box in desktop points whose corners may be off screen.
pub type DesktopBox = euclid::Box2D<i64, Desktop>;

/// The integer mapping between a window's extent in points and the extent of
/// its backing in pixels. The two sizes need not have a whole ratio, so the
/// conversions round explicitly.
#[derive(Clone, Copy, Debug)]
pub struct PixelMap {
    points: DesktopSize,
    pixels: PixelSize,
}

impl PixelMap {
    /// The mapping from `points` onto `pixels`, or `None` if either is empty.
    pub fn new(points: DesktopSize, pixels: PixelSize) -> Option<Self> {
        (!points.is_empty() && !pixels.is_empty()).then_some(Self { points, pixels })
    }

    /// The backing's size in pixels.
    pub const fn pixels(self) -> PixelSize {
        self.pixels
    }

    /// The pixel offset containing a point offset, rounding down.
    pub fn to_pixels_floor(self, offset: DesktopOffset) -> PixelOffset {
        PixelOffset::new(
            offset.x * i64::from(self.pixels.width) / i64::from(self.points.width),
            offset.y * i64::from(self.pixels.height) / i64::from(self.points.height),
        )
    }

    /// The point offset of a pixel offset, rounding down.
    pub fn to_points_floor(self, offset: PixelOffset) -> DesktopOffset {
        DesktopOffset::new(
            offset.x * i64::from(self.points.width) / i64::from(self.pixels.width),
            offset.y * i64::from(self.points.height) / i64::from(self.pixels.height),
        )
    }

    /// The point offset of a pixel offset, rounding up.
    pub fn to_points_ceil(self, offset: PixelOffset) -> DesktopOffset {
        let pixels = (i64::from(self.pixels.width), i64::from(self.pixels.height));
        DesktopOffset::new(
            (offset.x * i64::from(self.points.width) + pixels.0 - 1) / pixels.0,
            (offset.y * i64::from(self.points.height) + pixels.1 - 1) / pixels.1,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_map_rounds_between_units() {
        assert!(PixelMap::new(DesktopSize::new(0, 4), PixelSize::new(8, 8)).is_none());
        assert!(PixelMap::new(DesktopSize::new(4, 4), PixelSize::new(8, 0)).is_none());
        let map = PixelMap::new(DesktopSize::new(10, 10), PixelSize::new(15, 15)).unwrap();
        assert_eq!(
            map.to_pixels_floor(DesktopOffset::new(3, 0)),
            PixelOffset::new(4, 0)
        );
        assert_eq!(
            map.to_points_floor(PixelOffset::new(5, 14)),
            DesktopOffset::new(3, 9)
        );
        assert_eq!(
            map.to_points_ceil(PixelOffset::new(5, 14)),
            DesktopOffset::new(4, 10)
        );
    }
}
