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
    /// Which of a window's transforms: a window keeps one for each number a client picks, and is drawn with all of them, in
    /// ascending order.
    TransformPlacement(i32)
}
impl TransformPlacement {
    /// The window's main transform, from desktop points to the window's own: what all the others make together. A client
    /// asks for it, but does not set it.
    pub const MAIN: Self = Self(0x7fff_ff00);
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
    /// Which of a window's buffer files a frame is in: the library in the app that draws the windows raises it whenever it
    /// replaces the file, even with one of the same size.
    BufferGeneration(u32)
}
newtype! {
    /// The number of a window's frame, which the library in the app that draws the windows counts.
    FrameNumber(u32)
}
newtype! {
    /// A `CGDirectDisplayID`.
    DisplayId(u32)
}
newtype! {
    /// The seed of the display configuration (`CGSDisplayChangedSeed`): it changes when the displays do, and a request that
    /// carries one is only good while it is current.
    DisplayChangedSeed(u32)
}
newtype! {
    /// A seed of the update batching in Apple's SkyLight (the argument of `SLSReenableUpdateTokenWithSeed`). What issues
    /// it is not understood; the ones Calculator sent in a recording only grow.
    UpdateSeed(u32)
}
newtype! {
    /// A structural region's id, which a connection reserves a range of (`ReserveStructuralRegionIDRange`).
    StructuralRegionId(u64)
}
newtype! {
    /// A color space's identifier, as `CGColorSpaceGetIdentifier` gives it.
    ColorSpaceId(u32)
}
newtype! {
    /// A system keyboard shortcut's id (`CGSSymbolicHotKey`).
    SymbolicHotKey(u32)
}
newtype! {
    /// A Spaces ID (`CGSSpaceID`).
    SpaceId(u64)
}
newtype! {
    /// A login session's id (`kCGSSessionIDKey`).
    SessionId(u32)
}
newtype! {
    /// A `CAContext`'s `contextId`. Zero names no context.
    ContextId(u32)
}

impl ContextId {
    /// No context.
    pub const NONE: Self = Self(0);
}

impl SessionId {
    /// The one session this server has, the console session. 257 is the id of the console session on the Big Sur reference
    /// VM, a recorded constant.
    pub const CONSOLE: Self = Self(257);
}

impl BufferGeneration {
    /// The one after this. Wraps around.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

impl FrameNumber {
    /// The one after this. Wraps around.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

impl WindowId {
    /// No window.
    pub const NONE: Self = Self(0);
    /// The menu bar window WindowServer owns, which is number 3 on macOS too. Presses on the bar are
    /// events for it. Numbers handed out to apps start well above.
    pub const MENU_BAR: Self = Self(3);
}

impl SurfaceId {
    /// No surface.
    pub const NONE: Self = Self(0);
}

impl StructuralRegionId {
    /// No region. Reserved ids start at 1.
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

impl Pid {
    /// This process.
    #[inline]
    pub fn current() -> Self {
        Self(std::process::id())
    }
}

newtype! {
    /// A window's surface (`CGSSurfaceID`). Its number is unique in the session, not only in the window. Zero names no
    /// surface.
    SurfaceId(u32)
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
        // Saturating: an id near the top is no routine, and callers reject it first (`checked_reply`), but a reply id must
        // never be a panic or a wrapped-around valid id.
        Self(self.0.saturating_add(Self::REPLY_OFFSET))
    }

