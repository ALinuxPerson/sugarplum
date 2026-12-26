//! How the hand-written replies about a connection's windows are encoded, and what the routines' replies are made of.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::replies::WordsRoutine;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::GetWindowListWithTagsReply;
use crate::{GetOnScreenWindowCount, GetWindowListWithTags};

impl ReplyMessage for GetWindowListWithTagsReply {
    type Request = GetWindowListWithTags;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetWindowListWithTags::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .list(&self.windows)
            .value(self.windows.len() as u32)
            .build()
    }
}

impl WordsRoutine for GetOnScreenWindowCount {
    const REPLY_WORDS: usize = 1;
}
