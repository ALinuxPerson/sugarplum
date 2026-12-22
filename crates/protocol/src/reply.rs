//! Replies and their bodies.

use sugarplum_models::{
    BackingType, ConnectionId, DesktopPoint, DesktopRect, DesktopSize, DisplayConfig, DisplayScale,
    DockOrientation, DockReason, EventMask, HostTime, InputSnapshot, Modifiers, MouseButtons,
    PixelScale, RefreshRate, Seq, WindowId, WindowLevel, WindowTags,
};
use zerocopy::little_endian::{F64, I32, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use crate::{Decode, DecodeError, Encode, Frame, Header};

/// The body of a successful reply. The request decides which one to read.
pub trait ReplyBody: Encode + Decode {}

impl Encode for DesktopRect {
    fn encode_into(&self, frame: &mut Frame) {
        frame.x.set(self.origin.x);
        frame.y.set(self.origin.y);
        frame.w.set(self.size.width);
        frame.h.set(self.size.height);
    }
}

impl Decode for DesktopRect {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        Ok(Self::new(
            frame.x.get(),
            frame.y.get(),
            frame.w.get(),
            frame.h.get(),
        ))
    }
}

/// The text field of input events and pointer query replies.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct SnapshotText {
    timestamp_ns: U64,
    buttons: U32,
    event_number: U32,
    click_count: U32,
    unused: [u8; 4],
}

impl Encode for InputSnapshot {
    fn encode_into(&self, frame: &mut Frame) {
        frame.text = zerocopy::transmute!(SnapshotText {
            timestamp_ns: self.timestamp.as_nanos().into(),
            buttons: self.buttons.bits().into(),
            event_number: self.event_number.into(),
            click_count: self.click_count.into(),
            unused: [0; 4],
        });
    }
}

impl Decode for InputSnapshot {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        let text: SnapshotText = zerocopy::transmute!(frame.text);
        Ok(Self {
            timestamp: HostTime::from_nanos(text.timestamp_ns.get()),
            buttons: MouseButtons::from_bits_retain(text.buttons.get()),
            event_number: text.event_number.get(),
            click_count: text.click_count.get(),
        })
    }
}

/// Reply to [`ClientMessage::Connect`](crate::ClientMessage::Connect).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connected {
    /// The socket's ID.
    pub connection: ConnectionId,
    /// The session's display mode.
    pub display: DisplayConfig,
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct DisplayText {
    width: U32,
    height: U32,
    refresh_hz: U32,
    scale: U32,
    unused: [u8; 8],
}

impl ReplyBody for Connected {}

impl Encode for Connected {
    fn encode_into(&self, frame: &mut Frame) {
        frame.w.set(self.connection.0);
        frame.text = zerocopy::transmute!(DisplayText {
            width: self.display.size.width.into(),
            height: self.display.size.height.into(),
            refresh_hz: self.display.refresh.0.into(),
            scale: self.display.scale_factor().into(),
            unused: [0; 8],
        });
    }
}

impl Decode for Connected {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        let text: DisplayText = zerocopy::transmute!(frame.text);
        Ok(Self {
            connection: ConnectionId(frame.w.get()),
            display: DisplayConfig {
                size: DesktopSize::new(text.width.get(), text.height.get()),
                refresh: RefreshRate(text.refresh_hz.get()),
                scale: DisplayScale::new(text.scale.get()),
            },
        })
    }
}

/// A window's accepted bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Geometry {
    /// The window.
    pub wid: WindowId,
    /// Where it is.
    pub rect: DesktopRect,
}

impl ReplyBody for Geometry {}

impl Encode for Geometry {
    fn encode_into(&self, frame: &mut Frame) {
        frame.wid.set(self.wid.0);
        self.rect.encode_into(frame);
    }
}

impl Decode for Geometry {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        Ok(Self {
            wid: WindowId(frame.wid.get()),
            rect: DesktopRect::decode(frame)?,
        })
    }
}

/// The window under a point. All zero for an empty hit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hit {
    /// The window, or [`WindowId::NONE`].
    pub wid: WindowId,
    /// The owner's connection.
    pub owner: ConnectionId,
    /// The window's top left corner.
    pub origin: DesktopPoint,
}

impl ReplyBody for Hit {}

impl Encode for Hit {
    fn encode_into(&self, frame: &mut Frame) {
        frame.wid.set(self.wid.0);
        frame.w.set(self.owner.0);
        frame.x.set(self.origin.x);
        frame.y.set(self.origin.y);
    }
}

impl Decode for Hit {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        Ok(Self {
            wid: WindowId(frame.wid.get()),
            owner: ConnectionId(frame.w.get()),
            origin: DesktopPoint::new(frame.x.get(), frame.y.get()),
        })
    }
}

bitflags::bitflags! {
    struct WindowFlags: u32 {
        const ORDERED = 1;
        const OPAQUE = 2;
    }
}

/// A window's attributes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metadata {
    /// The window.
    pub wid: WindowId,
    /// Its level.
    pub level: WindowLevel,
    /// A `CGSBackingType`.
    pub backing_type: BackingType,
    /// Whether it is ordered in.
    pub ordered: bool,
    /// Whether it is opaque.
    pub opaque: bool,
    /// The owner's connection.
    pub owner: ConnectionId,
    /// Its tag bits.
    pub tags: WindowTags,
    /// Pixels per point.
    pub resolution: PixelScale,
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct MetadataText {
    tags: [u8; 16],
    resolution: F64,
}

