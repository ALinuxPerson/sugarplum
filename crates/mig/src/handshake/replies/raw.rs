//! The bodies of the handshake replies as they are laid out.

use sugarplum_models::ReturnCode;
use zerocopy::little_endian::{I32, U32};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::{
    ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersionReply, NewConnectionPortReply,
};
use crate::message::NdrRecord;

/// The body of [`GetCoreGraphicsServerVersionReply`]: the fields `_XGetCoreGraphicsServerVersion` stores at offsets 40 to 59.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct VersionBody {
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

/// The body of [`NewConnectionPortReply`]: the NDR record and the connection id.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct ConnectionBody {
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

/// The body of [`ConnectionGetPidAndVersionReply`]: the NDR record, `RetCode`, and the two words.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct PidBody {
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
