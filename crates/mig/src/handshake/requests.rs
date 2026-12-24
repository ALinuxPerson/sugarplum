//! The handshake requests.

mod impls;

use sugarplum_models::{ConnectionId, PortHandle};

use super::ClientFlags;
use crate::macros::request;

request! {
    /// `GetSessionPort` (29010): the client asks for a send right to the session port.
    ///
    /// The request is a bare 24-byte header: its only argument is the reply port. The reply
    /// ([`GetSessionPortReply`](super::GetSessionPortReply)) is 40 bytes, complex, with one port descriptor. 139 of the 145 requests in the four recordings
    /// got it; the other 6 got the 36-byte status reply 1000 (`kCGErrorFailure`).
    GetSessionPort = 29010
}

request! {
    /// `GetCoreGraphicsServerVersion` (29000): the request is a bare 24-byte header.
    GetCoreGraphicsServerVersion = 29000
}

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

request! {
    /// `ConnectionGetPIDAndVersion` (29801): the request is 36 bytes, simple: the NDR record and the
    /// connection id.
    #[derive(Copy, Eq)]
    ConnectionGetPidAndVersion = 29801 {
        /// The connection id, as `NewConnectionPort` replied it.
        cid: ConnectionId,
    }
}
