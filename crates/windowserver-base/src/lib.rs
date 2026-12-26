//! WindowServer without its I/O: what Apple's SkyLight asks for, the state it is about (windows, stacking, Spaces, pointer,
//! keyboard, menu bar and client sessions), and what the clients are told.
//!
//! The caller owns the sockets, the shared-memory mappings, the clock and the screen. It gives [`WindowServer`] each message
//! of a client and each input, and carries out the [`Outgoing`] that comes back.
//!
//! A request is answered by a handler, which changes the session with operations: typed methods that note what happened as
//! `Event`s. Some changes of a window that nobody is told of, such as of its surfaces, it makes on the `Scene` directly. Once
//! an operation is over, `WindowServer::tell_clients` turns its events into messages.

#![forbid(unsafe_code)]

/// Log a warning a peer can trigger: the first of each kind on a connection at `warn`, the repeats at `debug`.
macro_rules! peer_warn {
    ($server:expr, $client:expr, $kind:literal, $($rest:tt)+) => {
        if $server.connections.first_warning($client, $kind) {
            tracing::warn!($($rest)+);
        } else {
            tracing::debug!($($rest)+);
        }
    };
}

mod background;
mod backing;
mod color_spaces;
mod connection;
mod cursors;
mod display_description;
mod event;
mod event_queue;
mod focus;
mod front_report;
mod hot_keys;
mod input;
mod key_focus;
pub mod limits;
mod memory;
mod menu_bar;
mod operations;
mod outgoing;
mod pointer;
mod presenter;
mod scene;
mod server;
mod session;
mod skylight;
mod spaces;
mod status_items;
mod structural_regions;
mod tools;
mod window_list;

pub use backing::Backings;
pub use connection::{AppConnection, Application, ServiceRequest};
pub use front_report::FRONT_REPORT_TIMEOUT;
pub use input::{Hotkey, Input, is_modifier};
pub use menu_bar::MenuBarView;
pub use operations::DockPlace;
pub use outgoing::{Delivery, Outgoing};
pub use scene::{
    Surface, SurfaceContent, SurfaceState, Window, WindowAttributes, WindowKey, WindowTransform,
};
pub use server::{Config, FADE_STEP, WindowServer};
pub use structural_regions::StructuralRegion;
pub use tools::{FileName, ScreenshotRequest, WindowListRequest};

pub(crate) use background::BackgroundRegion;
pub(crate) use event::Event;
pub(crate) use input::{HitStart, InputAction, InputEvent};
pub(crate) use key_focus::{KeyFocusEvent, KeyFocusHolder, KeyFocusNotice};
pub(crate) use spaces::{ManagedDisplay, SpaceRecord};
