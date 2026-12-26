//! `TransactionCommitAsync`: the operations an app collected in a SkyLight transaction, and the packed list they are in.
//!
//! The format is from the disassembly of the server's stub and of the reader it hands the list to, in SkyLight 20G1443, and
//! agrees with the 84 samples of the first Big Sur recordings, the 6 of `goal27-mig-dock` and the 29 of
//! `goal27-mig-status-items`, which have only the operations of [`Operation`].

#![forbid(unsafe_code)]

use euclid::{Length, Rect};
use sugarplum_models::{
    AppearanceTheme, MessageId, OrderMode, StatusItemFlags, StatusItemPriority,
    StatusItemRegistration, WindowId, WindowLevel, WindowLocal,
};
use sugarplum_skylight_protocol_base::body::BodyReader;
use sugarplum_skylight_protocol_base::fields::DisplayIdentifier;
use sugarplum_skylight_protocol_base::message::{Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::RequestMessage;

/// The most bytes of a list that go in the message itself: `cmp edx, 0x4000` in `__XTransactionCommitAsync`.
pub const MAX_INLINE_LIST: usize = 0x4000;

/// The preferred position of a status item that has none.
pub const NO_PREFERRED_POSITION: f32 = f32::MAX;

/// `TransactionCommitAsync` (29629): apply a transaction.
///
/// - **Client:** `SLSTransactionCommit`.
/// - **Request:** complex: one out-of-line descriptor, then the byte count of the list and the list itself, padded to
///   four, then the byte count of the out-of-line region. The list is in one of the two places and the other is empty.
/// - **Reply:** none.
/// - **Samples:** 84, 6 in `goal27-mig-dock` and 29 in `goal27-mig-status-items`. The list is in the message in all.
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
#[derive(Clone, Debug, PartialEq)]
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
    /// Opcode 0x3a, `SLSTransactionSystemStatusBarRegisterSortedWindow`: make the window a status item, or change how it is
    /// one.
    RegisterStatusItem {
        /// The window.
        wid: WindowId,
        /// The display whose bar it is for, if one is named: the main one in every sample. A text in UTF-16, which no
        /// sample has, is read too, and written as UTF-8.
        display: Option<DisplayIdentifier>,
        /// How it asks to be placed. A negative index is `None` and is written as -1.
        registration: StatusItemRegistration,
    },
    /// Opcode 0x3c, `SLSTransactionSystemStatusBarUnregisterWindow`: the window is a status item no more. In no recording.
    UnregisterStatusItem {
        /// The window.
        wid: WindowId,
    },
    /// Opcode 0x3d, `SLSTransactionSystemStatusBarSetSelectedContentFrame`: where a status item is highlighted while its menu
    /// is open.
    SetSelectedContentFrame {
        /// The item's window.
        wid: WindowId,
        /// The highlight, which is a little wider than the window, or all 0 to end it.
        frame: Rect<f64, WindowLocal>,
    },
}

impl Operation {
    /// The window the operation is about.
    pub const fn wid(&self) -> WindowId {
        match *self {
            Self::Order { wid, .. }
            | Self::OrderGroup { wid, .. }
            | Self::SetLevel { wid, .. }
            | Self::SetSystemLevel { wid, .. }
            | Self::Reset { wid }
            | Self::RegisterStatusItem { wid, .. }
            | Self::UnregisterStatusItem { wid }
            | Self::SetSelectedContentFrame { wid, .. } => wid,
        }
    }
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
    const REGISTER_STATUS_ITEM: Self = Self(0x3a);
    const UNREGISTER_STATUS_ITEM: Self = Self(0x3c);
    const SET_SELECTED_CONTENT_FRAME: Self = Self(0x3d);
    /// The last opcode the server has an operation for.
    const LAST: Self = Self::SET_SELECTED_CONTENT_FRAME;
    /// Ends a list.
    const END: Self = Self(0xff);
}