    /// The id of the reply, or `None` if the request id is so large that adding the offset overflows: no routine has one.
    #[must_use]
    pub const fn checked_reply(self) -> Option<Self> {
        match self.0.checked_add(Self::REPLY_OFFSET) {
            Some(id) => Some(Self(id)),
            None => None,
        }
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

    /// The first handle WindowServer may choose for a memory object ([`PortHandle::memory`]). The relay issues its
    /// own handles for clients' ports below this.
    pub const MEMORY_BASE: Self = Self(0x4000_0000);

    /// A handle for the `index`th memory object WindowServer asks the relay to make on one connection. The
    /// handles from [`PortHandle::MEMORY_BASE`] up to the two reserved ones are WindowServer's to choose, so
    /// they cannot collide with the relay's own. `None` once the range runs out.
    #[must_use]
    pub const fn memory(index: u32) -> Option<Self> {
        match Self::MEMORY_BASE.0.checked_add(index) {
            Some(handle) if handle < Self::SESSION.0 => Some(Self(handle)),
            _ => None,
        }
    }

    /// Whether this handle is in the range WindowServer chooses for memory objects.
    #[must_use]
    pub const fn is_memory(self) -> bool {
        self.0 >= Self::MEMORY_BASE.0 && self.0 < Self::SESSION.0
    }

    /// Whether the relay reserves this handle for its own ports.
    #[must_use]
    pub const fn is_reserved(self) -> bool {
        self.0 >= Self::SESSION.0
    }
}

impl ReturnCode {
    /// `KERN_SUCCESS`.
    pub const SUCCESS: Self = Self(0);
    /// `kCGErrorFailure`: the status of a window request that names no window of the sender's, or that is refused for a
    /// limit. Big Sur answers `GetWindowOwner` and `GetWindowRightHolder` for an unknown window with it (recording
    /// `goal27-mig-paired`); that the other window routines do the same is inferred.
    pub const CG_FAILURE: Self = Self(1000);
    /// `kCGErrorIllegalArgument`: `CreateWindow`'s answer to a backing type it does not take, and the Spaces and
    /// transaction routines' to a display, Space, window or list that does not exist or is malformed.
    pub const CG_ILLEGAL_ARGUMENT: Self = Self(1001);
    /// `kCGErrorInvalidConnection`: `SetAuxConn`'s answer to a connection that does not exist or is not the sender's.
    pub const CG_INVALID_CONNECTION: Self = Self(1002);
    /// `kCGErrorRangeCheck`: the answer of `GetSymbolicHotKeyRepresentation` and `GetSymbolicHotKeyValue` to an id past the
    /// last hot key, and of `RemoveHotKey` to one that is not set.
    pub const CG_RANGE_CHECK: Self = Self(1007);
    /// `kCGErrorTypeCheck`: `AddStructuralRegionOfType`'s answer to a type of region that does not exist.
    pub const CG_TYPE_CHECK: Self = Self(1008);
    /// `kCGErrorInvalidOperation`: `SpaceGetType`'s answer to a Space that does not exist.
    pub const CG_INVALID_OPERATION: Self = Self(1010);
    /// `kCGErrorNoneAvailable`: `RegisterForKey`'s answer for a key that another process has.
    pub const CG_NONE_AVAILABLE: Self = Self(1011);
    /// `procNotFound`: the Carbon status for a process serial number nobody registered.
    pub const PROC_NOT_FOUND: Self = Self(-600);
    /// `paramErr`.
    pub const PARAM_ERR: Self = Self(-50);
    /// `memFullErr`: `CreateApplication`'s answer to the process serial number 0:0.
    pub const MEM_FULL_ERR: Self = Self(-108);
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
        )]
        #[display("{:X}", _0.hyphenated())]
        #[debug("{self}")]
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
    /// All ones: a client's name for the main display, whatever its UUID is.
    pub const MAIN: Self = Self(Uuid::max());

    /// The UUID of a display.
    pub const fn of(display: DisplayId) -> Self {
        Self(Uuid::from_u128(
            0xa4da_117b_2067_4430_8001_0000_0000_0000 | display.0 as u8 as u128,
        ))
    }

    /// The UUID whose bytes are these, in the order it is written.
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(Uuid::from_bytes(bytes))
    }

    /// Its bytes, in the order it is written.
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
    fn memory_handles_sit_between_the_relays_and_the_reserved_ones() {
        let first = PortHandle::memory(0).unwrap();
        assert_eq!(first, PortHandle::MEMORY_BASE);
        assert!(first.is_memory() && !first.is_reserved());
        assert!(!PortHandle(1).is_memory() && !PortHandle::SESSION.is_memory());
        assert!(!PortHandle::CONNECTION.is_memory() && PortHandle::CONNECTION.is_reserved());
        let last =
            PortHandle::memory(PortHandle::SESSION.0 - PortHandle::MEMORY_BASE.0 - 1).unwrap();
        assert!(last.is_memory());
        assert_eq!(
            PortHandle::memory(PortHandle::SESSION.0 - PortHandle::MEMORY_BASE.0),
            None
        );
        assert_eq!(PortHandle::memory(u32::MAX), None);
    }

    #[test]
    fn uuids_print_and_parse_as_apple_writes_them() {
        let uuid = DisplayUuid::of(DisplayId::MAIN);
        assert_eq!(uuid.to_string(), "A4DA117B-2067-4430-8001-000000000001");
        assert_eq!(uuid.to_string().parse(), Ok(uuid));
        assert_eq!(uuid.to_string().to_ascii_lowercase().parse(), Ok(uuid));
        assert!("Main".parse::<DisplayUuid>().is_err());
    }
}
