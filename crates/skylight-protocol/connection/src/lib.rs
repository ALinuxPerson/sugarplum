//! The connection-level routines a client calls around its windows: event coalescing, update batching, hot keys,
//! connection properties, cursors, show/hide requests between processes, color spaces and the display seed.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-3` and `-nohost`, decoded with
//! `harness/macos-probe/mig-samples.py`). Each type says what is understood and what is a recorded constant, with
//! the number of samples. A request that the recordings show without a reply port (header bits `0x1100`) gets no
//! reply from the server whatever this crate could build: the relay passes a zero token.
//!
//! [`event_stream`] is the format of what `GetPortStreamOutofline` returns.

#![forbid(unsafe_code)]

pub mod event_stream;
mod replies;
mod requests;

use bitflags::bitflags;
use derive_more::{AsRef, From};
use sugarplum_models::{EventFlags, VirtualKeycode};
use sugarplum_skylight_protocol_base::body::{BodyReader, Words};
use sugarplum_skylight_protocol_base::formats::plist::{Plist, Value};
use sugarplum_skylight_protocol_base::message::{MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::wire;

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

/// The number the server gives a show or hide request, by which the client that carried it out completes it
/// ([`CompleteServiceReq`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServiceRequestId(pub u32);

wire!(newtype Field: ServiceRequestId);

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

/// A key that one process at a time is told of ([`RegisterForKey`]). Which key each number is, is not known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpecialKey(pub u32);

impl SpecialKey {
    /// The last one the server knows; the first is 0.
    pub const LAST: Self = Self(6);
    /// Any key, for [`ExitSpecialKeyMode`].
    pub const ANY: Self = Self(0x3e7);
}

/// Which hot keys work ([`SetGlobalHotKeyOperatingMode`]): 0 all of them, by what Dock sends. 2 is not understood.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HotKeyMode(pub u32);

wire!(newtype Field: SpecialKey, HotKeyMode);

bitflags! {
    /// How [`SetEventCapture`] captures events. Read from the server's binary, which knows four bits; the name is ours.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct EventCaptureOptions: u32 {
        /// No other connection may capture events meanwhile.
        const EXCLUSIVE = 0x4;
        /// The bits that are not understood.
        const UNDECODED = 0x1 | 0x2 | 0x1_0000;
    }
}

wire!(bitflags Field: EventCaptureOptions);

/// How many times the session's cursor was changed. A client compares the number it got for its cursor with the one in the
/// scoreboard (`shmem::Page::EventScoreboard`), at 0x10, to see whether that cursor is still the current one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CursorSeed(pub u32);

wire!(newtype Field: CursorSeed);

/// One drawing of a cursor, among the pixels of a [`RegisterCursorImages`]. A cursor has one for each scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorImage {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels, of all frames together.
    pub height: u32,
    /// Its first pixel.
    pub first: u32,
    /// How many pixels it has: the width times the height in every sample. The server does not read it.
    pub count: u32,
}

impl CursorImage {
    /// Whether the image lies inside `pixels` pixels.
    const fn fits(self, pixels: usize) -> bool {
        let end = (self.width as u64 * self.height as u64).checked_add(self.first as u64);
        matches!(end, Some(end) if end <= pixels as u64)
    }
}

impl Words for CursorImage {
    const WORDS: usize = 4;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        let [width, height, first, count] = body.value()?;
        Ok(Self {
            width,
            height,
            first,
            count,
        })
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value([self.width, self.height, self.first, self.count])
    }
}

/// Words of a request that are kept as sent, and that nothing reads.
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

/// A color space as CoreGraphics serializes it: a property list whose root is the bytes of an ICC profile or the name of a
/// color space. Two are equal if their bytes are.
#[derive(Clone, Debug, PartialEq, Eq, From, AsRef)]
#[from(Plist, Vec<u8>)]
#[as_ref([u8])]
pub struct SerializedColorSpace(Plist);

impl SerializedColorSpace {
    /// How many bytes it has.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.0.len()
    }

    /// Whether it is a property list that [reads](Plist::read). What the root is, is not looked at.
    #[must_use]
    pub fn is_readable(&self) -> bool {
        self.0.read().is_some()
    }
}

/// What a trackpad with pressure sensing does: a property list, or no bytes for no configuration.
#[derive(Clone, Debug, PartialEq, Eq, From, AsRef)]
#[from(Plist, Vec<u8>)]
#[as_ref([u8])]
pub struct PressureConfiguration(Plist);

impl PressureConfiguration {
    /// How many bytes it has.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.0.len()
    }

    /// Whether Apple's server takes it: none, or a dictionary with 1 for `Version` and, for `Behaviors`, an array of
    /// dictionaries that each have a number for `BehaviorID` (`_mthid_unserializeGestureConfiguration` in MultitouchSupport).
    /// That function also reads property lists that are not binary, which no client sends.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        fn is_configuration(value: &Value) -> bool {
            let entry = |key| value.as_dictionary()?.get(key);
            let is_behavior = |behavior: &Value| {
                let id = behavior.as_dictionary().and_then(|it| it.get("BehaviorID"));
                matches!(id, Some(Value::Integer(_) | Value::Real(_)))
            };
            entry("Version").and_then(Value::as_signed_integer) == Some(1)
                && entry("Behaviors")
                    .and_then(Value::as_array)
                    .is_some_and(|behaviors| behaviors.iter().all(is_behavior))
        }
        self.0.is_empty() || self.0.read().is_some_and(|value| is_configuration(&value))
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

wire!(newtype Field: AcceleratorId);

#[cfg(test)]
mod tests;
