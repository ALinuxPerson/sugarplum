//! How the hand-written replies about the order of the windows are encoded, and what the routines' replies are made of.

use sugarplum_skylight_protocol_base::replies::WordsRoutine;
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::OrderingGroupReply;
use crate::helpers::window_ids_reply;
use crate::{BlockWindowOrdering, GetWindowOrderingGroup};

impl ReplyMessage for OrderingGroupReply {
    type Request = GetWindowOrderingGroup;

    fn encode(&self) -> Vec<u8> {
        window_ids_reply::<GetWindowOrderingGroup>(&self.windows)
    }
}

impl WordsRoutine for BlockWindowOrdering {
    const REPLY_WORDS: usize = 1;
}
