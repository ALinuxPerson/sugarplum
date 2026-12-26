//! The replies to the connection-level requests.

mod base;
mod impls;

use sugarplum_models::{KeyFocusId, SymbolicHotKey, WindowId};
use sugarplum_skylight_protocol_base::reply;

use super::requests::{
    GetSymbolicHotKeyValue, RegisterCursorImages, ServiceForDisplayNumber, StealKeyFocusReturningID,
};
use super::{CursorSeed, HotKeyRepresentation, KeyEquivalent};

pub use base::*;

/// The reply to [`GetSymbolicHotKeyRepresentation`](super::GetSymbolicHotKeyRepresentation): what the hot key is
/// pressed with.
///
/// - **Layout:** 88 bytes: a status of 0 and a 52-byte structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyRepresentationReply {
    /// The hot key asked about.
    pub hot_key: SymbolicHotKey,
    /// Its representation.
    pub representation: HotKeyRepresentation,
}

reply! {
    /// The reply to [`GetSymbolicHotKeyValue`](super::GetSymbolicHotKeyValue): the key the hot key is pressed with.
    ///
    /// - **Layout:** 48 bytes: a status of 0 and the key.
    GetSymbolicHotKeyValueReply for GetSymbolicHotKeyValue, 48 bytes
    status body {
        /// The key.
        key: KeyEquivalent,
    }
}

/// The reply to [`GetCursorScale`](super::GetCursorScale): the size of the cursor.
///
/// - **Layout:** 40 bytes: a status of 0 and the scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetCursorScaleReply {
    /// The size of the cursor, where 1 is normal: 1 in the sample.
    pub scale: f32,
}

reply! {
    /// The reply to [`RegisterCursorImages`](super::RegisterCursorImages): the seed of the session's cursor.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the seed.
    RegisterCursorImagesReply for RegisterCursorImages, 40 bytes
    status body {
        /// The seed of the session's cursor, now that it is this one: 14, 16 and 18 in the samples. The stub writes none for
        /// a cursor that is not made current.
        seed: CursorSeed,
    }
}

reply! {
    /// The reply to [`StealKeyFocusReturningID`](super::StealKeyFocusReturningID): what to release the keys with.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the id.
    StealKeyFocusReturningIDReply for StealKeyFocusReturningID, 40 bytes
    status body {
        /// The id: 101 for a session's first, and one more for each after that.
        id: KeyFocusId,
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

/// The reply to [`GetSymbolicHotKeyValuesAndStates`](super::GetSymbolicHotKeyValuesAndStates): the key and state of
/// each hot key.
///
/// - **Layout:** 52 bytes and 16 for each hot key: a status of 0 and four counted arrays, the characters, the key
///   codes, the modifiers and the states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyValuesAndStatesReply {
    /// The hot keys asked about, in the order of the request.
    pub hot_keys: Vec<HotKeyState>,
}

/// The reply to [`GetWindowListWithTags`](super::GetWindowListWithTags): the windows that match.
///
/// - **Layout:** 44 bytes and 4 for each window: a status that is always 0, the number of windows, their ids inline and
///   the number again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetWindowListWithTagsReply {
    /// The windows, front to back: at most [`MAX_LISTED_WINDOWS`].
    pub windows: Vec<WindowId>,
}

reply! {
    /// The reply to [`ServiceForDisplayNumber`]: that there is no service.
    ///
    /// - **Layout:** 40 bytes, complex: one port (`COPY_SEND`), null here, and no body.
    ServiceForDisplayNumberReply for ServiceForDisplayNumber, 40 bytes
    fixed ports { NULL: CopySend }
}
