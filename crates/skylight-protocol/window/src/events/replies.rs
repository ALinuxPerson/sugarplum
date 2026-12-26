//! The replies to the requests about the events of a window.

mod helpers;
mod impls;

use sugarplum_models::{ConnectionId, WindowId, WindowPoint};

pub use helpers::*;

/// A window under a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundWindow {
    /// The window.
    pub wid: WindowId,
    /// The connection that owns it, or 0.
    pub owner: ConnectionId,
    /// The point in the window's coordinates.
    pub point: WindowPoint,
}

/// The reply to [`FindWindow`](super::FindWindow): the window under the point.
///
/// - **Layout:** 52 bytes: a status of 0, the point, the window and its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FindWindowReply(
    /// The window, or `None` for none: window 0 of connection 0, with the least `i32` for both coordinates.
    pub Option<FoundWindow>,
);
