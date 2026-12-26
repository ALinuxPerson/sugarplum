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

/// The unit of window-local coordinates: points with the origin at the window's top-left corner. `ShapeWindow`'s regions
/// and a window's structural regions are in this unit; add the window's origin ([`window_to_desktop`]) to get desktop
/// points.
#[derive(Clone, Copy, Debug)]
pub enum WindowLocal {}

/// The unit of a layer's own coordinates (`CALayer.bounds`): points with the origin of the layer's coordinate space. For a
/// window's root layer that space is the window's own, and a size in it is the window's size in desktop points (convert with
/// [`euclid::Size2D::cast_unit`] where that is meant).
#[derive(Clone, Copy, Debug)]
pub enum LayerLocal {}

/// A rectangle in a layer's own coordinates, in fractional points.
pub type LayerRect = euclid::Rect<f64, LayerLocal>;

/// A point in a window's own coordinates.
pub type WindowPoint = euclid::Point2D<i32, WindowLocal>;

/// A size in points, as a window-local extent.
pub type WindowSize = euclid::Size2D<u32, WindowLocal>;

/// A box in a window's own coordinates, which may extend past the window (a resize margin starts at -4).
pub type WindowBox = euclid::Box2D<i32, WindowLocal>;

/// A box in desktop points with 32-bit coordinates, the wire's width.
pub type DesktopBox32 = euclid::Box2D<i32, Desktop>;

/// The translation from a window's coordinates to the desktop's, for a window whose top-left corner is at `origin`.
#[must_use]
pub const fn window_to_desktop(
    origin: DesktopPoint,
) -> euclid::Translation2D<i32, WindowLocal, Desktop> {
    euclid::Translation2D::new(origin.x, origin.y)
}

/// Backing pixels per desktop point.
pub type PixelScale = euclid::Scale<f64, Desktop, Pixel>;

/// A size in backing pixels.
pub type PixelSize = euclid::Size2D<u32, Pixel>;

/// A length in desktop points.
pub type DesktopLength = euclid::Length<i32, Desktop>;

/// Bytes from the start of one row of a pixel buffer to the start of the next (`bytesPerRow`). At least the row's pixels,
/// and at most the row rounded up to [`crate::display::ROW_ALIGNMENT`]. Zero means "tightly packed" in a `Flush`.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    derive_more::Display,
    serde::Serialize,
    serde::Deserialize,
)]
#[display("{_0}")]
pub struct Stride(pub u32);

impl Stride {
    /// The stride of a row `width` pixels wide with nothing after it.
    #[must_use]
    pub const fn packed(width: u32) -> Self {
        Self(width.saturating_mul(crate::display::BYTES_PER_PIXEL))
    }

    /// The stride in bytes, to index a buffer with.
    #[must_use]
    pub const fn bytes(self) -> usize {
        self.0 as usize
    }
}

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
    /// The rectangle a box of desktop points covers. A box with its corners the wrong way round has no extent.
    #[must_use]
    pub fn from_box(on_desktop: DesktopBox32) -> Self {
        Self {
            origin: on_desktop.min,
            size: DesktopSize::new(
                on_desktop
                    .max
                    .x
                    .saturating_sub(on_desktop.min.x)
                    .max(0)
                    .unsigned_abs(),
                on_desktop
                    .max
                    .y
                    .saturating_sub(on_desktop.min.y)
                    .max(0)
                    .unsigned_abs(),
            ),
        }
    }

    /// The rectangle a window-local box covers on the desktop, for a window at `origin`. A box with its corners the wrong way
    /// round has no extent. `None` if a corner does not fit in desktop points (a request can carry any `i32` in a region and
    /// at an origin).
    #[must_use]
    pub fn from_window_box(local: WindowBox, origin: DesktopPoint) -> Option<Self> {
        let corner = |point: euclid::Point2D<i32, WindowLocal>| {
            Some(DesktopPoint::new(
                origin.x.checked_add(point.x)?,
                origin.y.checked_add(point.y)?,
            ))
        };
        Some(Self::from_box(DesktopBox32::new(
            corner(local.min)?,
            corner(local.max)?,
        )))
    }

    /// A rectangle from its top left corner and extent.
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            origin: DesktopPoint::new(x, y),
            size: DesktopSize::new(width, height),
        }
    }

    /// The same rectangle in fractional points.
    #[must_use]
    pub fn to_f64(self) -> euclid::Rect<f64, Desktop> {
        euclid::Rect::new(self.origin.to_f64(), self.size.to_f64())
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
    #[test]
    fn a_window_box_moves_to_the_desktop_with_the_windows_origin() {
        // A window at (840, 60) with the margin of an event shape (starts at -4) and its own rectangle.
        let origin = DesktopPoint::new(840, 60);
        let margin = WindowBox::new(euclid::point2(-4, -4), euclid::point2(236, 325));
        assert_eq!(
            DesktopRect::from_window_box(margin, origin),
            Some(DesktopRect::new(836, 56, 240, 329))
        );
        let own = WindowBox::new(euclid::point2(0, 0), euclid::point2(232, 321));
        assert_eq!(
            DesktopRect::from_window_box(own, origin),
            Some(DesktopRect::new(840, 60, 232, 321))
        );
        // The translation is typed: window points in, desktop points out.
        let corner: DesktopPoint =
            window_to_desktop(origin).transform_point(WindowPoint::new(7, 6));
        assert_eq!(corner, DesktopPoint::new(847, 66));
        // A box with its corners the wrong way round has no extent.
        let inverted = WindowBox::new(euclid::point2(10, 10), euclid::point2(0, 0));
        assert_eq!(
            DesktopRect::from_window_box(inverted, origin).map(|rect| rect.size),
            Some(DesktopSize::new(0, 0))
        );
        // A corner past the range of desktop points is refused, not wrapped or panicked on.
        let far = DesktopPoint::new(i32::MAX - 10, 0);
        let wide = WindowBox::new(euclid::point2(0, 0), euclid::point2(11, 5));
        assert_eq!(DesktopRect::from_window_box(wide, far), None);
        let edge = WindowBox::new(euclid::point2(0, 0), euclid::point2(10, 5));
        assert!(DesktopRect::from_window_box(edge, far).is_some());
        assert_eq!(
            DesktopRect::from_window_box(
                WindowBox::new(euclid::point2(-1, 0), euclid::point2(5, 5)),
                DesktopPoint::new(i32::MIN, 0)
            ),
            None
        );
    }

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
