//! The recorded questions about the menu bar and its status items, decoded by [`decode`] and encoded again.

use sugarplum_models::{DisplayUuid, MessageId, PortKind, WindowId};
use sugarplum_skylight_protocol::fields::DisplayIdentifier;
use sugarplum_skylight_protocol::request::{Call, decode};
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::status_bar::*;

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
