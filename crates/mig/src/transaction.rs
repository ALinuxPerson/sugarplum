//! `TransactionCommitAsync`: the operations an app collected in a SkyLight transaction, and the packed list they are in.
//!
//! The format is from the disassembly of the server's stub and of the reader it hands the list to, in SkyLight 20G1443, and
//! agrees with the 84 samples of the first Big Sur recordings and the 6 of `goal27-mig-dock`, which have only the operations
//! of [`Operation`].

use sugarplum_models::{MessageId, OrderMode, WindowId, WindowLevel};

use crate::body::BodyReader;
use crate::message::{Message, MessageBuilder, MigError};
use crate::routine::RequestMessage;

/// The most bytes of a list that go in the message itself: `cmp edx, 0x4000` in `__XTransactionCommitAsync`.
pub const MAX_INLINE_LIST: usize = 0x4000;

/// `TransactionCommitAsync` (29629, 84 samples, no reply port): apply a transaction (`SLSTransactionCommit`). Complex: one
/// out-of-line descriptor, then the byte count of the list and the list itself, padded to four, then the byte count of the
/// out-of-line region. The list is in one of the two places and the other is empty; in the message in every sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionCommitAsync {
    /// The packed operations, which [`OperationList::read`] reads.
    pub list: Vec<u8>,
}

impl RequestMessage for TransactionCommitAsync {
    const ID: MessageId = MessageId(29629);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::with_regions(message, 1)?;
        let inline = body.bytes(MAX_INLINE_LIST)?;
        let out_of_line = body.region(1)?;
        body.finish()?;
        let list = match (inline, out_of_line) {
            (list, []) | ([], list) if !list.is_empty() => list,
            _ => return Err(MigError::CgIllegalArgument),
        };
        Ok(Self {
            list: list.to_vec(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let (inline, out_of_line) = if self.list.len() > MAX_INLINE_LIST {
            (&[][..], &self.list[..])
        } else {
            (&self.list[..], &[][..])
        };
        // The client does not clear its message, so the padding is 0xaa in every sample.
        let padding = inline.len().next_multiple_of(4) - inline.len();
        MessageBuilder::request(Self::ID)
            .region(out_of_line)
            .ndr()
            .value(inline.len() as u32)
            .body(inline)
            .body(&[0xaa; 4][..padding])
            .value(out_of_line.len() as u32)
            .build()
    }
}

/// One operation of a transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Opcode 1, `SLSTransactionOrderWindow`: move the window alone.
    Order {
        /// The window.
        wid: WindowId,
        /// Where to put it, of which the list holds the low byte.
        mode: OrderMode,
        /// The window to place it against, or [`WindowId::NONE`].
        relative: WindowId,
    },
    /// Opcode 2, `SLSTransactionOrderWindowGroup`: move the window with the windows attached to it.
    OrderGroup {
        /// The window.
        wid: WindowId,
        /// Where to put it, as in [`Order`](Self::Order).
        mode: OrderMode,
        /// The window to place it against, or [`WindowId::NONE`].
        relative: WindowId,
    },
    /// Opcode 6, `SLSTransactionSetWindowLevel`.
    SetLevel {
        /// The window.
        wid: WindowId,
        /// Its new level.
        level: WindowLevel,
    },
    /// Opcode 0x13, `SLSTransactionSetWindowSystemLevel`: a level that takes the place of the window's own until it is
    /// cleared. Dock's app switcher has one, in the only sample.
    SetSystemLevel {
        /// The window.
        wid: WindowId,
        /// Its system level.
        level: WindowLevel,
    },
    /// Opcode 0x16, `SLSTransactionResetWindow`.
    Reset {
        /// The window.
        wid: WindowId,
    },
}

/// The byte that starts an operation of a packed list and says which one it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Opcode(pub u8);

impl Opcode {
    const ORDER: Self = Self(0x01);
    const ORDER_GROUP: Self = Self(0x02);
    const SET_LEVEL: Self = Self(0x06);
    const SET_SYSTEM_LEVEL: Self = Self(0x13);
    const RESET: Self = Self(0x16);
    /// The last opcode the server has an operation for.
    const LAST: Self = Self(0x3d);
    /// Ends a list.
    const END: Self = Self(0xff);
}

/// What was read of a transaction's packed list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OperationList {
    /// The operations, in the order they apply.
    pub operations: Vec<Operation>,
    /// The operation this crate does not read that the list was given up at, if it was. Its length is not known, so
    /// nothing after it can be read either.
    pub unread_opcode: Option<Opcode>,
}

