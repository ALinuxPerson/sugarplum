//! The operations of a SkyLight transaction, carried after a
//! [`ClientMessage::Transaction`](crate::ClientMessage::Transaction) frame: 16-byte records, each
//! four little-endian words: the kind, the window, a value and a relative window.
//!
//! | Kind | Operation | Value | Relative |
//! | --- | --- | --- | --- |
//! | 1 | [`Operation::SetLevel`] | the level | 0 |
//! | 2 | [`Operation::Order`] | the mode, -1 to 2 | the relative window |
//! | 3 | [`Operation::OrderGroup`] | the mode, -1 to 2 | the relative window |
//! | 4 | [`Operation::Reset`] | 0 | 0 |

mod raw;

use sugarplum_models::{OrderPlace, WindowId, WindowLevel};
use zerocopy::IntoBytes;

use raw::Record;

/// The most operations one transaction carries. Later ones are dropped.
pub const MAX_OPERATIONS: usize = 4096;

const RECORD_LEN: usize = size_of::<Record>();

/// One operation of a transaction. Only valid order modes exist here: SkyLight skips the others when
/// they are added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    /// `SLSTransactionSetWindowLevel`.
    SetLevel {
        /// The window.
        wid: WindowId,
        /// Its new level.
        level: WindowLevel,
    },
    /// `SLSTransactionOrderWindow`: move the window alone.
    Order {
        /// The window.
        wid: WindowId,
        /// Where to put it.
        place: OrderPlace,
        /// The window to place it against, or [`WindowId::NONE`].
        relative: WindowId,
    },
    /// `SLSTransactionOrderWindowGroup`: move the window with the windows attached to it.
    OrderGroup {
        /// The window.
        wid: WindowId,
        /// Where to put it.
        place: OrderPlace,
        /// The window to place it against, or [`WindowId::NONE`].
        relative: WindowId,
    },
    /// `SLSTransactionResetWindow`: take the window out of its ordering group.
    Reset {
        /// The window.
        wid: WindowId,
    },
}

impl Operation {
    /// The window the operation is about.
    pub const fn wid(&self) -> WindowId {
        match *self {
            Self::SetLevel { wid, .. }
            | Self::Order { wid, .. }
            | Self::OrderGroup { wid, .. }
            | Self::Reset { wid } => wid,
        }
    }
}

/// The payload for `operations`, at most [`MAX_OPERATIONS`] of them.
pub fn encode(operations: &[Operation]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(operations.len().min(MAX_OPERATIONS) * RECORD_LEN);
    for operation in operations.iter().take(MAX_OPERATIONS) {
        bytes.extend_from_slice(Record::from(operation).as_bytes());
    }
    bytes
}

/// The operations in a payload, in order. A record that is not an operation (an unknown kind or an
/// invalid mode), a trailing partial record and anything past [`MAX_OPERATIONS`] is ignored.
pub fn decode(payload: &[u8]) -> Vec<Operation> {
    payload
        .as_chunks::<RECORD_LEN>()
        .0
        .iter()
        .take(MAX_OPERATIONS)
        .filter_map(|chunk| {
            let record: Record = zerocopy::transmute!(*chunk);
            record.operation()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Operation> {
        let wid = WindowId(7);
        vec![
            Operation::SetLevel {
                wid,
                level: WindowLevel::PopUpMenu,
            },
            Operation::SetLevel {
                wid,
                level: WindowLevel::Other(-5),
            },
            Operation::Order {
                wid,
                place: OrderPlace::Out,
                relative: WindowId::NONE,
            },
            Operation::Order {
                wid,
                place: OrderPlace::Below,
                relative: WindowId(9),
            },
            Operation::OrderGroup {
                wid,
                place: OrderPlace::Front,
                relative: WindowId::NONE,
            },
            Operation::OrderGroup {
                wid,
                place: OrderPlace::Above,
                relative: WindowId(3),
            },
            Operation::Reset { wid },
        ]
    }

    #[test]
    fn operations_round_trip_in_order() {
        let operations = all();
        let bytes = encode(&operations);
        assert_eq!(bytes.len(), operations.len() * RECORD_LEN);
        assert_eq!(decode(&bytes), operations);
    }

    #[test]
    fn records_keep_their_bytes() {
        let bytes = encode(&[Operation::Order {
            wid: WindowId(5),
            place: OrderPlace::Below,
            relative: WindowId(6),
        }]);
        assert_eq!(
            bytes,
            [2, 0, 0, 0, 5, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 6, 0, 0, 0]
        );
    }

    #[test]
    fn bad_records_are_skipped_and_the_count_is_capped() {
        let mut bytes = encode(&all());
        // Mode 3, an unknown kind, and a partial record at the end.
        bytes.extend_from_slice(&[2, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0]);
        bytes.extend_from_slice(&[9, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        bytes.extend_from_slice(&[1, 2, 3]);
        assert_eq!(decode(&bytes), all());
        let many = vec![Operation::Reset { wid: WindowId(1) }; MAX_OPERATIONS + 5];
        assert_eq!(decode(&encode(&many)).len(), MAX_OPERATIONS);
    }

    #[test]
    fn every_kind_keeps_its_bytes() {
        let wid = WindowId(5);
        for (operation, record) in [
            (
                Operation::SetLevel {
                    wid,
                    level: WindowLevel::Other(-5),
                },
                [1, 0, 0, 0, 5, 0, 0, 0, 0xfb, 0xff, 0xff, 0xff, 0, 0, 0, 0],
            ),
            (
                Operation::OrderGroup {
                    wid,
                    place: OrderPlace::Above,
                    relative: WindowId(6),
                },
                [3, 0, 0, 0, 5, 0, 0, 0, 1, 0, 0, 0, 6, 0, 0, 0],
            ),
            (
                Operation::Reset { wid },
                [4, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            ),
        ] {
            assert_eq!(encode(&[operation]), record);
            assert_eq!(decode(&record), [operation]);
        }
    }

    #[test]
    fn a_bad_record_counts_toward_the_cap() {
        let reset = Operation::Reset { wid: WindowId(1) };
        let mut bytes = vec![9; RECORD_LEN];
        bytes.extend(encode(&vec![reset; MAX_OPERATIONS]));
        assert_eq!(decode(&bytes).len(), MAX_OPERATIONS - 1);
    }
}
