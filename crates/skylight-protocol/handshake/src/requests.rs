//! The handshake requests.

mod impls;

use sugarplum_models::{ConnectionId, PortHandle};
use sugarplum_skylight_protocol_base::request;

use super::ClientFlags;
use crate::replies::{
    ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersionReply, GetSessionPortReply,
};

request! {
    /// `GetSessionPort` (29010): the client asks for a send right to the session port.
    ///
    /// - **Request:** service port, a bare 24-byte header: its only argument is the reply port.
    /// - **Reply:** [`GetSessionPortReply`](super::GetSessionPortReply), or status 1000 (`kCGErrorFailure`).
    /// - **Samples:** 145. 139 got the port, and the other 6 the 36-byte status reply 1000.
    GetSessionPort = 29010 -> GetSessionPortReply
}

request! {
    /// `GetCoreGraphicsServerVersion` (29000): the server's version.
    ///
    /// - **Request:** service and session ports, a bare 24-byte header.
    /// - **Reply:** [`GetCoreGraphicsServerVersionReply`](super::GetCoreGraphicsServerVersionReply).
    /// - **Samples:** 51.
    GetCoreGraphicsServerVersion = 29000 -> GetCoreGraphicsServerVersionReply
}

/// `NewConnectionPort` (29800): the client asks for a connection.
///
/// - **Request:** session port, complex, `0x44` bytes plus the padded string: one port descriptor, the port the server
///   later wakes the client on, sent `MOVE_SEND` (the stub refuses another disposition with `MIG_TYPE_ERROR`); the NDR
///   record; a `u32` zero (the inline array's offset); the bundle identifier's length including its NUL; the
///   identifier, padded to four bytes; and three `u32` flag words ([`ClientFlags`]).
/// - **Reply:** [`NewConnectionPortReply`](super::NewConnectionPortReply).
/// - **Samples:** 69. The array's offset is 0 in all.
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
    /// `ConnectionGetPIDAndVersion` (29801): the process behind a connection id.
    ///
    /// - **Request:** session port, simple, 36 bytes: the NDR record and the connection id.
    /// - **Reply:** [`ConnectionGetPidAndVersionReply`](super::ConnectionGetPidAndVersionReply).
    /// - **Samples:** 8.
    #[derive(Copy, Eq)]
    ConnectionGetPidAndVersion = 29801 -> ConnectionGetPidAndVersionReply {
        /// The connection id, as `NewConnectionPort` replied it.
        cid: ConnectionId,
    }
}
