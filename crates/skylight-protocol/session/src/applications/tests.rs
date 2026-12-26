use std::time::Duration;

use sugarplum_models::ProcessSerialNumber;
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::*;

#[test]
fn how_long_an_app_is_unresponsive_is_a_float() {
    let words = |reply: EventAppUnresponsiveStatusReply| {
        reply.encode()[24..]
            .as_chunks()
            .0
            .iter()
            .map(|&word| u32::from_le_bytes(word))
            .collect::<Vec<_>>()
    };
    // The recorded reply for an app that takes its events.
    let responsive = EventAppUnresponsiveStatusReply::default();
    assert_eq!(words(responsive), [0, 1, 0, 0, 0]);
    let stuck = EventAppUnresponsiveStatusReply {
        unresponsive_for: Duration::from_millis(2500),
        flags: UnresponsiveFlags::from_bits_retain(3),
    };
    assert_eq!(words(stuck), [0, 1, 0, 0x4020_0000, 3]);
}

#[test]
fn the_next_app_is_asked_for_with_a_bare_header_and_answered_with_its_number() {
    let request = GetNextToFrontProcess.encode();
    assert_eq!(request.len(), 24);
    let message = Message::parse(&request).unwrap();
    assert_eq!(
        GetNextToFrontProcess::decode(&message),
        Ok(GetNextToFrontProcess)
    );
    let psn = ProcessSerialNumber { high: 1, low: 2 };
    let words = [0, 44, 0, 0, 0, 29449, 0, 1, 0, 1, 2];
    assert_eq!(
        GetNextToFrontProcessReply { psn }.encode(),
        words.map(u32::to_le_bytes).concat()
    );
}
