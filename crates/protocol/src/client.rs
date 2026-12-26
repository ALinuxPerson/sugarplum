//! Messages to WindowServer.

use sugarplum_models::{
    MessageId, PixelSize, PortKind, ReturnCode, ScreenshotFlags, Stride, WindowId,
};

use crate::frame::opcode;
use crate::mach::FrontAppOutcome;
use crate::{Decode, DecodeError, Encode, Frame, Message, Opcode};

/// A message to WindowServer from the Mach relay, an app's readback library or one of the harness's tools.
///
/// The sender's pid and the request sequence number are in the frame's
/// [`Header`](crate::Header).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientMessage {
    /// This connection is the **presenter** of the sender's process: it fills the buffers of windows that process's
    /// Mach connection made (Apple's SkyLight owns the windows; a small library in the app reads its layers back and
    /// publishes them). Not an app: no registration, activation or events. After it the connection may send
    /// [`Flush`](Self::Flush) for windows of the sender's pid that a Mach connection of that process owns, and nothing else.
    /// A connection presents once, for one process, and a process has one presenter; the presenter goes with the process's
    /// last Mach connection. Answered with [`Connected`](crate::Connected) (the display) if the header has a sequence number
    /// and the presenter was attached; refused, with a failed reply, if not. It is then sent
    /// [`FrameAccepted`](crate::ServerMessage::FrameAccepted) for each frame taken and
    /// [`WindowGone`](crate::ServerMessage::WindowGone) for each window that goes (and for a `Flush` of one that does not
    /// exist).
    Present,
    /// Publish a frame for the current window size.
    Flush {
        /// The window.
        wid: WindowId,
        /// The size of the published pixels.
        size: PixelSize,
        /// Bytes per row; zero means tightly packed.
        stride: Stride,
        /// Changes whenever the producer replaces the shared file, even at the same size.
        generation: u32,
        /// The producer's frame counter.
        frame: u32,
    },
    /// A Mach message the relay received on one of its ports, followed on the socket by `len` bytes: the
    /// message and its out-of-line blob, see [`mach`](crate::mach). The sender's pid is the frame's
    /// [`Header::pid`](crate::Header), and a nonzero sequence number is the token a reply must carry
    /// (zero: the message had no reply port).
    MachRequest {
        /// The kind of port it arrived on.
        port: PortKind,
        /// The message's `msgh_id`.
        msgh_id: MessageId,
        /// The payload's length.
        len: u32,
    },
    /// The answer to [`ServerMessage::MachMemoryRead`](crate::ServerMessage::MachMemoryRead), from the relay,
    /// followed on the socket by `len` bytes. The token is the frame's sequence number.
    MachMemoryData {
        /// Whether the read was in bounds. If not, no bytes follow.
        ok: bool,
        /// The payload's length.
        len: u32,
    },
    /// The answer to [`ServerMessage::MachFrontApp`](crate::ServerMessage::MachFrontApp), from the relay. The token is
    /// the frame's sequence number.
    MachFrontAppReported {
        /// What became of the report.
        outcome: FrontAppOutcome,
    },
    /// Save the desktop to a PNG file.
    Screenshot {
        /// The file name, at most 23 bytes.
        name: String,
        /// What to include.
        flags: ScreenshotFlags,
    },
    /// Save the window list (stacking order, front to back) to a JSON file next to the screenshots.
    ///
    /// Frame: `text` the file name, at most 23 bytes, ending in `.json`.
    WindowList {
        /// The file name.
        name: String,
    },
}

impl Encode for ClientMessage {
    /// `Flush` carries its own counter in place of the header's sequence number.
    fn encode_into(&self, frame: &mut Frame) {
        let op = match *self {
            Self::Present => Opcode::Present,
            Self::Flush {
                wid,
                size,
                stride,
                generation,
                frame: counter,
            } => {
                frame.wid.set(wid.0);
                frame.w.set(size.width);
                frame.h.set(size.height);
                frame.arg0.set(stride.0.cast_signed());
                frame.x.set(generation as i32);
                frame.seq.set(counter);
                Opcode::Flush
            }
            Self::MachRequest { port, msgh_id, len } => {
                frame.arg0.set(u32::from(port).cast_signed());
                frame.x.set(msgh_id.0);
                frame.w.set(len);
                Opcode::MachRequest
            }
            Self::MachMemoryData { ok, len } => {
                frame.arg0.set(i32::from(!ok));
                frame.w.set(len);
                Opcode::MachMemoryData
            }
            Self::MachFrontAppReported { outcome } => {
                let (kind, status) = match outcome {
                    FrontAppOutcome::Told(status) => (0, status.0),
                    FrontAppOutcome::Superseded => (1, 0),
                    FrontAppOutcome::Unavailable => (2, 0),
                };
                frame.arg0.set(kind);
                frame.x.set(status);
                Opcode::MachFrontAppReported
            }
            Self::Screenshot { ref name, flags } => {
                frame.set_text(name);
                frame.arg0.set(flags.bits() as i32);
                Opcode::Screenshot
            }
            Self::WindowList { ref name } => {
                frame.set_text(name);
                Opcode::WindowList
            }
        };
        frame.op.set(op.into());
    }
}

impl Decode for ClientMessage {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        let op = opcode(frame)?;
        let arg0 = frame.arg0.get();
        Ok(match op {
            Opcode::Present => Self::Present,
            Opcode::Flush => Self::Flush {
                wid: WindowId(frame.wid.get()),
                size: PixelSize::new(frame.w.get(), frame.h.get()),
                stride: Stride(u32::try_from(arg0).unwrap_or(0)),
                generation: frame.x.get() as u32,
                frame: frame.seq.get(),
            },
            Opcode::MachRequest => Self::MachRequest {
                port: PortKind::try_from(arg0.cast_unsigned()).map_err(|_| DecodeError::Value {
                    field: "mach port kind",
                    value: arg0.into(),
                })?,
                msgh_id: MessageId(frame.x.get()),
                len: frame.w.get(),
            },
            Opcode::MachMemoryData => Self::MachMemoryData {
                ok: arg0 == 0,
                len: frame.w.get(),
            },
            Opcode::MachFrontAppReported => Self::MachFrontAppReported {
                outcome: match arg0 {
                    0 => FrontAppOutcome::Told(ReturnCode(frame.x.get())),
                    1 => FrontAppOutcome::Superseded,
                    2 => FrontAppOutcome::Unavailable,
                    _ => {
                        return Err(DecodeError::Value {
                            field: "front app outcome",
                            value: arg0.into(),
                        });
                    }
                },
            },
            Opcode::Screenshot => Self::Screenshot {
                name: frame.text_str(),
                flags: ScreenshotFlags::from_bits_truncate(arg0 as u32),
            },
            Opcode::WindowList => Self::WindowList {
                name: frame.text_str(),
            },
            Opcode::Reply
            | Opcode::MachReply
            | Opcode::MachMemoryCreate
            | Opcode::MachMemoryWrite
            | Opcode::MachMemoryRead
            | Opcode::MachMemoryDestroy
            | Opcode::FrameAccepted
            | Opcode::WindowGone
            | Opcode::MachWake
            | Opcode::MachFrontApp
            | Opcode::MachSignal => return Err(DecodeError::Direction(op)),
        })
    }
}

impl Message for ClientMessage {
    fn payload_len(&self) -> usize {
        match *self {
            Self::MachRequest { len, .. } | Self::MachMemoryData { len, .. } => len as usize,
            _ => 0,
        }
    }
}
