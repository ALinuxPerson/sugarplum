//! The socket protocol between WindowServer and its clients: 64-byte [`Frame`]s, some
//! followed by a payload. The clients are the Mach relay, the layer readback library and
//! the harness's tools.
//!
//! Opcodes and the per-opcode meaning of the frame fields stay inside this
//! crate. Both ends build and match on [`ClientMessage`] and [`ServerMessage`].

#![forbid(unsafe_code)]

mod client;
mod frame;
pub mod mach;
mod reply;
mod server;
mod stream;

pub use client::ClientMessage;
pub use frame::{Decode, DecodeError, Encode, FRAME_LEN, Frame, Header, MAGIC, Opcode};
pub use reply::{Connected, Reply, ReplyBody};
pub use server::ServerMessage;
pub use stream::{FrameDecoder, Message, Packet, PayloadTooLarge};
