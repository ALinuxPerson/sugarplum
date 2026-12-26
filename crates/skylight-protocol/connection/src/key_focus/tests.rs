use sugarplum_models::{KeyFocusId, KeyFocusOptions, ProcessSerialNumber};
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::*;
use crate::tests::{assert_recorded, words};

#[test]
fn the_whole_reply_of_the_key_focus_process() {
    let psn = ProcessSerialNumber {
        high: 1,
        low: 0x34034,
    };
    let bytes = |low, flag| {
        [0, 48, 0, 0, 0, 29439, 0, 1, 0, 1, low, flag]
            .map(u32::to_le_bytes)
            .concat()
    };
    assert_eq!(
        GetKeyFocusProcessReply {
            psn,
            has_focus: true
        }
        .encode(),
        bytes(0x34034, 1)
    );
    assert_eq!(
        GetKeyFocusProcessReply {
            psn,
            has_focus: false
        }
        .encode(),
        bytes(0x34034, 0)
    );
}

#[test]
fn taking_and_releasing_the_keys_is_as_recorded() {
    let options = KeyFocusOptions::PERSISTS | KeyFocusOptions::RESUMES;
    let steal = StealKeyFocusReturningID { options };
    assert_recorded(&steal, &[0x880]);
    let options = options | KeyFocusOptions::NOT_TYPING;
    assert_recorded(&StealKeyFocusReturningID { options }, &[0xc80]);
    // A bit without a name is kept. This one is in no recording.
    let options = options | KeyFocusOptions::from_bits_retain(0x1);
    assert_recorded(&StealKeyFocusReturningID { options }, &[0xc81]);
    let id = KeyFocusId(101);
    let taken = ReplyMessage::encode(&StealKeyFocusReturningIDReply { id });
    assert_eq!((taken.len(), words(&taken)), (40, vec![0, 0x65]));
    assert_recorded(&ReleaseKeyFocusWithID { id }, &[0x65]);
}
