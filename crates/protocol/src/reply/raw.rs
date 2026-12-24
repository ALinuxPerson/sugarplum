//! The text field of the replies that use it, as it is laid out.

use sugarplum_models::{
    DesktopSize, DisplayConfig, DisplayScale, DockOrientation, DockReason, HostTime, InputSnapshot,
    MouseButtons, PixelScale, RefreshRate, WindowTags,
};
use zerocopy::little_endian::{F64, I32, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::{DockBounds, Metadata};

/// The text field of input events and pointer query replies.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct SnapshotText {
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

/// The text field of [`Connected`](super::Connected).
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct DisplayText {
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

/// The text field of [`Metadata`].
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct MetadataText {
    tags: [u8; 16],
    resolution: F64,
}
const _: () = assert!(size_of::<MetadataText>() == 24);

impl MetadataText {
    pub(super) fn tags(&self) -> WindowTags {
        self.tags.into()
    }

    pub(super) const fn resolution(&self) -> PixelScale {
        PixelScale::new(self.resolution.get())
    }
}

impl From<&Metadata> for MetadataText {
    fn from(metadata: &Metadata) -> Self {
        Self {
            tags: metadata.tags.into(),
            resolution: metadata.resolution.get().into(),
        }
    }
}

/// The text field of [`DockBounds`].
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct DockText {
    orientation: I32,
    reason: I32,
    unused: [u8; 16],
}
const _: () = assert!(size_of::<DockText>() == 24);

impl DockText {
    pub(super) fn orientation(&self) -> DockOrientation {
        self.orientation.get().into()
    }

    pub(super) const fn reason(&self) -> DockReason {
        DockReason(self.reason.get())
    }
}

impl From<&DockBounds> for DockText {
    fn from(bounds: &DockBounds) -> Self {
        Self {
            orientation: i32::from(bounds.orientation).into(),
            reason: i32::from(bounds.reason).into(),
            unused: [0; 16],
        }
    }
}
