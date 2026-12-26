//! What a call of the server leads to outside of it.

use sugarplum_models::{ConnectionId, DesktopRect, Pid, PixelSize};
use sugarplum_protocol::ServerMessage;

use crate::{InputEvent, KeyFocusNotice, ScreenshotRequest, WindowKey, WindowListRequest};

/// Something that a client is to be told, or that a layer around the server may keep state of its own for. [`Effects`]
/// has them in the order they happened.
///
/// [`Effects`]: crate::Effects
#[derive(Clone, Debug)]
pub enum Event {
    /// Keyboard or pointer input for a connection.
    Input {
        /// The connection that gets it.
        to: ConnectionId,
        /// Its process.
        pid: Pid,
        /// The input.
        event: InputEvent,
    },
    /// An app became the front app, or is not it any more.
    AppActivation {
        /// The connection that is told: the oldest of the process.
        to: ConnectionId,
        /// The process.
        pid: Pid,
        /// Whether it is in front now.
        active: bool,
    },
    /// The menu bar has room for a status item that was not in it, or has no more room for one that was. A new item is not
    /// in it until it is laid out, so one that fits is reported when it registers.
    ///
    /// Not reported for an item that asked for that ([`StatusItemFlags::UNREPORTED`](sugarplum_models::StatusItemFlags)),
    /// nor when an item is no longer one.
    StatusItemShown {
        /// The item's window.
        key: WindowKey,
        /// The connection that owns it.
        owner: ConnectionId,
        /// Whether it is in the bar now.
        shown: bool,
    },
    /// The server gave a status item its place in the menu bar.
    StatusItemPlaced {
        /// The item's window.
        key: WindowKey,
        /// The connection that owns it.
        owner: ConnectionId,
        /// Where the window is now.
        rect: DesktopRect,
    },
    /// The keys or the typing focus went from one holder to another, which one of those it concerns is to be told.
    KeyFocus(KeyFocusNotice),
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
    /// A message of the socket protocol for a connection, with the bytes that follow its frame.
    Message {
        /// The receiving connection.
        to: ConnectionId,
        /// The process the message is addressed to.
        pid: Pid,
        /// The message.
        message: ServerMessage,
        /// The bytes that follow its frame, usually none.
        payload: Vec<u8>,
    },
    /// A screenshot to take, then answer with
    /// [`WindowServer::complete_screenshot`](crate::WindowServer::complete_screenshot).
    Screenshot(ScreenshotRequest),
    /// A window list to write to a file, then answer with
    /// [`WindowServer::complete_window_list`](crate::WindowServer::complete_window_list).
    WindowList(WindowListRequest),
}
