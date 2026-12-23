//! The socket protocol between WindowServer and its clients: 64-byte [`Frame`]s, some
//! followed by a payload. The clients are the pinned build of our own SkyLight, the
//! layer readback library and the Mach relay.
//!
//! Opcodes and the per-opcode meaning of the frame fields stay inside this
//! crate. Both ends build and match on [`ClientMessage`] and [`ServerMessage`].

#![forbid(unsafe_code)]

pub mod background;
mod client;
mod frame;
pub mod mach;
mod reply;
mod server;
pub mod spaces;
mod stream;
pub mod transaction;

pub use client::{AppPolicy, ClientMessage, FadeProperty};
pub use frame::{Decode, DecodeError, Encode, FRAME_LEN, Frame, Header, MAGIC, Opcode};
pub use reply::{
    BackgroundMask, Connected, DockBounds, Geometry, Hit, Metadata, PointerState, Reply, ReplyBody,
};
pub use server::{InputAction, InputEvent, ServerMessage};
pub use stream::{FrameDecoder, Message, Packet, PayloadTooLarge};
