//! How the replies to the requests of a window's backing are encoded.

use zerocopy::little_endian::{U32, U64};
use zerocopy::{Immutable, IntoBytes, KnownLayout};

use super::{GetWindowBackingInfoReply, GetWindowBackingPortReply};
use crate::backing::requests::{GetWindowBackingInfo, GetWindowBackingPort};
use crate::message::{Disposition, MessageBuilder, NdrRecord};
use crate::routine::{ReplyMessage, RequestMessage};

impl ReplyMessage for GetWindowBackingInfoReply {
    type Request = GetWindowBackingInfo;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetWindowBackingInfo::ID)
            .port(self.info, Disposition::MoveSend)
            .build()
    }
}

/// The body of [`GetWindowBackingPortReply`], after its port descriptor.
#[repr(C)]
#[derive(IntoBytes, Immutable, KnownLayout)]
struct BackingPortBody {
    ndr: NdrRecord,
    size: U64,
    row_bytes: U32,
    has_alpha: u8,
    pad: [u8; 3],
}

impl ReplyMessage for GetWindowBackingPortReply {
    type Request = GetWindowBackingPort;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetWindowBackingPort::ID)
            .port(self.pixels, Disposition::MoveSend)
            .fixed(&BackingPortBody {
                ndr: NdrRecord::LITTLE_ENDIAN,
                size: self.size.into(),
                row_bytes: self.row_bytes.0.into(),
                has_alpha: u8::from(self.has_alpha),
                pad: [0; 3],
            })
            .build()
    }
}
