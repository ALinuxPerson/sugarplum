//! How the hand-written replies about the look of a window are encoded, and what the routines' replies are made of.

use sugarplum_skylight_protocol_base::body::Field;
use sugarplum_skylight_protocol_base::replies::{WordsReply, WordsRoutine};
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::ResolutionReply;
use crate::{GetWindowDepth, GetWindowResolution};

impl ReplyMessage for ResolutionReply {
    type Request = GetWindowResolution;

    fn encode(&self) -> Vec<u8> {
        ReplyMessage::encode(&WordsReply::<GetWindowResolution, 1>::new([self
            .resolution
            .word()]))
    }
}

impl WordsRoutine for GetWindowResolution {
    const REPLY_WORDS: usize = 1;
}

impl WordsRoutine for GetWindowDepth {
    const REPLY_WORDS: usize = 1;
}
