//! Big Sur WindowServer's Mach (MIG) protocol: message layouts, the server's routine table, request
//! validation, and typed requests and replies for the routines that are decoded so far.
//!
//! Apple's SkyLight talks to WindowServer with MIG messages: a request id picks a routine, and the stub in
//! WindowServer checks the request's size and shape before it runs. This crate has no I/O and no state.
//!
//! - [`message`]: the layout of a forwarded Mach message (header, descriptors, NDR record), a builder for
//!   one, and the 36-byte MIG error reply.
//! - [`routine`]: the 656 routines of the Big Sur `20G1443` server (generated from
//!   `config/skylight-mig/20G1443.tsv`), which port kind serves which subsystem, and the generic size and
//!   shape check every stub makes.
//! - [`handshake`]: the typed requests and replies of the connection handshake, with their layouts.
//! - [`request`]: [`request::decode`], which validates a request and returns it typed.
//!
//! How the messages reach the server (ports become handles, out-of-line memory a blob) is the relay's
//! envelope, in `sugarplum-protocol`. The message layouts here are the envelope's payload.

#![forbid(unsafe_code)]

pub mod handshake;
pub mod message;
pub mod request;
pub mod routine;
mod table;
