//! Typed messages over the 64-byte [`AquaIpcMsg`] frame.
//!
//! Opcodes and the per-opcode meaning of the frame fields stay private to this
//! module. Both ends build and match on [`ClientMessage`] and [`ServerMessage`].

use crate::{AQUA_MAGIC, AquaIpcMsg, DisplayConfig, input::InputSnapshot};

mod op {
    pub const CREATE: u32 = 1;
    pub const SHAPE: u32 = 2;
    pub const MOVE: u32 = 3;
    pub const ORDER: u32 = 4;
    pub const TITLE: u32 = 5;
    pub const FLUSH: u32 = 6;
    pub const RELEASE: u32 = 7;
    pub const LEVEL: u32 = 8;
    pub const ACTIVATE_PID: u32 = 9;
    pub const APP_POLICY: u32 = 10;
    pub const STATUS_ITEM: u32 = 11;
    pub const CONNECT: u32 = 12;
    pub const WINDOW_BOUNDS: u32 = 13;
    pub const WINDOW_AT: u32 = 14;
    pub const WINDOW_METADATA: u32 = 15;
    pub const WINDOW_OPACITY: u32 = 16;
    pub const WINDOW_RESOLUTION: u32 = 17;
    pub const WINDOW_TAGS: u32 = 18;
    pub const SPACES: u32 = 19;
    pub const POINTER_STATE: u32 = 20;
    pub const DOCK_BOUNDS: u32 = 21;
    pub const POINTER_MOTION: u32 = 100;
    pub const POINTER_BUTTON: u32 = 101;
    pub const KEYBOARD_KEY: u32 = 102;
    pub const APP_ACTIVATE: u32 = 103;
    pub const KEYBOARD_LAYOUT: u32 = 104;
    pub const SCREENSHOT: u32 = 105;
    pub const STATUS_FRAME: u32 = 106;
    pub const REPLY: u32 = 107;
    pub const REPLY_FRAME: u32 = 108;
    pub const SPACES_REPLY: u32 = 109;
}

/// The `arg0` of a failed reply (`kCGErrorFailure`).
const FAILURE: i32 = 1000;
const WINDOW_ORDERED: u32 = 1;
const WINDOW_OPAQUE: u32 = 2;
const SCREENSHOT_CURSOR: i32 = 1;
const SCREENSHOT_OUTPUT: i32 = 2;

