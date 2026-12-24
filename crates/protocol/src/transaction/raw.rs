//! A record of the payload as it is laid out, and its bytes.

use sugarplum_models::{OrderPlace, WindowId, WindowLevel};
use zerocopy::little_endian::{I32, U32};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::Operation;

const SET_LEVEL: u32 = 1;
const ORDER: u32 = 2;
const ORDER_GROUP: u32 = 3;
const RESET: u32 = 4;

/// One operation, whose `kind` is one of the constants above.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
pub(super) struct Record {
    kind: U32,
    wid: U32,
    value: I32,
    relative: U32,
}

/// Bytes of a record.
pub(super) const RECORD_LEN: usize = size_of::<Record>();
const _: () = assert!(RECORD_LEN == 16);

impl Record {
    fn new(kind: u32, wid: WindowId, value: i32, relative: WindowId) -> Self {
        Self {
            kind: kind.into(),
            wid: wid.0.into(),
            value: value.into(),
            relative: relative.0.into(),
        }
    }

    pub(super) fn append_to(&self, bytes: &mut Vec<u8>) {
        bytes.extend_from_slice(self.as_bytes());
    }

    /// The operation, or `None` for an unknown kind or an invalid mode.
    pub(super) fn operation(&self) -> Option<Operation> {
        let (wid, relative) = (WindowId(self.wid.get()), WindowId(self.relative.get()));
        let place = || OrderPlace::try_from(self.value.get()).ok();
        Some(match self.kind.get() {
            SET_LEVEL => Operation::SetLevel {
                wid,
                level: WindowLevel::from(self.value.get()),
            },
            ORDER => Operation::Order {
                wid,
                place: place()?,
                relative,
            },
            ORDER_GROUP => Operation::OrderGroup {
                wid,
                place: place()?,
                relative,
            },
            RESET => Operation::Reset { wid },
            _ => return None,
        })
    }
}

impl From<[u8; RECORD_LEN]> for Record {
    fn from(bytes: [u8; RECORD_LEN]) -> Self {
        zerocopy::transmute!(bytes)
    }
}

impl From<&Operation> for Record {
    fn from(operation: &Operation) -> Self {
        match *operation {
            Operation::SetLevel { wid, level } => {
                Self::new(SET_LEVEL, wid, level.into(), WindowId::NONE)
            }
            Operation::Order {
                wid,
                place,
                relative,
            } => Self::new(ORDER, wid, place.into(), relative),
            Operation::OrderGroup {
                wid,
                place,
                relative,
            } => Self::new(ORDER_GROUP, wid, place.into(), relative),
            Operation::Reset { wid } => Self::new(RESET, wid, 0, WindowId::NONE),
        }
    }
}
