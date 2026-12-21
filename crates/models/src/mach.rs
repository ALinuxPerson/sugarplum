//! Values the Mach relay's socket protocol and WindowServer's MIG handlers share.

use num_enum::{IntoPrimitive, TryFromPrimitive};

/// How the client of a relay memory object may map it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, IntoPrimitive, TryFromPrimitive)]
#[repr(u32)]
pub enum MemoryAccess {
    /// The client's mapping can be written as well as read: the object's own entry is handed out. Zero on the wire,
    /// which is what every `MachMemoryCreate` frame had before the access was a field.
    ReadWrite = 0,
    /// The client can map the pages read-only: a read-only entry is handed out.
    ReadOnly = 1,
}

/// The port a request arrived on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, IntoPrimitive, TryFromPrimitive)]
#[repr(u32)]
pub enum PortKind {
    /// The bootstrap service port, `com.apple.windowserver.active`.
    Service = 0,
    /// The relay's session port.
    Session = 1,
    /// A connection port.
    Connection = 2,
}
