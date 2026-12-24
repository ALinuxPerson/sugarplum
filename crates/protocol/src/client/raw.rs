//! The text field of the client messages that use it for more than a string, as it is laid out: each
//! struct converts to and from the field's bytes and what they hold.

use color::Rgba8;
use sugarplum_models::{MenuBarRecord, MenuBarRect, PixelScale, WindowTags};
use zerocopy::little_endian::{F32, F64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

/// The text field of [`ClientMessage::MenuBars`](super::ClientMessage::MenuBars). What is missing is zero; the frame's
/// `arg0` says what is there.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct MenuBarsText {
    highlight: [F32; 4],
    tint: [u8; 4],
    unused: [u8; 4],
}
const _: () = assert!(size_of::<MenuBarsText>() == 24);

impl From<[u8; 24]> for MenuBarsText {
    fn from(text: [u8; 24]) -> Self {
        zerocopy::transmute!(text)
    }
}

impl From<MenuBarsText> for [u8; 24] {
    fn from(text: MenuBarsText) -> Self {
        zerocopy::transmute!(text)
    }
}

impl MenuBarsText {
    pub(super) fn highlight(&self) -> MenuBarRect {
        let [x, y, width, height] = self.highlight.map(F32::get);
        MenuBarRect {
            x,
            y,
            width,
            height,
        }
    }

    pub(super) const fn tint(&self) -> Rgba8 {
        Rgba8::from_u8_array(self.tint)
    }
}

impl From<&MenuBarRecord> for MenuBarsText {
    fn from(record: &MenuBarRecord) -> Self {
        let highlight = record.highlight.unwrap_or_default();
        Self {
            highlight: [
                highlight.x.into(),
                highlight.y.into(),
                highlight.width.into(),
                highlight.height.into(),
            ],
            tint: record.tint.map_or([0; 4], Rgba8::to_u8_array),
            unused: [0; 4],
        }
    }
}

/// The text field of [`ClientMessage::WindowResolution`](super::ClientMessage::WindowResolution).
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct ResolutionText {
    resolution: F64,
    unused: [u8; 16],
}
const _: () = assert!(size_of::<ResolutionText>() == 24);

impl From<[u8; 24]> for ResolutionText {
    fn from(text: [u8; 24]) -> Self {
        zerocopy::transmute!(text)
    }
}

impl From<ResolutionText> for [u8; 24] {
    fn from(text: ResolutionText) -> Self {
        zerocopy::transmute!(text)
    }
}

impl From<PixelScale> for ResolutionText {
    fn from(resolution: PixelScale) -> Self {
        Self {
            resolution: resolution.get().into(),
            unused: [0; 16],
        }
    }
}

impl From<ResolutionText> for PixelScale {
    fn from(text: ResolutionText) -> Self {
        Self::new(text.resolution.get())
    }
}

/// The text field of [`ClientMessage::WindowTags`](super::ClientMessage::WindowTags).
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct TagsText {
    mask: [u8; 16],
    unused: [u8; 8],
}
const _: () = assert!(size_of::<TagsText>() == 24);

impl From<[u8; 24]> for TagsText {
    fn from(text: [u8; 24]) -> Self {
        zerocopy::transmute!(text)
    }
}

impl From<TagsText> for [u8; 24] {
    fn from(text: TagsText) -> Self {
        zerocopy::transmute!(text)
    }
}

impl From<WindowTags> for TagsText {
    fn from(mask: WindowTags) -> Self {
        Self {
            mask: mask.into(),
            unused: [0; 8],
        }
    }
}

impl From<TagsText> for WindowTags {
    fn from(text: TagsText) -> Self {
        text.mask.into()
    }
}
