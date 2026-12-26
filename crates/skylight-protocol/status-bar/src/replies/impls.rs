//! How a preferred position is encoded, and the unit of the metrics' count.

use sugarplum_skylight_protocol_base::body::Field;
use sugarplum_skylight_protocol_base::fields::NO_PREFERRED_POSITION;
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::replies::{ArrayRoutine, WordsReply, WordsRoutine};
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use crate::replies::PreferredPositionReply;
use crate::requests::{CopySystemStatusBarMetrics, SystemStatusBarGetWindowPreferredPosition};

impl WordsRoutine for SystemStatusBarGetWindowPreferredPosition {
    const REPLY_WORDS: usize = 1;
}

impl ReplyMessage for PreferredPositionReply {
    type Request = SystemStatusBarGetWindowPreferredPosition;

    fn encode(&self) -> Vec<u8> {
        let position = self
            .position
            .map_or(NO_PREFERRED_POSITION, |position| position.get());
        ReplyMessage::encode(&WordsReply::<Self::Request, 1>::new([position.word()]))
    }
}

// The count is the byte length: 226 in 11 of 11 replies.
impl ArrayRoutine for CopySystemStatusBarMetrics {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}