impl OperationList {
    /// Read a list up to its end: the end marker, the last byte, an opcode the server has no operation for or an operand that
    /// is cut short. The operations before that count in every case, as they do in the server.
    #[must_use]
    pub fn read(bytes: &[u8]) -> Self {
        let mut list = Self::default();
        let mut reader = PackedReader { rest: bytes };
        while let Some(opcode) = reader.byte().map(Opcode) {
            let operation = match opcode {
                Opcode::ORDER => reader
                    .order()
                    .map(|(wid, mode, relative)| Operation::Order {
                        wid,
                        mode,
                        relative,
                    }),
                Opcode::ORDER_GROUP => {
                    reader
                        .order()
                        .map(|(wid, mode, relative)| Operation::OrderGroup {
                            wid,
                            mode,
                            relative,
                        })
                }
                Opcode::SET_LEVEL => reader
                    .window_and_level()
                    .map(|(wid, level)| Operation::SetLevel { wid, level }),
                Opcode::SET_SYSTEM_LEVEL => reader
                    .window_and_level()
                    .map(|(wid, level)| Operation::SetSystemLevel { wid, level }),
                Opcode::RESET => reader.window().map(|wid| Operation::Reset { wid }),
                _ if (1..=Opcode::LAST.0).contains(&opcode.0) => {
                    list.unread_opcode = Some(opcode);
                    None
                }
                // The end marker is one of these.
                _ => None,
            };
            let Some(operation) = operation else { break };
            list.operations.push(operation);
        }
        list
    }

    /// The packed list of `operations` with its end marker, as SkyLight writes it.
    #[must_use]
    pub fn write(operations: &[Operation]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for &operation in operations {
            match operation {
                Operation::Order {
                    wid,
                    mode,
                    relative,
                }
                | Operation::OrderGroup {
                    wid,
                    mode,
                    relative,
                } => {
                    let alone = matches!(operation, Operation::Order { .. });
                    let opcode = if alone {
                        Opcode::ORDER
                    } else {
                        Opcode::ORDER_GROUP
                    };
                    bytes.push(opcode.0);
                    pack(wid.0.into(), &mut bytes);
                    bytes.push(i32::from(mode) as u8);
                    pack(relative.0.into(), &mut bytes);
                }
                Operation::SetLevel { wid, level } | Operation::SetSystemLevel { wid, level } => {
                    let own = matches!(operation, Operation::SetLevel { .. });
                    let opcode = if own {
                        Opcode::SET_LEVEL
                    } else {
                        Opcode::SET_SYSTEM_LEVEL
                    };
                    bytes.push(opcode.0);
                    pack(wid.0.into(), &mut bytes);
                    pack(i32::from(level).into(), &mut bytes);
                }
                Operation::Reset { wid } => {
                    bytes.push(Opcode::RESET.0);
                    pack(wid.0.into(), &mut bytes);
                }
            }
        }
        bytes.push(Opcode::END.0);
        bytes
    }
}

/// Append a packed integer: a tag byte and the fewest bytes that hold the value, most significant first. The tag's high
/// nibble is how many bytes follow and its low bit the sign, which the bytes left out are filled with.
fn pack(value: i64, bytes: &mut Vec<u8>) {
    let negative = value < 0;
    let filled = if negative { !value } else { value };
    let len = 8 - filled.leading_zeros() as usize / 8;
    bytes.push((len as u8) << 4 | u8::from(negative));
    bytes.extend(&value.to_be_bytes()[8 - len..]);
}

