//! The routines every client calls after it has a connection, and the session-wide ones every client calls.
//!
//! Layouts come from the Big Sur recording (`goal27-mig-paired` and `-2`, hex of every message WindowServer
//! received and built; decode them with `harness/macos-probe/mig-samples.py`) and the disassembly of the
//! server stubs in SkyLight 20G1443. Each type says which fields are understood and how that is known, and which
//! are recorded constants with the number of samples. Most notification numbers, masks and options are carried as
//! typed words and not decoded: what they mean is not known.
//!
//! [`display_state`] is the format of what `GetDisplaySystemState` returns.

pub mod display_state;
mod replies;
mod requests;

use bitflags::bitflags;

use crate::macros::wire;

pub use replies::*;
pub use requests::*;

/// A word the client sends or the server answers that is carried as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word(pub u32);

wire!(newtype Field: Word);

/// A notification or event kind number in an interest list: Big Sur's own numbering, not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NotifyKind(pub u32);

wire!(newtype Field: NotifyKind);

impl NotifyKind {
    /// Dock's `newo`, once at each launch, by the four bytes it carries. What it says is not understood.
    pub const DOCK_STARTED: Self = Self(1200);
    /// The Dock's rectangle changed: the payload is the body of a [`SetDockRectWithReason`] after the NDR record.
    pub const DOCK_RECT: Self = Self(1201);
    /// A status item is in the menu bar now: the payload is its window number. Only the connection that owns the item gets it.
    pub const STATUS_ITEM_SHOWN: Self = Self(1310);
    /// The menu bar has no more room for a status item, with the same payload. Read from the server's binary.
    pub const STATUS_ITEM_HIDDEN: Self = Self(1311);

    /// The kinds a client may post itself ([`PostBroadcastNotification`]). Only the first three are in the recording.
    pub const BROADCASTS: [Self; 7] = [
        Self::DOCK_STARTED,
        Self::DOCK_RECT,
        Self(1202),
        Self(1204),
        Self(1205),
        Self(1207),
        Self(1208),
    ];
}

bitflags! {
    /// How an app is doing that may have stopped taking its events: empty for one that takes them. Read from the server's
    /// binary, which sets three bits.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct UnresponsiveFlags: u32 {
        /// The bits that are not understood.
        const UNDECODED = 0x1 | 0x2 | 0x4;
    }
}

wire!(bitflags Field: UnresponsiveFlags);

bitflags! {
    /// The process notifications a connection asks for with [`SetNotifications`], a bit for each kind
    /// ([`ProcessNotification::interest`](crate::connection::event_stream::ProcessNotification::interest)). Clients set bits of
    /// other kinds too, and every connection starts with one, which are kept without a name.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ProcessNotificationMask: u32 {
        /// [`KEY_FOCUS_DISPLACED`](crate::connection::event_stream::ProcessNotification::KEY_FOCUS_DISPLACED).
        const KEY_FOCUS_DISPLACED = 0x1000;
        /// [`KEY_FOCUS_TAKEN`](crate::connection::event_stream::ProcessNotification::KEY_FOCUS_TAKEN).
        const KEY_FOCUS_TAKEN = 0x4000;
        /// [`KEY_FOCUS_RETURNED`](crate::connection::event_stream::ProcessNotification::KEY_FOCUS_RETURNED).
        const KEY_FOCUS_RETURNED = 0x8000;
        /// [`TYPING_FOCUS_CHANGED`](crate::connection::event_stream::ProcessNotification::TYPING_FOCUS_CHANGED).
        const TYPING_FOCUS_CHANGED = 0x20_0000;
    }
}

wire!(bitflags Field: ProcessNotificationMask);

/// A gesture event mask: bits of Big Sur's gesture event types, not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GestureMask(pub u64);

wire!(newtype u64: GestureMask);

#[cfg(test)]
mod tests;
