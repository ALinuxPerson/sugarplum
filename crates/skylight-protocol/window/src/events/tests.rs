use sugarplum_models::{ConnectionId, EventMask, WindowId, WindowPoint};
use sugarplum_skylight_protocol_base::body::BodyReader;
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};
use zerocopy::little_endian::U32;

use super::*;

fn hex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap())
        .collect()
}

#[test]
fn a_found_window_is_answered_as_recorded() {
    // The recorded replies: window 0x40 of connection 0x3333 at 116 8, and nothing.
    let found = FoundWindow {
        wid: WindowId(0x40),
        owner: ConnectionId(0x3333),
        point: WindowPoint::new(116, 8),
    };
    let min = i32::MIN.cast_unsigned();
    for (found, words) in [
        (Some(found), [0, 116, 8, 0x40, 0x3333]),
        (None, [0, min, min, 0, 0]),
    ] {
        let reply = ReplyMessage::encode(&FindWindowReply(found));
        assert_eq!(reply.len(), 52);
        let body = Message::parse(&reply).unwrap().body;
        assert_eq!(body[8..], words.map(u32::to_le_bytes).concat());
    }
}

#[test]
fn routing_records_hold_the_values_of_the_recorded_ones() {
    // The reply of `goal27-mig-paired-3` for the point 640 400.
    let recorded = hex(concat!(
        "62706c6973743030d20102030f5f100f526f7574696e67205265636f72647358",
        "57696e646f774944a104d3050607080d0e584c6f636174696f6e5a436f6e7465",
        "78742049445d436f6e6e656374696f6e204944d2090a0b0c5158515923408050",
        "0000000000234075a0000000000010001137",
        "93103f080d1f282a313a4553585a5c656e7073000000000000010100000000",
        "0000001000000000000000000000000000000075",
    ));
    let found = FoundWindow {
        wid: WindowId(0x3f),
        owner: ConnectionId(0x3793),
        point: WindowPoint::new(522, 346),
    };
    let ours = routing_records(&found).read().unwrap();
    assert_eq!(Some(&ours), Plist::from(recorded).read().as_ref());
    // The coordinates are reals, as recorded, which the comparison above tells from integers.
    let records = ours.as_dictionary().unwrap()["Routing Records"].as_array();
    let location = &records.unwrap()[0].as_dictionary().unwrap()["Location"];
    assert_eq!(
        location.as_dictionary().unwrap()["X"].as_real(),
        Some(522.0)
    );
}

#[test]
fn event_types_without_a_name_survive_a_round_trip() {
    let request = SetWindowEventMask {
        wid: WindowId(7),
        mask: EventMask::from_bits_retain(0xee5c_ffde),
    };
    let bytes = request.encode();
    let message = Message::parse(&bytes).unwrap();
    let words: [U32; 2] = BodyReader::new(&message).unwrap().fixed().unwrap();
    assert_eq!(words, [7, 0xee5c_ffde]);
    assert_eq!(SetWindowEventMask::decode(&message), Ok(request));
}
