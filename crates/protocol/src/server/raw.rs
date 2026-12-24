//! The part of an input event's text field that [`InputWords`](super::InputWords) uses, as it is laid out.

use zerocopy::little_endian::U32;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

/// The text field of an input event: the [`InputSnapshot`](sugarplum_models::InputSnapshot), which leaves the last four
/// bytes unused, and the owner connection in them.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct OwnerText {
    _snapshot: [u8; 20],
    pub(super) owner: U32,
}
const _: () = assert!(size_of::<OwnerText>() == 24);
