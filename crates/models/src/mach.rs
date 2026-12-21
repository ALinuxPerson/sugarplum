//! Values the Mach relay's socket protocol and WindowServer's MIG handlers share.

use num_enum::{IntoPrimitive, TryFromPrimitive};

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
