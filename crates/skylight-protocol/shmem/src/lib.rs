//! The routines that hand out shared memory as port rights, and what is known of the pages.
//!
//! Apple's client maps what these routines return. The server stubs make a memory entry for each page
//! (`mach_make_memory_entry_64`) and reply with the send rights, `MOVE_SEND` in every recorded reply but that of
//! `GetRealtimeDisplayDataShmemPort`, which has `COPY_SEND`. WindowServer here has the relay own the pages (`sugarplum_ipc`'s
//! memory messages) and names them by handle.
//!
//! Sizes come from the stubs' `mach_make_memory_entry_64` calls, in SkyLight (`_XGetEventShmem`) and CoreDisplay
//! (`_CGXGetDisplayShmem`, `CoreDisplay_CopyRealtimeDisplayInfoShmem`), both 20G1443. Of what the pages contain, only the
//! [`CursorLocation`] in the scoreboard has a type here. The rest is handed out zeroed, which is a documented gap and not a
//! layout: `skylight-protocol/windowserver-mig/formats.md` lists the other fields that are known.

#![forbid(unsafe_code)]

mod replies;
mod requests;

use sugarplum_models::{DesktopPoint, MemoryAccess};

pub use replies::*;
pub use requests::*;

/// What a page is for, and how big it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    /// `GetEventShmem`'s first page: the scoreboard, mapped read-only by `_CGSScoreboard`. 0x400 bytes. The session has one,
    /// which every client maps. It starts with the [`CursorLocation`].
    EventScoreboard,
    /// `GetEventShmem`'s second page, made for the client's audit token (`WSEventSourceCreateGraphShmem...`):
    /// the event source's graph, read through `_CGSEventSourceShmemCreateFromMemoryEntry`. 0x3c8 bytes.
    EventSource,
    /// `GetDisplayShmem`'s first page: `gDisplayState`. 0x28 bytes.
    DisplayState,
    /// `GetDisplayShmem`'s second page: `gCGXDisplayROInfo`. 0x17800 bytes.
    DisplayReadOnlyInfo,
    /// `GetDisplayShmem`'s third page, from the callbacks table. 0x1781c bytes.
    DisplayCallbacks,
    /// `GetRealtimeDisplayInfoShmem`'s page: the realtime display info. 0x1408 bytes.
    RealtimeDisplayInfo,
    /// `GetRealtimeDisplayDataShmemPort`'s page. Its size is not known: one page, provisional.
    RealtimeDisplayData,
}

impl Page {
    /// The size the server makes the entry with, in bytes, before the kernel rounds it to pages.
    #[must_use]
    pub const fn size(self) -> u32 {
        match self {
            Self::EventScoreboard => 0x400,
            Self::EventSource => 0x3c8,
            Self::DisplayState => 0x28,
            Self::DisplayReadOnlyInfo => 0x1_7800,
            Self::DisplayCallbacks => 0x1_781c,
            Self::RealtimeDisplayInfo => 0x1408,
            Self::RealtimeDisplayData => 0x1000,
        }
    }

    /// How the client may map the page: read-only only where the client is known to map it read-only, read-write
    /// otherwise (a read-only entry cannot be mapped writable, and the client asserts when its map fails). Each
    /// `mach_vm_map` below is in 20G1443's SkyLight; its current and maximum protection are immediates (1 is
    /// `VM_PROT_READ`, 3 is read-write).
    ///
    /// - [`Page::EventScoreboard`]: read-only, `CGSScoreboard` (size 0x400, protection 1).
    /// - [`Page::EventSource`]: read-only, `CGSEventSourceShmemCreateFromMemoryEntry` (0x3c8, 1).
    /// - [`Page::DisplayState`]: **read-write**, `initDisplayState` (0x28, protection 3), which asserts that the map
    ///   succeeds: observed failing under Darling when the entry was read-only.
    /// - [`Page::DisplayReadOnlyInfo`] and [`Page::DisplayCallbacks`]: read-only, `initDisplayState` (0x2f00 and 0x2f1c, 1).
    /// - [`Page::RealtimeDisplayData`]: read-only, `WS::RealtimeDisplayDataMapping::shmem` (0x40, 1).
    /// - [`Page::RealtimeDisplayInfo`]: read-write, the protection the client maps it with is not established: it is
    ///   mapped by CoreDisplay's `CoreDisplay_CopyRealtimeDisplayInfoShmem`, not by anything in SkyLight.
    #[must_use]
    pub const fn access(self) -> MemoryAccess {
        match self {
            Self::DisplayState | Self::RealtimeDisplayInfo => MemoryAccess::ReadWrite,
            Self::EventScoreboard
            | Self::EventSource
            | Self::DisplayReadOnlyInfo
            | Self::DisplayCallbacks
            | Self::RealtimeDisplayData => MemoryAccess::ReadOnly,
        }
    }
}

/// Where the pointer is, as the scoreboard ([`Page::EventScoreboard`]) holds it: what `SLSGetCurrentCursorLocation` returns
/// without asking the server. Two `f32`, x and then y, in the screen points that events carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorLocation(pub DesktopPoint);

impl CursorLocation {
    /// Where in the page it is.
    pub const OFFSET: u32 = 0;

    /// Its bytes in the page.
    #[must_use]
    pub const fn encode(self) -> [u8; 8] {
        let mut bytes = [0; 8];
        let (x, y) = bytes.split_at_mut(4);
        x.copy_from_slice(&(self.0.x as f32).to_le_bytes());
        y.copy_from_slice(&(self.0.y as f32).to_le_bytes());
        bytes
    }
}

#[cfg(test)]
mod tests;
