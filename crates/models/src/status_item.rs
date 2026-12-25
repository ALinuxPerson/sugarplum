//! What an app tells WindowServer about a status item: a window at the right end of the menu bar.

use euclid::Length;

use crate::Desktop;
use crate::id::newtype;

newtype! {
    /// How far right a status item goes: an item with a higher priority is to the right of one with a lower priority.
    StatusItemPriority(i32)
}

impl StatusItemPriority {
    /// What AppKit gives an ordinary item. Control Center and the clock have priorities just below `i32::MAX`.
    pub const ORDINARY: Self = Self(1000);
}

newtype! {
    /// An `SLSAppearanceTheme`.
    AppearanceTheme(u32)
}

impl AppearanceTheme {
    /// The light appearance.
    pub const LIGHT: Self = Self(0);
}

bitflags::bitflags! {
    /// How a status item behaves. The names are ours, and the meanings are read from the server's binary. Bits `0x1` and
    /// `0x10`, which every recorded item has too, are not understood.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct StatusItemFlags: u32 {
        /// Its connection is not told when the item is shown or hidden.
        const UNREPORTED = 0x2;
        /// An item with a preferred position goes where one of [`StatusItemPriority::ORDINARY`] does, whatever its own
        /// priority is.
        const POSITION_BEFORE_PRIORITY = 0x40;
    }
}

/// How a status item asks to be placed in the bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusItemRegistration {
    /// Its priority, which an item keeps as long as it is registered.
    pub priority: StatusItemPriority,
    /// How it behaves.
    pub flags: StatusItemFlags,
    /// After how many of the items that have an index themselves it is inserted, or `None` to insert it after every item.
    pub index: Option<u32>,
    /// How far from the right end of the bar it wants to be.
    pub preferred_position: Option<Length<f32, Desktop>>,
    /// The appearance it was drawn for.
    pub appearance: AppearanceTheme,
}

/// An ordinary item that states nothing about its place.
impl Default for StatusItemRegistration {
    fn default() -> Self {
        Self {
            priority: StatusItemPriority::ORDINARY,
            flags: StatusItemFlags::empty(),
            index: None,
            preferred_position: None,
            appearance: AppearanceTheme::LIGHT,
        }
    }
}
