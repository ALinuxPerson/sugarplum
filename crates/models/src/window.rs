//! Window placement and properties.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

/// A `CGWindowLevel`, with standard levels resolved for Big Sur (20G1443).
#[derive(Clone, Copy, num_enum::FromPrimitive, num_enum::IntoPrimitive)]
#[repr(i32)]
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

/// What a window is to a display (`SLSManagedDisplaySetRoleWindow`). A display has at most one window of a role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, num_enum::FromPrimitive, num_enum::IntoPrimitive)]
#[repr(u64)]
pub enum WindowRole {
    /// The window with the desktop's icons, which Finder names. Apple's server knows no other role.
    Desktop = 1,
    /// Any other number, as sent.
    #[num_enum(catch_all)]
    Other(u64),
}

/// What a structural region of a window is for (`SLSAddStructuralRegionOfType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, num_enum::FromPrimitive, num_enum::IntoPrimitive)]
#[repr(u32)]
pub enum StructuralRegionType {
    /// A plain structural region. No recording has one.
    Structural = 0,
    /// A tracking region, as in every recorded request.
    Tracking = 1,
    /// Any other number, as sent. Apple's server refuses it.
    #[num_enum(catch_all)]
    Other(u32),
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

/// An order mode Big Sur refuses (`kCGErrorIllegalArgument`, 1001), such as 3 or -2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidOrderMode(pub i32);

impl fmt::Display for InvalidOrderMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid window order mode {}", self.0)
    }
}

impl std::error::Error for InvalidOrderMode {}

impl TryFrom<i32> for OrderPlace {
    type Error = InvalidOrderMode;

    /// The modes Big Sur 20G1443 accepts: -1 (below), 0 (out), 1 (above) and 2 (front). Anything else
    /// is refused and changes nothing.
    fn try_from(value: i32) -> Result<Self, InvalidOrderMode> {
        match value {
            0 => Ok(Self::Out),
            1 => Ok(Self::Above),
            2 => Ok(Self::Front),
            -1 => Ok(Self::Below),
            _ => Err(InvalidOrderMode(value)),
        }
    }
}

/// How a window attached to a parent with `SLSAddWindowToWindowOrderingGroup` sits against it: the
/// `ordering` argument. 1 is above and -1 below; the meaning of other values is not known, and they
/// count as above.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupOrdering {
    /// Directly above the parent.
    #[default]
    Above,
    /// Directly below the parent.
    Below,
}

impl From<i32> for GroupOrdering {
    fn from(value: i32) -> Self {
        if value == -1 {
            Self::Below
        } else {
            Self::Above
        }
    }
}

