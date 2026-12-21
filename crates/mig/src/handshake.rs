//! The routines of the connection handshake: what the client needs to get a connection and ask who it is.
//!
//! Layouts come from the Big Sur recording (`goal27-mig-paired` and `-2`, hex of every message
//! WindowServer received and built) and the disassembly of the server stubs and client stubs in
//! SkyLight 20G1443. Each routine says which fields are understood and which are copied from the
//! recording as constants, and with how many samples.

use sugarplum_models::{ConnectionId, MessageId, Pid, PortHandle, ReturnCode};
use zerocopy::little_endian::U32;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use crate::message::{Descriptor, Disposition, Message, MessageBuilder, MigError, NdrRecord};
use crate::routine::{ReplyMessage, RequestMessage};

/// A word the server sends or receives and nothing understands yet: its recorded values are kept so a
/// client sees what Big Sur's WindowServer sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownWord(pub u32);

/// The version of the server, which `GetCoreGraphicsServerVersion` reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerVersion(pub u32);

/// The three flag words of a `NewConnectionPort` request, copied from the client's call. They mean what
/// that call's caller meant and are not decoded. The 33 recordings show (0,0,1) for most apps, (1,0,0)
/// for the Dock, (0,1,0) for widget extensions and (0,0,0) for XPC services.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientFlags(pub [u32; 3]);

/// `GetSessionPort` (29010): the client asks for a send right to the session port.
///
/// The request is a bare 24-byte header: its only argument is the reply port. The reply
/// ([`GetSessionPortReply`]) is 40 bytes, complex, with one port descriptor. 139 of the 145 requests in the four recordings
/// got it; the other 6 got the 36-byte status reply 1000 (`kCGErrorFailure`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSessionPort;

impl RequestMessage for GetSessionPort {
    const ID: MessageId = MessageId(29010);

    fn decode(_: &Message<'_>) -> Result<Self, MigError> {
        Ok(Self)
    }

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::request(Self::ID).build()
    }
}

/// The reply to [`GetSessionPort`]: a send right to the session port (`MAKE_SEND`; the recorded name was
/// always the session port).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSessionPortReply;

impl ReplyMessage for GetSessionPortReply {
    type Request = GetSessionPort;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetSessionPort::ID)
            .port(PortHandle::SESSION, Disposition::MakeSend)
            .build()
    }
}

/// `GetCoreGraphicsServerVersion` (29000): the request is a bare 24-byte header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetCoreGraphicsServerVersion;

impl RequestMessage for GetCoreGraphicsServerVersion {
    const ID: MessageId = MessageId(29000);

    fn decode(_: &Message<'_>) -> Result<Self, MigError> {
        Ok(Self)
    }

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::request(Self::ID).build()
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

/// The reply to [`GetCoreGraphicsServerVersion`] (60 bytes, complex): a port descriptor with the
/// session's port (`MAKE_SEND`), the NDR record, then the three fields below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetCoreGraphicsServerVersionReply {
    /// The server version the client reads: 600 in all 24 recorded replies.
    pub version: ServerVersion,
    /// Constant zero in all 24 recordings, meaning unknown.
    pub unknown: UnknownWord,
    /// A byte copied from the session record (`+0x48`): 1 in all 24 recordings, meaning unknown. The
    /// recorded padding after it was uninitialized stack, and is sent as zero.
    pub session_flag: UnknownWord,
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

/// The start of a `NewConnectionPort` body: the NDR record and the inline array's offset and count.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ArrayHeader {
    ndr: NdrRecord,
    offset: U32,
    count: U32,
}

const _: () = assert!(size_of::<ArrayHeader>() == 16);

/// `NewConnectionPort` (29800): the client asks for a connection.
///
/// The request is complex, `0x44` bytes plus the padded string: one port descriptor, the port the server
/// later wakes the client on, sent `MOVE_SEND` (the stub refuses another disposition with
/// `MIG_TYPE_ERROR`); the NDR record; a `u32` zero (the inline array's offset, 33 of 33 recordings);
/// the bundle identifier's length including its NUL; the identifier, padded to four bytes; and three
/// `u32` flag words ([`ClientFlags`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewConnectionPort {
    /// The relay's handle for the event wakeup port.
    pub event_port: PortHandle,
    /// The client's bundle identifier.
    pub bundle: String,
    /// The flag words, carried and not used.
    pub flags: ClientFlags,
}

impl NewConnectionPort {
    /// The longest bundle identifier array the stub accepts.
    const MAX_ARRAY: usize = 1024;
}

impl RequestMessage for NewConnectionPort {
    /// The one request the relay treats specially: arriving on the session port, it makes the relay open
    /// a new socket and forward the request there instead of on its control socket. The reply decides
    /// whether the socket stays: if it names [`PortHandle::CONNECTION`] the relay creates the connection
    /// port for that socket, otherwise it closes the socket.
    const ID: MessageId = MessageId(29800);

