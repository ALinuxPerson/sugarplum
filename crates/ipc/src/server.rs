//! Messages from WindowServer.

use serde::{Deserialize, Serialize};
use sugarplum_models::{
    BufferGeneration, DisplayConfig, FrameNumber, MemoryAccess, PixelSize, PortHandle,
    ProcessSerialNumber, ScreenshotError, Seq, WindowId,
};

/// A message from WindowServer to a client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerMessage {
    /// The sender of a [`ClientMessage::Present`](crate::ClientMessage::Present) is now its process's presenter.
    PresenterAttached {
        /// The session's display, whose scale decides the size a frame must have.
        display: DisplayConfig,
    },
    /// The sender of a [`ClientMessage::Present`](crate::ClientMessage::Present) is not its process's presenter: the process
    /// has no Mach connection, it still has another presenter, or it is not known to be the one that opened the socket.
    PresenterRefused,
    /// The answer to a [`ClientMessage::MachRequest`](crate::ClientMessage::MachRequest).
    MachReply {
        /// The request's token.
        token: Seq,
        /// The reply message and its out-of-line blob, see [`mach`](crate::mach).
        #[serde(with = "serde_bytes")]
        payload: Vec<u8>,
    },
    /// Make a memory object of `size` bytes (rounded up to pages) in the relay, filed under `handle`, which
    /// WindowServer chose with [`PortHandle::memory`]. A later [`ServerMessage::MachReply`] may name the
    /// handle in a port descriptor, which gives the client a send right to the object.
    MachMemoryCreate {
        /// The object's handle on this connection.
        handle: PortHandle,
        /// Its size in bytes.
        size: u32,
        /// How the client may map it. The server asks for read-only for every page it fills and the client only
        /// reads.
        access: MemoryAccess,
    },
    /// Write into a memory object.
    MachMemoryWrite {
        /// The object.
        handle: PortHandle,
        /// Where to write.
        offset: u32,
        /// What to write.
        #[serde(with = "serde_bytes")]
        bytes: Vec<u8>,
    },
    /// Read `len` bytes at `offset` of a memory object, answered with
    /// [`ClientMessage::MachMemoryData`](crate::ClientMessage::MachMemoryData) carrying `token`.
    MachMemoryRead {
        /// The object.
        handle: PortHandle,
        /// Where to read.
        offset: u32,
        /// How many bytes.
        len: u32,
        /// Names the answer.
        token: Seq,
    },
    /// Drop a memory object.
    MachMemoryDestroy {
        /// The object.
        handle: PortHandle,
    },
    /// Wake a Mach client: send the bare 24-byte message with id 0 that tells it to fetch its events
    /// (`GetPortStreamOutofline`) to the send right the relay holds under `port`. `port` is the handle the
    /// client's `NewConnectionPort` named as its event port, and the relay refuses any handle that is not a
    /// send right it holds for this connection. The send never blocks: a full queue means a wakeup is already
    /// pending, and a dead port means the client is gone, so neither is an error.
    MachWake {
        /// The event port's handle on this connection.
        port: PortHandle,
    },
    /// Signal the Mach semaphore whose send right the relay holds under `port`, and give the right up: the handle is
    /// consumed. A client blocks on such a semaphore until the server has done what it asked for in a one-way request
    /// (`ReenableUpdateForConnectionSync`). The relay refuses any handle that is not a send right it holds for this
    /// connection. It does not check that the right is a semaphore's: the signal then fails, and the right is given up
    /// all the same. A semaphore that is gone means the client is, so it is not an error.
    MachSignal {
        /// The semaphore's handle on this connection.
        port: PortHandle,
    },
    /// Tell LaunchServices that the app with this serial number is in front, on the relay's control socket. WindowServer
    /// tells it on Big Sur, but ours runs outside Darling. The relay answers every one with
    /// [`ClientMessage::MachFrontAppReported`](crate::ClientMessage::MachFrontAppReported) carrying `token`.
    MachFrontApp {
        /// The app.
        psn: ProcessSerialNumber,
        /// Names the answer.
        token: Seq,
    },
    /// The server took a presenter's frame (`ClientMessage::Flush` on a presenter connection) for a window. With
    /// [`ServerMessage::WindowGone`] and the answer to its `Present`, all that a presenter is ever sent.
    FrameAccepted {
        /// The window.
        wid: WindowId,
        /// The buffer generation of the frame.
        generation: BufferGeneration,
        /// The presenter's frame counter.
        frame: FrameNumber,
    },
    /// A window of a presenter's process does not exist in the server: it was released, or the Mach connection that owned
    /// it went away, or the presenter flushed a window the server never had. The presenter, which cannot see the window
    /// go (that happens over Mach, inside Apple's SkyLight), drops everything it keeps for `wid` and stops sending it.
    WindowGone {
        /// The window.
        wid: WindowId,
    },
    /// Answers [`ClientMessage::Screenshot`](crate::ClientMessage::Screenshot): the size of the image that was written.
    Screenshot(Result<PixelSize, ScreenshotError>),
    /// Answers [`ClientMessage::WindowList`](crate::ClientMessage::WindowList): how many windows are in the list that was
    /// written.
    WindowList(Result<u32, ScreenshotError>),
}
