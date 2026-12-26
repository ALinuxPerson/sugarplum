//! How the hand-written replies about hot keys are encoded, and what the routines' replies are made of.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::replies::{WordsReply, WordsRoutine};
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::{
    GetSymbolicHotKeyRepresentationReply, GetSymbolicHotKeyValuesAndStatesReply, HotKeyState,
};
use crate::{
    GetSymbolicHotKeyRepresentation, GetSymbolicHotKeyValuesAndStates, HotKeyRepresentation,
    HotKeyTrigger, IsSymbolicHotKeyEnabled,
};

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

impl WordsRoutine for GetSymbolicHotKeyRepresentation {
    const REPLY_WORDS: usize = 13;
}

impl WordsRoutine for IsSymbolicHotKeyEnabled {
    const REPLY_WORDS: usize = 1;
}