/// What was read of a transaction's packed list.
#[derive(Clone, Debug, Default, PartialEq)]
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
                Opcode::REGISTER_STATUS_ITEM => reader.status_item(),
                Opcode::UNREGISTER_STATUS_ITEM => reader
                    .window()
                    .map(|wid| Operation::UnregisterStatusItem { wid }),
                Opcode::SET_SELECTED_CONTENT_FRAME => reader.selected_content_frame(),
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
        /// Append a display's identifier, in UTF-8.
        fn pack_text(display: Option<&DisplayIdentifier>, bytes: &mut Vec<u8>) {
            let Some(display) = display else {
                bytes.push(NO_TEXT);
                return;
            };
            let text = display.to_string();
            bytes.push(UTF_8);
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.into_bytes());
        }

        let mut bytes = Vec::new();
        for operation in operations {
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
                    bytes.push(i32::from(*mode) as u8);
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
                    pack(i32::from(*level).into(), &mut bytes);
                }
                Operation::Reset { wid } => {
                    bytes.push(Opcode::RESET.0);
                    pack(wid.0.into(), &mut bytes);
                }
                Operation::RegisterStatusItem {
                    wid,
                    display,
                    registration,
                } => {
                    bytes.push(Opcode::REGISTER_STATUS_ITEM.0);
                    pack(wid.0.into(), &mut bytes);
                    pack(registration.priority.0.into(), &mut bytes);
                    pack_text(display.as_ref(), &mut bytes);
                    pack(registration.flags.bits().into(), &mut bytes);
                    pack(registration.index.map_or(-1, i64::from), &mut bytes);
                    let position = registration
                        .preferred_position
                        .map_or(NO_PREFERRED_POSITION, |position| position.get());
                    pack_float(position, &mut bytes);
                    pack(registration.appearance.0.into(), &mut bytes);
                }
                Operation::UnregisterStatusItem { wid } => {
                    bytes.push(Opcode::UNREGISTER_STATUS_ITEM.0);
                    pack(wid.0.into(), &mut bytes);
                }
                Operation::SetSelectedContentFrame { wid, frame } => {
                    bytes.push(Opcode::SET_SELECTED_CONTENT_FRAME.0);
                    pack(wid.0.into(), &mut bytes);
                    let Rect { origin, size } = frame;
                    for value in [origin.x, origin.y, size.width, size.height] {
                        pack_double(value, &mut bytes);
                    }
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

/// The tag byte of a number that is not whole, as an `f32` and as an `f64`: the size in the high nibble, as an integer has it,
/// and the bit 8. The value's own bytes follow, least significant first.
const FLOAT: u8 = 0x48;
const DOUBLE: u8 = 0x88;

/// Append an `f64`: as an integer if it is whole.
fn pack_double(value: f64, bytes: &mut Vec<u8>) {
    let whole = value as i64;
    if whole as f64 == value {
        pack(whole, bytes);
    } else {
        bytes.push(DOUBLE);
        bytes.extend(value.to_le_bytes());
    }
}

/// Append an `f32`: as an integer if it is whole and one can hold it.
fn pack_float(value: f32, bytes: &mut Vec<u8>) {
    let whole = value as i64;
    if whole as f32 == value {
        pack(whole, bytes);
    } else {
        bytes.push(FLOAT);
        bytes.extend(value.to_le_bytes());
    }
}

/// The first byte of a text: there is none, or its length and it follow in UTF-16 or UTF-8.
const NO_TEXT: u8 = 0;
const UTF_16: u8 = 1;
const UTF_8: u8 = 2;

/// Reads a packed list. `None` from a method is an operand that is cut short or malformed.
struct PackedReader<'a> {
    rest: &'a [u8],
}

