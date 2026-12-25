//! The replies to the connection-level requests.

mod base;
mod impls;

use sugarplum_models::{SymbolicHotKey, WindowId};

use super::requests::{GetSymbolicHotKeyValue, RegisterCursorImages};
use super::{CursorSeed, HotKeyRepresentation, KeyEquivalent};
use crate::macros::reply;

pub use base::*;

/// The reply to [`GetSymbolicHotKeyRepresentation`](super::GetSymbolicHotKeyRepresentation), 88 bytes: a status of 0 and a 52-byte structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyRepresentationReply {
    /// The hot key asked about.
    pub hot_key: SymbolicHotKey,
    /// Its representation.
    pub representation: HotKeyRepresentation,
}

reply! {
    /// The reply to [`GetSymbolicHotKeyValue`](super::GetSymbolicHotKeyValue), 48 bytes: a status of 0 and the key.
    GetSymbolicHotKeyValueReply for GetSymbolicHotKeyValue, 48 bytes
    status body {
        /// The key.
        key: KeyEquivalent,
    }
}

/// The reply to [`GetCursorScale`](super::GetCursorScale), 40 bytes: a status of 0 and the scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetCursorScaleReply {
    /// The size of the cursor, where 1 is normal: 1 in the sample.
    pub scale: f32,
}

reply! {
    /// The reply to [`RegisterCursorImages`](super::RegisterCursorImages), 40 bytes: a status of 0 and the seed.
    RegisterCursorImagesReply for RegisterCursorImages, 40 bytes
    status body {
        /// The seed of the session's cursor, now that it is this one: 14, 16 and 18 in the samples. The stub writes none for
        /// a cursor that is not made current.
        seed: CursorSeed,
    }
}

/// What [`GetSymbolicHotKeyValuesAndStates`](super::GetSymbolicHotKeyValuesAndStates) answers for one hot key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKeyState {
    /// The key it is pressed with.
    pub key: KeyEquivalent,
    /// Whether it is enabled.
    pub enabled: bool,
}

/// The reply to [`GetSymbolicHotKeyValuesAndStates`](super::GetSymbolicHotKeyValuesAndStates): a status of 0 and four counted arrays, the characters, the key codes,
/// the modifiers and the states (52 bytes and 16 for each hot key).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyValuesAndStatesReply {
    /// The hot keys asked about, in the order of the request.
    pub hot_keys: Vec<HotKeyState>,
}

/// The reply to [`GetWindowListWithTags`](super::GetWindowListWithTags): a status that is always 0, the number of windows, their ids inline and the number
/// again (44 bytes and 4 for each window).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetWindowListWithTagsReply {
    /// The windows, front to back: at most [`MAX_LISTED_WINDOWS`].
    pub windows: Vec<WindowId>,
}
