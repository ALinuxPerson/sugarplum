//! The routines every client calls after it has a connection, and the session-wide ones every client calls.
//!
//! Layouts come from the Big Sur recording (`goal27-mig-paired` and `-2`, hex of every message WindowServer
//! received and built; decode them with `harness/macos-probe/mig-samples.py`) and the disassembly of the
//! server stubs in SkyLight 20G1443. Each type says which fields are understood and how that is known, and which
//! are recorded constants with the number of samples. Most notification numbers, masks and options are carried as
//! typed words and not decoded: what they mean is not known.
//!
//! [`display_state`] is the format of what `GetDisplaySystemState` returns.

#![forbid(unsafe_code)]

mod applications;
pub mod display_state;
mod displays;
mod dock;
mod environment;
mod menu_bar;
mod notifications;
mod spaces;

use sugarplum_skylight_protocol_base::wire;

pub use applications::*;
pub use displays::*;
pub use dock::*;
pub use environment::*;
pub use menu_bar::*;
pub use notifications::*;
pub use spaces::*;

/// A word the client sends or the server answers that is carried as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word(pub u32);

wire!(newtype Field: Word);

#[cfg(test)]
mod tests;
