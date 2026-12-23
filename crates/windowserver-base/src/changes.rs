//! What a call did to the session's state that a layer around the server may keep state of its own for.

use sugarplum_models::{ConnectionId, Pid, PixelSize};

use crate::{Effects, WindowKey};

/// One change, reported in [`Effects::changes`]. Ignoring it is harmless.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    /// How many of the call's [`Effects::deliveries`] came before it, so a message about it can go where it happened.
    pub position: usize,
    /// What changed.
    pub kind: ChangeKind,
}

/// What changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// The size its app draws a window at changed ([`Window::pixel_size`](crate::Window::pixel_size)).
    WindowResized {
        /// The window.
        key: WindowKey,
        /// Its size after this change. One call can make several, or go on to release the window.
        size: PixelSize,
    },
    /// A window is gone: its client released it, or disconnected.
    WindowReleased {
        /// The window.
        key: WindowKey,
        /// The connection that owned it.
        owner: ConnectionId,
    },
    /// The last connection of a process closed.
    ProcessLeft(Pid),
}

impl Effects {
    /// Report a change at this place among the deliveries.
    pub(crate) fn report(&mut self, kind: ChangeKind) {
        self.changes.push(Change {
            position: self.deliveries.len(),
            kind,
        });
    }
}
