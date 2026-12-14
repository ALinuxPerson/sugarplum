//! The wire protocol between SkyLight and WindowServer: 64-byte [`Frame`]s, some
//! followed by a payload.
//!
//! Opcodes and the per-opcode meaning of the frame fields stay inside this
//! crate. Both ends build and match on [`ClientMessage`] and [`ServerMessage`].

#![forbid(unsafe_code)]
#![warn(
    missing_docs,
    rustdoc::broken_intra_doc_links,
    clippy::missing_const_for_fn,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::mod_module_files
)]

mod client;
mod frame;
mod reply;
mod server;
pub mod spaces;
mod stream;

pub use client::{AppPolicy, ClientMessage};
pub use frame::{Decode, DecodeError, Encode, FRAME_LEN, Frame, Header, MAGIC, Opcode};
pub use reply::{Connected, DockBounds, Geometry, Hit, Metadata, PointerState, Reply, ReplyBody};
pub use server::{InputAction, InputEvent, ServerMessage};
pub use stream::{FrameDecoder, Message, Packet, PayloadTooLarge};

#[cfg(test)]
mod tests;
