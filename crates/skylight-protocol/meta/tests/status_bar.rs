//! The recorded questions about the menu bar's status items, decoded by [`decode`] and encoded again.

use sugarplum_models::{MessageId, PortKind, WindowId};
use sugarplum_skylight_protocol::request::{Call, decode};
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::status_bar::*;

/// A request of these words with the header the relay forwards.
fn request(id: MessageId, words: &[u32]) -> Vec<u8> {
    let size = 24 + 4 * words.len();
    [0, size as u32, 0, 0, 0, id.0.cast_unsigned()]
        .iter()
        .chain(words)
        .flat_map(|word| word.to_le_bytes())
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
        typed(id, &request(id, &[0, 1, wid.0])),
        StatusBarCall::PreferredPosition(SystemStatusBarGetWindowPreferredPosition { wid })
    );
    let id = CopySystemStatusBarMetrics::ID;
    assert_eq!(
        typed(id, &request(id, &[])),
        StatusBarCall::Metrics(CopySystemStatusBarMetrics)
    );
}
