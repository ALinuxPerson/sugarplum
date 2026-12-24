//! The replies about Spaces that have no type of their own.

use sugarplum_models::{SpaceId, SpaceType};

use crate::message::MessageBuilder;
use crate::routine::{ReplyMessage, RequestMessage};
use crate::spaces::requests::{ManagedDisplayGetCurrentSpace, SpaceCopyName, SpaceGetType};
use crate::window::WordsReply;

/// The most bytes of a name in the reply to [`SpaceCopyName`], with its NUL.
const MAX_SPACE_NAME: usize = 0x400;

/// The reply to [`SpaceCopyName`]: a status of 0 and the name as an inline string, 48 bytes for the empty name every sample
/// has. A name too long for the server's buffer (0x400 bytes with the NUL) is cut.
#[must_use]
pub fn space_name_reply(name: &str) -> Vec<u8> {
    MessageBuilder::reply_to(SpaceCopyName::ID)
        .ndr()
        .value(sugarplum_models::ReturnCode::SUCCESS.0)
        .string(&name[..name.floor_char_boundary(MAX_SPACE_NAME - 1)])
        .build()
}

/// The reply to [`SpaceGetType`], 40 bytes: a status of 0 and the type.
#[must_use]
pub fn space_type_reply(kind: SpaceType) -> Vec<u8> {
    let kind = i32::from(kind).cast_unsigned();
    ReplyMessage::encode(&WordsReply::<SpaceGetType, 1>::new([kind]))
}

/// The reply to [`ManagedDisplayGetCurrentSpace`], 44 bytes: a status of 0 and the Space.
#[must_use]
pub fn current_space_reply(space: SpaceId) -> Vec<u8> {
    let words = [space.0 as u32, (space.0 >> 32) as u32];
    ReplyMessage::encode(&WordsReply::<ManagedDisplayGetCurrentSpace, 2>::new(words))
}