impl From<GroupOrdering> for i32 {
    fn from(ordering: GroupOrdering) -> Self {
        match ordering {
            GroupOrdering::Above => 1,
            GroupOrdering::Below => -1,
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

/// The order mode a client sent: an [`OrderPlace`], or a number that is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderMode {
    /// A mode Big Sur accepts.
    Place(OrderPlace),
    /// Any other number, as sent.
    Other(i32),
}

impl From<i32> for OrderMode {
    fn from(mode: i32) -> Self {
        OrderPlace::try_from(mode).map_or(Self::Other(mode), Self::Place)
    }
}

impl From<OrderMode> for i32 {
    fn from(mode: OrderMode) -> Self {
        match mode {
            OrderMode::Place(place) => place.into(),
            OrderMode::Other(mode) => mode,
        }
    }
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

bitflags::bitflags! {
    /// The `options` argument of `_SLPSSetFrontProcessWithOptions`, which a front-process request
    /// carries to WindowServer. Bits not named here are kept as sent.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct FrontOptions: u32 {
        /// Bring every window of the app forward, not only the one the app orders itself. Big
        /// Sur's Dock sends it (`0x100`) for a tile click on a running app and for Command-Tab.
        /// The meaning is inferred from those two uses, not read from WindowServer.
        const ALL_WINDOWS = 0x100;
    }
}

/// A window's 128 tag bits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, derive_more::From, derive_more::Into)]
pub struct WindowTags(pub [u8; 16]);

/// The tag that the server sets itself.
impl WindowTags {
    /// The window is attached to a parent in a movement group. Big Sur's server sets it and takes it away again.
    pub const MOVES_WITH_PARENT: Self = Self::bit(7);
}

/// The tags that decide whether a click on the window activates its app. The bits are those Big Sur 20G1443's `SLSSet...`
/// setters use; the semantics are from their names.
impl WindowTags {
    /// `SLSSetAvoidsActivation`.
    pub const AVOIDS_ACTIVATION: Self = Self::bit(15);
    /// `SLSSetPreventsActivation`, set on every `NSWindowStyleMaskNonactivatingPanel` panel.
    pub const PREVENTS_ACTIVATION: Self = Self::bit(16);
    /// `SLSSetDeferOrdering`.
    pub const DEFER_ORDERING: Self = Self::bit(19);
    /// `SLSSetDeferActivation`.
    pub const DEFER_ACTIVATION: Self = Self::bit(20);
    /// `SLSSetIgnoreAsFrontWindow`.
    pub const IGNORE_AS_FRONT_WINDOW: Self = Self::bit(21);
}

impl WindowTags {
    /// Only bit `n` set, counting from the least significant bit of the first byte. Bits past 127
    /// are not representable and give no tags.
    pub const fn bit(n: u8) -> Self {
        let mut tags = [0; 16];
        let byte = (n / 8) as usize;
        if byte < tags.len() {
            tags[byte] = 1 << (n % 8);
        }
        Self(tags)
    }

    /// Whether every bit of `mask` is set.
    pub fn contains(&self, mask: Self) -> bool {
        self.0
            .iter()
            .zip(mask.0)
            .all(|(tag, mask)| tag & mask == mask)
    }

    /// Whether any bit of `mask` is set.
    pub fn intersects(&self, mask: Self) -> bool {
        self.0.iter().zip(mask.0).any(|(tag, mask)| tag & mask != 0)
    }

    /// The tags as one 128-bit little-endian value.
    pub const fn as_u128(&self) -> u128 {
        u128::from_le_bytes(self.0)
    }

    /// The tags whose low 64 bits are `bits`. The rest are unset.
    pub const fn from_low_u64(bits: u64) -> Self {
        Self((bits as u128).to_le_bytes())
    }

    /// The low 64 bits, which is all that Big Sur's window messages carry. Tags 64 to 127 are
    /// dropped.
    pub const fn low_u64(&self) -> u64 {
        self.as_u128() as u64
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
    fn places_keep_their_values_and_other_modes_are_refused() {
        for value in [-1, 0, 1, 2] {
            assert_eq!(OrderPlace::try_from(value).map(i32::from), Ok(value));
        }
        for value in [3, -2, 7, i32::MIN, 256] {
            assert_eq!(OrderPlace::try_from(value), Err(InvalidOrderMode(value)));
            assert_eq!(OrderMode::from(value), OrderMode::Other(value));
            assert_eq!(i32::from(OrderMode::from(value)), value);
        }
    }

    #[test]
    fn group_orderings_are_above_unless_minus_one() {
        assert_eq!(GroupOrdering::from(1), GroupOrdering::Above);
        assert_eq!(GroupOrdering::from(-1), GroupOrdering::Below);
        assert_eq!(GroupOrdering::from(0), GroupOrdering::Above);
        assert_eq!(GroupOrdering::from(5), GroupOrdering::Above);
        assert_eq!(i32::from(GroupOrdering::Below), -1);
    }

    #[test]
    fn tags_set_and_clear_bits() {
        let mut tags = WindowTags::from_low_u64(0x0106);
        tags.insert(WindowTags::from_low_u64(1));
        tags.remove(WindowTags::from_low_u64(2));
        assert_eq!(tags, WindowTags::from_low_u64(0x0105));
    }

    #[test]
    fn single_bits_are_little_endian() {
        assert_eq!(WindowTags::bit(0), WindowTags::from_low_u64(1));
        assert_eq!(WindowTags::bit(16), WindowTags::from_low_u64(0x1_0000));
        assert_eq!(WindowTags::bit(21), WindowTags::from_low_u64(0x20_0000));
        assert_eq!(WindowTags::bit(127).0[15], 0x80);
        assert_eq!(WindowTags::bit(128), WindowTags::default());
        assert_eq!(WindowTags::bit(20).as_u128(), 1 << 20);
        for n in 128..=u8::MAX {
            assert_eq!(WindowTags::bit(n), WindowTags::default());
        }
    }

    #[test]
    fn the_activation_tags_are_the_bits_of_big_surs_setters() {
        for (tag, bits) in [
            (WindowTags::AVOIDS_ACTIVATION, 0x8000),
            (WindowTags::PREVENTS_ACTIVATION, 0x1_0000),
            (WindowTags::DEFER_ORDERING, 0x8_0000),
            (WindowTags::DEFER_ACTIVATION, 0x10_0000),
            (WindowTags::IGNORE_AS_FRONT_WINDOW, 0x20_0000),
        ] {
            assert_eq!(tag.as_u128(), bits);
        }
    }

    #[test]
    fn the_low_64_bits_convert_and_the_high_half_is_dropped() {
        assert_eq!(WindowTags::from_low_u64(1), WindowTags::bit(0));
        assert_eq!(WindowTags::from_low_u64(1 << 40), WindowTags::bit(40));
        let mut tags = WindowTags::bit(40);
        tags.insert(WindowTags::bit(64));
        tags.insert(WindowTags::bit(127));
        assert_eq!(tags.low_u64(), 1 << 40);
        assert_eq!(
            WindowTags::from_low_u64(tags.low_u64()),
            WindowTags::bit(40)
        );
    }

    #[test]
    fn contains_needs_every_bit() {
        let mut tags = WindowTags::bit(16);
        assert!(tags.contains(WindowTags::bit(16)));
        assert!(!tags.contains(WindowTags::bit(15)));
        tags.insert(WindowTags::bit(15));
        assert!(tags.contains(WindowTags::bit(15)));
        let both = WindowTags::from_low_u64(0x1_8100);
        assert!(!tags.contains(both));
        assert!(WindowTags::default().contains(WindowTags::default()));
    }

    #[test]
    fn intersects_needs_one_bit() {
        let tags = WindowTags::from_low_u64(0x100_0000_0003);
        assert!(tags.intersects(WindowTags::from_low_u64(0b0110)));
        assert!(tags.intersects(WindowTags::bit(40)));
        assert!(!tags.intersects(WindowTags::from_low_u64(0xff0c)));
        assert!(!tags.intersects(WindowTags::default()));
        assert!(!WindowTags::default().intersects(tags));
    }

    #[test]
    fn front_options_name_the_all_windows_bit() {
        assert!(FrontOptions::from_bits_retain(0x100).contains(FrontOptions::ALL_WINDOWS));
        assert!(FrontOptions::from_bits_retain(0x1ff).contains(FrontOptions::ALL_WINDOWS));
        assert!(!FrontOptions::empty().contains(FrontOptions::ALL_WINDOWS));
        assert_eq!(FrontOptions::from_bits_retain(0x1ff).bits(), 0x1ff);
    }
}
