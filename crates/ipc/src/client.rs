//! Messages to WindowServer.

use serde::{Deserialize, Serialize};
use sugarplum_models::{
    BufferGeneration, FrameNumber, MessageId, Pid, PixelSize, PortKind, ScreenshotFlags, Seq,
    Stride, WindowId,
};

use crate::mach::FrontAppOutcome;

/// A message to WindowServer from the Mach relay, an app's readback library or one of the harness's tools.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMessage {
    /// This connection is the **presenter** of a process: it fills the buffers of windows that process's Mach connection
    /// made (Apple's SkyLight owns the windows; a small library in the app reads its layers back and publishes them). Not an
    /// app: no registration, activation or events. After it the connection may send [`Flush`](Self::Flush) for windows of
    /// that process that a Mach connection of it owns, and nothing else. A connection presents once, for one process, and a
    /// process has one presenter; the presenter goes with the process's last Mach connection. Answered with
    /// [`PresenterAttached`](crate::ServerMessage::PresenterAttached) or
    /// [`PresenterRefused`](crate::ServerMessage::PresenterRefused). An attached presenter is then sent
    /// [`FrameAccepted`](crate::ServerMessage::FrameAccepted) for each frame taken and
    /// [`WindowGone`](crate::ServerMessage::WindowGone) for each window that goes (and for a `Flush` of one that does not
    /// exist).
    Present {
        /// The process it presents for, which must be the one that opened the socket.
        pid: Pid,
    },
    /// Publish a frame for the current window size.
    Flush {
        /// The window.
        wid: WindowId,
        /// The size of the published pixels.
        size: PixelSize,
        /// Bytes per row; zero means tightly packed.
        stride: Stride,
        /// Changes whenever the producer replaces the shared file, even at the same size.
        generation: BufferGeneration,
        /// The producer's frame counter.
        frame: FrameNumber,
    },
    /// A Mach message the relay received on one of its ports.
    MachRequest {
        /// The process that sent it.
        pid: Pid,
        /// Names the reply. `None` if the message had no reply port.
        token: Option<Seq>,
        /// The kind of port it arrived on.
        port: PortKind,
        /// The message's `msgh_id`.
        msgh_id: MessageId,
        /// The message and its out-of-line blob, see [`mach`](crate::mach).
        #[serde(with = "serde_bytes")]
        payload: Vec<u8>,
    },
    /// The answer to [`ServerMessage::MachMemoryRead`](crate::ServerMessage::MachMemoryRead), from the relay.
    MachMemoryData {
        /// The read this answers.
        token: Seq,
        /// The bytes, or `None` if the read was out of bounds.
        #[serde(with = "serde_bytes")]
        bytes: Option<Vec<u8>>,
    },
    /// The answer to [`ServerMessage::MachFrontApp`](crate::ServerMessage::MachFrontApp), from the relay.
    MachFrontAppReported {
        /// The report this answers.
        token: Seq,
        /// What became of it.
        outcome: FrontAppOutcome,
    },
    /// Save the desktop to a PNG file. Answered with [`ServerMessage::Screenshot`](crate::ServerMessage::Screenshot). A tool
    /// sends one request on a connection.
    Screenshot {
        /// The file's name.
        name: String,
        /// What to include.
        flags: ScreenshotFlags,
    },
    /// Save the window list (stacking order, front to back) to a JSON file next to the screenshots. Answered with
    /// [`ServerMessage::WindowList`](crate::ServerMessage::WindowList).
    WindowList {
        /// The file's name.
        name: String,
    },
}
