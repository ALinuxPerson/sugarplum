//! How the handshake replies are encoded.

use sugarplum_models::{PortHandle, ReturnCode};
use zerocopy::little_endian::U32;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::{
    ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersionReply, GetSessionPortReply,
    NewConnectionPortReply,
};
use crate::handshake::requests::{
    ConnectionGetPidAndVersion, GetCoreGraphicsServerVersion, GetSessionPort, NewConnectionPort,
};
use crate::handshake::{ServerVersion, UnknownWord};
use crate::message::{Disposition, MessageBuilder, NdrRecord};
use crate::routine::{ReplyMessage, RequestMessage};

impl ReplyMessage for GetSessionPortReply {
    type Request = GetSessionPort;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetSessionPort::ID)
            .port(PortHandle::SESSION, Disposition::MakeSend)
            .build()
    }
}

/// The body of the reply: the fields `_XGetCoreGraphicsServerVersion` stores at offsets 40 to 59.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct VersionBody {
    ndr: NdrRecord,
    version: U32,
    unknown: U32,
    session_flag: U32,
}

const _: () = assert!(size_of::<VersionBody>() == 20);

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
        let body = VersionBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            version: self.version.0.into(),
            unknown: self.unknown.0.into(),
            session_flag: self.session_flag.0.into(),
        };
        MessageBuilder::reply_to(GetCoreGraphicsServerVersion::ID)
            .port(PortHandle::SESSION, Disposition::MakeSend)
            .fixed(&body)
            .build()
    }
}

/// The body of the reply: the NDR record and the connection id.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ConnectionBody {
    ndr: NdrRecord,
    cid: U32,
}

const _: () = assert!(size_of::<ConnectionBody>() == 12);

impl ReplyMessage for NewConnectionPortReply {
    type Request = NewConnectionPort;

    fn encode(&self) -> Vec<u8> {
        let body = ConnectionBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            cid: self.cid.0.into(),
        };
        MessageBuilder::reply_to(NewConnectionPort::ID)
            .port(PortHandle::CONNECTION, Disposition::MakeSend)
            .fixed(&body)
            .build()
    }
}

/// The body of the reply: the NDR record, `RetCode`, and the two words.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct PidBody {
    ndr: NdrRecord,
    ret_code: zerocopy::little_endian::I32,
    pid: U32,
    version: U32,
}

const _: () = assert!(size_of::<PidBody>() == 20);

impl ReplyMessage for ConnectionGetPidAndVersionReply {
    type Request = ConnectionGetPidAndVersion;

    fn encode(&self) -> Vec<u8> {
        let body = PidBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            pid: self.pid.0.into(),
            version: self.version.0.into(),
        };
        MessageBuilder::reply_to(ConnectionGetPidAndVersion::ID)
            .fixed(&body)
            .build()
    }
}
