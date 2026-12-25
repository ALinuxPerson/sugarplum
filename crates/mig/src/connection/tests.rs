use sugarplum_models::{
    ConnectionId, EventFlags, PortHandle, StructuralRegionId, UpdateSeed, VirtualKeycode,
};

use super::*;
use crate::formats::plist::{Dictionary, Plist, Value};
use crate::message::Message;
use crate::routine::{ReplyMessage, RequestMessage};

/// Control-F4, which Calculator asks for while a menu is open.
const CONTROL_F4: KeyEquivalent = KeyEquivalent {
    character: KeyEquivalent::ANY_CHARACTER,
    key_code: VirtualKeycode(0x76),
    modifiers: EventFlags::CONTROL,
};

/// The words of a reply after the NDR record.
fn words(reply: &[u8]) -> Vec<u32> {
    let (words, rest) = Message::parse(reply).unwrap().body[8..].as_chunks();
    assert!(rest.is_empty());
    words.iter().map(|&word| u32::from_le_bytes(word)).collect()
}

#[test]
fn a_reenable_request_keeps_its_two_ports_apart() {
    let request = ReenableUpdateForConnectionSync {
        coalescing_port: PortHandle(4),
        semaphore: PortHandle(7),
        seed: UpdateSeed(0x25),
    };
    let bytes = RequestMessage::encode(&request);
    assert_eq!(bytes.len(), 64);
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!((word(28), word(40), word(60)), (4, 7, 0x25));
    let message = Message::parse(&bytes).unwrap();
    assert_eq!(
        ReenableUpdateForConnectionSync::decode(&message),
        Ok(request)
    );
}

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
fn no_accelerator_is_a_null_port_and_an_id() {
    // The recorded reply for unit 2, but for its reply port's name.
    let want = [52, 0, 0, 0, 32105, 1, 0, 0, 0x13_0000, 0, 1, 2];
    let reply = accelerator_reply(AcceleratorId(2));
    let words: Vec<_> = reply
        .as_chunks()
        .0
        .iter()
        .map(|&word| u32::from_le_bytes(word))
        .collect();
    // The first word has the disposition of the reply port, which the relay fills in.
    assert_eq!(words[1..], want);
    assert!(Message::parse(&reply).unwrap().header.complex());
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

#[test]
fn obscuring_the_cursor_and_spinning_are_one_word_each() {
    // The first is recorded in `goal27-mig-paired-3`; the second has no recording.
    let request = |id: u32, word: u32| {
        [0, 36, 0, 0, 0, id, 0, 1, word]
            .map(u32::to_le_bytes)
            .concat()
    };
    let obscure = ObscureCursor {
        cid: ConnectionId(0x3793),
    };
    let recorded = request(29818, 0x3793);
    assert_eq!(obscure.encode(), recorded);
    let decoded = ObscureCursor::decode(&Message::parse(&recorded).unwrap());
    assert_eq!(decoded, Ok(obscure));
    // A flag is its low byte.
    for (word, spinning) in [(0, false), (1, true), (0xdead_be00, false)] {
        let message = request(29582, word);
        let decoded = ConnectionSetSpinning::decode(&Message::parse(&message).unwrap());
        assert_eq!(decoded, Ok(ConnectionSetSpinning { spinning }), "{word:#x}");
    }
}

#[test]
fn a_regions_pressure_configuration_is_out_of_line() {
    // No recording has this request: the layout is from the disassembly of the client and the stub.
    let request = TrackingRegionSetForceConfig {
        id: StructuralRegionId(0x3325),
        configuration: vec![7; 5].into(),
    };
    let payload = request.encode();
    let message = Message::parse(&payload).unwrap();
    assert_eq!(message.header.size, 64);
    assert_eq!(message.region(0), Some(&[7; 5][..]));
    assert_eq!(
        message.body[8..],
        [0x3325, 0, 5_u32].map(u32::to_le_bytes).concat()
    );
    assert_eq!(TrackingRegionSetForceConfig::decode(&message), Ok(request));
}

#[test]
fn a_pressure_configuration_has_a_version_and_behaviors_with_ids() {
    let valid = |plist: Plist| PressureConfiguration::from(plist).is_valid();
    let dictionary = |entries: &[(&str, Value)]| {
        let entries = entries.iter().map(|(key, value)| (*key, value.clone()));
        Value::Dictionary(Dictionary::from_iter(entries))
    };
    let configuration = |version: Value, behaviors: Value| {
        dictionary(&[("Version", version), ("Behaviors", behaviors)])
    };
    let behavior = dictionary(&[("BehaviorID", 4.into())]);
    for taken in [
        configuration(1.into(), Value::Array(vec![behavior.clone()])),
        configuration(1.into(), Value::Array(Vec::new())),
    ] {
        assert!(valid(Plist::write(&taken)), "{taken:?}");
    }
    assert!(valid(Plist::default()), "none");
    let nameless = dictionary(&[("BehaviorID", "4".into())]);
    for refused in [
        configuration(2.into(), Value::Array(vec![behavior.clone()])),
        configuration("1".into(), Value::Array(vec![behavior.clone()])),
        configuration(1.into(), behavior.clone()),
        configuration(1.into(), Value::Array(vec![behavior.clone(), nameless])),
        dictionary(&[("Version", 1.into())]),
        dictionary(&[("Behaviors", Value::Array(vec![behavior]))]),
        Value::Array(Vec::new()),
    ] {
        assert!(!valid(Plist::write(&refused)), "{refused:?}");
    }
    assert!(!valid(vec![1, 2, 3].into()));
}
