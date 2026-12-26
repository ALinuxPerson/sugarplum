//! The packed list of operations that a transaction is: what the operations are, and how a list of them is read and written.

pub(crate) mod helpers;

use euclid::Rect;
use sugarplum_models::{OrderMode, StatusItemRegistration, WindowId, WindowLevel, WindowLocal};
use sugarplum_skylight_protocol_base::fields::{DisplayIdentifier, NO_PREFERRED_POSITION};

use helpers::{NO_TEXT, PackedReader, UTF_8, pack, pack_double, pack_float};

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
    pub(crate) const ORDER: Self = Self(0x01);
    const ORDER_GROUP: Self = Self(0x02);
    pub(crate) const SET_LEVEL: Self = Self(0x06);
    const SET_SYSTEM_LEVEL: Self = Self(0x13);
    pub(crate) const RESET: Self = Self(0x16);
    const REGISTER_STATUS_ITEM: Self = Self(0x3a);
    const UNREGISTER_STATUS_ITEM: Self = Self(0x3c);
    const SET_SELECTED_CONTENT_FRAME: Self = Self(0x3d);
    /// The last opcode the server has an operation for.
    const LAST: Self = Self::SET_SELECTED_CONTENT_FRAME;
    /// Ends a list.
    pub(crate) const END: Self = Self(0xff);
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
