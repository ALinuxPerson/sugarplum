//! What the server has the compositor do after a call.

use sugarplum_models::ConnectionId;
use sugarplum_protocol::ServerMessage;
use sugarplum_windowserver_base::Hotkey;

use crate::{ScreenshotRequest, WindowListRequest};

/// A message to put on a client's socket.
#[derive(Debug)]
pub struct Delivery {
    /// The receiving connection.
    pub to: ConnectionId,
    /// The message.
    pub message: ServerMessage,
}

/// What the caller has to do after a call.
#[derive(Debug, Default)]
#[must_use = "the messages in it have not been sent yet"]
pub struct Outgoing {
    /// Messages to send, in order.
    pub deliveries: Vec<Delivery>,
    /// Screenshots to take, then to send the [answer](ScreenshotRequest::answer) of.
    pub screenshots: Vec<ScreenshotRequest>,
    /// Window lists to write to files, then to send the [answer](WindowListRequest::answer) of.
    pub window_lists: Vec<WindowListRequest>,
    /// What is on screen changed.
    pub redraw: bool,
    /// The pointer moved.
    pub moved: bool,
    /// A compositor shortcut was pressed.
    pub hotkey: Option<Hotkey>,
}

impl Outgoing {
    /// Add a message.
    pub(crate) fn send(&mut self, to: ConnectionId, message: ServerMessage) {
        self.deliveries.push(Delivery { to, message });
    }
}
