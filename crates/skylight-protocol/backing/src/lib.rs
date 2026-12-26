//! The routines of a window's backing: the memory Apple's client maps and draws a window into, and how it tells the
//! server what it drew.
//!
//! The server hands out two memory objects for a window: an info page whose first word is a generation
//! ([`GetWindowBackingInfo`]) and the pixels ([`GetWindowBackingPort`]). On every lock of the backing the client compares
//! that word with the one it cached and, if it differs, asks for the pixels again. It reports what it drew with
//! [`FlushRegion`], and [`SynchronizeWindowBackingStore`] is the barrier after which it may draw again.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired` and `-2`, `-3`, `-nohost`, decoded with
//! `harness/macos-probe/mig-samples.py`) and the disassembly of the server stubs in SkyLight 20G1443.

#![forbid(unsafe_code)]

mod replies;
mod requests;

pub use replies::*;
pub use requests::*;

#[cfg(test)]
mod tests;
