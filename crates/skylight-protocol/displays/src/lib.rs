//! The routines about the displays: the state of all of them, what a client can ask about one, and the seed that says whether
//! a client's picture of them is current.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired`, `-2`, `-3` and `-nohost`, decoded with
//! `harness/macos-probe/mig-samples.py`) and the disassembly of the server stubs in SkyLight 20G1443. Each type says what is
//! understood and what is a recorded constant, with the number of samples.
//!
//! [`display_state`] is the format of what `GetDisplaySystemState` returns.

#![forbid(unsafe_code)]

pub mod display_state;
mod replies;
mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

/// The server's number for a graphics accelerator (`CGXDisplayAcceleratorID`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcceleratorId(pub u32);

wire!(newtype Field: AcceleratorId);

#[cfg(test)]
mod tests;
