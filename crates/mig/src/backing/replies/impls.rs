//! How the reply that names a window's info page is encoded.

use super::GetWindowBackingInfoReply;
use crate::backing::requests::GetWindowBackingInfo;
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
