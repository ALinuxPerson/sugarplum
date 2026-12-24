//! The bodies of the window replies as they are laid out.

use zerocopy::little_endian::U32;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::CreateWindowReply;
use crate::message::NdrRecord;

/// `NDR`, then `CreateWindow`'s reply fields after its port descriptor.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct CreateReplyBody {
    ndr: NdrRecord,
    wid: U32,
    connection: U32,
    unknown: U32,
    one: U32,
    color_space: U32,
}
const _: () = assert!(size_of::<CreateReplyBody>() == 28);

impl From<&CreateWindowReply> for CreateReplyBody {
    fn from(reply: &CreateWindowReply) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            wid: reply.wid.0.into(),
            connection: reply.connection.0.into(),
            unknown: reply.unknown.into(),
            one: reply.one.into(),
            color_space: reply.color_space.0.into(),
        }
    }
}
