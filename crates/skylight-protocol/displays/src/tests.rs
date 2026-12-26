use sugarplum_models::{DisplayId, DisplayUuid, PixelSize};
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, Value};
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::replies::{ArrayReply, WordsReply};
use sugarplum_skylight_protocol_base::routine::{Reply, ReplyMessage, RequestMessage};

use super::display_state::{DisplayUnit, ModelNumber, VendorNumber};
use super::*;

/// The words of a reply after the NDR record.
fn words(reply: &[u8]) -> Vec<u32> {
    let (words, rest) = Message::parse(reply).unwrap().body[8..].as_chunks();
    assert!(rest.is_empty());
    words.iter().map(|&word| u32::from_le_bytes(word)).collect()
}

/// Check that a request is these recorded words after its header, both ways.
#[track_caller]
fn assert_recorded<R: RequestMessage + PartialEq + std::fmt::Debug>(request: &R, recorded: &[u32]) {
    let bytes = request.encode();
    assert_eq!(words(&bytes), recorded);
    assert_eq!(
        R::decode(&Message::parse(&bytes).unwrap()).as_ref(),
        Ok(request)
    );
}

#[test]
fn no_accelerator_is_a_null_port_and_an_id() {
    // The recorded reply for unit 2, but for its reply port's name.
    let want = [52, 0, 0, 0, 32105, 1, 0, 0, 0x13_0000, 0, 1, 2];
    let reply = AcceleratorForDisplayNumberReply {
        id: AcceleratorId(2),
    }
    .encode();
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
fn control_centers_display_requests_are_as_recorded() {
    let display = DisplayId(0x5b81_c5c0);
    assert_recorded(&DisplayGetPresetCount { display }, &[display.0]);
    assert_recorded(&DisplayIsThermallyLimited { display }, &[display.0]);
    assert_recorded(&CopyDisplayInfoDictionary { display }, &[display.0]);
    let unit = DisplayUnit(0);
    assert_recorded(&ServiceForDisplayNumber { display, unit }, &[display.0, 0]);

    let presets = ReplyMessage::encode(&WordsReply::<DisplayGetPresetCount, 1>::new([0]));
    assert_eq!((presets.len(), words(&presets)), (40, vec![0, 0]));
    let limited = Reply::<DisplayIsThermallyLimited>::payload(&false).unwrap();
    assert_eq!((limited.len(), words(&limited)), (40, vec![0, 0]));
    // The recorded reply but for the names of its ports, here null and its reply port's.
    let service = ReplyMessage::encode(&ServiceForDisplayNumberReply {});
    let service: Vec<_> = service
        .as_chunks()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect();
    assert_eq!(service[1..], [40, 0, 0, 0, 32104, 1, 0, 0, 0x13_0000]);
}

#[test]
fn a_displays_info_has_the_recorded_keys_and_types() {
    let info = display_info_dictionary(
        DisplayId(0x5b81_c5c0),
        DisplayUuid::MAIN,
        PixelSize::new(1280, 800),
        VendorNumber(0x756e_6b6e),
        ModelNumber(0x717),
    );
    let value = info.read().unwrap();
    // The recorded values.
    let recorded: Dictionary = [
        ("DisplayProductID", Value::from(1815)),
        ("DisplayVendorID", Value::from(1_970_170_734)),
        ("kCGDisplayID", Value::from(1_535_231_424)),
        ("kCGDisplayPixelWidth", Value::from(1280)),
        ("kCGDisplayPixelHeight", Value::from(800)),
        (
            "kCGDisplayUUID",
            Value::from("FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF"),
        ),
        ("kCGDisplayIsAirPlay", Value::from(false)),
        ("kCGDisplayIsVirtualDevice", Value::from(false)),
    ]
    .into_iter()
    .collect();
    assert_eq!(value, Value::from(recorded));
    let reply = ArrayReply::<CopyDisplayInfoDictionary>::new(info.clone()).encode();
    assert_eq!(words(&reply)[..1], [info.len() as u32]);
}
