//! The window routines of Big Sur's WindowServer: creating, shaping and describing windows.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-2` and `-3`, decoded with
//! `harness/macos-probe/mig-samples.py`) and the disassembly of the server stubs in SkyLight 20G1443. A plain
//! window request is NDR, the window id and some words; its reply is a status and some words. Regions travel out
//! of line in the format of [`crate::region`]. Every type says which fields are understood and how that is known,
//! and which are recorded constants with their sample counts.

mod replies;
mod requests;

use std::time::Duration;

use bitflags::bitflags;

use crate::body::{BodyReader, Codec, Field, OutOfLine};
use crate::macros::wire;
use crate::message::{MessageBuilder, MigError};

pub use replies::*;
pub use requests::*;

bitflags! {
    /// The edges of a snapping rectangle that a dragged window can stop at.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct SnappingEdges: u64 {
        /// The left one.
        const LEFT = 0x1;
        /// The top one.
        const TOP = 0x2;
        /// The right one.
        const RIGHT = 0x4;
        /// The bottom one.
        const BOTTOM = 0x8;
    }
}

/// How long a fade takes, which is an `f32` of seconds on the wire.
///
/// It keeps the number as sent beside the time, and is encoded from it: a [`Duration`] rounds to nanoseconds, and cannot hold
/// every `f32`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FadeTime {
    time: Option<Duration>,
    sent: f32,
}

impl FadeTime {
    /// The fade time an app sends as this many seconds.
    #[must_use]
    pub fn from_secs_f32(sent: f32) -> Self {
        // `f32::max` makes a 0 of NaN, which is no time.
        let time = Duration::try_from_secs_f32(sent.max(0.0))
            .ok()
            .filter(|_| !sent.is_nan());
        Self { time, sent }
    }

    /// The time: zero for a negative number, and `None` for NaN, infinity and a number too large for a [`Duration`].
    #[must_use]
    pub const fn time(self) -> Option<Duration> {
        self.time
    }

    /// The number of seconds as sent, for a log.
    #[must_use]
    pub const fn as_sent(self) -> f32 {
        self.sent
    }
}

impl Field for FadeTime {
    fn from_word(word: u32) -> Self {
        Self::from_secs_f32(f32::from_word(word))
    }
    fn word(self) -> u32 {
        self.sent.word()
    }
}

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