/// Reads a packed list. `None` from a method is an operand that is cut short or malformed.
struct PackedReader<'a> {
    rest: &'a [u8],
}

impl PackedReader<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (&byte, rest) = self.rest.split_first()?;
        self.rest = rest;
        Some(byte)
    }

    /// An integer as [`pack`] writes it. One of more than 8 bytes is refused: the server would shift the first ones out.
    fn integer(&mut self) -> Option<i64> {
        let tag = self.byte()?;
        let len = usize::from(tag >> 4);
        if len > size_of::<i64>() {
            return None;
        }
        let (bytes, rest) = self.rest.split_at_checked(len)?;
        self.rest = rest;
        let fill = if tag & 1 == 1 { -1 } else { 0 };
        Some(
            bytes
                .iter()
                .fold(fill, |value: i64, &byte| value << 8 | i64::from(byte)),
        )
    }

    /// A window id: the low 32 bits of an integer.
    fn window(&mut self) -> Option<WindowId> {
        self.integer().map(|value| WindowId(value as u32))
    }

    /// The operands of the two ordering operations: the window, the mode and the relative window.
    fn order(&mut self) -> Option<(WindowId, OrderMode, WindowId)> {
        let wid = self.window()?;
        let mode = OrderMode::from(i32::from(self.byte()?.cast_signed()));
        Some((wid, mode, self.window()?))
    }

    fn window_and_level(&mut self) -> Option<(WindowId, WindowLevel)> {
        let wid = self.window()?;
        Some((wid, WindowLevel::from(self.integer()? as i32)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::OrderPlace;

    fn group(wid: u32, mode: i32, relative: u32) -> Operation {
        Operation::OrderGroup {
            wid: WindowId(wid),
            mode: mode.into(),
            relative: WindowId(relative),
        }
    }

    fn level(wid: u32, level: i32) -> Operation {
        Operation::SetLevel {
            wid: WindowId(wid),
            level: WindowLevel::from(level),
        }
    }

    #[test]
    fn recorded_lists_are_read_and_written_back() {
        // Lists of the recordings: a sheet that opens, one that closes, a menu that gets its level, and the app switcher
        // that opens.
        let sheet = [
            0x02, 0x10, 0x47, 0x01, 0x10, 0x3f, 0x06, 0x10, 0x48, 0x00, 0x06, 0x10, 0x48, 0x00,
            0xff,
        ];
        let closing = [
            0x02, 0x10, 0x49, 0x00, 0x00, 0x06, 0x10, 0x49, 0x00, 0x02, 0x10, 0x3f, 0x00, 0x00,
            0x16, 0x10, 0x3f, 0x02, 0x10, 0x49, 0x00, 0x00, 0xff,
        ];
        let menu = [
            0x06, 0x10, 0x4b, 0x10, 0x65, 0x06, 0x10, 0x4b, 0x10, 0x65, 0xff,
        ];
        let switcher = [
            0x13, 0x10, 0x58, 0x20, 0x01, 0xf2, 0x02, 0x10, 0x58, 0x01, 0x00, 0xff,
        ];
        let system_level = Operation::SetSystemLevel {
            wid: WindowId(0x58),
            level: WindowLevel::from(498),
        };
        let reset = Operation::Reset {
            wid: WindowId(0x3f),
        };
        for (bytes, operations) in [
            (
                &sheet[..],
                &[group(0x47, 1, 0x3f), level(0x48, 0), level(0x48, 0)][..],
            ),
            (
                &closing,
                &[
                    group(0x49, 0, 0),
                    level(0x49, 0),
                    group(0x3f, 0, 0),
                    reset,
                    group(0x49, 0, 0),
                ],
            ),
            (&menu, &[level(0x4b, 0x65), level(0x4b, 0x65)]),
            (&switcher, &[system_level, group(0x58, 1, 0)]),
        ] {
            let list = OperationList::read(bytes);
            assert_eq!(list.operations, operations);
            assert_eq!(list.unread_opcode, None);
            assert_eq!(OperationList::write(operations), bytes);
        }
    }

    #[test]
    fn an_order_mode_is_a_signed_byte() {
        for (mode, byte) in [
            (OrderMode::Place(OrderPlace::Below), 0xff),
            (OrderMode::Other(-2), 0xfe),
            (OrderMode::Other(0x7f), 0x7f),
        ] {
            let operations = [Operation::Order {
                wid: WindowId(7),
                mode,
                relative: WindowId::NONE,
            }];
            let bytes = OperationList::write(&operations);
            assert_eq!(bytes, [0x01, 0x10, 0x07, byte, 0x00, 0xff]);
            assert_eq!(OperationList::read(&bytes).operations, operations);
        }
    }

    #[test]
    fn integers_are_packed_in_the_fewest_bytes() {
        for (value, packed) in [
            (0, &[0x00][..]),
            (-1, &[0x01]),
            (0x47, &[0x10, 0x47]),
            (0xff, &[0x10, 0xff]),
            (-256, &[0x11, 0x00]),
            (0x0100, &[0x20, 0x01, 0x00]),
            (
                i64::from(i32::MIN) + 45,
                &[0x41, 0x80, 0x00, 0x00, 0x2d][..],
            ),
            (i64::MIN, &[0x81, 0x80, 0, 0, 0, 0, 0, 0, 0]),
            (
                i64::MAX,
                &[0x80, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            ),
        ] {
            let mut bytes = Vec::new();
            pack(value, &mut bytes);
            assert_eq!(bytes, packed, "{value}");
            let mut reader = PackedReader { rest: &bytes };
            assert_eq!(reader.integer(), Some(value));
            assert!(reader.rest.is_empty());
        }
        // More bytes than an integer has, all of them there.
        let mut reader = PackedReader { rest: &[0x90; 10] };
        assert_eq!(reader.integer(), None);
    }

    #[test]
    fn a_list_keeps_what_comes_before_its_end() {
        const ORDER: u8 = Opcode::ORDER.0;
        const SET_LEVEL: u8 = Opcode::SET_LEVEL.0;
        const RESET: u8 = Opcode::RESET.0;
        const END: u8 = Opcode::END.0;
        let first = [SET_LEVEL, 0x10, 0x07, 0x10, 0x65];
        let read = |rest: &[u8]| OperationList::read(&[&first, rest].concat());
        let kept = OperationList {
            operations: vec![level(7, 0x65)],
            unread_opcode: None,
        };
        // Nothing more, the end marker with something after it, opcodes the server has no operation for, and operands that
        // are cut short.
        for rest in [
            &[][..],
            &[END, RESET, 0x10, 0x07],
            &[0x00, RESET, 0x10, 0x07],
            &[0x3e, RESET, 0x10, 0x07],
            &[RESET],
            &[RESET, 0x20, 0x07],
            &[ORDER, 0x10, 0x07],
            &[ORDER, 0x10, 0x07, 0x01],
            &[RESET, 0x90, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ] {
            assert_eq!(read(rest), kept, "{rest:x?}");
        }
        // An operation this crate does not read.
        for opcode in [0x03, 0x15, 0x17, 0x3d] {
            let want = OperationList {
                unread_opcode: Some(Opcode(opcode)),
                ..kept.clone()
            };
            assert_eq!(read(&[opcode, RESET, 0x10, 0x07]), want);
        }
    }

    #[test]
    fn a_list_too_long_for_the_message_goes_out_of_line() {
        for len in [1, MAX_INLINE_LIST, MAX_INLINE_LIST + 1] {
            let request = TransactionCommitAsync {
                list: vec![Opcode::END.0; len],
            };
            let payload = request.encode();
            let message = Message::parse(&payload).unwrap();
            let out_of_line = message.region(0).unwrap().len();
            assert_eq!(out_of_line, if len > MAX_INLINE_LIST { len } else { 0 });
            assert_eq!(TransactionCommitAsync::decode(&message), Ok(request));
        }
    }
}
