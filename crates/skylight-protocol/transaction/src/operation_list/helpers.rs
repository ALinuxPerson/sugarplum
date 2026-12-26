//! The packed numbers and texts of a list of operations, and the reader that takes them and the operands made of them.

use euclid::{Length, Rect};
use sugarplum_models::{
    AppearanceTheme, OrderMode, StatusItemFlags, StatusItemPriority, StatusItemRegistration,
    WindowId, WindowLevel,
};
use sugarplum_skylight_protocol_base::fields::{DisplayIdentifier, NO_PREFERRED_POSITION};

use super::Operation;

/// Append a packed integer: a tag byte and the fewest bytes that hold the value, most significant first. The tag's high
/// nibble is how many bytes follow and its low bit the sign, which the bytes left out are filled with.
pub(crate) fn pack(value: i64, bytes: &mut Vec<u8>) {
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
pub(crate) fn pack_double(value: f64, bytes: &mut Vec<u8>) {
    let whole = value as i64;
    if whole as f64 == value {
        pack(whole, bytes);
    } else {
        bytes.push(DOUBLE);
        bytes.extend(value.to_le_bytes());
    }
}

/// Append an `f32`: as an integer if it is whole and one can hold it.
pub(crate) fn pack_float(value: f32, bytes: &mut Vec<u8>) {
    let whole = value as i64;
    if whole as f32 == value {
        pack(whole, bytes);
    } else {
        bytes.push(FLOAT);
        bytes.extend(value.to_le_bytes());
    }
}

/// The first byte of a text: there is none, or its length and it follow in UTF-16 or UTF-8.
pub(super) const NO_TEXT: u8 = 0;
const UTF_16: u8 = 1;
pub(super) const UTF_8: u8 = 2;

/// Reads a packed list. `None` from a method is an operand that is cut short or malformed.
pub(crate) struct PackedReader<'a> {
    pub(crate) rest: &'a [u8],
}

impl<'a> PackedReader<'a> {
    pub(super) fn byte(&mut self) -> Option<u8> {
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
    pub(crate) fn double(&mut self) -> Option<f64> {
        match self.byte()? {
            DOUBLE => self.array().map(f64::from_le_bytes),
            tag => self.integer_after(tag).map(|whole| whole as f64),
        }
    }

    /// An `f32` as [`pack_float`] writes it.
    pub(crate) fn float(&mut self) -> Option<f32> {
        match self.byte()? {
            FLOAT => self.array().map(f32::from_le_bytes),
            tag => self.integer_after(tag).map(|whole| whole as f32),
        }
    }

    /// An integer as [`pack`] writes it. One of more than 8 bytes is refused: the server would shift the first ones out.
    pub(crate) fn integer(&mut self) -> Option<i64> {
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
    pub(super) fn window(&mut self) -> Option<WindowId> {
        self.integer().map(|value| WindowId(value as u32))
    }

    /// The operands of the two ordering operations: the window, the mode and the relative window.
    pub(super) fn order(&mut self) -> Option<(WindowId, OrderMode, WindowId)> {
        let wid = self.window()?;
        let mode = OrderMode::from(i32::from(self.byte()?.cast_signed()));
        Some((wid, mode, self.window()?))
    }

    pub(super) fn window_and_level(&mut self) -> Option<(WindowId, WindowLevel)> {
        let wid = self.window()?;
        Some((wid, WindowLevel::from(self.integer()? as i32)))
    }

    /// The operands of the operation that registers a status item.
    pub(super) fn status_item(&mut self) -> Option<Operation> {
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
    pub(super) fn selected_content_frame(&mut self) -> Option<Operation> {
        let wid = self.window()?;
        let origin = euclid::point2(self.double()?, self.double()?);
        let size = euclid::size2(self.double()?, self.double()?);
        let frame = Rect::new(origin, size);
        Some(Operation::SetSelectedContentFrame { wid, frame })
    }
}
