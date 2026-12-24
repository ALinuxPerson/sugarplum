//! The connection-level routines a client calls around its windows: event coalescing, update batching, hot keys,
//! connection properties, cursors, show/hide requests between processes, color spaces and the display seed.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-3` and `-nohost`, decoded with
//! `harness/macos-probe/mig-samples.py`). Each type says what is understood and what is a recorded constant, with
//! the number of samples. A request that the recordings show without a reply port (header bits `0x1100`) gets no
//! reply from the server whatever this module could build: the relay passes a zero token.

mod replies;
mod requests;

use bitflags::bitflags;
use sugarplum_models::{EventFlags, VirtualKeycode};

use crate::body::{BodyReader, Words};
use crate::macros::wire;
use crate::message::{MessageBuilder, MigError};

pub use replies::*;
pub use requests::*;

/// What a symbolic hot key is pressed with. The meanings are read from the server's binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotKeyTrigger {
    /// A key.
    Key(KeyEquivalent),
    /// A mouse button: its three words, which are not understood.
    MouseButton([u32; 3]),
    /// Modifiers alone.
    Modifiers {
        /// Probably those that must be up.
        up: EventFlags,
        /// Probably those that must be down.
        down: EventFlags,
    },
}

impl HotKeyTrigger {
    /// The three words a representation has for it.
    fn words(self) -> [u32; 3] {
        match self {
            Self::Key(key) => [
                key.character.into(),
                key.key_code.0.into(),
                key.modifiers.bits(),
            ],
            Self::MouseButton(words) => words,
            Self::Modifiers { up, down } => [up.bits(), down.bits(), 0],
        }
    }

    /// Its words read as a key's: the character, the key code and the modifiers. They mean that for [`Key`](Self::Key) only,
    /// but [`GetSymbolicHotKeyValuesAndStates`] reads every kind so.
    #[must_use]
    pub fn as_key(self) -> KeyEquivalent {
        let [character, key_code, modifiers] = self.words();
        KeyEquivalent {
            character: character as u16,
            key_code: VirtualKeycode(key_code as u16),
            modifiers: EventFlags::from_bits_retain(modifiers),
        }
    }
}

/// How a symbolic hot key is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKeyRepresentation {
    /// What it is pressed with.
    pub trigger: HotKeyTrigger,
    /// A flags word, 8 for `0xa4`. Its meaning is not known.
    pub flags: u32,
}

/// A key and the modifiers it is pressed with, as the hot key routines carry them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEquivalent {
    /// The character the key types, or [`Self::ANY_CHARACTER`]. The stubs read the low half of its word.
    pub character: u16,
    /// The key.
    pub key_code: VirtualKeycode,
    /// The modifiers, or [`Self::ANY_MODIFIERS`].
    pub modifiers: EventFlags,
}

impl KeyEquivalent {
    /// The character of a hot key that only its key code decides.
    pub const ANY_CHARACTER: u16 = 0xffff;
    /// The modifiers of a hot key that is pressed whatever modifiers are held.
    pub const ANY_MODIFIERS: EventFlags = EventFlags::from_bits_retain(u32::MAX);
}

/// The character, the key code and the modifiers, a word each.
impl Words for KeyEquivalent {
    const WORDS: usize = 3;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        Ok(Self {
            character: body.value::<u32>()? as u16,
            key_code: body.value()?,
            modifiers: body.value()?,
        })
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message
            .value(u32::from(self.character))
            .value(self.key_code)
            .value(self.modifiers)
    }
}

/// The number a client gives a hot key of its own, by which it removes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HotKeyId(pub u64);

wire!(newtype u64: HotKeyId);

bitflags! {
    /// How [`SetHotKey`] sets a hot key. The meanings are read from the server's binary; the names are ours.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct HotKeyOptions: u32 {
        /// No other connection may ask for the key.
        const EXCLUSIVE = 0x1;
        /// Kept by the server and not understood.
        const UNDECODED = 0x2;
    }
}

wire!(bitflags Field: HotKeyOptions);

/// Words of a request that are not understood: kept as sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UndecodedWords<const N: usize>(pub [u32; N]);

impl<const N: usize> Words for UndecodedWords<N> {
    const WORDS: usize = N;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value().map(Self)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.0)
    }
}

/// The user the server runs as, which the session dictionary names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionUser {
    /// The primary group id.
    pub gid: u32,
    /// The login name.
    pub short_name: String,
    /// The full name, or empty.
    pub long_name: String,
}

/// The server's number for a graphics accelerator (`CGXDisplayAcceleratorID`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcceleratorId(pub u32);

#[cfg(test)]
mod tests;
