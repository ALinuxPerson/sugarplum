//! The half of WindowServer that Apple's SkyLight talks to, with no I/O: [`MachWindowServer`], which wraps the session's
//! state machine ([`sugarplum_windowserver_base::WindowServer`]) with what Mach clients ask for and are told.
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
//! The rest belongs to no group of routines: `server` is [`MachWindowServer`] itself, `outgoing` is what its calls return,
//! `events` tells the clients what happened, `memory` keeps the relay's memory objects, `presenter` takes the frames of an
//! app's readback library, `front_report` tells LaunchServices which app is in front, `tools` answers the harness's tools, and
//! [`limits`] bounds what a client can make the server hold. What a key types is [`sugarplum_keyboard`]'s business.

#![forbid(unsafe_code)]

/// Log a warning a peer can trigger: the first of each kind on a connection at `warn`, the repeats at `debug`.
macro_rules! peer_warn {
    ($server:expr, $client:expr, $kind:literal, $($rest:tt)+) => {
        if $server.clients.first_warning($client, $kind) {
            tracing::warn!($($rest)+);
        } else {
            tracing::debug!($($rest)+);
        }
    };
}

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
mod request;
mod server;
mod session;
mod shmem;
mod spaces;
mod status_bar;
mod surface;
mod tools;
mod transaction;
mod window;

pub use connection::{Application, MachConnection, StructuralRegion};
pub use front_report::FRONT_REPORT_TIMEOUT;
pub use outgoing::{Delivery, Outgoing};
pub use server::MachWindowServer;
pub use tools::{ScreenshotRequest, WindowListRequest, is_valid_name};
pub use window::MachWindow;