    /// The stub replies [`MigError::BadArguments`] for the wrong descriptor count, an array that is too
    /// long, a size that does not fit it, or no NUL in it, and [`MigError::TypeError`] for a port that
    /// is not a moved send right.
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let [descriptor] = message.descriptors[..] else {
            return Err(MigError::BadArguments);
        };
        // One descriptor that is not a port is `MIG_TYPE_ERROR`, as the stub says.
        let Descriptor::Port {
            handle,
            disposition,
        } = descriptor
        else {
            return Err(MigError::TypeError);
        };
        if disposition != Disposition::MoveSend {
            return Err(MigError::TypeError);
        }
        let (array, rest) =
            ArrayHeader::read_from_prefix(message.body).map_err(|_| MigError::BadArguments)?;
        let count = array.count.get() as usize;
        let padded = count.next_multiple_of(4);
        if count > Self::MAX_ARRAY || rest.len() != padded + size_of::<[U32; 3]>() {
            return Err(MigError::BadArguments);
        }
        let (text, tail) = rest.split_at(padded);
        let text = &text[..count];
        let end = text
            .iter()
            .position(|&byte| byte == 0)
            .ok_or(MigError::BadArguments)?;
        let (flags, _) = <[U32; 3]>::read_from_prefix(tail).map_err(|_| MigError::BadArguments)?;
        Ok(Self {
            event_port: handle,
            bundle: String::from_utf8_lossy(&text[..end]).into_owned(),
            flags: ClientFlags(flags.map(U32::get)),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut text = self.bundle.as_bytes().to_vec();
        text.push(0);
        let array = ArrayHeader {
            ndr: NdrRecord::LITTLE_ENDIAN,
            offset: 0.into(),
            count: (text.len() as u32).into(),
        };
        text.resize(text.len().next_multiple_of(4), 0);
        let flags = self.flags.0.map(U32::new);
        MessageBuilder::request(Self::ID)
            .port(self.event_port, Disposition::MoveSend)
            .fixed(&array)
            .body(&text)
            .fixed(&flags)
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

/// The reply to [`NewConnectionPort`] (52 bytes, complex): a port descriptor for the connection port
/// (`MAKE_SEND`), the NDR record and the connection id.
///
/// On Big Sur the connection id is the connection port's name in WindowServer. Here it is whatever the
/// server chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewConnectionPortReply {
    /// The connection id.
    pub cid: ConnectionId,
}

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

/// `ConnectionGetPIDAndVersion` (29801): the request is 36 bytes, simple: the NDR record and the
/// connection id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectionGetPidAndVersion {
    /// The connection id, as `NewConnectionPort` replied it.
    pub cid: ConnectionId,
}

impl RequestMessage for ConnectionGetPidAndVersion {
    const ID: MessageId = MessageId(29801);

    /// The stub replies [`MigError::BadArguments`] if the body is too short.
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (body, _) =
            ConnectionBody::read_from_prefix(message.body).map_err(|_| MigError::BadArguments)?;
        Ok(Self {
            cid: ConnectionId(body.cid.get()),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let body = ConnectionBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            cid: self.cid.0.into(),
        };
        MessageBuilder::request(Self::ID).fixed(&body).build()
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

/// The reply to [`ConnectionGetPidAndVersion`] (44 bytes, simple): the NDR record, `RetCode` 0, then two
/// words.
///
/// The stub returns the two halves of one 64-bit field of its connection record; the client stores
/// the first as the pid (it matched the recorded process in 4 of 4 samples) and the second as a
/// "version". The second word's recorded values (2150, 2131, 4357, 4335) grow with the pid at a ratio of
/// 2.33 and are not understood.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectionGetPidAndVersionReply {
    /// The connection's process.
    pub pid: Pid,
    /// Not understood; the server sends 0.
    pub version: UnknownWord,
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_routine_is_in_the_table_under_its_name() {
        let name = |routine: Option<&crate::routine::Routine>| routine.map(|routine| routine.name);
        assert_eq!(name(GetSessionPort::routine()), Some("GetSessionPort"));
        assert_eq!(
            name(GetCoreGraphicsServerVersion::routine()),
            Some("GetCoreGraphicsServerVersion")
        );
        assert_eq!(
            name(NewConnectionPort::routine()),
            Some("NewConnectionPort")
        );
        assert_eq!(
            name(ConnectionGetPidAndVersion::routine()),
            Some("ConnectionGetPIDAndVersion")
        );
    }

    #[test]
    fn replies_carry_their_requests_id_plus_100() {
        let id = |reply: Vec<u8>| Message::parse(&reply).unwrap().header.id;
        assert_eq!(
            id(ReplyMessage::encode(&GetSessionPortReply)),
            MessageId(29110)
        );
        assert_eq!(
            id(ReplyMessage::encode(&NewConnectionPortReply {
                cid: ConnectionId(1)
            })),
            MessageId(29900)
        );
    }
}
