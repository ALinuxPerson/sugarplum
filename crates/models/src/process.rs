//! A process as Carbon and SkyLight name it.

use derive_more::{Debug, Display};
use serde::{Deserialize, Serialize};

/// A `ProcessSerialNumber`: the pair of words Carbon and SkyLight use to name an application, which the client
/// sends in `CreateApplication` before it uses the number in other calls.
#[derive(
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Debug,
    Display,
    Serialize,
    Deserialize,
)]
#[debug("{high:#x}:{low:#x}")]
#[display("{high:#x}:{low:#x}")]
pub struct ProcessSerialNumber {
    /// `highLongOfPSN`.
    pub high: u32,
    /// `lowLongOfPSN`.
    pub low: u32,
}

impl ProcessSerialNumber {
    /// `kCurrentProcess`: the number a process uses for itself without having asked for its own.
    pub const CURRENT_PROCESS: Self = Self { high: 0, low: 2 };
}
