//! The bodies of the session replies as they are laid out.

use sugarplum_models::ReturnCode;
use zerocopy::little_endian::{F32, I32, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::{
    ArrayReply, ArrayRoutine, GetAppearanceThemeReply, GetDebugOptionsReply,
    GetDockRectWithReasonReply, GetSpaceManagementModeReply, GetWindowServerTimebaseReply,
    SetNotificationsReply,
};
use crate::message::NdrRecord;

/// A status and a word.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct WordBody {
    ndr: NdrRecord,
    ret_code: I32,
    value: U32,
}
const _: () = assert!(size_of::<WordBody>() == 16);

impl From<&SetNotificationsReply> for WordBody {
    fn from(reply: &SetNotificationsReply) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: reply.status.0.into(),
            value: reply.word.0.into(),
        }
    }
}

impl From<&GetAppearanceThemeReply> for WordBody {
    fn from(reply: &GetAppearanceThemeReply) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            value: reply.theme.0.into(),
        }
    }
}

impl From<&GetDebugOptionsReply> for WordBody {
    fn from(reply: &GetDebugOptionsReply) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            value: reply.options.0.into(),
        }
    }
}

/// A status and a 64-bit number.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct QwordBody {
    ndr: NdrRecord,
    ret_code: I32,
    value: U64,
}
const _: () = assert!(size_of::<QwordBody>() == 20);

impl From<&GetSpaceManagementModeReply> for QwordBody {
    fn from(reply: &GetSpaceManagementModeReply) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            value: reply.mode.into(),
        }
    }
}

/// A status, the bounds of the Dock (x, y, width and height), why it has them and the edge it is on.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct DockBody {
    ndr: NdrRecord,
    ret_code: I32,
    rect: [F32; 4],
    reason: I32,
    orientation: I32,
}
const _: () = assert!(size_of::<DockBody>() == 36);

impl From<&GetDockRectWithReasonReply> for DockBody {
    fn from(reply: &GetDockRectWithReasonReply) -> Self {
        let rect = reply.rect;
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            rect: [
                F32::new(rect.origin.x as f32),
                F32::new(rect.origin.y as f32),
                F32::new(rect.size.width as f32),
                F32::new(rect.size.height as f32),
            ],
            reason: reply.reason.0.into(),
            orientation: i32::from(reply.orientation).into(),
        }
    }
}

/// A status and two words.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct TwoWordsBody {
    ndr: NdrRecord,
    ret_code: I32,
    first: U32,
    second: U32,
}
const _: () = assert!(size_of::<TwoWordsBody>() == 20);

impl From<&GetWindowServerTimebaseReply> for TwoWordsBody {
    fn from(reply: &GetWindowServerTimebaseReply) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            first: reply.numerator.into(),
            second: reply.denominator.into(),
        }
    }
}

/// The length of an out-of-line array, in the routine's own unit.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct ArrayBody {
    ndr: NdrRecord,
    count: U32,
}
const _: () = assert!(size_of::<ArrayBody>() == 12);

impl<R: ArrayRoutine> From<&ArrayReply<R>> for ArrayBody {
    fn from(reply: &ArrayReply<R>) -> Self {
        Self {
            ndr: NdrRecord::LITTLE_ENDIAN,
            count: ((reply.bytes.len() / R::BYTES_PER_COUNT) as u32).into(),
        }
    }
}
