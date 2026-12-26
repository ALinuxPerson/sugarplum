use std::time::Duration;

use euclid::{Rect, point2, size2};
use sugarplum_models::{
    AppearanceTheme, DockOrientation, DockReason, MessageId, PortHandle, ReturnCode,
};
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::message::{
    Message, MessageBuilder, MigError, encode_request,
};
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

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
    pub(super) const DOCK_RECT_REPLY: [u8; 60] = [
        0x12, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x63, 0xc3, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x6b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x42, 0x00, 0x80, 0x36, 0x44, 0x00,
        0x20, 0x95, 0x44, 0x00, 0x00, 0x8c, 0x42, 0x05, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00,
    ];
    pub(super) const DEATH_WATCH_REPLY: [u8; 40] = [
        0x12, 0x00, 0x00, 0x80, 0x28, 0x00, 0x00, 0x00, 0xaf, 0xc4, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0xb0, 0x71, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x1a,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x14, 0x00,
    ];
    pub(super) const DEVICES_REPLY: [u8; 56] = [
        0x12, 0x00, 0x00, 0x80, 0x38, 0x00, 0x00, 0x00, 0x9f, 0xc8, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x3b, 0x74, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xd0, 0x93,
        0x51, 0x29, 0xa0, 0x7f, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x3b, 0x03, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3b, 0x03, 0x00, 0x00,
    ];
}

/// The payload the relay forwards for a recorded request.
fn forwarded(raw: &[u8]) -> Vec<u8> {
    encode_request::<()>(raw, |_, _, _| Ok(PortHandle(5)), |_, _, _| unreachable!()).unwrap()
}

/// A reply with the fields the relay owns (bits, reply port) set as in , and the bytes the stub left
/// uninitialized (0xaa in the recording) taken from .
fn same_as(ours: &[u8], recorded: &[u8], uninitialized: &[usize]) -> (Vec<u8>, Vec<u8>) {
    let mut ours = ours.to_vec();
    ours[..4].copy_from_slice(&recorded[..4]);
    ours[8..20].copy_from_slice(&recorded[8..20]);
    let mut recorded = recorded.to_vec();
    for &at in uninitialized {
        recorded[at] = ours[at];
    }
    (ours, recorded)
}

#[test]
fn the_dock_reply_is_four_floats_the_reason_and_the_orientation() {
    // Big Sur's Dock at the time: x 43, y 730, 1193 by 70 as floats, reason 5, orientation 2.
    let reply = GetDockRectWithReasonReply {
        rect: Rect::new(point2(43.0, 730.0), size2(1193.0, 70.0)),
        reason: DockReason(5),
        orientation: DockOrientation::Bottom,
    };
    let (ours, recorded) = same_as(
        &ReplyMessage::encode(&reply),
        &recorded::DOCK_RECT_REPLY,
        &[],
    );
    assert_eq!(ours, recorded);
}

