//! How the session port reply is encoded, and the version the server answers by default.

use sugarplum_models::PortHandle;

use super::{GetCoreGraphicsServerVersionReply, GetSessionPortReply};
use crate::handshake::requests::GetSessionPort;
use crate::handshake::{ServerVersion, UnknownWord};
use crate::message::{Disposition, MessageBuilder};
use crate::routine::{ReplyMessage, RequestMessage};

impl ReplyMessage for GetSessionPortReply {
    type Request = GetSessionPort;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetSessionPort::ID)
            .port(PortHandle::SESSION, Disposition::MakeSend)
            .build()
    }
}

impl Default for GetCoreGraphicsServerVersionReply {
    fn default() -> Self {
        Self {
            version: ServerVersion(600),
            unknown: UnknownWord(0),
            session_flag: UnknownWord(1),
        }
    }
}
