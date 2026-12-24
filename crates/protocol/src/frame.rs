//! The fixed-size frame and the traits that fill and read it.

use num_enum::{IntoPrimitive, TryFromPrimitive};
use sugarplum_models::{Pid, Seq};
use zerocopy::little_endian::{I32, U32};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

/// Bytes in a frame.
pub const FRAME_LEN: usize = 64;

/// The first word of every frame, "AUQA" on the wire.
pub const MAGIC: u32 = 0x4151_5541;

/// One message on the socket.
///
/// Apart from `magic`, `op`, `pid` and `seq`, each opcode gives the fields its
/// own meaning.
#[repr(C, align(4))]
#[derive(Clone, Copy, Debug, FromBytes, IntoBytes, Immutable, KnownLayout)]
pub struct Frame {
    /// [`MAGIC`].
    pub magic: U32,
    /// An [`Opcode`].
    pub op: U32,
    /// A window number.
    pub wid: U32,
    /// The client's process.
    pub pid: U32,
    /// Often a horizontal position.
    pub x: I32,
    /// Often a vertical position.
    pub y: I32,
    /// Often a width.
    pub w: U32,
    /// Often a height.
    pub h: U32,
    /// A signed argument or status.
    pub arg0: I32,
    /// The request's sequence number.
    pub seq: U32,
    /// Text or packed values.
    pub text: [u8; 24],
}

const _: () = assert!(size_of::<Frame>() == FRAME_LEN);
const _: () = assert!(align_of::<Frame>() == 4);
const _: () = assert!(Frame::TEXT_MAX + 1 == 24);

impl Frame {
    /// The most bytes of text a frame carries: its 24-byte field leaves a terminating NUL.
    pub const TEXT_MAX: usize = 23;

    /// A frame with its header set and every other field zero.
    pub fn new(header: Header) -> Self {
        Self {
            magic: MAGIC.into(),
            pid: header.pid.0.into(),
            seq: header.seq.0.into(),
            ..zerocopy::transmute!([0u8; FRAME_LEN])
        }
    }

    /// The fields that do not depend on the message.
    pub const fn header(&self) -> Header {
        Header {
            pid: Pid(self.pid.get()),
            seq: Seq(self.seq.get()),
        }
    }

    /// The text field up to its first NUL.
    pub fn text_str(&self) -> String {
        let end = self
            .text
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(self.text.len());
        String::from_utf8_lossy(&self.text[..end]).into_owned()
    }

    /// Store up to 23 bytes, leaving a terminating NUL.
    pub(crate) fn set_text(&mut self, text: &str) {
        let bytes = text.as_bytes();
        let length = bytes.len().min(Self::TEXT_MAX);
        self.text[..length].copy_from_slice(&bytes[..length]);
    }
}

impl From<[u8; FRAME_LEN]> for Frame {
    fn from(bytes: [u8; FRAME_LEN]) -> Self {
        zerocopy::transmute!(bytes)
    }
}

impl From<Frame> for [u8; FRAME_LEN] {
    fn from(frame: Frame) -> Self {
        zerocopy::transmute!(frame)
    }
}

/// The part of a frame every message has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    /// The client's process: the sender of a request, the recipient of an
    /// answer or event.
    pub pid: Pid,
    /// The request's sequence number, or zero.
    pub seq: Seq,
}

impl From<Pid> for Header {
    fn from(pid: Pid) -> Self {
        Self {
            pid,
            seq: Seq::default(),
        }
    }
}

