use euclid::Length;
use sugarplum_models::{AppearanceTheme, DisplayUuid};
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::*;

const MAIN: &str = "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF";

/// The bytes of a simple reply after the NDR record.
fn body(reply: &[u8]) -> &[u8] {
    &Message::parse(reply).unwrap().body[8..]
}

#[test]
fn a_preferred_position_is_a_float() {
    // The recorded values.
    for (position, bytes) in [
        (None, [0xff, 0xff, 0x7f, 0x7f]),
        (Some(212.0), [0x00, 0x00, 0x54, 0x43]),
        (Some(283.0), [0x00, 0x80, 0x8d, 0x43]),
    ] {
        let position = position.map(Length::new);
        let reply = ReplyMessage::encode(&PreferredPositionReply { position });
        assert_eq!(reply.len(), 40);
        assert_eq!(body(&reply), [[0; 4], bytes].concat());
    }
}

#[test]
fn the_menu_bar_exists_as_recorded() {
    let reply = ReplyMessage::encode(&MenuBarExistsReply { exists: true });
    assert_eq!(reply.len(), 40);
    assert_eq!(body(&reply), [0, 0, 0, 0, 1, 0, 0, 0]);
}

#[test]
fn the_metrics_say_what_the_recorded_ones_do() {
    // The region of all 11 replies.
    let recorded = [
        &b"bplist00\xd2\x01\x02\x03\x04_\x10\x17activeDisplayIdentifierXdisplays_\x10\x24"[..],
        MAIN.as_bytes(),
        b"\xa1\x05\xd3\x06\x07\x08\x09\x0a\x0b_\x10\x11currentAppearance[appearancesZidentifier\
          \x10\x00\xa1\x09_\x10\x24",
        MAIN.as_bytes(),
        b"\x08\x0d'0WY`t\x80\x8b\x8d\x8f\0\0\0\0\0\0\x01\x01\0\0\0\0\0\0\0\x0c",
        &[0; 15],
        b"\xb6",
    ]
    .concat();
    assert_eq!(recorded.len(), 226);
    let ours = status_bar_metrics(
        DisplayUuid::MAIN,
        &[AppearanceTheme::LIGHT],
        AppearanceTheme::LIGHT,
    );
    // The two writers put the objects in another order.
    let value = ours.read();
    assert!(value.is_some());
    assert_eq!(value, Plist::from(recorded).read());

    let reply = ReplyMessage::encode(&ArrayReply::<CopySystemStatusBarMetrics>::new(ours.clone()));
    let message = Message::parse(&reply).unwrap();
    assert_eq!(message.header.size, 56);
    assert_eq!(message.region(0), Some(ours.as_bytes()));
    assert_eq!(message.body[8..], (ours.len() as u32).to_le_bytes());
}