impl<'a> PackedReader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (&byte, rest) = self.rest.split_first()?;
        self.rest = rest;
        Some(byte)
    }

    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (bytes, rest) = self.rest.split_at_checked(len)?;
        self.rest = rest;
        Some(bytes)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.try_into().ok()
    }

    /// An `f64` as [`pack_double`] writes it.
    fn double(&mut self) -> Option<f64> {
        match self.byte()? {
            DOUBLE => self.array().map(f64::from_le_bytes),
            tag => self.integer_after(tag).map(|whole| whole as f64),
        }
    }

    /// An `f32` as [`pack_float`] writes it.
    fn float(&mut self) -> Option<f32> {
        match self.byte()? {
            FLOAT => self.array().map(f32::from_le_bytes),
            tag => self.integer_after(tag).map(|whole| whole as f32),
        }
    }

    /// An integer as [`pack`] writes it. One of more than 8 bytes is refused: the server would shift the first ones out.
    fn integer(&mut self) -> Option<i64> {
        let tag = self.byte()?;
        self.integer_after(tag)
    }

    /// The rest of an integer that starts with this tag.
    fn integer_after(&mut self, tag: u8) -> Option<i64> {
        let len = usize::from(tag >> 4);
        if len > size_of::<i64>() {
            return None;
        }
        let bytes = self.bytes(len)?;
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

    /// The operands of the operation that registers a status item.
    fn status_item(&mut self) -> Option<Operation> {
        let wid = self.window()?;
        let priority = StatusItemPriority(self.integer()? as i32);
        // The encoding, then the number of its units.
        let display = match self.byte()? {
            NO_TEXT => None,
            encoding @ (UTF_16 | UTF_8) => {
                let units = u32::from_le_bytes(self.array()?) as usize;
                let width = if encoding == UTF_16 {
                    size_of::<u16>()
                } else {
                    1
                };
                // The server takes no text of no units either.
                let bytes = self.bytes(units.checked_mul(width).filter(|&len| len > 0)?)?;
                // A text that is not valid in its encoding is none.
                if encoding == UTF_16 {
                    let units: Vec<_> = bytes
                        .as_chunks()
                        .0
                        .iter()
                        .map(|&unit| u16::from_le_bytes(unit))
                        .collect();
                    String::from_utf16(&units).ok()
                } else {
                    String::from_utf8(bytes.to_vec()).ok()
                }
            }
            _ => return None,
        };
        let flags = StatusItemFlags::from_bits_retain(self.integer()? as u32);
        let index = u32::try_from(self.integer()? as i32).ok();
        let position = self.float()?;
        let appearance = AppearanceTheme(self.integer()? as u32);
        Some(Operation::RegisterStatusItem {
            wid,
            display: display.map(DisplayIdentifier::from),
            registration: StatusItemRegistration {
                priority,
                flags,
                index,
                preferred_position: (position != NO_PREFERRED_POSITION)
                    .then(|| Length::new(position)),
                appearance,
            },
        })
    }

    /// The operands of the operation that highlights a status item.
    fn selected_content_frame(&mut self) -> Option<Operation> {
        let wid = self.window()?;
        let origin = euclid::point2(self.double()?, self.double()?);
        let size = euclid::size2(self.double()?, self.double()?);
        let frame = Rect::new(origin, size);
        Some(Operation::SetSelectedContentFrame { wid, frame })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::{DisplayUuid, OrderPlace};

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

    /// What an item of the recording asks for.
    fn item(
        priority: i32,
        flags: u32,
        index: u32,
        position: Option<f32>,
    ) -> StatusItemRegistration {
        StatusItemRegistration {
            priority: StatusItemPriority(priority),
            flags: StatusItemFlags::from_bits_retain(flags),
            index: Some(index),
            preferred_position: position.map(Length::new),
            appearance: AppearanceTheme::LIGHT,
        }
    }

    fn register(wid: u32, registration: StatusItemRegistration) -> Operation {
        Operation::RegisterStatusItem {
            wid: WindowId(wid),
            display: Some(DisplayIdentifier::Uuid(DisplayUuid::MAIN)),
            registration,
        }
    }

    #[test]
    fn recorded_status_items_are_read_and_written_back() {
        // `goal27-mig-status-items`: the bytes before and after the display's identifier.
        for (wid, before, after, registration) in [
            // SystemUIServer: Eject and Time Machine.
            (
                0x42,
                &[0x20, 0x03, 0xe8][..],
                &[0x10, 0x51, 0x10, 0x05, 0x48, 0xff, 0xff, 0x7f, 0x7f][..],
                item(1000, 0x51, 5, None),
            ),
            (
                0x45,
                &[0x20, 0x03, 0xe8],
                &[0x10, 0x51, 0x10, 0x14, 0x48, 0xff, 0xff, 0x7f, 0x7f],
                item(1000, 0x51, 20, None),
            ),
            // ControlCenter: the clock, Control Center and Wi-Fi, which was moved by hand once.
            (
                0x48,
                &[0x40, 0x7f, 0xff, 0xff, 0xf5],
                &[0x10, 0x11, 0x00, 0x48, 0xff, 0xff, 0x7f, 0x7f],
                item(i32::MAX - 10, 0x11, 0, None),
            ),
            (
                0x4a,
                &[0x40, 0x7f, 0xff, 0xff, 0xe1],
                &[0x10, 0x11, 0x10, 0x01, 0x48, 0xff, 0xff, 0x7f, 0x7f],
                item(i32::MAX - 30, 0x11, 1, None),
            ),
            (
                0x4c,
                &[0x20, 0x03, 0xe8],
                &[0x10, 0x51, 0x10, 0x03, 0x20, 0x01, 0x1b],
                item(1000, 0x51, 3, Some(283.0)),
            ),
        ] {
            let bytes = [
                &[0x3a, 0x10, wid as u8],
                before,
                &[0x02, 0x24, 0x00, 0x00, 0x00],
                b"FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF",
                after,
                &[0x00, 0xff],
            ]
            .concat();
            let operations = [register(wid, registration)];
            assert_eq!(OperationList::read(&bytes).operations, operations);
            assert_eq!(OperationList::write(&operations), bytes);
        }
    }

    #[test]
    fn recorded_highlights_are_read_and_written_back() {
        for (bytes, [x, y, width, height]) in [
            (
                &[
                    0x3d, 0x10, 0x42, 0x11, 0xfe, 0x00, 0x10, 0x2a, 0x10, 0x18, 0xff,
                ][..],
                [-2.0, 0.0, 42.0, 24.0],
            ),
            (&[0x3d, 0x10, 0x42, 0x00, 0x00, 0x00, 0x00, 0xff], [0.0; 4]),
        ] {
            let operations = [Operation::SetSelectedContentFrame {
                wid: WindowId(0x42),
                frame: Rect::new(euclid::point2(x, y), euclid::size2(width, height)),
            }];
            let list = OperationList::read(bytes);
            assert_eq!(list.operations, operations);
            assert_eq!(list.unread_opcode, None);
            assert_eq!(OperationList::write(&operations), bytes);
        }
    }

    #[test]
    fn an_unregistered_status_item_is_a_window() {
        // No recording has this one.
        let operations = [Operation::UnregisterStatusItem {
            wid: WindowId(0x42),
        }];
        let bytes = [0x3c, 0x10, 0x42, 0xff];
        assert_eq!(OperationList::read(&bytes).operations, operations);
        assert_eq!(OperationList::write(&operations), bytes);
    }

    #[test]
    fn a_number_that_is_not_whole_is_its_own_bytes() {
        let mut bytes = Vec::new();
        pack_float(1.5, &mut bytes);
        pack_double(-0.25, &mut bytes);
        pack_float(-3.0, &mut bytes);
        pack_double(f64::INFINITY, &mut bytes);
        #[rustfmt::skip]
        assert_eq!(
            bytes,
            [
                0x48, 0, 0, 0xc0, 0x3f,
                0x88, 0, 0, 0, 0, 0, 0, 0xd0, 0xbf,
                0x11, 0xfd,
                0x88, 0, 0, 0, 0, 0, 0, 0xf0, 0x7f,
            ]
        );
        let mut reader = PackedReader { rest: &bytes };
        assert_eq!(reader.float(), Some(1.5));
        assert_eq!(reader.double(), Some(-0.25));
        assert_eq!(reader.float(), Some(-3.0));
        assert_eq!(reader.double(), Some(f64::INFINITY));
        assert!(reader.rest.is_empty());
        for cut in [&[0x48, 0, 0, 0][..], &[]] {
            assert_eq!(PackedReader { rest: cut }.float(), None);
        }
        for cut in [&[0x88, 0, 0, 0, 0, 0, 0, 0][..], &[0x20, 0]] {
            assert_eq!(PackedReader { rest: cut }.double(), None);
        }
    }

    #[test]
    fn a_status_items_display_is_a_text_or_none() {
        let read = |text: &[u8]| {
            let bytes = [
                &[0x3a, 0x10, 0x07, 0x00],
                text,
                &[0x02, 0x01, 0x10, 0x05, 0x00],
            ]
            .concat();
            let list = OperationList::read(&bytes);
            assert_eq!(list.unread_opcode, None);
            match list.operations.into_iter().next() {
                Some(Operation::RegisterStatusItem { display, .. }) => Ok(display),
                None => Err(()),
                other => panic!("{other:?}"),
            }
        };
        let main = || Some(DisplayIdentifier::Other("Main".into()));
        assert_eq!(read(b"\x00"), Ok(None));
        assert_eq!(read(b"\x02\x04\0\0\0Main"), Ok(main()));
        assert_eq!(read(b"\x01\x04\0\0\0M\0a\0i\0n\0"), Ok(main()));
        // Texts that are not valid.
        assert_eq!(read(b"\x02\x01\0\0\0\xff"), Ok(None));
        assert_eq!(read(b"\x01\x01\0\0\0\x00\xd8"), Ok(None));
        // No units, more than there are, and another encoding.
        assert_eq!(read(b"\x02\0\0\0\0"), Err(()));
        assert_eq!(read(b"\x01\0\0\0\0"), Err(()));
        assert_eq!(read(b"\x02\xff\xff\xff\xffMain"), Err(()));
        assert_eq!(read(b"\x01\xff\xff\xff\xffMain"), Err(()));
        assert_eq!(read(b"\x03\x04\0\0\0Main"), Err(()));
    }

    #[test]
    fn a_status_item_without_an_index_or_a_position_is_written_with_the_servers_values() {
        let registration = StatusItemRegistration::default();
        let operations = [Operation::RegisterStatusItem {
            wid: WindowId(7),
            display: None,
            registration,
        }];
        let bytes = OperationList::write(&operations);
        #[rustfmt::skip]
        assert_eq!(
            bytes,
            [
                0x3a, 0x10, 0x07, 0x20, 0x03, 0xe8, 0x00, 0x00, 0x01,
                0x48, 0xff, 0xff, 0x7f, 0x7f, 0x00, 0xff,
            ]
        );
        assert_eq!(OperationList::read(&bytes).operations, operations);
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
        for opcode in [0x03, 0x15, 0x17, 0x3b] {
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
