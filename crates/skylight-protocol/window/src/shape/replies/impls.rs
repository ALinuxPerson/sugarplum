//! How the hand-written replies about the shape of a window are encoded, and what the routines' replies are made of.

use sugarplum_skylight_protocol_base::replies::{WordsReply, WordsRoutine};
use sugarplum_skylight_protocol_base::routine::ReplyMessage;

use super::ShapeBoundsReply;
use crate::GetWindowShapeBounds;

impl ReplyMessage for ShapeBoundsReply {
    type Request = GetWindowShapeBounds;

    fn encode(&self) -> Vec<u8> {
        let word = |value: i32| u32::from_le_bytes(value.to_le_bytes());
        ReplyMessage::encode(&WordsReply::<GetWindowShapeBounds, 4>::new([
            word(self.rect.origin.x),
            word(self.rect.origin.y),
            self.rect.size.width,
            self.rect.size.height,
        ]))
    }
}

impl WordsRoutine for GetWindowShapeBounds {
    const REPLY_WORDS: usize = 4;
}
