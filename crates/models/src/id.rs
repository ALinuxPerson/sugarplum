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
newtype! {
    /// A `CGWindowLevel`.
    WindowLevel(i32)
}

impl WindowId {
    /// No window.
    pub const NONE: Self = Self(0);
}

impl DisplayId {
    /// The only display.
    pub const MAIN: Self = Self(1);
}

impl SpaceId {
    /// The first user Space, which always exists.
    pub const USER: Self = Self(1);
}

impl WindowLevel {
    /// `kCGDockWindowLevel`.
    pub const DOCK: Self = Self(20);
    /// Big Sur's `kCGStatusWindowLevel`.
    pub const STATUS: Self = Self(25);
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
