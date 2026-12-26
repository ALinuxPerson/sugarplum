use euclid::Length;
use sugarplum_models::{AppearanceTheme, DisplayUuid, MessageId, PortKind, WindowId};

use super::*;
use crate::fields::DisplayIdentifier;
use crate::formats::plist::Plist;
use crate::message::Message;
use crate::replies::ArrayReply;
use crate::request::{Call, decode};
use crate::routine::{ReplyMessage, RequestMessage};

const MAIN: &str = "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF";

/// A request of these words with the header the relay forwards.
fn request(id: MessageId, words: &[u32], text: &[u8]) -> Vec<u8> {
    let size = 24 + 4 * words.len() + text.len();
    [0, size as u32, 0, 0, 0, id.0.cast_unsigned()]
        .iter()
        .chain(words)
        .flat_map(|word| word.to_le_bytes())
        .chain(text.iter().copied())
        .collect()
}

/// Decode a recorded request, which must encode back to its bytes.
fn typed(id: MessageId, payload: &[u8]) -> StatusBarCall {
    match decode(PortKind::Connection, id, payload) {
        Ok(Call::StatusBar(call)) => {
            assert_eq!(call.encode(), payload);
            call
        }
        other => panic!("{other:?}"),
    }
}

/// The bytes of a simple reply after the NDR record.
fn body(reply: &[u8]) -> &[u8] {
    &Message::parse(reply).unwrap().body[8..]
}

#[test]
fn the_recorded_questions_decode() {
    let wid = WindowId(0x45);
    let id = SystemStatusBarGetWindowPreferredPosition::ID;
    assert_eq!(
        typed(id, &request(id, &[0, 1, wid.0], b"")),
        StatusBarCall::PreferredPosition(SystemStatusBarGetWindowPreferredPosition { wid })
    );
    let id = MenuBarExists::ID;
    assert_eq!(
        typed(id, &request(id, &[], b"")),
        StatusBarCall::MenuBarExists(MenuBarExists)
    );
    let id = CopySystemStatusBarMetrics::ID;
    assert_eq!(
        typed(id, &request(id, &[], b"")),
        StatusBarCall::Metrics(CopySystemStatusBarMetrics)
    );
    let id = GetMenuBarUsesRTLLayoutOnDisplayLegacy::ID;
    let payload = request(id, &[0, 1, 0, 0x25], format!("{MAIN}\0\0\0\0").as_bytes());
    assert_eq!(payload.len(), 80);
    let display = DisplayIdentifier::Uuid(DisplayUuid::MAIN);
    assert_eq!(
        typed(id, &payload),
        StatusBarCall::UsesRtlLayout(GetMenuBarUsesRTLLayoutOnDisplayLegacy { display })
    );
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
