//! Messages from WindowServer.

use sugarplum_models::{
    MemoryAccess, PortHandle, ProcessSerialNumber, ScreenshotError, Seq, WindowId,
};

use crate::frame::opcode;
use crate::{Decode, DecodeError, Encode, Frame, Message, Opcode, Reply};

/// A message from WindowServer to a client. The recipient's pid is in the
/// frame's [`Header`](crate::Header).
#[derive(Clone, Debug)]
pub enum ServerMessage {
    /// The answer to a [`ClientMessage::Present`](crate::ClientMessage::Present).
    Reply(Reply),
    /// The answer to a [`ClientMessage::MachRequest`](crate::ClientMessage::MachRequest), followed on the
    /// socket by `len` bytes: a reply message and its out-of-line blob, see [`mach`](crate::mach).
    MachReply {
        /// The request's token, which the frame's sequence number carries.
        token: Seq,
        /// The payload's length.
        len: u32,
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
    /// Write the `len` bytes that follow the frame at `offset` of a memory object.
    MachMemoryWrite {
        /// The object.
        handle: PortHandle,
        /// Where to write.
        offset: u32,
        /// The payload's length.
        len: u32,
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
    /// [`ServerMessage::WindowGone`] and the display reply, all that a presenter is ever sent.
    FrameAccepted {
        /// The window.
        wid: WindowId,
        /// The buffer generation of the frame.
        generation: u32,
        /// The presenter's frame counter.
        frame: u32,
    },
    /// A window of a presenter's process does not exist in the server: it was released, or the Mach connection that owned
    /// it went away, or the presenter flushed a window the server never had. The presenter, which cannot see the window
    /// go (that happens over Mach, inside Apple's SkyLight), drops everything it keeps for `wid` and stops sending it.
    WindowGone {
        /// The window.
        wid: WindowId,
    },
    /// Answers [`ClientMessage::Screenshot`](crate::ClientMessage::Screenshot).
    Screenshot {
        /// The request.
        seq: Seq,
        /// Whether the file was written.
        result: Result<(), ScreenshotError>,
        /// The image's width.
        width: u32,
        /// The image's height.
        height: u32,
    },
    /// Answers [`ClientMessage::WindowList`](crate::ClientMessage::WindowList).
    WindowList {
        /// The request.
        seq: Seq,
        /// Whether the file was written.
        result: Result<(), ScreenshotError>,
        /// How many windows it lists.
        count: u32,
    },
}

impl Encode for ServerMessage {
    fn encode_into(&self, frame: &mut Frame) {
        let op = match *self {
            Self::Reply(Reply(reply)) => {
                let pid = frame.pid;
                *frame = reply;
                frame.pid = pid;
                Opcode::Reply
            }
            Self::MachReply { token, len } => {
                frame.seq.set(token.0);
                frame.w.set(len);
                Opcode::MachReply
            }
            Self::MachMemoryCreate {
                handle,
                size,
                access,
            } => {
                frame.wid.set(handle.0);
                frame.w.set(size);
                frame.arg0.set(u32::from(access).cast_signed());
                Opcode::MachMemoryCreate
            }
            Self::MachMemoryWrite {
                handle,
                offset,
                len,
            } => {
                frame.wid.set(handle.0);
                frame.x.set(offset.cast_signed());
                frame.w.set(len);
                Opcode::MachMemoryWrite
            }
            Self::MachMemoryRead {
                handle,
                offset,
                len,
                token,
            } => {
                frame.wid.set(handle.0);
                frame.x.set(offset.cast_signed());
                frame.w.set(len);
                frame.seq.set(token.0);
                Opcode::MachMemoryRead
            }
            Self::MachMemoryDestroy { handle } => {
                frame.wid.set(handle.0);
                Opcode::MachMemoryDestroy
            }
            Self::MachWake { port } => {
                frame.wid.set(port.0);
                Opcode::MachWake
            }
            Self::MachSignal { port } => {
                frame.wid.set(port.0);
                Opcode::MachSignal
            }
            Self::MachFrontApp { psn, token } => {
                frame.w.set(psn.high);
                frame.h.set(psn.low);
                frame.seq.set(token.0);
                Opcode::MachFrontApp
            }
            Self::FrameAccepted {
                wid,
                generation,
                frame: counter,
            } => {
                frame.wid.set(wid.0);
                frame.w.set(generation);
                frame.h.set(counter);
                Opcode::FrameAccepted
            }
            Self::WindowGone { wid } => {
                frame.wid.set(wid.0);
                Opcode::WindowGone
            }
            Self::Screenshot {
                seq,
                result,
                width,
                height,
            } => {
                frame.seq.set(seq.0);
                frame.arg0.set(result.map_or_else(i32::from, |()| 0));
                frame.w.set(width);
                frame.h.set(height);
                Opcode::Screenshot
            }
            Self::WindowList { seq, result, count } => {
                frame.seq.set(seq.0);
                frame.arg0.set(result.map_or_else(i32::from, |()| 0));
                frame.w.set(count);
                Opcode::WindowList
            }
        };
        frame.op.set(op.into());
    }
}

impl Decode for ServerMessage {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        let op = opcode(frame)?;
        let arg0 = frame.arg0.get();
        let seq = Seq(frame.seq.get());
        Ok(match op {
            Opcode::Reply => Self::Reply(Reply(*frame)),
            Opcode::MachReply => Self::MachReply {
                token: seq,
                len: frame.w.get(),
            },
            Opcode::MachMemoryCreate => Self::MachMemoryCreate {
                handle: PortHandle(frame.wid.get()),
                size: frame.w.get(),
                access: MemoryAccess::try_from(frame.arg0.get().cast_unsigned()).map_err(|_| {
                    DecodeError::Value {
                        field: "memory access",
                        value: i64::from(frame.arg0.get()),
                    }
                })?,
            },
            Opcode::MachMemoryWrite => Self::MachMemoryWrite {
                handle: PortHandle(frame.wid.get()),
                offset: frame.x.get().cast_unsigned(),
                len: frame.w.get(),
            },
            Opcode::MachMemoryRead => Self::MachMemoryRead {
                handle: PortHandle(frame.wid.get()),
                offset: frame.x.get().cast_unsigned(),
                len: frame.w.get(),
                token: seq,
            },
            Opcode::MachMemoryDestroy => Self::MachMemoryDestroy {
                handle: PortHandle(frame.wid.get()),
            },
            Opcode::MachWake => Self::MachWake {
                port: PortHandle(frame.wid.get()),
            },
            Opcode::MachSignal => Self::MachSignal {
                port: PortHandle(frame.wid.get()),
            },
            Opcode::MachFrontApp => Self::MachFrontApp {
                psn: ProcessSerialNumber {
                    high: frame.w.get(),
                    low: frame.h.get(),
                },
                token: seq,
            },
            Opcode::FrameAccepted => Self::FrameAccepted {
                wid: WindowId(frame.wid.get()),
                generation: frame.w.get(),
                frame: frame.h.get(),
            },
            Opcode::WindowGone => Self::WindowGone {
                wid: WindowId(frame.wid.get()),
            },
            Opcode::Screenshot => Self::Screenshot {
                seq,
                result: if arg0 == 0 {
                    Ok(())
                } else {
                    Err(
                        ScreenshotError::try_from(arg0).map_err(|_| DecodeError::Value {
                            field: "screenshot code",
                            value: arg0.into(),
                        })?,
                    )
                },
                width: frame.w.get(),
                height: frame.h.get(),
            },
            Opcode::WindowList => Self::WindowList {
                seq,
                result: if arg0 == 0 {
                    Ok(())
                } else {
                    Err(
                        ScreenshotError::try_from(arg0).map_err(|_| DecodeError::Value {
                            field: "window list code",
                            value: arg0.into(),
                        })?,
                    )
                },
                count: frame.w.get(),
            },
            Opcode::Present
            | Opcode::Flush
            | Opcode::MachRequest
            | Opcode::MachMemoryData
            | Opcode::MachFrontAppReported => return Err(DecodeError::Direction(op)),
        })
    }
}

impl Message for ServerMessage {
    fn payload_len(&self) -> usize {
        match *self {
            Self::MachMemoryWrite { len, .. } | Self::MachReply { len, .. } => len as usize,
            _ => 0,
        }
    }
}
