//! Spaces values.

use num_enum::{IntoPrimitive, TryFromPrimitive};
use serde::{Deserialize, Serialize};

use crate::id::newtype;

/// A `CGSSpaceType`.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive, TryFromPrimitive, Serialize, Deserialize,
)]
#[repr(i32)]
#[serde(into = "i32", try_from = "i32")]
pub enum SpaceType {
    /// An ordinary desktop Space.
    User = 0,
    /// A Space the system owns, such as the Dock's.
    System = 2,
    /// A Space of a connection, which goes with it: the Dock's, Mission Control's, the app switcher's and Notification
    /// Center's are such.
    Connection = 3,
    /// A fullscreen app's Space.
    Fullscreen = 4,
}

newtype! {
    /// A Space's absolute level. Not a window level.
    SpaceLevel(i32)
}

bitflags::bitflags! {
    /// Which Spaces a query reports, a `CGSSpaceMask`. A client's other bits, such as 16 and 19, are kept as sent.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(from = "u32", into = "u32")]
    pub struct SpaceMask: u32 {
        /// The current Space. The name is that of the reconstructed `CGSSpaceMask`. Apple's server only wants this bit or the
        /// next to select anything.
        const CURRENT = 1 << 0;
        /// The Spaces that are not current. The name is from the same place.
        const OTHERS = 1 << 1;
        /// The Spaces a display can switch to.
        const USER = 1 << 2;
        /// The Spaces that belong to a connection.
        const CONNECTION = 1 << 3;
        /// Every Space.
        const ALL = Self::CURRENT.bits() | Self::OTHERS.bits() | Self::USER.bits() | Self::CONNECTION.bits();
    }
}

impl SpaceMask {
    /// Whether the mask selects Spaces that belong to a connection.
    #[must_use]
    pub const fn selects_connection_spaces(self) -> bool {
        self.contains(Self::CONNECTION)
    }

    /// Whether the mask selects the other Spaces: always, except when it asks for those of a connection alone. Apple's
    /// server selects no Space at all for a mask that names neither group.
    #[must_use]
    pub const fn selects_other_spaces(self) -> bool {
        self.contains(Self::USER) || !self.selects_connection_spaces()
    }
}

impl From<u32> for SpaceMask {
    fn from(bits: u32) -> Self {
        Self::from_bits_retain(bits)
    }
}

impl From<SpaceMask> for u32 {
    fn from(mask: SpaceMask) -> Self {
        mask.bits()
    }
}
