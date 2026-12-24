//! The bodies of the handshake replies as they are laid out, and the encoding of the replies that have one.

use sugarplum_models::{PortHandle, ReturnCode};
use zerocopy::little_endian::{I32, U32};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::{
    ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersionReply, NewConnectionPortReply,
};
use crate::handshake::requests::{
    ConnectionGetPidAndVersion, GetCoreGraphicsServerVersion, NewConnectionPort,
};
use crate::message::{Disposition, MessageBuilder, NdrRecord};
use crate::routine::{ReplyMessage, RequestMessage};

/// The body of [`GetCoreGraphicsServerVersionReply`]: the fields `_XGetCoreGraphicsServerVersion` stores at offsets 40 to 59.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct VersionBody {
    ndr: NdrRecord,
    version: U32,
    unknown: U32,
    session_flag: U32,
}
const _: () = assert!(size_of::<VersionBody>() == 20);

impl From<&GetCoreGraphicsServerVersionReply> for VersionBody {
    fn from(reply: &GetCoreGraphicsServerVersionReply) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            version: reply.version.0.into(),
            unknown: reply.unknown.0.into(),
            session_flag: reply.session_flag.0.into(),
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

/// The body of [`NewConnectionPortReply`]: the NDR record and the connection id.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ConnectionBody {
    ndr: NdrRecord,
    cid: U32,
}
const _: () = assert!(size_of::<ConnectionBody>() == 12);

impl From<&NewConnectionPortReply> for ConnectionBody {
    fn from(reply: &NewConnectionPortReply) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            cid: reply.cid.0.into(),
        }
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

/// The body of [`ConnectionGetPidAndVersionReply`]: the NDR record, `RetCode`, and the two words.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct PidBody {
    ndr: NdrRecord,
    ret_code: I32,
    pid: U32,
    version: U32,
}
const _: () = assert!(size_of::<PidBody>() == 20);

impl From<&ConnectionGetPidAndVersionReply> for PidBody {
    fn from(reply: &ConnectionGetPidAndVersionReply) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            pid: reply.pid.0.into(),
            version: reply.version.0.into(),
        }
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
