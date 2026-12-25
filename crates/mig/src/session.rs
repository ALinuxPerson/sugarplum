//! The routines every client calls after it has a connection, and the session-wide ones every client calls.
//!
//! Layouts come from the Big Sur recording (`goal27-mig-paired` and `-2`, hex of every message WindowServer
//! received and built; decode them with `harness/macos-probe/mig-samples.py`) and the disassembly of the
//! server stubs in SkyLight 20G1443. Each type says which fields are understood and how that is known, and which
//! are recorded constants with the number of samples. Notification numbers, masks and options are carried as
//! typed words and not decoded: what they mean is not known.
//!
//! [`display_state`] is the format of what `GetDisplaySystemState` returns.

pub mod display_state;
mod replies;
mod requests;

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

/// A gesture event mask: bits of Big Sur's gesture event types, not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GestureMask(pub u64);

wire!(newtype u64: GestureMask);

#[cfg(test)]
mod tests;
