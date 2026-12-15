//! Messages from WindowServer to apps.

use sugarplum_models::{
    DesktopPoint, EvdevCode, InputSnapshot, Modifiers, MouseButton, ScreenshotError, Seq, WindowId,
    XkbKeycode,
};

use crate::frame::opcode;
use crate::{Decode, DecodeError, Encode, Frame, Geometry, Message, Opcode, Reply, spaces};

/// A keyboard or pointer event for a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputEvent {
    /// The window receiving it.
    pub wid: WindowId,
    /// Pointer position.
    pub position: DesktopPoint,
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
    /// Where a registered status item now is.
    StatusFrame(Geometry),
    /// Keyboard or pointer input.
    Input(InputEvent),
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
}

impl ServerMessage {
    /// The sequence number of the request this answers, if it is a reply.
    /// Screenshot replies go to a tool, which reads them itself.
    pub const fn reply_seq(&self) -> Option<Seq> {
        match self {
            Self::Reply(reply) | Self::FrameReply(reply) => Some(reply.seq()),
            Self::SpacesReply { seq, .. } => Some(*seq),
            _ => None,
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
            Self::StatusFrame(geometry) => {
                geometry.encode_into(frame);
                Opcode::StatusFrame
            }
            Self::Input(event) => {
                frame.wid.set(event.wid.0);
                frame.x.set(event.position.x);
                frame.y.set(event.position.y);
                frame.h.set(event.modifiers.bits());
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
                frame.w.set(code);
                frame.arg0.set(down.into());
                op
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
            Ok::<_, DecodeError>(Self::Input(InputEvent {
                wid: WindowId(frame.wid.get()),
                position: DesktopPoint::new(frame.x.get(), frame.y.get()),
                modifiers: Modifiers::from_bits_retain(frame.h.get()),
                action,
                snapshot: InputSnapshot::decode(frame)?,
            }))
        };
        Ok(match op {
            Opcode::Reply => Self::Reply(Reply(*frame)),
            Opcode::ReplyFrame => Self::FrameReply(Reply(*frame)),
            Opcode::SpacesReply => Self::SpacesReply {
                seq,
                status: if arg0 == 0 {
                    Ok(())
                } else {
                    Err(spaces::Error::from(arg0))
                },
                len: frame.w.get(),
            },
            Opcode::StatusFrame => Self::StatusFrame(Geometry::decode(frame)?),
            Opcode::KeyboardKey => input(InputAction::Key {
                code: XkbKeycode(frame.w.get()),
                down,
            })?,
            Opcode::PointerButton => {
                let code = frame.w.get();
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
            | Opcode::BackgroundMask => return Err(DecodeError::Direction(op)),
        })
    }
}

impl Message for ServerMessage {
    fn payload_len(&self) -> usize {
        match *self {
            Self::SpacesReply { len, .. } => len as usize,
            _ => 0,
        }
    }
}
