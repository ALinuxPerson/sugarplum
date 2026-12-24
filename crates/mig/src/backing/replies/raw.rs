//! The bodies of the replies to the requests of a window's backing as they are laid out.

use zerocopy::little_endian::{U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::GetWindowBackingPortReply;
use crate::message::NdrRecord;

/// The body of [`GetWindowBackingPortReply`], after its port descriptor.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct BackingPortBody {
    ndr: NdrRecord,
    size: U64,
    row_bytes: U32,
    has_alpha: u8,
    pad: [u8; 3],
}
const _: () = assert!(size_of::<BackingPortBody>() == 24);

impl From<&GetWindowBackingPortReply> for BackingPortBody {
    fn from(reply: &GetWindowBackingPortReply) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            size: reply.size.into(),
            row_bytes: reply.row_bytes.0.into(),
            has_alpha: reply.has_alpha.into(),
            pad: [0; 3],
        }
    }
}
