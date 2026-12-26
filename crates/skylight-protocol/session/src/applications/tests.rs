use std::time::Duration;

use sugarplum_skylight_protocol_base::routine::ReplyMessage;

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
