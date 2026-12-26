//! The replies to the requests about hot keys.

mod impls;

use sugarplum_models::SymbolicHotKey;
use sugarplum_skylight_protocol_base::reply;

use super::{GetSymbolicHotKeyValue, HotKeyRepresentation, KeyEquivalent};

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
