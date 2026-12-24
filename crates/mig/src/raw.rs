//! The parts of a message body that more than one module lays out, and the encoding of the replies made of them.

use sugarplum_models::{DesktopRect, MessageId, ReturnCode};
use zerocopy::little_endian::{F64, I32};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use crate::message::{MessageBuilder, NdrRecord};

/// The body of a reply that holds a status and one boolean.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct BoolBody {
    ndr: NdrRecord,
    ret_code: I32,
    value: u8,
    pad: [u8; 3],
}
const _: () = assert!(size_of::<BoolBody>() == 16);

/// The status is success.
impl From<bool> for BoolBody {
    fn from(value: bool) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            value: value.into(),
            pad: [0; 3],
        }
    }
}

/// A reply that holds a status and one boolean (40 bytes).
pub(crate) fn bool_reply(request: MessageId, value: bool) -> Vec<u8> {
    MessageBuilder::reply_to(request)
        .fixed(&BoolBody::from(value))
        .build()
}

/// A rectangle as four doubles: x, y, the width and the height.
pub(crate) fn double_rect(rect: DesktopRect) -> [F64; 4] {
    [
        rect.origin.x.into(),
        rect.origin.y.into(),
        rect.size.width.into(),
        rect.size.height.into(),
    ]
    .map(F64::new)
}
