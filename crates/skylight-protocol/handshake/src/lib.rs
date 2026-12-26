//! The routines of the connection handshake: what the client needs to get a connection and ask who it is.
//!
//! Layouts come from the Big Sur recording (`goal27-mig-paired` and `-2`, hex of every message
//! WindowServer received and built) and the disassembly of the server stubs and client stubs in
//! SkyLight 20G1443. Each routine says which fields are understood and which are copied from the
//! recording as constants, and with how many samples.

#![forbid(unsafe_code)]

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

/// A word the server sends or receives and nothing understands yet: its recorded values are kept so a
/// client sees what Big Sur's WindowServer sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownWord(pub u32);

/// The version of the server, which `GetCoreGraphicsServerVersion` reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerVersion(pub u32);

wire!(newtype Field: UnknownWord, ServerVersion);

/// The three flag words of a `NewConnectionPort` request, copied from the client's call. They mean what
/// that call's caller meant and are not decoded. The 33 recordings show (0,0,1) for most apps, (1,0,0)
/// for the Dock, (0,1,0) for widget extensions and (0,0,0) for XPC services.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientFlags(pub [u32; 3]);

#[cfg(test)]
mod tests;
