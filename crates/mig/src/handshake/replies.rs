//! The replies to the handshake requests.

mod impls;

use sugarplum_models::{ConnectionId, Pid};

use super::requests::{
    ConnectionGetPidAndVersion, GetCoreGraphicsServerVersion, NewConnectionPort,
};
use super::{ServerVersion, UnknownWord};
use crate::macros::reply;

/// The reply to [`GetSessionPort`](super::GetSessionPort): a send right to the session port (`MAKE_SEND`; the recorded name was
/// always the session port).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSessionPortReply;

reply! {
    /// The reply to [`GetCoreGraphicsServerVersion`](super::GetCoreGraphicsServerVersion) (60 bytes, complex): a port descriptor with the
    /// session's port (`MAKE_SEND`), the NDR record, then the three fields below.
    GetCoreGraphicsServerVersionReply for GetCoreGraphicsServerVersion, 60 bytes
    fixed ports { SESSION: MakeSend }
    body {
        /// The server version the client reads: 600 in all 24 recorded replies.
        version: ServerVersion,
        /// Constant zero in all 24 recordings, meaning unknown.
        unknown: UnknownWord,
        /// A byte copied from the session record (`+0x48`): 1 in all 24 recordings, meaning unknown. The
        /// recorded padding after it was uninitialized stack, and is sent as zero.
        session_flag: UnknownWord,
    }
}

reply! {
    /// The reply to [`NewConnectionPort`](super::NewConnectionPort) (52 bytes, complex): a port descriptor for the connection port
    /// (`MAKE_SEND`), the NDR record and the connection id.
    ///
    /// On Big Sur the connection id is the connection port's name in WindowServer. Here it is whatever the
    /// server chooses.
    NewConnectionPortReply for NewConnectionPort, 52 bytes
    fixed ports { CONNECTION: MakeSend }
    body {
        /// The connection id.
        cid: ConnectionId,
    }
}

reply! {
    /// The reply to [`ConnectionGetPidAndVersion`](super::ConnectionGetPidAndVersion) (44 bytes, simple): the NDR record, `RetCode` 0, then two
    /// words.
    ///
    /// The stub returns the two halves of one 64-bit field of its connection record; the client stores
    /// the first as the pid (it matched the recorded process in 4 of 4 samples) and the second as a
    /// "version". The second word's recorded values (2150, 2131, 4357, 4335) grow with the pid at a ratio of
    /// 2.33 and are not understood.
    ConnectionGetPidAndVersionReply for ConnectionGetPidAndVersion, 44 bytes
    status body {
        /// The connection's process.
        pid: Pid,
        /// Not understood; the server sends 0.
        version: UnknownWord,
    }
}
