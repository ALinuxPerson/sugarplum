//! Values the Mach relay's messages and WindowServer's MIG handlers share.

use serde::{Deserialize, Serialize};

/// How the client of a relay memory object may map it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MemoryAccess {
    /// The client's mapping can be written as well as read: the object's own entry is handed out.
    ReadWrite,
    /// The client can map the pages read-only: a read-only entry is handed out.
    ReadOnly,
}

/// The port a request arrived on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PortKind {
    /// The bootstrap service port, `com.apple.windowserver.active`.
    Service,
    /// The relay's session port.
    Session,
    /// A connection port.
    Connection,
}
