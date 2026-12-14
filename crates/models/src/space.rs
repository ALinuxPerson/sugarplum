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
    /// A fullscreen app's Space.
    Fullscreen = 4,
}

newtype! {
    /// A Space's absolute level. Not a window level.
    SpaceLevel(i32)
}
newtype! {
    /// The bits that select which Spaces a query reports.
    SpaceMask(u32)
}
