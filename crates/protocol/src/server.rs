//! Messages from WindowServer to apps.

use sugarplum_models::{
    ConnectionId, DesktopPoint, EvdevCode, InputSnapshot, MemoryAccess, Modifiers, MouseButton,
    MouseButtons, PortHandle, ProcessSerialNumber, ScreenshotError, Seq, WindowId, XkbKeycode,
};

use crate::frame::opcode;
use crate::{Decode, DecodeError, Encode, Frame, Geometry, Message, Opcode, Reply, mach, spaces};

/// A keyboard or pointer event for a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputEvent {
    /// The window the event is for. [`WindowId::NONE`] for an event no window is under.
    pub wid: WindowId,
    /// The connection that owns `wid`; the default for [`WindowId::NONE`].
    pub owner: ConnectionId,
    /// Pointer position on the desktop.
    pub position: DesktopPoint,
    /// Pointer position relative to the origin of `wid`; equal to `position` for
    /// [`WindowId::NONE`].
    pub window_position: DesktopPoint,
    /// The session's modifiers after this event.
    pub modifiers: Modifiers,
    /// What happened.
    pub action: InputAction,
    /// The pointer's buttons after this event.
    pub snapshot: InputSnapshot,
}

/// What an [`InputEvent`] reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputAction {
    /// A key went down or up.
    Key {
        /// The key.
        code: XkbKeycode,
        /// Down rather than up.
        down: bool,
    },
    /// A pointer button went down or up.
    Button {
        /// The button.
        button: MouseButton,
        /// Down rather than up.
        down: bool,
    },
    /// The pointer moved.
    Motion,
    /// The pointer entered the shape of the app's background events.
    Entered,
    /// The pointer left the shape of the app's background events.
    Exited,
}

