//! The window routines of Big Sur's WindowServer: creating, shaping and describing windows.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-2` and `-3`, decoded with
//! `harness/macos-probe/mig-samples.py`) and the disassembly of the server stubs in SkyLight 20G1443. A plain
//! window request is NDR, the window id and some words; its reply is a status and some words. Regions travel out
//! of line in the format of [`crate::region`]. Every type says which fields are understood and how that is known,
//! and which are recorded constants with their sample counts.

mod replies;
mod requests;

use crate::body::{BodyReader, Codec, OutOfLine};
use crate::macros::wire;
use crate::message::{MessageBuilder, MigError};

pub use replies::*;
pub use requests::*;

/// Which transform [`GetWindowTransform`] asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransformSelector(pub u32);

impl TransformSelector {
    /// The window's main transform, from desktop points to the window's own. Every sample asks for this one. Any other
    /// value is the id of a transform stored beside it (`SLSGetWindowTransform` always asks for 0), and the reply is the
    /// identity if none is stored under it.
    pub const MAIN: Self = Self(0x7fff_ff00);
}

wire!(newtype Field: TransformSelector);

/// A value of a window property: what the recordings carry (a binary plist with one object).
#[derive(Clone, Debug, PartialEq)]
pub enum PropertyValue {
    /// A boolean.
    Bool(bool),
    /// A number.
    Real(f64),
    /// A string.
    String(String),
    /// Anything else, as the plist bytes.
    Other(Vec<u8>),
}

impl PropertyValue {
    /// Read the root object of a binary plist (`bplist00`) with [`crate::plist::read`]. Booleans, integers, reals and
    /// strings are decoded (an integer becomes a number); any other object, and a plist that does not read, is
    /// [`PropertyValue::Other`] with the bytes.
    #[must_use]
    pub fn from_plist(bytes: &[u8]) -> Self {
        use crate::plist::{Value, read};
        match read(bytes) {
            Some(Value::Boolean(flag)) => Self::Bool(flag),
            // `FadeDuration` arrives as an integer when it is whole; it is a number all the same.
            Some(Value::Integer(number)) => match (number.as_signed(), number.as_unsigned()) {
                (Some(number), _) => Self::Real(number as f64),
                (None, Some(number)) => Self::Real(number as f64),
                (None, None) => Self::Other(bytes.to_vec()),
            },
            Some(Value::Real(number)) => Self::Real(number),
            Some(Value::String(text)) => Self::String(text),
            _ => Self::Other(bytes.to_vec()),
        }
    }

    /// The value as a binary plist (`Other` as the bytes it holds).
    #[must_use]
    pub fn to_plist(&self) -> Vec<u8> {
        use crate::plist::{Value, write};
        match self {
            Self::Other(bytes) => bytes.clone(),
            Self::Bool(flag) => write(&Value::Boolean(*flag)),
            Self::String(text) => write(&Value::String(text.clone())),
            Self::Real(real) => write(&Value::Real(*real)),
        }
    }
}

impl Codec<PropertyValue> for OutOfLine {
    const REGIONS: usize = 1;
    fn read(body: &mut BodyReader<'_>) -> Result<PropertyValue, MigError> {
        body.region(1).map(PropertyValue::from_plist)
    }
    fn write(value: &PropertyValue, message: MessageBuilder) -> MessageBuilder {
        message.counted_region(&value.to_plist(), 1)
    }
}

/// One of the rights to a window that [`GetWindowRightHolder`] asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowRight(pub u32);

impl WindowRight {
    /// Whether the server knows the right: 1, 2 or 4. The stub reads the owner for 1, and for 2 and 4 a connection of their
    /// own, or the owner if there is none. What the two allow is not known.
    #[must_use]
    pub const fn is_known(self) -> bool {
        matches!(self.0, 1 | 2 | 4)
    }
}

wire!(newtype Field: WindowRight);

#[cfg(test)]
mod tests;
