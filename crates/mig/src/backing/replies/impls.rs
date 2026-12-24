//! How the replies to the requests of a window's backing are encoded.

use super::raw::BackingPortBody;
use super::{GetWindowBackingInfoReply, GetWindowBackingPortReply};
use crate::backing::requests::{GetWindowBackingInfo, GetWindowBackingPort};
use crate::message::{Disposition, MessageBuilder};
use crate::routine::{ReplyMessage, RequestMessage};

impl ReplyMessage for GetWindowBackingInfoReply {
    type Request = GetWindowBackingInfo;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetWindowBackingInfo::ID)
            .port(self.info, Disposition::MoveSend)
            .build()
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
