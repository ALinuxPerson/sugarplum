//! The Mach relay: a process inside Darling that owns the real Mach ports of WindowServer and forwards
//! what arrives on them to the compositor over its Unix socket.
//!
//! The relay decodes nothing about what a message means. It turns each message's port rights into
//! handles and its out-of-line regions into a blob ([`sugarplum_protocol::mach`]), sends it on a socket,
//! and turns the compositor's reply back into a Mach message. See [`relay`] for the ports and sockets.
//!
//! It also tells LaunchServices which app is in front, for WindowServer, which cannot do so from outside Darling.

#![forbid(unsafe_code)]

pub mod handles;
#[cfg(target_os = "macos")]
pub mod relay;
