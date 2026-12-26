use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::*;
use crate::tests::words;

/// Control-F4, which Calculator asks for while a menu is open.
const CONTROL_F4: KeyEquivalent = KeyEquivalent {
    character: KeyEquivalent::ANY_CHARACTER,
    key_code: VirtualKeycode(0x76),
    modifiers: EventFlags::CONTROL,
};

#[test]
fn a_hot_keys_value_is_a_character_a_key_and_modifiers() {
    // The recorded reply for `0x32`: Control-Command-Space.
    let key = KeyEquivalent {
        character: 0x20,
        key_code: VirtualKeycode(0x31),
        modifiers: EventFlags::CONTROL | EventFlags::COMMAND,
    };
    let reply = ReplyMessage::encode(&GetSymbolicHotKeyValueReply { key });
    assert_eq!(reply.len(), 48);
    assert_eq!(words(&reply), [0, 0x20, 0x31, 0x14_0000]);
}

#[test]
fn the_whole_reply_of_a_hot_keys_value() {
    let reply = GetSymbolicHotKeyValueReply { key: CONTROL_F4 };
    let expected = [0, 48, 0, 0, 0, 29911, 0, 1, 0, 0xffff, 0x76, 0x4_0000];
    assert_eq!(reply.encode(), expected.map(u32::to_le_bytes).concat());
}

#[test]
fn any_hot_keys_words_are_read_as_a_key() {
    assert_eq!(HotKeyTrigger::Key(CONTROL_F4).as_key(), CONTROL_F4);
    // The recorded `0xa4`, whose character is the low half of the modifiers that must be up.
    let modifiers = HotKeyTrigger::Modifiers {
        up: EventFlags::from_bits_retain(0xfffb_ffff),
        down: EventFlags::CONTROL,
    };
    let read = KeyEquivalent {
        character: 0xffff,
        key_code: VirtualKeycode(0),
        modifiers: EventFlags::empty(),
    };
    assert_eq!(modifiers.as_key(), read);
}

#[test]
fn hot_key_values_and_states_are_four_arrays() {
    let hot_keys = [true, false]
        .map(|enabled| HotKeyState {
            key: CONTROL_F4,
            enabled,
        })
        .to_vec();
    let reply = ReplyMessage::encode(&GetSymbolicHotKeyValuesAndStatesReply { hot_keys });
    assert_eq!(reply.len(), 52 + 2 * 16);
    let (control, any) = (0x4_0000, 0xffff);
    assert_eq!(
        words(&reply),
        [0, 2, any, any, 2, 0x76, 0x76, 2, control, control, 2, 1, 0]
    );
    let none = GetSymbolicHotKeyValuesAndStatesReply {
        hot_keys: Vec::new(),
    };
    assert_eq!(words(&ReplyMessage::encode(&none)), [0; 5]);
}

#[test]
fn a_hot_key_takes_the_modifiers_of_the_stubs_mask() {
    let valid = |modifiers| {
        let modifiers = EventFlags::from_bits_retain(modifiers);
        SetHotKey {
            id: HotKeyId(4),
            key: KeyEquivalent {
                modifiers,
                ..CONTROL_F4
            },
            options: HotKeyOptions::empty(),
        }
        .has_valid_modifiers()
    };
    for modifiers in [0, 0x4_0000, 0xbe_0000, u32::MAX] {
        assert!(valid(modifiers), "{modifiers:#x}");
    }
    // Caps Lock, the Help key's bit and a side's bit.
    for modifiers in [0x1_0000, 0x40_0000, 0x4_0001] {
        assert!(!valid(modifiers), "{modifiers:#x}");
    }
}
