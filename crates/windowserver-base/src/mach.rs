//! What Apple's SkyLight asks of [`WindowServer`](crate::WindowServer) in Mach messages, and what it is told.
//!
//! The modules that answer requests are named after the modules of [`sugarplum_skylight_protocol`] that the requests are
//! typed in, so the handler of a request of `sugarplum_skylight_protocol::window` is in `window`:
//!
//! - `request`: takes a request the relay forwards, has it decoded, and hands it to its handler.
//! - `handshake`: a session, a connection, and who a connection is.
//! - `session`: the session port's routines, and what clients are told of the session's display.
//! - `shmem`: the pages a process shares with the server.
//! - `connection`: the connection-level routines and what is kept for each connection.
//! - `window`: the window routines and what is kept for each window.
//! - `menu_bar`: an app's menu bar.
//! - `status_bar`: the menu bar as status items see it, and what the app of an item is told of it.
//! - `transaction`: several window operations applied as one.
//! - `spaces`: the routines about Spaces.
//! - `surface`: the surfaces of a window.
//! - `backing`: the memory a client draws a window into.
//!
//! The rest belongs to no group of routines: `outgoing` is what the compositor gets back,
//! `events` tells the clients what happened, `memory` keeps the relay's memory objects, `presenter` takes the frames of an
//! app's readback library, `front_report` tells LaunchServices which app is in front, `tools` answers the harness's tools, and
//! [`limits`] bounds what a client can make the server hold. What a key types is [`sugarplum_keyboard`]'s business.

mod backing;
mod connection;
mod events;
mod front_report;
mod handshake;
pub mod limits;
mod memory;
mod menu_bar;
mod outgoing;
mod presenter;
pub(crate) mod request;
mod session;
mod shmem;
mod spaces;
mod status_bar;
mod surface;
pub(crate) mod tools;
mod transaction;
mod window;

pub(crate) use connection::Clients;
pub use connection::{Application, MachConnection};
pub use front_report::FRONT_REPORT_TIMEOUT;
pub(crate) use front_report::FrontReports;
pub(crate) use memory::Memory;
pub use outgoing::{Delivery, Outgoing};
pub(crate) use session::SessionState;
pub use tools::{FileName, ScreenshotRequest, WindowListRequest};
pub use window::MachWindow;
pub(crate) use window::WindowState;
