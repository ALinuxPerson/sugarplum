//! How a Space's name and the revealed menu bar's bounds are encoded, and what the routines' replies are made of.

use sugarplum_skylight_protocol_base::body::double_rect;
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::replies::ArrayRoutine;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};
use zerocopy::little_endian::F64;

use super::helpers::MAX_SPACE_NAME;
use super::{GetRevealedMenuBarBoundsReply, SpaceCopyNameReply};
use crate::requests::{
    CopyActiveMenuBarDisplayIdentifier, CopyManagedDisplaySpaces, CopyWindowsWithOptionsAndTags,
    GetRevealedMenuBarBounds, SpaceCopyManagedShape, SpaceCopyName,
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

impl ReplyMessage for SpaceCopyNameReply {
    type Request = SpaceCopyName;

    fn encode(&self) -> Vec<u8> {
        let end = self.name.floor_char_boundary(MAX_SPACE_NAME - 1);
        MessageBuilder::reply_to(SpaceCopyName::ID)
            .ndr()
            .value(sugarplum_models::ReturnCode::SUCCESS.0)
            .string(&self.name[..end])
            .build()
    }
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
