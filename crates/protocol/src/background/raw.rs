//! A rectangle of the payload as it is laid out.

use sugarplum_models::DesktopRect;
use zerocopy::little_endian::{I32, U32};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct RawRect {
    x: I32,
    y: I32,
    width: U32,
    height: U32,
}
const _: () = assert!(size_of::<RawRect>() == 16);

impl From<&DesktopRect> for RawRect {
    fn from(rect: &DesktopRect) -> Self {
        Self {
            x: rect.origin.x.into(),
            y: rect.origin.y.into(),
            width: rect.size.width.into(),
            height: rect.size.height.into(),
        }
    }
}

impl From<RawRect> for DesktopRect {
    fn from(raw: RawRect) -> Self {
        Self::new(raw.x.get(), raw.y.get(), raw.width.get(), raw.height.get())
    }
}