impl ReplyBody for Metadata {}

impl Encode for Metadata {
    fn encode_into(&self, frame: &mut Frame) {
        let mut flags = WindowFlags::empty();
        flags.set(WindowFlags::ORDERED, self.ordered);
        flags.set(WindowFlags::OPAQUE, self.opaque);
        frame.wid.set(self.wid.0);
        frame.x.set(self.level.into());
        frame.y.set(self.backing_type.into());
        frame.w.set(flags.bits());
        frame.h.set(self.owner.0);
        frame.text = zerocopy::transmute!(MetadataText {
            tags: self.tags.into(),
            resolution: self.resolution.get().into(),
        });
    }
}

impl Decode for Metadata {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        let flags = WindowFlags::from_bits_truncate(frame.w.get());
        let text: MetadataText = zerocopy::transmute!(frame.text);
        Ok(Self {
            wid: WindowId(frame.wid.get()),
            level: WindowLevel::from(frame.x.get()),
            backing_type: BackingType::from(frame.y.get()),
            ordered: flags.contains(WindowFlags::ORDERED),
            opaque: flags.contains(WindowFlags::OPAQUE),
            owner: ConnectionId(frame.h.get()),
            tags: text.tags.into(),
            resolution: PixelScale::new(text.resolution.get()),
        })
    }
}

/// The pointer's position and buttons, and the session's modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerState {
    /// Where it is.
    pub position: DesktopPoint,
    /// Its buttons.
    pub input: InputSnapshot,
    /// The session's modifiers, as input events carry them: held keys, with Caps Lock as a toggle.
    /// They travel in the frame's `w`.
    pub modifiers: Modifiers,
}

impl ReplyBody for PointerState {}

impl Encode for PointerState {
    fn encode_into(&self, frame: &mut Frame) {
        frame.x.set(self.position.x);
        frame.y.set(self.position.y);
        frame.w.set(self.modifiers.bits());
        self.input.encode_into(frame);
    }
}

impl Decode for PointerState {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        Ok(Self {
            position: DesktopPoint::new(frame.x.get(), frame.y.get()),
            input: InputSnapshot::decode(frame)?,
            modifiers: Modifiers::from_bits_retain(frame.w.get()),
        })
    }
}

/// The background event mask an app last set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackgroundMask {
    /// The events it wants, empty if it set none.
    pub mask: EventMask,
}

impl ReplyBody for BackgroundMask {}

impl Encode for BackgroundMask {
    fn encode_into(&self, frame: &mut Frame) {
        frame.w.set(self.mask.bits());
    }
}

impl Decode for BackgroundMask {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        Ok(Self {
            mask: EventMask::from_bits_retain(frame.w.get()),
        })
    }
}

/// The visible Dock, with Big Sur's orientation and reason values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DockBounds {
    /// The screen area it occupies.
    pub rect: DesktopRect,
    /// The screen edge it is on.
    pub orientation: DockOrientation,
    /// Why it has these bounds.
    pub reason: DockReason,
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct DockText {
    orientation: I32,
    reason: I32,
    unused: [u8; 16],
}

impl ReplyBody for DockBounds {}

impl Encode for DockBounds {
    fn encode_into(&self, frame: &mut Frame) {
        self.rect.encode_into(frame);
        frame.text = zerocopy::transmute!(DockText {
            orientation: i32::from(self.orientation).into(),
            reason: i32::from(self.reason).into(),
            unused: [0; 16],
        });
    }
}

impl Decode for DockBounds {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        let text: DockText = zerocopy::transmute!(frame.text);
        Ok(Self {
            rect: DesktopRect::decode(frame)?,
            orientation: DockOrientation::from(text.orientation.get()),
            reason: DockReason(text.reason.get()),
        })
    }
}

/// The answer to a request, read as the [`ReplyBody`] that request calls for.
#[derive(Clone, Copy, Debug)]
pub struct Reply(pub(crate) Frame);

impl Reply {
    /// A successful reply.
    pub fn new(seq: Seq, body: &impl ReplyBody) -> Self {
        let mut reply = Self::empty(seq);
        body.encode_into(&mut reply.0);
        reply
    }

    /// A successful reply with no body.
    pub fn empty(seq: Seq) -> Self {
        Self(Frame::new(Header {
            seq,
            ..Header::default()
        }))
    }

    /// A reply to a request that failed.
    pub fn failed(seq: Seq) -> Self {
        let mut reply = Self::empty(seq);
        reply.0.arg0.set(sugarplum_models::CgError::Failure.code());
        reply
    }

    /// The request this answers.
    #[inline]
    pub const fn seq(&self) -> Seq {
        Seq(self.0.seq.get())
    }

    /// The body, or `None` if the request failed.
    pub fn body<R: ReplyBody>(&self) -> Option<R> {
        (self.0.arg0.get() == 0)
            .then(|| R::decode(&self.0).ok())
            .flatten()
    }
}
