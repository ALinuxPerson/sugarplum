//! What the message groups of Big Sur WindowServer's Mach (MIG) protocol share: the layout of a message, the fields of its
//! body, the server's routine table, and the macros that declare requests and replies.
//!
//! The crates of the groups, such as `sugarplum-skylight-protocol-window`, build on this one, and
//! `sugarplum-skylight-protocol` brings them together. This crate has no I/O and no state, and knows no group.
//!
//! - [`message`]: the layout of a forwarded Mach message (header, descriptors, NDR record), a builder for
//!   one, and the 36-byte MIG error reply.
//! - [`body`]: the fields of a message body: a reader that follows the stubs' rules and the matching methods of the
//!   message builder, and the codecs that lay out a request's fields.
//! - [`fields`] and [`replies`]: the types of fields and the replies that several of the groups use.
//! - [`macros`]: [`request!`] and [`reply!`], which declare a request and a reply of a fixed size from the list of their
//!   fields, [`calls!`], which declares two enums for a list of requests, one that decodes them and one of their replies, and
//!   [`wire!`], which lays out the types that only wrap a number or a set of flags.
//! - [`routine`]: the 656 routines of the Big Sur `20G1443` server ([`table`], generated from
//!   `config/skylight-mig/20G1443.tsv`), which port kind serves which subsystem, and the generic size and
//!   shape check every stub makes.
//! - [`formats`]: the data formats that messages of several groups carry:
//!   - [`formats::plist`]: [`Plist`](formats::plist::Plist), the bytes of a binary property list, read and written by the
//!     `plist` crate within a size limit.
//!   - [`formats::region`]: the serialized region format and a typed [`Region`](formats::region::Region).

#![forbid(unsafe_code)]

// What the macros expand to names these through `$crate`.
pub use sugarplum_models::{MessageId, PortHandle, ReturnCode};

pub mod body;
pub mod fields;
pub mod formats;
pub mod macros;
pub mod message;
pub mod replies;
pub mod routine;
/// The server's routines as the generator wrote them; [`routine`] looks one up.
pub mod table;
