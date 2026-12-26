//! The questions AppKit asks about the menu bar and its status items. An app registers an item with a transaction
//! ([`Operation::RegisterStatusItem`](sugarplum_skylight_protocol_transaction::Operation::RegisterStatusItem)).
//!
//! Layouts are from the disassembly of the server stubs in SkyLight 20G1443 and agree with the Big Sur recording
//! `goal27-mig-status-items`, in which SystemUIServer and ControlCenter restart: the sample counts are from there.

#![forbid(unsafe_code)]

mod replies;
mod requests;

pub use replies::*;
pub use requests::*;

#[cfg(test)]
mod tests;
