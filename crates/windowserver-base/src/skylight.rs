//! What Apple's SkyLight asks for: the answers to its Mach messages.
//!
//! The modules are named after those of [`sugarplum_skylight_protocol`] that the requests are typed in, so a request of
//! `sugarplum_skylight_protocol::window` is answered in `window`:
//!
//! - `handler`: what every routine's handler has in common: the `Handler` trait, and what it is given and gives back.
//! - `refusal`: why a request is refused, and with which status.
//! - `request`: takes a request the relay forwards, has it decoded, and hands it to its handler.
//! - `handshake`: a session, a connection, and who a connection is.
//! - `session`: the session port's routines.
//! - `displays`: the routines about the displays, and what clients are told of the session's display.
//! - `shmem`: the pages a process shares with the server.
//! - `connection`: the connection-level routines.
//! - `window`: the window routines.
//! - `menu_bar`: an app's menu bar, and the questions about the bar.
//! - `status_bar`: the menu bar as status items see it, and what the app of an item is told of it.
//! - `transaction`: several window operations applied as one.
//! - `spaces`: the routines about Spaces.
//! - `surface`: the surfaces of a window.
//! - `backing`: the memory a client draws a window into.
//!
//! A handler is an implementation of `Handler` on the type of the request. The file of a group holds the functions that match
//! on a request and run its handler, and the handlers. In a group with several subjects (`connection`, `window` and `session`)
//! these are in a module for each, named as in the protocol crate. What they use is in the group's `helpers` module, with what
//! is called when no request is being answered.

mod backing;
mod connection;
mod displays;
mod handler;
mod handshake;
mod menu_bar;
mod refusal;
pub(crate) mod request;
mod session;
mod shmem;
mod spaces;
mod status_bar;
mod surface;
mod transaction;
mod window;
