//! How the revealed menu bar's bounds are encoded, and what the routines' replies are made of.

use zerocopy::IntoBytes;
use zerocopy::little_endian::F64;

use super::GetRevealedMenuBarBoundsReply;
use crate::message::MessageBuilder;
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::ArrayRoutine;
use crate::spaces::requests::{
    CopyWindowsWithOptionsAndTags, GetRevealedMenuBarBounds, ManagedDisplayGetCurrentSpace,
    SpaceGetType,
};
use crate::window::WordsRoutine;

// The count is the number of `u32` ids: 0, 1 or 2 in the recorded replies.
impl ArrayRoutine for CopyWindowsWithOptionsAndTags {
    const BYTES_PER_COUNT: usize = size_of::<u32>();
}

impl WordsRoutine for SpaceGetType {
    const REPLY_WORDS: usize = 1;
}
impl WordsRoutine for ManagedDisplayGetCurrentSpace {
    const REPLY_WORDS: usize = 2;
}

impl ReplyMessage for GetRevealedMenuBarBoundsReply {
    type Request = GetRevealedMenuBarBounds;

    fn encode(&self) -> Vec<u8> {
        let rect = self
            .bounds
            .map_or([f64::INFINITY, f64::INFINITY, 0.0, 0.0], |bounds| {
                [
                    bounds.origin.x.into(),
                    bounds.origin.y.into(),
                    bounds.size.width.into(),
                    bounds.size.height.into(),
                ]
            });
        MessageBuilder::reply_to(GetRevealedMenuBarBounds::ID)
            .ndr()
            .value(sugarplum_models::ReturnCode::SUCCESS.0)
            .body(rect.map(F64::new).as_bytes())
            .build()
    }
}
