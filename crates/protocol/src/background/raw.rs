//! A rectangle of the payload as it is laid out, and its bytes.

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

/// Bytes of a rectangle.
pub(super) const RECT_LEN: usize = size_of::<RawRect>();
const _: () = assert!(RECT_LEN == 16);

impl RawRect {
    pub(super) fn append_to(&self, bytes: &mut Vec<u8>) {
        bytes.extend_from_slice(self.as_bytes());
    }
}

impl From<[u8; RECT_LEN]> for RawRect {
    fn from(bytes: [u8; RECT_LEN]) -> Self {
        zerocopy::transmute!(bytes)
    }
}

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