/// Position and size in top-left desktop coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    fn write(self, frame: &mut AquaIpcMsg) {
        (frame.x, frame.y) = (self.x, self.y);
        (frame.w, frame.h) = (self.width, self.height);
    }

    fn read(frame: &AquaIpcMsg) -> Self {
        Self {
            x: frame.x,
            y: frame.y,
            width: frame.w,
            height: frame.h,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppPolicy {
    Regular,
    /// A UI element or background-only app (`LSUIElement` or `LSBackgroundOnly`
    /// true), which launching never activates.
    UiElement,
}

/// A message from an app (or the screenshot tool) to WindowServer.
///
/// The sender's pid and the request sequence number are header fields, given to
/// [`ClientMessage::encode`]. A `wid` is a global window ID.
#[derive(Clone, Debug, PartialEq)]
pub enum ClientMessage {
    /// Register the socket. Answered with [`Connected`].
    Connect,
    /// Sent once on connect, before any window message.
    AppPolicy(AppPolicy),
    /// Answered with the new ID and accepted [`Geometry`]. `wid` is zero from a
    /// client; WindowServer assigns it.
    Create {
        wid: u32,
        rect: Rect,
        backing_type: i32,
    },
    /// Change window bounds. `keep_origin` preserves the server's origin.
    Shape {
        wid: u32,
        rect: Rect,
        keep_origin: bool,
    },
    Move {
        wid: u32,
        x: i32,
        y: i32,
    },
    /// Stack relative to `relative_to` (zero for no reference). Place 2 raises
    /// above all windows in its stacking group.
    Order {
        wid: u32,
        place: i32,
        relative_to: u32,
    },
    /// At most 23 bytes of the title are carried.
    Title {
        wid: u32,
        title: String,
        /// An AppKit status-item popup.
        status_popup: bool,
    },
    /// Publish a frame for the current window size. `frame` is the producer's
    /// frame counter.
    Flush {
        wid: u32,
        width: u32,
        height: u32,
        stride: u32,
        frame: u32,
    },
    Release {
        wid: u32,
    },
    Level {
        wid: u32,
        level: i32,
    },
    ActivatePid {
        target: u32,
    },
    /// Register or remove a sorted menu-bar window.
    StatusItem {
        wid: u32,
        registered: bool,
    },
    /// Answered with [`Geometry`].
    WindowBounds {
        wid: u32,
    },
    /// Find the visible window at a desktop pixel. Answered with [`Hit`].
    WindowAt {
        x: i32,
        y: i32,
    },
    /// Answered with [`Metadata`].
    WindowMetadata {
        wid: u32,
    },
    WindowOpacity {
        wid: u32,
        opaque: bool,
    },
    WindowResolution {
        wid: u32,
        resolution: f64,
    },
    /// Set or clear the tag bits in `mask`.
    WindowTags {
        wid: u32,
        mask: [u8; 16],
        clear: bool,
    },
    /// A Spaces request, followed on the socket by `len` bytes of JSON.
    Spaces {
        len: u32,
    },
    /// Answered with [`PointerState`].
    PointerState,
    /// Answered with [`DockBounds`].
    DockBounds,
    /// Save the desktop to a PNG file named in at most 23 bytes.
    Screenshot {
        name: String,
        cursor: bool,
        /// Capture the output buffer, including letterbox.
        output: bool,
    },
}

impl ClientMessage {
    /// The window the message is about, or zero.
    pub fn wid(&self) -> u32 {
        match *self {
            Self::Create { wid, .. }
            | Self::Shape { wid, .. }
            | Self::Move { wid, .. }
            | Self::Order { wid, .. }
            | Self::Title { wid, .. }
            | Self::Flush { wid, .. }
            | Self::Release { wid }
            | Self::Level { wid, .. }
            | Self::StatusItem { wid, .. }
            | Self::WindowBounds { wid }
            | Self::WindowMetadata { wid }
            | Self::WindowOpacity { wid, .. }
            | Self::WindowResolution { wid, .. }
            | Self::WindowTags { wid, .. } => wid,
            Self::Connect
            | Self::AppPolicy(_)
            | Self::ActivatePid { .. }
            | Self::WindowAt { .. }
            | Self::Spaces { .. }
            | Self::PointerState
            | Self::DockBounds
            | Self::Screenshot { .. } => 0,
        }
    }

    /// Build the frame. `Flush` carries its own counter in place of `seq`.
    pub fn encode(&self, pid: u32, seq: u32) -> AquaIpcMsg {
        let mut frame = AquaIpcMsg::new(0);
        (frame.pid, frame.seq, frame.wid) = (pid, seq, self.wid());
        frame.op = match *self {
            Self::Connect => op::CONNECT,
            Self::AppPolicy(policy) => {
                frame.arg0 = i32::from(policy == AppPolicy::UiElement);
                op::APP_POLICY
            }
            Self::Create {
                rect, backing_type, ..
            } => {
                rect.write(&mut frame);
                frame.arg0 = backing_type;
                op::CREATE
            }
            Self::Shape {
                rect, keep_origin, ..
            } => {
                rect.write(&mut frame);
                frame.arg0 = keep_origin.into();
                op::SHAPE
            }
            Self::Move { x, y, .. } => {
                (frame.x, frame.y) = (x, y);
                op::MOVE
            }
            Self::Order {
                place, relative_to, ..
            } => {
                (frame.arg0, frame.w) = (place, relative_to);
                op::ORDER
            }
            Self::Title {
                ref title,
                status_popup,
                ..
            } => {
                frame.set_text(title);
                frame.arg0 = status_popup.into();
                op::TITLE
            }
            Self::Flush {
                width,
                height,
                stride,
                frame: counter,
                ..
            } => {
                (frame.w, frame.h) = (width, height);
                (frame.arg0, frame.seq) = (stride as i32, counter);
                op::FLUSH
            }
            Self::Release { .. } => op::RELEASE,
            Self::Level { level, .. } => {
                frame.arg0 = level;
                op::LEVEL
            }
            Self::ActivatePid { target } => {
                frame.arg0 = target as i32;
                op::ACTIVATE_PID
            }
            Self::StatusItem { registered, .. } => {
                frame.arg0 = registered.into();
                op::STATUS_ITEM
            }
            Self::WindowBounds { .. } => op::WINDOW_BOUNDS,
            Self::WindowAt { x, y } => {
                (frame.x, frame.y) = (x, y);
                op::WINDOW_AT
            }
            Self::WindowMetadata { .. } => op::WINDOW_METADATA,
            Self::WindowOpacity { opaque, .. } => {
                frame.arg0 = opaque.into();
                op::WINDOW_OPACITY
            }
            Self::WindowResolution { resolution, .. } => {
                frame.text[..8].copy_from_slice(&resolution.to_le_bytes());
                op::WINDOW_RESOLUTION
            }
            Self::WindowTags { mask, clear, .. } => {
                frame.text[..16].copy_from_slice(&mask);
                frame.arg0 = clear.into();
                op::WINDOW_TAGS
            }
            Self::Spaces { len } => {
                frame.w = len;
                op::SPACES
            }
            Self::PointerState => op::POINTER_STATE,
            Self::DockBounds => op::DOCK_BOUNDS,
            Self::Screenshot {
                ref name,
                cursor,
                output,
            } => {
                frame.set_text(name);
                frame.arg0 = if cursor { SCREENSHOT_CURSOR } else { 0 }
                    | if output { SCREENSHOT_OUTPUT } else { 0 };
                op::SCREENSHOT
            }
        };
        frame
    }

    /// Read the message in a frame. The pid and sequence number stay in the
    /// frame header. `None` for a bad magic number or an unknown opcode.
    pub fn decode(frame: &AquaIpcMsg) -> Option<Self> {
        if frame.magic != AQUA_MAGIC {
            return None;
        }
        let wid = frame.wid;
        let flag = frame.arg0 != 0;
        Some(match frame.op {
            op::CONNECT => Self::Connect,
            op::APP_POLICY => Self::AppPolicy(if frame.arg0 == 1 {
                AppPolicy::UiElement
            } else {
                AppPolicy::Regular
            }),
            op::CREATE => Self::Create {
                wid,
                rect: Rect::read(frame),
                backing_type: frame.arg0,
            },
            op::SHAPE => Self::Shape {
                wid,
                rect: Rect::read(frame),
                keep_origin: flag,
            },
            op::MOVE => Self::Move {
                wid,
                x: frame.x,
                y: frame.y,
            },
            op::ORDER => Self::Order {
                wid,
                place: frame.arg0,
                relative_to: frame.w,
            },
            op::TITLE => Self::Title {
                wid,
                title: frame.text_str(),
                status_popup: flag,
            },
            op::FLUSH => Self::Flush {
                wid,
                width: frame.w,
                height: frame.h,
                stride: u32::try_from(frame.arg0).unwrap_or(0),
                frame: frame.seq,
            },
            op::RELEASE => Self::Release { wid },
            op::LEVEL => Self::Level {
                wid,
                level: frame.arg0,
            },
            op::ACTIVATE_PID => Self::ActivatePid {
                target: u32::try_from(frame.arg0).unwrap_or(0),
            },
            op::STATUS_ITEM => Self::StatusItem {
                wid,
                registered: flag,
            },
            op::WINDOW_BOUNDS => Self::WindowBounds { wid },
            op::WINDOW_AT => Self::WindowAt {
                x: frame.x,
                y: frame.y,
            },
            op::WINDOW_METADATA => Self::WindowMetadata { wid },
            op::WINDOW_OPACITY => Self::WindowOpacity { wid, opaque: flag },
            op::WINDOW_RESOLUTION => Self::WindowResolution {
                wid,
                resolution: f64::from_le_bytes(frame.text[..8].try_into().unwrap()),
            },
            op::WINDOW_TAGS => Self::WindowTags {
                wid,
                mask: frame.text[..16].try_into().unwrap(),
                clear: flag,
            },
            op::SPACES => Self::Spaces { len: frame.w },
            op::POINTER_STATE => Self::PointerState,
            op::DOCK_BOUNDS => Self::DockBounds,
            op::SCREENSHOT => Self::Screenshot {
                name: frame.text_str(),
                cursor: frame.arg0 & SCREENSHOT_CURSOR != 0,
                output: frame.arg0 & SCREENSHOT_OUTPUT != 0,
            },
            _ => return None,
        })
    }
}

/// The body of a successful reply. The request decides which one to read.
pub trait ReplyBody: Sized {
    fn write(&self, frame: &mut AquaIpcMsg);
    fn read(frame: &AquaIpcMsg) -> Self;
}

/// Reply to [`ClientMessage::Connect`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connected {
    pub connection: u32,
    pub display: DisplayConfig,
}

impl ReplyBody for Connected {
    fn write(&self, frame: &mut AquaIpcMsg) {
        frame.w = self.connection;
        frame.text[..4].copy_from_slice(&self.display.width.to_le_bytes());
        frame.text[4..8].copy_from_slice(&self.display.height.to_le_bytes());
        frame.text[8..12].copy_from_slice(&self.display.refresh_hz.to_le_bytes());
    }

    fn read(frame: &AquaIpcMsg) -> Self {
        let read =
            |offset: usize| u32::from_le_bytes(frame.text[offset..offset + 4].try_into().unwrap());
        Self {
            connection: frame.w,
            display: DisplayConfig {
                width: read(0),
                height: read(4),
                refresh_hz: read(8),
            },
        }
    }
}

/// A window's accepted bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Geometry {
    pub wid: u32,
    pub rect: Rect,
}