/// What a frame carries. Both directions share one number space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, IntoPrimitive, TryFromPrimitive)]
#[repr(u32)]
pub enum Opcode {
    /// Make a window.
    Create = 1,
    /// Change a window's bounds.
    Shape = 2,
    /// Change a window's origin.
    Move = 3,
    /// Change a window's stacking position.
    Order = 4,
    /// Name a window.
    Title = 5,
    /// Publish a window's pixels.
    Flush = 6,
    /// Destroy a window.
    Release = 7,
    /// Set a window's level.
    Level = 8,
    /// Make an app the front app.
    ActivatePid = 9,
    /// Say whether the app is a regular one that can own the menu bar.
    AppPolicy = 10,
    /// Register or remove a menu-bar status window.
    StatusItem = 11,
    /// Register the socket.
    Connect = 12,
    /// Query a window's bounds.
    WindowBounds = 13,
    /// Query the window under a point.
    WindowAt = 14,
    /// Query a window's attributes.
    WindowMetadata = 15,
    /// Set a window's opacity.
    WindowOpacity = 16,
    /// Set a window's resolution.
    WindowResolution = 17,
    /// Set or clear window tags.
    WindowTags = 18,
    /// A Spaces request.
    Spaces = 19,
    /// Query the pointer.
    PointerState = 20,
    /// Query the Dock's bounds.
    DockBounds = 21,
    /// Set an app's background event mask and shape.
    BackgroundEvents = 22,
    /// Query an app's background event mask.
    BackgroundMask = 23,
    /// Set a window's fade on order-out.
    WindowFade = 24,
    /// Describe the app's menu bar.
    MenuBars = 25,
    /// Complete the click activation WindowServer deferred.
    DeferredOrdering = 26,
    /// Apply a transaction's operations as one step.
    Transaction = 27,
    /// Attach a window to another's ordering group.
    AddToOrderingGroup = 28,
    /// Take a window out of its ordering group.
    RemoveFromOrderingGroup = 29,
    /// Query the windows attached under a window.
    CopyOrderingGroup = 30,
    /// A Mach message the relay received for WindowServer, followed by its payload (see [`mach`](crate::mach)).
    MachRequest = 31,
    /// What the relay read from one of its memory objects, followed by the bytes.
    MachMemoryData = 32,
    /// A connection says it presents the windows of its process, see [`ClientMessage::Present`](crate::ClientMessage::Present).
    Present = 33,
    /// What became of a front app report, see
    /// [`ClientMessage::MachFrontAppReported`](crate::ClientMessage::MachFrontAppReported).
    MachFrontAppReported = 34,
    /// The pointer moved.
    PointerMotion = 100,
    /// A pointer button changed.
    PointerButton = 101,
    /// A key changed.
    KeyboardKey = 102,
    /// The app gained or lost activation.
    AppActivate = 103,
    /// The session's keyboard layout.
    KeyboardLayout = 104,
    /// A screenshot request, and its answer.
    Screenshot = 105,
    /// A status item's new place.
    StatusFrame = 106,
    /// The answer to a request.
    Reply = 107,
    /// The answer to a move or shape.
    ReplyFrame = 108,
    /// The answer to a Spaces request.
    SpacesReply = 109,
    /// The pointer entered a background event shape.
    PointerEntered = 110,
    /// The pointer left a background event shape.
    PointerExited = 111,
    /// The pointer's pressed buttons and the session's modifiers changed.
    InputState = 112,
    /// A debug request for the window list, and its answer.
    WindowList = 113,
    /// The answer to an ordering group query.
    OrderingGroup = 114,
    /// The answer to a Mach request, followed by its payload.
    MachReply = 115,
    /// Make a memory object in the relay.
    MachMemoryCreate = 116,
    /// Write bytes, which follow the frame, into a memory object of the relay.
    MachMemoryWrite = 117,
    /// Read bytes from a memory object of the relay.
    MachMemoryRead = 118,
    /// Drop a memory object of the relay.
    MachMemoryDestroy = 119,
    /// A presenter's frame was taken, see [`ServerMessage::FrameAccepted`](crate::ServerMessage::FrameAccepted).
    FrameAccepted = 120,
    /// A window of a presenter's process is gone, see [`ServerMessage::WindowGone`](crate::ServerMessage::WindowGone).
    WindowGone = 121,
    /// Send a bare wakeup message to a port the relay holds, see [`ServerMessage::MachWake`](crate::ServerMessage::MachWake).
    MachWake = 122,
    /// Tell LaunchServices which app is in front, see [`ServerMessage::MachFrontApp`](crate::ServerMessage::MachFrontApp).
    MachFrontApp = 123,
    /// Signal a semaphore the relay holds, see [`ServerMessage::MachSignal`](crate::ServerMessage::MachSignal).
    MachSignal = 124,
}

/// Why a frame is not a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// The frame does not start with [`MAGIC`].
    #[error("bad magic number {0:#010x}")]
    Magic(u32),
    /// The opcode is not one of [`Opcode`].
    #[error("unknown opcode {0}")]
    Opcode(u32),
    /// The opcode belongs to the other direction.
    #[error("{0:?} is not a message in this direction")]
    Direction(Opcode),
    /// A field holds a value outside its set.
    #[error("invalid {field} value {value}")]
    Value {
        /// The field's name.
        field: &'static str,
        /// The value found.
        value: i64,
    },
}

/// A value that is carried in frame fields.
pub trait Encode {
    /// Write this value's fields, leaving the others alone.
    fn encode_into(&self, frame: &mut Frame);

    /// A new frame holding this value.
    fn encode(&self, header: Header) -> Frame {
        let mut frame = Frame::new(header);
        self.encode_into(&mut frame);
        frame
    }
}

/// A value that can be read from frame fields.
pub trait Decode: Sized {
    /// Read the value in a frame.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] if the frame does not hold such a value.
    fn decode(frame: &Frame) -> Result<Self, DecodeError>;
}

/// Check the magic number and name the opcode.
pub(crate) fn opcode(frame: &Frame) -> Result<Opcode, DecodeError> {
    let magic = frame.magic.get();
    if magic != MAGIC {
        return Err(DecodeError::Magic(magic));
    }
    let op = frame.op.get();
    Opcode::try_from(op).map_err(|_| DecodeError::Opcode(op))
}
