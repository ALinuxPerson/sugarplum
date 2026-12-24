//! How the handshake replies are encoded.

use sugarplum_models::PortHandle;

use super::raw::{ConnectionBody, PidBody, VersionBody};
use super::{
    ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersionReply, GetSessionPortReply,
    NewConnectionPortReply,
};
use crate::handshake::requests::{
    ConnectionGetPidAndVersion, GetCoreGraphicsServerVersion, GetSessionPort, NewConnectionPort,
};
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

impl ReplyMessage for GetCoreGraphicsServerVersionReply {
    type Request = GetCoreGraphicsServerVersion;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetCoreGraphicsServerVersion::ID)
            .port(PortHandle::SESSION, Disposition::MakeSend)
            .fixed(&VersionBody::from(self))
            .build()
    }
}

impl ReplyMessage for NewConnectionPortReply {
    type Request = NewConnectionPort;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(NewConnectionPort::ID)
            .port(PortHandle::CONNECTION, Disposition::MakeSend)
            .fixed(&ConnectionBody::from(self))
            .build()
    }
}

impl ReplyMessage for ConnectionGetPidAndVersionReply {
    type Request = ConnectionGetPidAndVersion;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(ConnectionGetPidAndVersion::ID)
            .fixed(&PidBody::from(self))
            .build()
    }
}