impl ReplyBody for Geometry {
    fn write(&self, frame: &mut AquaIpcMsg) {
        frame.wid = self.wid;
        self.rect.write(frame);
    }

    fn read(frame: &AquaIpcMsg) -> Self {
        Self {
            wid: frame.wid,
            rect: Rect::read(frame),
        }
    }
}

/// The window under a point. All zero for an empty hit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hit {
    pub wid: u32,
    /// The owner's connection ID.
    pub owner: u32,
    pub x: i32,
    pub y: i32,
}

impl ReplyBody for Hit {
    fn write(&self, frame: &mut AquaIpcMsg) {
        (frame.wid, frame.w) = (self.wid, self.owner);
        (frame.x, frame.y) = (self.x, self.y);
    }

    fn read(frame: &AquaIpcMsg) -> Self {
        Self {
            wid: frame.wid,
            owner: frame.w,
            x: frame.x,
            y: frame.y,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metadata {
    pub wid: u32,
    pub level: i32,
    pub backing_type: i32,
    pub ordered: bool,
    pub opaque: bool,
    /// The owner's connection ID.
    pub owner: u32,
    pub tags: [u8; 16],
    pub resolution: f64,
}

impl ReplyBody for Metadata {
    fn write(&self, frame: &mut AquaIpcMsg) {
        frame.wid = self.wid;
        (frame.x, frame.y) = (self.level, self.backing_type);
        frame.w = if self.ordered { WINDOW_ORDERED } else { 0 }
            | if self.opaque { WINDOW_OPAQUE } else { 0 };
        frame.h = self.owner;
        frame.text[..16].copy_from_slice(&self.tags);
        frame.text[16..].copy_from_slice(&self.resolution.to_le_bytes());
    }

    fn read(frame: &AquaIpcMsg) -> Self {
        Self {
            wid: frame.wid,
            level: frame.x,
            backing_type: frame.y,
            ordered: frame.w & WINDOW_ORDERED != 0,
            opaque: frame.w & WINDOW_OPAQUE != 0,
            owner: frame.h,
            tags: frame.text[..16].try_into().unwrap(),
            resolution: f64::from_le_bytes(frame.text[16..].try_into().unwrap()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerState {
    pub x: i32,
    pub y: i32,
    pub input: InputSnapshot,
}

impl ReplyBody for PointerState {
    fn write(&self, frame: &mut AquaIpcMsg) {
        (frame.x, frame.y) = (self.x, self.y);
        self.input.write(frame);
    }

    fn read(frame: &AquaIpcMsg) -> Self {
        Self {
            x: frame.x,
            y: frame.y,
            input: InputSnapshot::read(frame),
        }
    }
}

/// The visible Dock, with Big Sur's orientation and reason values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DockBounds {
    pub rect: Rect,
    pub orientation: i32,
    pub reason: i32,
}

impl ReplyBody for DockBounds {
    fn write(&self, frame: &mut AquaIpcMsg) {
        self.rect.write(frame);
        frame.text[..4].copy_from_slice(&self.orientation.to_le_bytes());
        frame.text[4..8].copy_from_slice(&self.reason.to_le_bytes());
    }

    fn read(frame: &AquaIpcMsg) -> Self {
        Self {
            rect: Rect::read(frame),
            orientation: i32::from_le_bytes(frame.text[..4].try_into().unwrap()),
            reason: i32::from_le_bytes(frame.text[4..8].try_into().unwrap()),
        }
    }
}

/// The answer to a request, read as the [`ReplyBody`] that request calls for.
#[derive(Clone, Copy, Debug)]
pub struct Reply(AquaIpcMsg);

impl Reply {
    pub fn new(seq: u32, body: &impl ReplyBody) -> Self {
        let mut frame = AquaIpcMsg::new(0);
        frame.seq = seq;
        body.write(&mut frame);
        Self(frame)
    }

    /// A successful reply with no body.
    pub fn empty(seq: u32) -> Self {
        let mut frame = AquaIpcMsg::new(0);
        frame.seq = seq;
        Self(frame)
    }

    pub fn failed(seq: u32) -> Self {
        let mut reply = Self::empty(seq);
        reply.0.arg0 = FAILURE;
        reply
    }

    pub fn seq(&self) -> u32 {
        self.0.seq
    }

    /// The body, or `None` if the request failed.
    pub fn body<R: ReplyBody>(&self) -> Option<R> {
        (self.0.arg0 == 0).then(|| R::read(&self.0))
    }
}

/// A keyboard or pointer event for a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputEvent {
    pub wid: u32,
    /// Pointer position in top-left desktop coordinates.
    pub x: i32,
    pub y: i32,
    /// The session's `INPUT_*` modifier bits after this event.
    pub modifiers: u32,
    pub action: InputAction,
    pub snapshot: InputSnapshot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputAction {
    /// An XKB key code (evdev plus 8).
    Key {
        code: u32,
        down: bool,
    },
    /// An evdev button code.
    Button {
        code: u32,
        down: bool,
    },
    Motion,
}

/// A message from WindowServer to a client. The recipient's pid is a header
/// field, given to [`ServerMessage::encode`].
#[derive(Clone, Debug)]
pub enum ServerMessage {
    Reply(Reply),
    /// A successful `Move` or `Shape` reply with a [`Geometry`] body. Clients
    /// apply it before handling later events.
    FrameReply(Reply),
    /// Followed on the socket by `len` bytes of JSON.
    SpacesReply {
        seq: u32,
        status: i32,
        len: u32,
    },
    /// Where a registered status item now is.
    StatusFrame(Geometry),
    Input(InputEvent),
    AppActivate {
        active: bool,
    },
    KeyboardLayout {
        /// At most 23 bytes are carried.
        name: String,
    },
    /// Answers [`ClientMessage::Screenshot`]. `code` is zero on success.
    Screenshot {
        seq: u32,
        code: i32,
        width: u32,
        height: u32,
    },
}

impl ServerMessage {
    pub fn encode(&self, pid: u32) -> AquaIpcMsg {
        let mut frame = AquaIpcMsg::new(0);
        match *self {
            Self::Reply(Reply(reply)) => {
                frame = reply;
                frame.op = op::REPLY;
            }
            Self::FrameReply(Reply(reply)) => {
                frame = reply;
                frame.op = op::REPLY_FRAME;
            }
            Self::SpacesReply { seq, status, len } => {
                frame.op = op::SPACES_REPLY;
                (frame.seq, frame.arg0, frame.w) = (seq, status, len);
            }
            Self::StatusFrame(geometry) => {
                frame.op = op::STATUS_FRAME;
                geometry.write(&mut frame);
            }
            Self::Input(event) => {
                frame.wid = event.wid;
                (frame.x, frame.y, frame.h) = (event.x, event.y, event.modifiers);
                let (opcode, code, down) = match event.action {
                    InputAction::Key { code, down } => (op::KEYBOARD_KEY, code, down),
                    InputAction::Button { code, down } => (op::POINTER_BUTTON, code, down),
                    InputAction::Motion => (op::POINTER_MOTION, 0, false),
                };
                (frame.op, frame.w, frame.arg0) = (opcode, code, down.into());
                event.snapshot.write(&mut frame);
            }
            Self::AppActivate { active } => {
                frame.op = op::APP_ACTIVATE;
                frame.arg0 = active.into();
            }
            Self::KeyboardLayout { ref name } => {
                frame.op = op::KEYBOARD_LAYOUT;
                frame.set_text(name);
            }
            Self::Screenshot {
                seq,
                code,
                width,
                height,
            } => {
                frame.op = op::SCREENSHOT;
                (frame.seq, frame.arg0, frame.w, frame.h) = (seq, code, width, height);
            }
        }
        frame.pid = pid;
        frame
    }

    /// Read the message in a frame. `None` for a bad magic number or an unknown
    /// opcode.
    pub fn decode(frame: &AquaIpcMsg) -> Option<Self> {
        if frame.magic != AQUA_MAGIC {
            return None;
        }
        let input = |action| {
            Self::Input(InputEvent {
                wid: frame.wid,
                x: frame.x,
                y: frame.y,
                modifiers: frame.h,
                action,
                snapshot: InputSnapshot::read(frame),
            })
        };
        let down = frame.arg0 != 0;
        Some(match frame.op {
            op::REPLY => Self::Reply(Reply(*frame)),
            op::REPLY_FRAME => Self::FrameReply(Reply(*frame)),
            op::SPACES_REPLY => Self::SpacesReply {
                seq: frame.seq,
                status: frame.arg0,
                len: frame.w,
            },
            op::STATUS_FRAME => Self::StatusFrame(Geometry::read(frame)),
            op::KEYBOARD_KEY => input(InputAction::Key {
                code: frame.w,
                down,
            }),
            op::POINTER_BUTTON => input(InputAction::Button {
                code: frame.w,
                down,
            }),
            op::POINTER_MOTION => input(InputAction::Motion),
            op::APP_ACTIVATE => Self::AppActivate { active: down },
            op::KEYBOARD_LAYOUT => Self::KeyboardLayout {
                name: frame.text_str(),
            },
            op::SCREENSHOT => Self::Screenshot {
                seq: frame.seq,
                code: frame.arg0,
                width: frame.w,
                height: frame.h,
            },
            _ => return None,
        })
    }

    /// The sequence number of the request this answers, if it is a reply.
    /// Screenshot replies go to a tool, which reads them itself.
    pub fn reply_seq(&self) -> Option<u32> {
        match self {
            Self::Reply(reply) | Self::FrameReply(reply) => Some(reply.seq()),
            Self::SpacesReply { seq, .. } => Some(*seq),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fields after the magic number and pid, as the wire has always had them.
    type Wire = (u32, u32, i32, i32, u32, u32, i32, u32);

    fn wire(frame: AquaIpcMsg) -> Wire {
        (
            frame.op, frame.wid, frame.x, frame.y, frame.w, frame.h, frame.arg0, frame.seq,
        )
    }

    fn text(bytes: &[u8]) -> [u8; 24] {
        let mut text = [0; 24];
        text[..bytes.len()].copy_from_slice(bytes);
        text
    }

    const RECT: Rect = Rect {
        x: -1,
        y: 2,
        width: 3,
        height: 4,
    };

    #[test]
    fn client_messages_keep_their_frames() {
        use ClientMessage as C;
        let mut tags = [0; 16];
        tags[15] = 0xff;
        let title = "abcdefghijklmnopqrstuvw";
        #[rustfmt::skip]
        let cases: Vec<(C, Wire, [u8; 24])> = vec![
            (C::Connect, (12, 0, 0, 0, 0, 0, 0, 9), text(b"")),
            (C::AppPolicy(AppPolicy::Regular), (10, 0, 0, 0, 0, 0, 0, 9), text(b"")),
            (C::AppPolicy(AppPolicy::UiElement), (10, 0, 0, 0, 0, 0, 1, 9), text(b"")),
            (C::Create { wid: 0, rect: RECT, backing_type: 2 }, (1, 0, -1, 2, 3, 4, 2, 9), text(b"")),
            (C::Shape { wid: 5, rect: RECT, keep_origin: true }, (2, 5, -1, 2, 3, 4, 1, 9), text(b"")),
            (C::Move { wid: 5, x: -1, y: 2 }, (3, 5, -1, 2, 0, 0, 0, 9), text(b"")),
            (C::Order { wid: 5, place: -1, relative_to: 6 }, (4, 5, 0, 0, 6, 0, -1, 9), text(b"")),
            (C::Title { wid: 5, title: title.into(), status_popup: true }, (5, 5, 0, 0, 0, 0, 1, 9), text(title.as_bytes())),
            (C::Flush { wid: 5, width: 3, height: 4, stride: 12, frame: 7 }, (6, 5, 0, 0, 3, 4, 12, 7), text(b"")),
            (C::Release { wid: 5 }, (7, 5, 0, 0, 0, 0, 0, 9), text(b"")),
            (C::Level { wid: 5, level: 20 }, (8, 5, 0, 0, 0, 0, 20, 9), text(b"")),
            (C::ActivatePid { target: 42 }, (9, 0, 0, 0, 0, 0, 42, 9), text(b"")),
            (C::StatusItem { wid: 5, registered: true }, (11, 5, 0, 0, 0, 0, 1, 9), text(b"")),
            (C::WindowBounds { wid: 5 }, (13, 5, 0, 0, 0, 0, 0, 9), text(b"")),
            (C::WindowAt { x: -1, y: 2 }, (14, 0, -1, 2, 0, 0, 0, 9), text(b"")),
            (C::WindowMetadata { wid: 5 }, (15, 5, 0, 0, 0, 0, 0, 9), text(b"")),
            (C::WindowOpacity { wid: 5, opaque: true }, (16, 5, 0, 0, 0, 0, 1, 9), text(b"")),
            (C::WindowResolution { wid: 5, resolution: 1.5 }, (17, 5, 0, 0, 0, 0, 0, 9), text(&1.5f64.to_le_bytes())),
            (C::WindowTags { wid: 5, mask: tags, clear: true }, (18, 5, 0, 0, 0, 0, 1, 9), text(&tags)),
            (C::Spaces { len: 80 }, (19, 0, 0, 0, 80, 0, 0, 9), text(b"")),
            (C::PointerState, (20, 0, 0, 0, 0, 0, 0, 9), text(b"")),
            (C::DockBounds, (21, 0, 0, 0, 0, 0, 0, 9), text(b"")),
            (C::Screenshot { name: "a.png".into(), cursor: true, output: true }, (105, 0, 0, 0, 0, 0, 3, 9), text(b"a.png")),
        ];
        for (message, expected, expected_text) in cases {
            let frame = message.encode(258, 9);
            assert_eq!((frame.magic, frame.pid), (AQUA_MAGIC, 258), "{message:?}");
            assert_eq!(wire(frame), expected, "{message:?}");
            assert_eq!(frame.text, expected_text, "{message:?}");
            assert_eq!(ClientMessage::decode(&frame), Some(message));
        }
    }

    #[test]
    fn server_messages_keep_their_frames() {
        use ServerMessage as S;
        let snapshot = InputSnapshot {
            timestamp_ns: 1,
            buttons: 2,
            event_number: 3,
            click_count: 4,
        };
        let input = |action| {
            S::Input(InputEvent {
                wid: 5,
                x: -1,
                y: 2,
                modifiers: 8,
                action,
                snapshot,
            })
        };
        let input_text = text(&[1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4]);
        let geometry = Geometry { wid: 5, rect: RECT };
        #[rustfmt::skip]
        let cases: Vec<(S, Wire, [u8; 24])> = vec![
            (S::Reply(Reply::new(9, &geometry)), (107, 5, -1, 2, 3, 4, 0, 9), text(b"")),
            (S::Reply(Reply::failed(9)), (107, 0, 0, 0, 0, 0, 1000, 9), text(b"")),
            (S::FrameReply(Reply::new(9, &geometry)), (108, 5, -1, 2, 3, 4, 0, 9), text(b"")),
            (S::SpacesReply { seq: 9, status: 2, len: 80 }, (109, 0, 0, 0, 80, 0, 2, 9), text(b"")),
            (S::StatusFrame(geometry), (106, 5, -1, 2, 3, 4, 0, 0), text(b"")),
            (input(InputAction::Motion), (100, 5, -1, 2, 0, 8, 0, 0), input_text),
            (input(InputAction::Button { code: 0x110, down: true }), (101, 5, -1, 2, 0x110, 8, 1, 0), input_text),
            (input(InputAction::Key { code: 38, down: false }), (102, 5, -1, 2, 38, 8, 0, 0), input_text),
            (S::AppActivate { active: true }, (103, 0, 0, 0, 0, 0, 1, 0), text(b"")),
            (S::KeyboardLayout { name: "de".into() }, (104, 0, 0, 0, 0, 0, 0, 0), text(b"de")),
            (S::Screenshot { seq: 9, code: 0, width: 1280, height: 800 }, (105, 0, 0, 0, 1280, 800, 0, 9), text(b"")),
        ];
        for (message, expected, expected_text) in cases {
            let frame = message.encode(258);
            assert_eq!((frame.magic, frame.pid), (AQUA_MAGIC, 258), "{message:?}");
            assert_eq!(wire(frame), expected, "{message:?}");
            assert_eq!(frame.text, expected_text, "{message:?}");
            let decoded = ServerMessage::decode(&frame).expect("decodes");
            assert_eq!(decoded.encode(258).to_bytes(), frame.to_bytes());
        }
    }

    #[test]
    fn reply_bodies_round_trip() {
        fn check<R: ReplyBody + PartialEq + std::fmt::Debug>(body: R) {
            assert_eq!(Reply::new(1, &body).body(), Some(body));
            assert_eq!(Reply::failed(1).body::<R>(), None);
        }
        check(Connected {
            connection: 0x10001,
            display: DisplayConfig {
                width: 1440,
                height: 900,
                refresh_hz: 60,
            },
        });
        check(Geometry { wid: 5, rect: RECT });
        check(Hit {
            wid: 5,
            owner: 6,
            x: -1,
            y: 2,
        });
        check(Metadata {
            wid: 5,
            level: 25,
            backing_type: 2,
            ordered: true,
            opaque: false,
            owner: 6,
            tags: [7; 16],
            resolution: 1.5,
        });
        check(PointerState {
            x: 1,
            y: 2,
            input: InputSnapshot {
                buttons: 1,
                ..InputSnapshot::default()
            },
        });
        check(DockBounds {
            rect: RECT,
            orientation: 2,
            reason: 0,
        });
    }

    #[test]
    fn unknown_frames_are_not_messages() {
        let unknown = AquaIpcMsg::new(99);
        assert_eq!(ClientMessage::decode(&unknown), None);
        assert!(ServerMessage::decode(&unknown).is_none());
        let mut bad_magic = ClientMessage::Connect.encode(1, 1);
        bad_magic.magic = 0;
        assert_eq!(ClientMessage::decode(&bad_magic), None);
    }
}
