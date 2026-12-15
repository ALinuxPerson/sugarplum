//! Window placement and properties.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

/// A `CGWindowLevel`, with standard levels resolved for Big Sur (20G1443).
#[derive(
    Clone,
    Copy,
    num_enum::FromPrimitive,
    num_enum::IntoPrimitive,
    serde::Serialize,
    serde::Deserialize,
)]
#[repr(i32)]
#[serde(from = "i32", into = "i32")]
pub enum WindowLevel {
    /// The base of the window level range.
    Base = i32::MIN,
    /// The minimum level available to apps.
    Minimum = i32::MIN + 5,
    /// The desktop background.
    Desktop = i32::MIN + 25,
    /// Icons on the desktop.
    DesktopIcon = i32::MIN + 45,
    /// The menu backstop.
    BackstopMenu = -20,
    /// Ordinary application windows.
    Normal = 0,
    /// Floating windows and torn-off menus share this level.
    Floating = 3,
    /// Modal panels.
    ModalPanel = 8,
    /// Utility windows.
    Utility = 19,
    /// The Dock.
    Dock = 20,
    /// The menu bar.
    MainMenu = 24,
    /// Status items.
    Status = 25,
    /// Pop-up menus.
    PopUpMenu = 101,
    /// Overlays.
    Overlay = 102,
    /// Help windows.
    Help = 200,
    /// Drag feedback.
    Dragging = 500,
    /// Screen savers.
    ScreenSaver = 1000,
    /// High-priority assistive technology windows.
    AssistiveTechHigh = 1500,
    /// The cursor.
    Cursor = i32::MAX - 17,
    /// The maximum level available to apps.
    Maximum = i32::MAX - 16,
    /// An unlisted level, including application-defined values.
    #[num_enum(catch_all)]
    Other(i32),
}

#[expect(
    clippy::derivable_impls,
    reason = "num_enum treats #[default] as an alternative to #[num_enum(catch_all)]"
)]
impl Default for WindowLevel {
    fn default() -> Self {
        Self::Normal
    }
}

impl PartialEq for WindowLevel {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for WindowLevel {}

impl PartialOrd for WindowLevel {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for WindowLevel {
    fn cmp(&self, other: &Self) -> Ordering {
        i32::from(*self).cmp(&i32::from(*other))
    }
}

impl Hash for WindowLevel {
    fn hash<H: Hasher>(&self, state: &mut H) {
        i32::from(*self).hash(state);
    }
}

impl fmt::Debug for WindowLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for WindowLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&i32::from(*self), f)
    }
}

/// The `place` argument of `SLSOrderWindow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderPlace {
    /// Order the window out (`kCGSOrderOut`).
    Out,
    /// Above the relative window, or on top without one (`kCGSOrderAbove`).
    Above,
    /// Below the relative window, or at the bottom without one
    /// (`kCGSOrderBelow`).
    Below,
    /// On top, ignoring any relative window (`kCGSOrderIn`).
    Front,
}

impl From<i32> for OrderPlace {
    /// Unnamed values count by their sign.
    fn from(value: i32) -> Self {
        match value {
            0 => Self::Out,
            2 => Self::Front,
            1.. => Self::Above,
            ..0 => Self::Below,
        }
    }
}

impl From<OrderPlace> for i32 {
    fn from(place: OrderPlace) -> Self {
        match place {
            OrderPlace::Out => 0,
            OrderPlace::Above => 1,
            OrderPlace::Below => -1,
            OrderPlace::Front => 2,
        }
    }
}

/// The `place` argument of `SLSOrderSurface`.
#[derive(
    Clone, Copy, Debug, Eq, PartialEq, num_enum::IntoPrimitive, num_enum::TryFromPrimitive,
)]
#[repr(i32)]
pub enum SurfacePlace {
    /// Below the relative surface, or at the bottom.
    Below = -1,
    /// Ordered out.
    Out = 0,
    /// Above the relative surface, or at the top.
    Above = 1,
}

/// A `CGSBackingType`: how a window's pixels are buffered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackingType {
    /// `kCGSBackingRetained`, which callers also pass to mean the default.
    Retained,
    /// `kCGSBackingBuffered`.
    Buffered,
    /// A backing code carried unchanged between the caller and WindowServer.
    Other(i32),
}

impl From<i32> for BackingType {
    fn from(code: i32) -> Self {
        match code {
            0 => Self::Retained,
            2 => Self::Buffered,
            code => Self::Other(code),
        }
    }
}

impl From<BackingType> for i32 {
    fn from(backing: BackingType) -> Self {
        match backing {
            BackingType::Retained => 0,
            BackingType::Buffered => 2,
            BackingType::Other(code) => code,
        }
    }
}

/// A window's 128 tag bits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, derive_more::From, derive_more::Into)]
pub struct WindowTags(pub [u8; 16]);

impl WindowTags {
    /// Tags from the leading bytes of a caller's buffer. The rest are unset.
    pub fn from_prefix(bytes: &[u8]) -> Self {
        let mut tags = [0; 16];
        let length = bytes.len().min(tags.len());
        tags[..length].copy_from_slice(&bytes[..length]);
        Self(tags)
    }

    /// Set every bit of `mask`.
    pub fn insert(&mut self, mask: Self) {
        for (tag, mask) in self.0.iter_mut().zip(mask.0) {
            *tag |= mask;
        }
    }

    /// Clear every bit of `mask`.
    pub fn remove(&mut self, mask: Self) {
        for (tag, mask) in self.0.iter_mut().zip(mask.0) {
            *tag &= !mask;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_levels_use_numeric_values_for_order_and_equality() {
        assert_eq!(i32::from(WindowLevel::Dock), 20);
        assert!(matches!(WindowLevel::from(20), WindowLevel::Dock));
        assert!(matches!(WindowLevel::from(21), WindowLevel::Other(21)));
        assert!(WindowLevel::Other(-1) < WindowLevel::Normal);
        assert!(WindowLevel::Other(19) < WindowLevel::Dock);
        assert_eq!(WindowLevel::Other(20), WindowLevel::Dock);
        assert!(WindowLevel::Other(21) > WindowLevel::Dock);
    }

    #[test]
    fn places_keep_their_values() {
        for value in [-1, 0, 1, 2] {
            assert_eq!(i32::from(OrderPlace::from(value)), value);
        }
        assert_eq!(OrderPlace::from(7), OrderPlace::Above);
        assert_eq!(OrderPlace::from(-7), OrderPlace::Below);
    }

    #[test]
    fn tags_set_and_clear_bits() {
        let mut tags = WindowTags::from_prefix(&[0b0110, 1]);
        tags.insert(WindowTags::from_prefix(&[0b0001]));
        tags.remove(WindowTags::from_prefix(&[0b0010]));
        assert_eq!(tags, WindowTags::from_prefix(&[0b0101, 1]));
    }
}
