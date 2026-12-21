//! Newtypes for identifiers, so one kind of number or UUID cannot stand in for another.

use std::str::FromStr;

use uuid::Uuid;

macro_rules! newtype {
    ($(#[$doc:meta])* $name:ident($inner:ty)) => {
        $(#[$doc])*
        // `Debug` and `Display` print the bare number, which log readers rely on.
        #[derive(
            Clone,
            Copy,
            Default,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            derive_more::Debug,
            derive_more::Display,
            derive_more::From,
            derive_more::Into,
            serde::Serialize,
            serde::Deserialize,
        )]
        #[debug("{_0}")]
        #[serde(transparent)]
        #[repr(transparent)]
        pub struct $name(pub $inner);
    };
}

pub(crate) use newtype;

newtype! {
    /// A process ID, as the Linux host numbers it.
    Pid(u32)
}
newtype! {
    /// A window number, global to a WindowServer session. Zero names no window.
    WindowId(u32)
}
newtype! {
    /// The ID WindowServer gives each client socket.
    ConnectionId(u32)
}
newtype! {
    /// A request's sequence number. Zero asks for no reply.
    Seq(u32)
}
newtype! {
    /// A `CGDirectDisplayID`.
    DisplayId(u32)
}
newtype! {
    /// A Spaces ID (`CGSSpaceID`).
    SpaceId(u64)
}
newtype! {
    /// A `CAContext`'s `contextId`. Zero names no context.
    ContextId(u32)
}

impl WindowId {
    /// No window.
    pub const NONE: Self = Self(0);
    /// The menu bar window WindowServer owns, which is number 3 on macOS too. Presses on the bar are
    /// events for it. Numbers handed out to apps start well above.
    pub const MENU_BAR: Self = Self(3);
}

impl DisplayId {
    /// The only display.
    pub const MAIN: Self = Self(1);
}

impl SpaceId {
    /// The first user Space, which always exists.
    pub const USER: Self = Self(1);
}

impl Pid {
    /// This process.
    #[inline]
    pub fn current() -> Self {
        Self(std::process::id())
    }
}

newtype! {
    /// A surface within one window (`CGSSurfaceID`). Zero names no surface.
    SurfaceId(u32)
}
newtype! {
    /// An owner of a Space, as `SLSSpaceAddOwner` names it.
    SpaceOwner(u32)
}

impl SurfaceId {
    /// No surface: the top or bottom of the stack when ordering.
    pub const NONE: Self = Self(0);
}

newtype! {
    /// A Mach message id (`msgh_id`): the routine a MIG request calls, or its reply's.
    MessageId(i32)
}
newtype! {
    /// A number the Mach relay uses in place of a Mach port name, for a right it keeps for a client or a port
    /// it owns. Zero is `MACH_PORT_NULL`.
    PortHandle(u32)
}
newtype! {
    /// A MIG reply's `RetCode`, zero for success.
    ReturnCode(i32)
}

/// A Mach port name: a number that names a right in *one task's* port space, as the kernel gives and takes
/// it. The same port has different names in different tasks. Not to be confused with [`PortHandle`], the
/// relay's stand-in for a client's port that travels over the socket to WindowServer, which is meaningful
/// to the relay alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PortName(pub u32);

impl PortName {
    /// `MACH_PORT_NULL`.
    pub const NULL: Self = Self(0);

    /// `MACH_PORT_DEAD`: the name of a right whose port is gone.
    pub const DEAD: Self = Self(u32::MAX);
}

impl std::fmt::Display for PortName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#x}", self.0)
    }
}

impl MessageId {
    /// How much a reply's id exceeds its request's.
    const REPLY_OFFSET: i32 = 100;

    /// The id of the reply to a request with this id.
    #[must_use]
    pub const fn reply(self) -> Self {
        Self(self.0 + Self::REPLY_OFFSET)
    }
}

impl PortHandle {
    /// `MACH_PORT_NULL`.
    pub const NULL: Self = Self(0);

    /// In a reply: the relay's own session port.
    pub const SESSION: Self = Self(u32::MAX - 1);

    /// In a reply: the connection port of the connection whose socket the reply travels on. The relay
    /// creates it on first use.
    pub const CONNECTION: Self = Self(u32::MAX);

    /// Whether the relay reserves this handle for its own ports.
    #[must_use]
    pub const fn is_reserved(self) -> bool {
        self.0 >= Self::SESSION.0
    }
}

impl ReturnCode {
    /// `KERN_SUCCESS`.
    pub const SUCCESS: Self = Self(0);
}

macro_rules! uuid_newtype {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        ///
        /// Prints as Apple writes UUIDs: hyphenated and uppercase.
        #[derive(
            Clone,
            Copy,
            Eq,
            PartialEq,
            Ord,
            PartialOrd,
            Hash,
            derive_more::Debug,
            derive_more::Display,
            derive_more::From,
            derive_more::Into,
            serde::Serialize,
            serde::Deserialize,
        )]
        #[display("{:X}", _0.hyphenated())]
        #[debug("{self}")]
        #[serde(transparent)]
        #[repr(transparent)]
        pub struct $name(Uuid);

        impl FromStr for $name {
            type Err = uuid::Error;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                text.parse().map(Self)
            }
        }
    };
}

uuid_newtype! {
    /// The identifier of a display, shared by display queries and the Spaces layout.
    DisplayUuid
}
uuid_newtype! {
    /// The identifier of a Space that was created during the session.
    SpaceUuid
}

impl DisplayUuid {
    /// The UUID of a display.
    pub const fn of(display: DisplayId) -> Self {
        Self(Uuid::from_u128(
            0xa4da_117b_2067_4430_8001_0000_0000_0000 | display.0 as u8 as u128,
        ))
    }

    /// The bytes `CFUUIDCreateWithBytes` takes.
    #[inline]
    pub const fn into_bytes(self) -> [u8; 16] {
        self.0.into_bytes()
    }
}

impl SpaceUuid {
    /// A new random UUID.
    pub fn random() -> Self {
        Self(Uuid::new_v4())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuids_print_and_parse_as_apple_writes_them() {
        let uuid = DisplayUuid::of(DisplayId::MAIN);
        assert_eq!(uuid.to_string(), "A4DA117B-2067-4430-8001-000000000001");
        assert_eq!(uuid.to_string().parse(), Ok(uuid));
        assert_eq!(uuid.to_string().to_ascii_lowercase().parse(), Ok(uuid));
        assert!("Main".parse::<DisplayUuid>().is_err());
    }
}
