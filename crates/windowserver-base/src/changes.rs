//! What a call did to the session's state that a layer around the server may keep state of its own for.

use sugarplum_models::{ConnectionId, Pid, PixelSize};

use crate::{Effects, KeyFocusNotice, WindowKey};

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
    /// The menu bar has room for a status item that was not in it, or has no more room for one that was. A new item is not
    /// in it until it is laid out, so one that fits is reported when it registers.
    ///
    /// Not reported for an item that asked for that ([`StatusItemFlags::UNREPORTED`](sugarplum_models::StatusItemFlags)),
    /// nor when an item is no longer one. The socket protocol has no message for it: its clients only get the frame of an item that
    /// is shown.
    StatusItemShown {
        /// The item's window.
        key: WindowKey,
        /// The connection that owns it.
        owner: ConnectionId,
        /// Whether it is in the bar now.
        shown: bool,
    },
    /// The keys or the typing focus went from one holder to another, which one of those it concerns is to be told. The socket
    /// protocol has no message for it: its clients cannot take the keys.
    KeyFocus(KeyFocusNotice),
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
