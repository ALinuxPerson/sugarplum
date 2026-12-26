//! What Apple's SkyLight asks for: the answers to its Mach messages.
//!
//! The modules are named after those of [`sugarplum_skylight_protocol`] that the requests are typed in, so a request of
//! `sugarplum_skylight_protocol::window` is answered in `window`:
//!
//! - `request`: takes a request the relay forwards, has it decoded, and hands it to its handler.
//! - `handshake`: a session, a connection, and who a connection is.
//! - `session`: the session port's routines, and what clients are told of the session's display.
//! - `shmem`: the pages a process shares with the server.
//! - `connection`: the connection-level routines.
//! - `window`: the window routines.
//! - `menu_bar`: an app's menu bar.
//! - `status_bar`: the menu bar as status items see it, and what the app of an item is told of it.
//! - `transaction`: several window operations applied as one.
//! - `spaces`: the routines about Spaces.
//! - `surface`: the surfaces of a window.
//! - `backing`: the memory a client draws a window into.

mod backing;
mod connection;
mod handshake;
mod menu_bar;
pub(crate) mod request;
mod session;
mod shmem;
mod spaces;
mod status_bar;
mod surface;
mod transaction;
mod window;
