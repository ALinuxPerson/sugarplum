//! What the server has the compositor do after a call.

use sugarplum_models::{ConnectionId, Pid};
use sugarplum_protocol::ServerMessage;
use sugarplum_windowserver_base::{Hotkey, ScreenshotRequest, WindowListRequest};

/// A message to put on a client's socket.
#[derive(Debug)]
pub struct Delivery {
    /// The receiving connection.
    pub to: ConnectionId,
    /// The process the message is addressed to.
    pub pid: Pid,
    /// The message.
    pub message: ServerMessage,
    /// The bytes that follow its frame, usually none.
    pub payload: Vec<u8>,
}

/// What the caller has to do after a call.
#[derive(Debug, Default)]
#[must_use = "the messages in it have not been sent yet"]
pub struct Outgoing {
    /// Messages to send, in order.
    pub deliveries: Vec<Delivery>,
    /// Screenshots to take, then answer with
    /// [`MachWindowServer::complete_screenshot`](crate::MachWindowServer::complete_screenshot).
    pub screenshots: Vec<ScreenshotRequest>,
    /// Window lists to write to files, then answer with
    /// [`MachWindowServer::complete_window_list`](crate::MachWindowServer::complete_window_list).
    pub window_lists: Vec<WindowListRequest>,
    /// What is on screen changed.
    pub redraw: bool,
    /// The pointer moved.
    pub moved: bool,
    /// A compositor shortcut was pressed.
    pub hotkey: Option<Hotkey>,
}

impl Outgoing {
    /// Add a message with no payload.
    pub(crate) fn send(&mut self, to: ConnectionId, pid: Pid, message: ServerMessage) {
        self.deliveries.push(Delivery {
            to,
            pid,
            message,
            payload: Vec::new(),
        });
    }
}
