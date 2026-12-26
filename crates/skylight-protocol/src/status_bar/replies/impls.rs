//! How a preferred position is encoded, and the unit of the metrics' count.

use crate::body::Field;
use crate::formats::plist::Plist;
use crate::routine::ReplyMessage;
use crate::session::ArrayRoutine;
use crate::status_bar::replies::PreferredPositionReply;
use crate::status_bar::requests::{
    CopySystemStatusBarMetrics, SystemStatusBarGetWindowPreferredPosition,
};
use crate::transaction::NO_PREFERRED_POSITION;
use crate::window::{WordsReply, WordsRoutine};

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
