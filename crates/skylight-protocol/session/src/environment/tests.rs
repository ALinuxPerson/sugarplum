use sugarplum_models::{MessageId, PortHandle};
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::*;
use crate::tests::same_as;

/// Requests as Big Sur's WindowServer received them (recording `goal27-mig-paired`, the hex of
/// each kernel-delivered message, Calculator's connection where a routine has one) and the replies it built.
mod recorded {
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
