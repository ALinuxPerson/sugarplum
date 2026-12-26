//! How a Space's name is encoded, and what the routines' replies are made of.

use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::replies::ArrayRoutine;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::SpaceCopyNameReply;
use super::helpers::MAX_SPACE_NAME;
use crate::requests::{
    CopyManagedDisplaySpaces, CopySpaces, CopySpacesForWindows, CopyWindowsWithOptionsAndTags,
    SpaceCopyManagedShape, SpaceCopyName,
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

// The count is the number of `u64` ids: 1 for 8 bytes in 50 of 50 replies.
impl ArrayRoutine for CopySpaces {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}

// The count is the number of `u64` ids: 1 for 8 bytes in 38 of 42 replies, 0 for none in 4.
impl ArrayRoutine for CopySpacesForWindows {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}
