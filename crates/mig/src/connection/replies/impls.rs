//! How the connection-level replies are encoded, and what the routines' replies are made of.

use sugarplum_models::ReturnCode;

use super::{
    GetCursorScaleReply, GetSymbolicHotKeyRepresentationReply,
    GetSymbolicHotKeyValuesAndStatesReply, GetWindowListWithTagsReply, HotKeyState,
};
use crate::connection::requests::{
    CopyColorSpace, CopyDisplayInfoDictionary, CopySessionClientDictionary, CopySpaces,
    CopySpacesForWindows, DequeueHideOrShowServiceReq, DisplayGetPresetCount,
    DisplayGetRefreshTiming, GetConnectionProperty, GetCursorScale, GetKeyFocusProcess,
    GetOnScreenWindowCount, GetPortStreamOutofline, GetSymbolicHotKeyRepresentation,
    GetSymbolicHotKeyValuesAndStates, GetWindowListWithTags, IsSymbolicHotKeyEnabled,
    RegisterColorSpace, ReserveStructuralRegionIDRange,
};
use crate::connection::{HotKeyRepresentation, HotKeyTrigger, SerializedColorSpace};
use crate::formats::plist::Plist;
use crate::message::MessageBuilder;
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::ArrayRoutine;
use crate::window::WordsReply;

impl ReplyMessage for GetCursorScaleReply {
    type Request = GetCursorScale;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetCursorScale::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(self.scale)
            .build()
    }
}

impl ReplyMessage for GetSymbolicHotKeyRepresentationReply {
    type Request = GetSymbolicHotKeyRepresentation;

    fn encode(&self) -> Vec<u8> {
        let HotKeyRepresentation { trigger, flags } = self.representation;
        let [first, second, third] = trigger.words();
        // The last word is 1 for a mouse button and 0 for the other kinds.
        let (kind, button) = match trigger {
            HotKeyTrigger::Key(_) => (1, 0),
            HotKeyTrigger::MouseButton(_) => (2, 1),
            HotKeyTrigger::Modifiers { .. } => (3, 0),
        };
        let words = [
            self.hot_key.0,
            first,
            second,
            third,
            0,
            0,
            0,
            0,
            0,
            0,
            flags,
            kind,
            button,
        ];
        ReplyMessage::encode(&WordsReply::<GetSymbolicHotKeyRepresentation, 13>::new(
            words,
        ))
    }
}

impl ReplyMessage for GetSymbolicHotKeyValuesAndStatesReply {
    type Request = GetSymbolicHotKeyValuesAndStates;

    fn encode(&self) -> Vec<u8> {
        let column = |word: fn(&HotKeyState) -> u32| -> Vec<u32> {
            self.hot_keys.iter().map(word).collect()
        };
        MessageBuilder::reply_to(GetSymbolicHotKeyValuesAndStates::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .list(&column(|state| state.key.character.into()))
            .list(&column(|state| state.key.key_code.0.into()))
            .list(&column(|state| state.key.modifiers.bits()))
            .list(&column(|state| state.enabled.into()))
            .build()
    }
}

impl ReplyMessage for GetWindowListWithTagsReply {
    type Request = GetWindowListWithTags;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetWindowListWithTags::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .list(&self.windows)
            .value(self.windows.len() as u32)
            .build()
    }
}

// The count is the number of `u64` ids: 1 for 8 bytes in 50 of 50 replies.
impl ArrayRoutine for CopySpaces {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}
// The count is the number of `u64` ids: 1 for 8 bytes in 38 of 42 replies, 0 for none in 4.
impl ArrayRoutine for CopySpacesForWindows {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}
// The count is the byte length: 3834 in 34 replies, 61 in 16.
impl ArrayRoutine for CopyColorSpace {
    type Array = SerializedColorSpace;
    const BYTES_PER_COUNT: usize = 1;
}
// The count is the byte length: 427 in 20 of 20 replies.
impl ArrayRoutine for CopySessionClientDictionary {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}
// The count is the byte length: 3036 in the one reply.
impl ArrayRoutine for CopyDisplayInfoDictionary {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}
// The count is the byte length in all 1777 replies, 936 of them not empty.
impl ArrayRoutine for GetPortStreamOutofline {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = 1;
}
// 0 for an empty array in 11 of 11 replies, which does not show the unit. Bytes, as for the other property lists.
impl ArrayRoutine for GetConnectionProperty {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}

impl crate::window::WordsRoutine for GetOnScreenWindowCount {
    const REPLY_WORDS: usize = 1;
}
impl crate::window::WordsRoutine for GetSymbolicHotKeyRepresentation {
    const REPLY_WORDS: usize = 13;
}
impl crate::window::WordsRoutine for IsSymbolicHotKeyEnabled {
    const REPLY_WORDS: usize = 1;
}
impl crate::window::WordsRoutine for RegisterColorSpace {
    const REPLY_WORDS: usize = 1;
}
impl crate::window::WordsRoutine for GetKeyFocusProcess {
    const REPLY_WORDS: usize = 3;
}
impl crate::window::WordsRoutine for DequeueHideOrShowServiceReq {
    const REPLY_WORDS: usize = 4;
}
impl crate::window::WordsRoutine for DisplayGetPresetCount {
    const REPLY_WORDS: usize = 1;
}
impl crate::window::WordsRoutine for DisplayGetRefreshTiming {
    const REPLY_WORDS: usize = 4;
}
impl crate::window::WordsRoutine for ReserveStructuralRegionIDRange {
    const REPLY_WORDS: usize = 2;
}
