//! The replies to the handshake requests.

mod impls;
mod raw;

use sugarplum_models::{ConnectionId, Pid};

use super::{ServerVersion, UnknownWord};

/// The reply to [`GetSessionPort`](super::GetSessionPort): a send right to the session port (`MAKE_SEND`; the recorded name was
/// always the session port).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSessionPortReply;

/// The reply to [`GetCoreGraphicsServerVersion`](super::GetCoreGraphicsServerVersion) (60 bytes, complex): a port descriptor with the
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

/// The reply to [`NewConnectionPort`](super::NewConnectionPort) (52 bytes, complex): a port descriptor for the connection port
/// (`MAKE_SEND`), the NDR record and the connection id.
///
/// On Big Sur the connection id is the connection port's name in WindowServer. Here it is whatever the
/// server chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewConnectionPortReply {
    /// The connection id.
    pub cid: ConnectionId,
}

/// The reply to [`ConnectionGetPidAndVersion`](super::ConnectionGetPidAndVersion) (44 bytes, simple): the NDR record, `RetCode` 0, then two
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
