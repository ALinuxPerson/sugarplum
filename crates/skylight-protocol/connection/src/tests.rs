use sugarplum_models::{
    ColorSpaceId, ConnectionId, EventMask, ProcessSerialNumber, StructuralRegionId, WindowId,
};
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, Plist, Value};
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol_session::RECORDED_DEVICES;

use super::*;

/// The words of a reply after the NDR record.
pub(crate) fn words(reply: &[u8]) -> Vec<u32> {
    let (words, rest) = Message::parse(reply).unwrap().body[8..].as_chunks();
    assert!(rest.is_empty());
    words.iter().map(|&word| u32::from_le_bytes(word)).collect()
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

/// Check that a request is these recorded words after its header, both ways.
#[track_caller]
pub(crate) fn assert_recorded<R: RequestMessage + PartialEq + std::fmt::Debug>(
    request: &R,
    recorded: &[u32],
) {
    let bytes = request.encode();
    assert_eq!(words(&bytes), recorded);
    assert_eq!(
        R::decode(&Message::parse(&bytes).unwrap()).as_ref(),
        Ok(request)
    );
}

#[test]
fn docks_connection_requests_are_as_recorded() {
    let psn = ProcessSerialNumber {
        high: 0,
        low: 0x3_8038,
    };
    let aux = SetAuxConn {
        psn,
        cid: ConnectionId(0x1_eb1b),
    };
    assert_recorded(&aux, &[0, 0x3_8038, 0x1_eb1b]);
    let register = RegisterForKey {
        psn,
        key: SpecialKey(2),
        register: true,
    };
    assert_recorded(&register, &[0, 0x3_8038, 2, 1]);
    let mode = SetGlobalHotKeyOperatingMode {
        mode: HotKeyMode(2),
    };
    assert_recorded(&mode, &[2]);
    let exit = ExitSpecialKeyMode {
        key: SpecialKey::ANY,
    };
    assert_recorded(&exit, &[0x3e7]);
    let capture = SetEventCapture {
        wid: WindowId::NONE,
        mask: EventMask::from_bits_retain(0x3fc0_10fe),
        options: EventCaptureOptions::from_bits_retain(1),
    };
    assert_recorded(&capture, &[0, 0x3fc0_10fe, 1]);
    let scale = ReplyMessage::encode(&GetCursorScaleReply { scale: 1.0 });
    assert_eq!((scale.len(), words(&scale)), (40, vec![0, 0x3f80_0000]));
}

#[test]
fn the_recorded_color_spaces_and_devices_read() {
    for id in RECORDED_COLOR_SPACES {
        let color_space = recorded_color_space(id).unwrap();
        assert!(color_space.is_readable(), "color space {:#x}", id.0);
    }
    assert!(RECORDED_DEVICES.read().is_some());
}

#[test]
fn the_whole_replies_that_are_ids_or_a_show_or_hide_request() {
    fn whole(reply: &impl ReplyMessage, id: u32, words: &[u32]) {
        let size = 36 + 4 * words.len() as u32;
        let expected = [&[0, size, 0, 0, 0, id, 0, 1, 0], words].concat();
        let expected: Vec<u8> = expected.into_iter().flat_map(u32::to_le_bytes).collect();
        assert_eq!(reply.encode(), expected, "{id}");
    }
    let id = ColorSpaceId(0x7ba0_6ee3);
    whole(&RegisterColorSpaceReply { id }, 29953, &[0x7ba0_6ee3]);
    let request = DequeueHideOrShowServiceReqReply {
        op: 3,
        id: ServiceRequestId(0xc),
        psn: ProcessSerialNumber {
            high: 1,
            low: 0x2f02f,
        },
    };
    whole(&request, 29548, &[3, 0xc, 1, 0x2f02f]);
    let first = StructuralRegionId(0x1_0000_0fb3);
    whole(
        &ReserveStructuralRegionIDRangeReply { first },
        29745,
        &[0xfb3, 1],
    );
}
