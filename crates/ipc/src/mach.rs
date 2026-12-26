//! The relay envelope: how Big Sur's Mach messages travel on the socket between the Mach relay (a process
//! inside Darling that owns the real ports) and WindowServer.
//!
//! The payload of a request or reply ([`ClientMessage::MachRequest`](crate::ClientMessage::MachRequest),
//! [`ServerMessage::MachReply`](crate::ServerMessage::MachReply)) is the Mach message from its header to the end of its
//! body, then a blob with the contents of its out-of-line regions. The relay has turned each port right into a
//! [`PortHandle`](sugarplum_models::PortHandle) and each out-of-line region into an offset in the blob. What the message
//! means, and its layout, is in `sugarplum-skylight-protocol`.
//!
//! A request has a token when the message had a reply port, and then the reply must carry it. A reply may name
//! [`PortHandle::SESSION`](sugarplum_models::PortHandle::SESSION) and
//! [`PortHandle::CONNECTION`](sugarplum_models::PortHandle::CONNECTION) for the relay's own ports.
//!
//! The relay also tells LaunchServices which app is in front, because WindowServer runs outside Darling:
//! [`ServerMessage::MachFrontApp`](crate::ServerMessage::MachFrontApp), answered with a [`FrontAppOutcome`].

use serde::{Deserialize, Serialize};
use sugarplum_models::ReturnCode;

/// The longest payload of a Mach request or reply, and the most bytes of a memory object read or written at once.
pub const MAX_PAYLOAD_LEN: usize = 16 * 1024 * 1024;

/// What became of a front app report ([`ServerMessage::MachFrontApp`](crate::ServerMessage::MachFrontApp)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrontAppOutcome {
    /// LaunchServices was told, and this is its status: [`ReturnCode::SUCCESS`] if it took the report.
    Told(ReturnCode),
    /// A newer report came before this one was passed on, so LaunchServices was told of the newer one only.
    Superseded,
    /// LaunchServices could not be called.
    Unavailable,
}
