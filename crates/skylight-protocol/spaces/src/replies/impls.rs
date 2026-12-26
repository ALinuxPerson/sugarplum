//! How the revealed menu bar's bounds are encoded, and what the routines' replies are made of.

use sugarplum_skylight_protocol_base::body::double_rect;
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::replies::{ArrayRoutine, WordsRoutine};
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};
use zerocopy::little_endian::F64;

use super::GetRevealedMenuBarBoundsReply;
use crate::requests::{
    CopyActiveMenuBarDisplayIdentifier, CopyManagedDisplaySpaces, CopyWindowsWithOptionsAndTags,
    GetRevealedMenuBarBounds, ManagedDisplayGetCurrentSpace, SpaceCopyManagedShape, SpaceGetType,
};

// The count is the number of `u32` ids: 0, 1 or 2 in the recorded replies.
impl ArrayRoutine for CopyWindowsWithOptionsAndTags {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = size_of::<u32>();
}

// The count is the byte length: 36 in the recorded reply.
impl ArrayRoutine for SpaceCopyManagedShape {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = 1;
}

// The count is the byte length: 214 in 3 of 3 replies.
impl ArrayRoutine for CopyManagedDisplaySpaces {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}

// The count is the byte length: 80 in the recorded reply.
impl ArrayRoutine for CopyActiveMenuBarDisplayIdentifier {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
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
        let rect = self.bounds.map_or(
            [f64::INFINITY, f64::INFINITY, 0.0, 0.0].map(F64::new),
            double_rect,
        );
        MessageBuilder::reply_to(GetRevealedMenuBarBounds::ID)
            .ndr()
            .value(sugarplum_models::ReturnCode::SUCCESS.0)
            .fixed(&rect)
            .build()
    }
}
