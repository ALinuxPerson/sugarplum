//! Integer geometry in desktop coordinates, with the origin at the top left.

/// The unit of top-left desktop coordinates.
#[derive(Clone, Copy, Debug)]
pub enum Desktop {}

/// A point on the desktop.
pub type DesktopPoint = euclid::Point2D<i32, Desktop>;

/// A size in desktop pixels.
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
