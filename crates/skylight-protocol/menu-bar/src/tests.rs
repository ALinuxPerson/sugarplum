use sugarplum_models::{DesktopRect, DisplayUuid};
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::*;

/// The bytes of a simple reply after the NDR record.
fn body(reply: &[u8]) -> &[u8] {
    &Message::parse(reply).unwrap().body[8..]
}

/// The body of a reply after the NDR record and the status, which is 0.
fn values(reply: &[u8]) -> Vec<u8> {
    let body = Message::parse(reply).unwrap().body;
    assert_eq!(body[8..12], [0; 4]);
    body[12..].to_vec()
}

#[test]
fn the_revealed_bar_is_four_unaligned_doubles() {
    let bar = DesktopRect::new(0, 0, 1280, 24);
    let reply = ReplyMessage::encode(&GetRevealedMenuBarBoundsReply { bounds: Some(bar) });
    assert_eq!(reply.len(), 68);
    // The recorded words: 1280.0 is 0x40940000_00000000 and 24.0 is 0x40380000_00000000.
    let words = [0, 0, 0, 0, 0, 0x4094_0000, 0, 0x4038_0000_u32];
    assert_eq!(values(&reply), words.map(u32::to_le_bytes).concat());
    let none = ReplyMessage::encode(&GetRevealedMenuBarBoundsReply { bounds: None });
    let words = [0, 0x7ff0_0000, 0, 0x7ff0_0000, 0, 0, 0, 0_u32];
    assert_eq!(values(&none), words.map(u32::to_le_bytes).concat());
}

#[test]
fn the_menu_bar_exists_as_recorded() {
    let reply = ReplyMessage::encode(&MenuBarExistsReply { exists: true });
    assert_eq!(reply.len(), 40);
    assert_eq!(body(&reply), [0, 0, 0, 0, 1, 0, 0, 0]);
}

#[test]
fn the_menu_bars_display_is_a_string_at_the_root() {
    let display = display_identifier(DisplayUuid::MAIN);
    assert_eq!(
        display.read().unwrap().as_string(),
        Some("FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF")
    );
}
