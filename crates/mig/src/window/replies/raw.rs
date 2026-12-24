//! The body of the reply to `CreateWindow` as it is laid out, and how the reply is encoded.

use zerocopy::little_endian::U32;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::CreateWindowReply;
use crate::message::{Disposition, MessageBuilder, NdrRecord};
use crate::routine::{ReplyMessage, RequestMessage};
use crate::window::requests::CreateWindow;

/// `NDR`, then `CreateWindow`'s reply fields after its port descriptor.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct CreateReplyBody {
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

impl ReplyMessage for CreateWindowReply {
    type Request = CreateWindow;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(CreateWindow::ID)
            .port(self.state, Disposition::MoveSend)
            .fixed(&CreateReplyBody::from(self))
            .build()
    }
}
