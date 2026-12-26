use sugarplum_models::PortHandle;
use sugarplum_skylight_protocol_base::message::{
    Message, MessageBuilder, MigError, encode_request,
};
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::*;

/// Requests as Big Sur's WindowServer received them (recording `goal27-mig-paired`, the hex of
/// each kernel-delivered message, Calculator's connection where a routine has one) and the replies it built.
mod recorded {
    pub(super) const SET_CONNECTION_INTERESTS: [u8; 48] = [
        0x12, 0x11, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00, 0x9b, 0x96, 0x01, 0x00, 0x0f, 0x66, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x8b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x88, 0x03, 0x00, 0x00, 0x8b, 0x03, 0x00, 0x00, 0x8a,
        0x03, 0x00, 0x00,
    ];
}

/// The payload the relay forwards for a recorded request.
fn forwarded(raw: &[u8]) -> Vec<u8> {
    encode_request::<()>(raw, |_, _, _| Ok(PortHandle(5)), |_, _, _| unreachable!()).unwrap()
}

#[test]
fn a_wrong_sized_list_is_refused() {
    let mut payload = forwarded(&recorded::SET_CONNECTION_INTERESTS);
    // The count says 2, the message holds 3 words.
    payload[32..36].copy_from_slice(&2u32.to_le_bytes());
    let message = Message::parse(&payload).unwrap();
    assert_eq!(
        SetConnectionNotifyInterests::decode(&message),
        Err(MigError::BadArguments)
    );
}

#[test]
fn a_broadcast_is_as_long_as_its_count_padded_to_four() {
    let decoded = |count: u32, bytes: &[u8]| {
        let body = [
            &[0; 8][..],
            &1200_u32.to_le_bytes(),
            &count.to_le_bytes(),
            bytes,
        ]
        .concat();
        let payload = MessageBuilder::request(PostBroadcastNotification::ID)
            .body(&body)
            .build();
        PostBroadcastNotification::decode(&Message::parse(&payload).unwrap())
            .map(|post| post.payload)
    };
    assert_eq!(decoded(0, &[]), Ok(vec![]));
    assert_eq!(decoded(3, b"abc\0"), Ok(b"abc".to_vec()));
    assert_eq!(decoded(0x4000, &[1; 0x4000]), Ok(vec![1; 0x4000]));
    for (count, bytes) in [
        (4, &b"abcdefgh"[..]),
        (5, b"abcd"),
        (u32::MAX, b"abcd"),
        (0x4001, &[1; 0x4004]),
    ] {
        assert_eq!(
            decoded(count, bytes),
            Err(MigError::BadArguments),
            "{count}"
        );
    }
}
