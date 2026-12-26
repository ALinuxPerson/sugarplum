//! What WindowServer and its clients send each other on its socket. The clients are the Mach relay, the layer readback
//! library and the harness's tools, which are subcommands of WindowServer itself.
//!
//! On the stream a message is its length, a little-endian `u32`, and that many bytes of [`postcard`]: see [`encode`] and
//! [`MessageDecoder`]. The bytes follow from the types. Reordering the variants of [`ClientMessage`] or [`ServerMessage`]
//! or the fields of one, or changing a type in one, changes the format. Nothing on the stream says which format it is,
//! because both ends always come from the same build. Input that does not decode therefore ends the connection.

#![forbid(unsafe_code)]

mod client;
pub mod mach;
mod server;
mod stream;

pub use client::ClientMessage;
pub use server::ServerMessage;
pub use stream::{DecodeError, MAX_MESSAGE_LEN, MessageDecoder, encode};