#[test]
fn the_death_watch_and_array_replies_have_the_recorded_shape() {
    let reply = SessionDeathWatchPortReply {
        port: PortHandle::SESSION,
    };
    let (mut ours, recorded) = same_as(
        &ReplyMessage::encode(&reply),
        &recorded::DEATH_WATCH_REPLY,
        &[],
    );
    ours[28..32].copy_from_slice(&recorded[28..32]);
    assert_eq!(ours, recorded);
    // An array reply with no bytes: one out-of-line descriptor of size 0, the NDR record and a zero length.
    let reply = ArrayReply::<GetDevices>::new(Plist::default());
    let payload = ReplyMessage::encode(&reply);
    let message = Message::parse(&payload).unwrap();
    assert_eq!(message.descriptors.len(), 1);
    assert_eq!(message.header.size, 56);
    assert_eq!(message.header.id, MessageId(29755));
    assert_eq!(recorded::DEVICES_REPLY.len(), 56);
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
fn every_field_of_a_reply_has_its_own_place() {
    fn body(reply: &impl ReplyMessage) -> Vec<u8> {
        Message::parse(&reply.encode()).unwrap().body[8..].to_vec()
    }
    assert_eq!(
        body(&SetNotificationsReply {
            status: ReturnCode::SUCCESS,
            word: ProcessNotificationMask::from_bits_retain(0x0403_0201)
        }),
        [0, 0, 0, 0, 1, 2, 3, 4]
    );
    assert_eq!(
        body(&GetAppearanceThemeReply {
            theme: AppearanceTheme(0x0403_0201)
        }),
        [0, 0, 0, 0, 1, 2, 3, 4]
    );
    assert_eq!(
        body(&GetDebugOptionsReply {
            options: Word(0x0403_0201)
        }),
        [0, 0, 0, 0, 1, 2, 3, 4]
    );
    assert_eq!(
        body(&GetSystemUIHasRTLDirectionReply { rtl: true }),
        [0, 0, 0, 0, 1, 0, 0, 0]
    );
    assert_eq!(
        body(&ServerMightHaveAccelerationReply { accelerated: true }),
        [0, 0, 0, 0, 1, 0, 0, 0]
    );
    assert_eq!(
        body(&GetSpaceManagementModeReply {
            mode: 0x0807_0605_0403_0201
        }),
        [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]
    );
    assert_eq!(
        body(&GetWindowServerTimebaseReply {
            numerator: 0x0403_0201,
            denominator: 0x0807_0605
        }),
        [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]
    );
}

/// The 24 bytes of the Dock's rectangle, which it both broadcasts and sets: (43, 730, 1193, 70), reason 5, at the bottom.
const DOCK_RECT: [u32; 6] = [0x422c_0000, 0x4436_8000, 0x4495_2000, 0x428c_0000, 5, 2];

#[test]
fn the_dock_sets_and_broadcasts_its_rectangle_as_recorded() {
    let recorded = |words: &[u32]| {
        words
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let rect = recorded(&DOCK_RECT);
    let set = SetDockRectWithReason {
        rect: Rect::new(point2(43.0, 730.0), size2(1193.0, 70.0)),
        reason: DockReason(5),
        orientation: DockOrientation::Bottom,
    };
    let bytes = [&recorded(&[0, 56, 0, 0, 0, 29446, 0, 1])[..], &rect].concat();
    assert_eq!(set.encode(), bytes);
    assert_eq!(
        SetDockRectWithReason::decode(&Message::parse(&bytes).unwrap()),
        Ok(set)
    );
    let post = PostBroadcastNotification {
        kind: NotifyKind::DOCK_RECT,
        payload: rect.clone(),
    };
    let bytes = [
        &recorded(&[0, 64, 0, 0, 0, 29322, 0, 1, 1201, 24])[..],
        &rect,
    ]
    .concat();
    assert_eq!(post.encode(), bytes);
    assert_eq!(
        PostBroadcastNotification::decode(&Message::parse(&bytes).unwrap()),
        Ok(post)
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
fn the_recorded_devices_are_a_plist() {
    assert!(RECORDED_DEVICES.as_bytes().starts_with(b"bplist00") && RECORDED_DEVICES.len() == 827);
}

#[test]
fn a_constant_equals_the_same_bytes_from_a_vec() {
    const DEVICES: Plist = RECORDED_DEVICES;
    assert_eq!(DEVICES, Plist::from(DEVICES.as_bytes().to_vec()));
    assert_eq!(Plist::from_static(b""), Plist::default());
}

#[test]
fn a_recorded_plist_cut_short_anywhere_is_refused_without_panicking() {
    let devices = RECORDED_DEVICES;
    let plist = devices.as_bytes();
    for length in 0..plist.len() {
        let cut = Plist::from(plist[..length].to_vec());
        assert_eq!(cut.read(), None, "{length} bytes");
    }
}
