//! The body of the reply that names a window's pixels as it is laid out, and how the reply is encoded.

use zerocopy::little_endian::{U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::GetWindowBackingPortReply;
use crate::backing::requests::GetWindowBackingPort;
use crate::message::{Disposition, MessageBuilder, NdrRecord};
use crate::routine::{ReplyMessage, RequestMessage};

/// The body of [`GetWindowBackingPortReply`], after its port descriptor.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct BackingPortBody {
    ndr: NdrRecord,
    size: U64,
    row_bytes: U32,
    has_alpha: u8,
    pad: [u8; 3],
}
const _: () = assert!(size_of::<BackingPortBody>() == 24);

impl From<&GetWindowBackingPortReply> for BackingPortBody {
    fn from(reply: &GetWindowBackingPortReply) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            size: reply.size.into(),
            row_bytes: reply.row_bytes.0.into(),
            has_alpha: reply.has_alpha.into(),
            pad: [0; 3],
        }
    }
}

impl ReplyMessage for GetWindowBackingPortReply {
    type Request = GetWindowBackingPort;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetWindowBackingPort::ID)
            .port(self.pixels, Disposition::MoveSend)
            .fixed(&BackingPortBody::from(self))
            .build()
    }
}