/// A message from WindowServer to a client. The recipient's pid is in the
/// frame's [`Header`](crate::Header).
#[derive(Clone, Debug)]
pub enum ServerMessage {
    /// The answer to a request.
    Reply(Reply),
    /// A successful `Move` or `Shape` reply with a [`Geometry`] body. Clients
    /// apply it before handling later events.
    FrameReply(Reply),
    /// The answer to a Spaces request, followed on the socket by `len` bytes of
    /// JSON.
    SpacesReply {
        /// The request.
        seq: Seq,
        /// Whether it succeeded.
        status: Result<(), spaces::Error>,
        /// The payload's length.
        len: u32,
    },
    /// The answer to [`ClientMessage::CopyOrderingGroup`](crate::ClientMessage::CopyOrderingGroup),
    /// followed on the socket by `len` bytes: the window IDs attached under the window, in group
    /// order, as little-endian `u32`s.
    OrderingGroup {
        /// The request.
        seq: Seq,
        /// The payload's length.
        len: u32,
    },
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
    /// Where a registered status item now is.
    StatusFrame(Geometry),
    /// Keyboard or pointer input.
    Input(InputEvent),
    /// The pointer's pressed buttons and the session's modifiers, sent to every client when either
    /// changes and once after it connects, ahead of the input event that changed them.
    InputState {
        /// The pressed buttons.
        buttons: MouseButtons,
        /// The session's modifiers as input events carry them.
        modifiers: Modifiers,
    },
    /// The app gained or lost activation.
    AppActivate {
        /// Gained rather than lost.
        active: bool,
    },
    /// The session's keyboard layout.
    KeyboardLayout {
        /// At most 23 bytes are carried.
        name: String,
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

/// The input-specific use of a frame's `w`, `h`, `arg0` and the last four bytes of `text`
/// (which [`InputSnapshot`] leaves unused), 96 bits for six values:
///
/// - `w`: the key or button code in the low 16 bits, the low 16 bits of the window-relative y in
///   the high 16.
/// - `h`: the modifiers in the low 15 bits, the key or button going down in bit 15, the high 16
///   bits of the window-relative y in the high 16.
/// - `arg0`: the window-relative x.
/// - `text[20..24]`: the owner connection, little-endian.
struct InputWords {
    code: u32,
    down: bool,
    modifiers: Modifiers,
    owner: ConnectionId,
    window_position: DesktopPoint,
}

const DOWN_BIT: u32 = 1 << 15;
const MODIFIER_MASK: u32 = DOWN_BIT - 1;
const OWNER_AT: usize = 20;

impl InputWords {
    const fn new(event: InputEvent, code: u32, down: bool) -> Self {
        Self {
            code,
            down,
            modifiers: event.modifiers,
            owner: event.owner,
            window_position: event.window_position,
        }
    }

    fn store(&self, frame: &mut Frame) {
        // Evdev and XKB codes are below 0x300.
        let code = u32::from(u16::try_from(self.code).unwrap_or(u16::MAX));
        let y = self.window_position.y.cast_unsigned();
        frame.w.set(code | (y & 0xffff) << 16);
        frame.h.set(
            (self.modifiers.bits() & MODIFIER_MASK)
                | if self.down { DOWN_BIT } else { 0 }
                | (y >> 16) << 16,
        );
        frame.arg0.set(self.window_position.x);
        frame.text[OWNER_AT..].copy_from_slice(&self.owner.0.to_le_bytes());
    }

    const fn load(frame: &Frame) -> Self {
        let (w, h) = (frame.w.get(), frame.h.get());
        let owner = [
            frame.text[OWNER_AT],
            frame.text[OWNER_AT + 1],
            frame.text[OWNER_AT + 2],
            frame.text[OWNER_AT + 3],
        ];
        Self {
            code: w & 0xffff,
            down: h & DOWN_BIT != 0,
            modifiers: Modifiers::from_bits_retain(h & MODIFIER_MASK),
            owner: ConnectionId(u32::from_le_bytes(owner)),
            window_position: DesktopPoint::new(
                frame.arg0.get(),
                ((w >> 16) | (h >> 16) << 16).cast_signed(),
            ),
        }
    }
}

impl Encode for ServerMessage {
    fn encode_into(&self, frame: &mut Frame) {
        let op = match *self {
            Self::Reply(Reply(reply)) | Self::FrameReply(Reply(reply)) => {
                let pid = frame.pid;
                *frame = reply;
                frame.pid = pid;
                if matches!(self, Self::Reply(_)) {
                    Opcode::Reply
                } else {
                    Opcode::ReplyFrame
                }
            }
            Self::SpacesReply { seq, status, len } => {
                frame.seq.set(seq.0);
                frame
                    .arg0
                    .set(status.map_or_else(|error| error.into(), |()| 0));
                frame.w.set(len);
                Opcode::SpacesReply
            }
            Self::OrderingGroup { seq, len } => {
                frame.seq.set(seq.0);
                frame.w.set(len);
                Opcode::OrderingGroup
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
            Self::StatusFrame(geometry) => {
                geometry.encode_into(frame);
                Opcode::StatusFrame
            }
            Self::Input(event) => {
                frame.wid.set(event.wid.0);
                frame.x.set(event.position.x);
                frame.y.set(event.position.y);
                event.snapshot.encode_into(frame);
                let (op, code, down) = match event.action {
                    InputAction::Key { code, down } => (Opcode::KeyboardKey, code.into(), down),
                    InputAction::Button { button, down } => {
                        (Opcode::PointerButton, button.evdev().into(), down)
                    }
                    InputAction::Motion => (Opcode::PointerMotion, 0, false),
                    InputAction::Entered => (Opcode::PointerEntered, 0, false),
                    InputAction::Exited => (Opcode::PointerExited, 0, false),
                };
                InputWords::new(event, code, down).store(frame);
                op
            }
            Self::InputState { buttons, modifiers } => {
                frame.w.set(modifiers.bits());
                frame.h.set(buttons.bits());
                Opcode::InputState
            }
            Self::AppActivate { active } => {
                frame.arg0.set(active.into());
                Opcode::AppActivate
            }
            Self::KeyboardLayout { ref name } => {
                frame.set_text(name);
                Opcode::KeyboardLayout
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
        let down = arg0 != 0;
        let seq = Seq(frame.seq.get());
        let input = |action| {
            let words = InputWords::load(frame);
            Ok::<_, DecodeError>(Self::Input(InputEvent {
                wid: WindowId(frame.wid.get()),
                owner: words.owner,
                position: DesktopPoint::new(frame.x.get(), frame.y.get()),
                window_position: words.window_position,
                modifiers: words.modifiers,
                action,
                snapshot: InputSnapshot::decode(frame)?,
            }))
        };
        Ok(match op {
            Opcode::Reply => Self::Reply(Reply(*frame)),
            Opcode::ReplyFrame => Self::FrameReply(Reply(*frame)),
            Opcode::OrderingGroup => Self::OrderingGroup {
                seq,
                len: frame.w.get(),
            },
            Opcode::SpacesReply => Self::SpacesReply {
                seq,
                status: if arg0 == 0 {
                    Ok(())
                } else {
                    Err(spaces::Error::from(arg0))
                },
                len: frame.w.get(),
            },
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
            Opcode::StatusFrame => Self::StatusFrame(Geometry::decode(frame)?),
            Opcode::KeyboardKey => {
                let words = InputWords::load(frame);
                input(InputAction::Key {
                    code: XkbKeycode(words.code),
                    down: words.down,
                })?
            }
            Opcode::PointerButton => {
                let words = InputWords::load(frame);
                let (code, down) = (words.code, words.down);
                let button =
                    MouseButton::from_evdev(EvdevCode(code)).ok_or(DecodeError::Value {
                        field: "button",
                        value: code.into(),
                    })?;
                input(InputAction::Button { button, down })?
            }
            Opcode::PointerMotion => input(InputAction::Motion)?,
            Opcode::PointerEntered => input(InputAction::Entered)?,
            Opcode::PointerExited => input(InputAction::Exited)?,
            Opcode::InputState => Self::InputState {
                buttons: MouseButtons::from_bits_retain(frame.h.get()),
                modifiers: Modifiers::from_bits_retain(frame.w.get()),
            },
            Opcode::AppActivate => Self::AppActivate { active: down },
            Opcode::KeyboardLayout => Self::KeyboardLayout {
                name: frame.text_str(),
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
            Opcode::Create
            | Opcode::Shape
            | Opcode::Move
            | Opcode::Order
            | Opcode::Title
            | Opcode::Flush
            | Opcode::Release
            | Opcode::Level
            | Opcode::ActivatePid
            | Opcode::AppPolicy
            | Opcode::StatusItem
            | Opcode::Connect
            | Opcode::WindowBounds
            | Opcode::WindowAt
            | Opcode::WindowMetadata
            | Opcode::WindowOpacity
            | Opcode::WindowResolution
            | Opcode::WindowTags
            | Opcode::Spaces
            | Opcode::PointerState
            | Opcode::DockBounds
            | Opcode::BackgroundEvents
            | Opcode::BackgroundMask
            | Opcode::WindowFade
            | Opcode::MenuBars
            | Opcode::DeferredOrdering
            | Opcode::Transaction
            | Opcode::AddToOrderingGroup
            | Opcode::RemoveFromOrderingGroup
            | Opcode::MachRequest
            | Opcode::MachMemoryData
            | Opcode::MachFrontAppReported
            | Opcode::Present
            | Opcode::CopyOrderingGroup => return Err(DecodeError::Direction(op)),
        })
    }
}

impl Message for ServerMessage {
    fn payload_len(&self) -> usize {
        match *self {
            Self::SpacesReply { len, .. }
            | Self::OrderingGroup { len, .. }
            | Self::MachMemoryWrite { len, .. }
            | Self::MachReply { len, .. } => len as usize,
            _ => 0,
        }
    }

    fn max_payload_len(&self) -> usize {
        match self {
            Self::MachReply { .. } | Self::MachMemoryWrite { .. } => mach::MAX_PAYLOAD_LEN,
            _ => spaces::MAX_PAYLOAD_LEN,
        }
    }
}
