//! The text field of the replies that use it, as it is laid out, and how those replies are put in a frame and read from
//! one.

use sugarplum_models::{
    BackingType, ConnectionId, DesktopRect, DesktopSize, DisplayConfig, DisplayScale,
    DockOrientation, DockReason, HostTime, InputSnapshot, MouseButtons, PixelScale, RefreshRate,
    WindowId, WindowLevel,
};
use zerocopy::little_endian::{F64, I32, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::{Connected, DockBounds, Metadata};
use crate::{Decode, DecodeError, Encode, Frame};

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
const _: () = assert!(size_of::<SnapshotText>() == 24);

impl From<&InputSnapshot> for SnapshotText {
    fn from(snapshot: &InputSnapshot) -> Self {
        Self {
            timestamp_ns: snapshot.timestamp.as_nanos().into(),
            buttons: snapshot.buttons.bits().into(),
            event_number: snapshot.event_number.into(),
            click_count: snapshot.click_count.into(),
            unused: [0; 4],
        }
    }
}

impl From<SnapshotText> for InputSnapshot {
    fn from(text: SnapshotText) -> Self {
        Self {
            timestamp: HostTime::from_nanos(text.timestamp_ns.get()),
            buttons: MouseButtons::from_bits_retain(text.buttons.get()),
            event_number: text.event_number.get(),
            click_count: text.click_count.get(),
        }
    }
}

impl Encode for InputSnapshot {
    fn encode_into(&self, frame: &mut Frame) {
        frame.text = zerocopy::transmute!(SnapshotText::from(self));
    }
}

impl Decode for InputSnapshot {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        let text: SnapshotText = zerocopy::transmute!(frame.text);
        Ok(text.into())
    }
}

/// The text field of [`Connected`].
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct DisplayText {
    width: U32,
    height: U32,
    refresh_hz: U32,
    scale: U32,
    unused: [u8; 8],
}
const _: () = assert!(size_of::<DisplayText>() == 24);

impl From<&DisplayConfig> for DisplayText {
    fn from(display: &DisplayConfig) -> Self {
        Self {
            width: display.size.width.into(),
            height: display.size.height.into(),
            refresh_hz: display.refresh.0.into(),
            scale: display.scale_factor().into(),
            unused: [0; 8],
        }
    }
}

impl From<DisplayText> for DisplayConfig {
    fn from(text: DisplayText) -> Self {
        Self {
            size: DesktopSize::new(text.width.get(), text.height.get()),
            refresh: RefreshRate(text.refresh_hz.get()),
            scale: DisplayScale::new(text.scale.get()),
        }
    }
}

impl Encode for Connected {
    fn encode_into(&self, frame: &mut Frame) {
        frame.w.set(self.connection.0);
        frame.text = zerocopy::transmute!(DisplayText::from(&self.display));
    }
}

impl Decode for Connected {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        let text: DisplayText = zerocopy::transmute!(frame.text);
        Ok(Self {
            connection: ConnectionId(frame.w.get()),
            display: text.into(),
        })
    }
}

/// The text field of [`Metadata`].
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct MetadataText {
    tags: [u8; 16],
    resolution: F64,
}
const _: () = assert!(size_of::<MetadataText>() == 24);

impl From<&Metadata> for MetadataText {
    fn from(metadata: &Metadata) -> Self {
        Self {
            tags: metadata.tags.into(),
            resolution: metadata.resolution.get().into(),
        }
    }
}

bitflags::bitflags! {
    struct WindowFlags: u32 {
        const ORDERED = 1;
        const OPAQUE = 2;
    }
}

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
        frame.text = zerocopy::transmute!(MetadataText::from(self));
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

/// The text field of [`DockBounds`].
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct DockText {
    orientation: I32,
    reason: I32,
    unused: [u8; 16],
}
const _: () = assert!(size_of::<DockText>() == 24);

impl From<&DockBounds> for DockText {
    fn from(bounds: &DockBounds) -> Self {
        Self {
            orientation: i32::from(bounds.orientation).into(),
            reason: i32::from(bounds.reason).into(),
            unused: [0; 16],
        }
    }
}

impl Encode for DockBounds {
    fn encode_into(&self, frame: &mut Frame) {
        self.rect.encode_into(frame);
        frame.text = zerocopy::transmute!(DockText::from(self));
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
