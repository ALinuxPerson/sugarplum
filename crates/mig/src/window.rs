//! The window routines of Big Sur's WindowServer: creating, shaping and describing windows.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-2` and `-3`, decoded with
//! `harness/macos-probe/mig-samples.py`) and the disassembly of the server stubs in SkyLight 20G1443. A plain
//! window request is NDR, the window id and some words; its reply is a status and some words. Regions travel out
//! of line in the format of [`crate::region`]. Every type says which fields are understood and how that is known,
//! and which are recorded constants with their sample counts.

use sugarplum_models::{
    BackingType, ColorSpaceId, ConnectionId, DesktopPoint, DesktopRect, EventMask, HostTime,
    MessageId, PixelScale, PortHandle, ReturnCode, WindowId, WindowLevel, WindowLocal, WindowTags,
};
use zerocopy::little_endian::{I32, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use crate::menu_bar::SetMenuBars;
use crate::message::{Descriptor, Disposition, Message, MessageBuilder, MigError, NdrRecord};
use crate::region::{Region, Unestablished};
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::StatusReply;

/// One word of a request or reply, as the type it carries.
pub trait Field: Copy {
    /// Read the word.
    fn from_word(word: u32) -> Self;
    /// The word.
    fn word(self) -> u32;
}

/// A request field of one or more words, as the type it carries: every [`Field`] is one word, and a process serial number,
/// an event's time, a structural region id or a window's tags are two.
pub trait Words: Sized {
    /// How many words the field takes.
    const WORDS: usize;
    /// Read the field from the first `WORDS` words.
    fn read(words: &[u32]) -> Self;
    /// Append the field's words.
    fn write(&self, out: &mut Vec<u32>);
}

impl<T: Field> Words for T {
    const WORDS: usize = 1;
    fn read(words: &[u32]) -> Self {
        Self::from_word(words[0])
    }
    fn write(&self, out: &mut Vec<u32>) {
        out.push(self.word());
    }
}

/// A process serial number: the high word, then the low.
impl Words for sugarplum_models::ProcessSerialNumber {
    const WORDS: usize = 2;
    fn read(words: &[u32]) -> Self {
        Self {
            high: words[0],
            low: words[1],
        }
    }
    fn write(&self, out: &mut Vec<u32>) {
        out.extend([self.high, self.low]);
    }
}

/// A 64-bit value: its low word, then its high.
impl Words for u64 {
    const WORDS: usize = 2;
    fn read(words: &[u32]) -> Self {
        Self::from(words[0]) | (Self::from(words[1]) << 32)
    }
    fn write(&self, out: &mut Vec<u32>) {
        out.extend([*self as u32, (*self >> 32) as u32]);
    }
}

/// An event's time: its nanoseconds as a `u64`.
impl Words for HostTime {
    const WORDS: usize = 2;
    fn read(words: &[u32]) -> Self {
        Self::from_nanos(u64::read(words))
    }
    fn write(&self, out: &mut Vec<u32>) {
        self.as_nanos().write(out);
    }
}

/// A structural region id: a `u64` as its low word, then its high.
impl Words for sugarplum_models::StructuralRegionId {
    const WORDS: usize = 2;
    fn read(words: &[u32]) -> Self {
        Self(u64::from(words[0]) | (u64::from(words[1]) << 32))
    }
    fn write(&self, out: &mut Vec<u32>) {
        out.extend([self.0 as u32, (self.0 >> 32) as u32]);
    }
}

/// The low 64 tag bits, which are all a message has room for: the low word, then the high.
impl Words for WindowTags {
    const WORDS: usize = 2;
    fn read(words: &[u32]) -> Self {
        Self::from_low_u64(u64::read(words))
    }
    fn write(&self, out: &mut Vec<u32>) {
        self.low_u64().write(out);
    }
}

impl Field for u32 {
    fn from_word(word: u32) -> Self {
        word
    }
    fn word(self) -> u32 {
        self
    }
}
impl Field for i32 {
    fn from_word(word: u32) -> Self {
        word as i32
    }
    fn word(self) -> u32 {
        self as u32
    }
}
impl Field for f32 {
    fn from_word(word: u32) -> Self {
        Self::from_bits(word)
    }
    fn word(self) -> u32 {
        self.to_bits()
    }
}
impl Field for bool {
    fn from_word(word: u32) -> Self {
        word & 0xff != 0
    }
    fn word(self) -> u32 {
        u32::from(self)
    }
}
impl Field for sugarplum_models::ConnectionId {
    fn from_word(word: u32) -> Self {
        Self(word)
    }
    fn word(self) -> u32 {
        self.0
    }
}
impl Field for sugarplum_models::DisplayId {
    fn from_word(word: u32) -> Self {
        Self(word)
    }
    fn word(self) -> u32 {
        self.0
    }
}
impl Field for sugarplum_models::DisplayChangedSeed {
    fn from_word(word: u32) -> Self {
        Self(word)
    }
    fn word(self) -> u32 {
        self.0
    }
}
impl Field for ColorSpaceId {
    fn from_word(word: u32) -> Self {
        Self(word)
    }
    fn word(self) -> u32 {
        self.0
    }
}
impl Field for sugarplum_models::SymbolicHotKey {
    fn from_word(word: u32) -> Self {
        Self(word)
    }
    fn word(self) -> u32 {
        self.0
    }
}
impl Field for sugarplum_models::SpaceMask {
    fn from_word(word: u32) -> Self {
        Self(word)
    }
    fn word(self) -> u32 {
        self.0
    }
}
impl Field for EventMask {
    fn from_word(word: u32) -> Self {
        Self::from_bits_retain(word)
    }
    fn word(self) -> u32 {
        self.bits()
    }
}
impl Field for WindowId {
    fn from_word(word: u32) -> Self {
        Self(word)
    }
    fn word(self) -> u32 {
        self.0
    }
}
impl Field for WindowLevel {
    fn from_word(word: u32) -> Self {
        Self::from(word as i32)
    }
    fn word(self) -> u32 {
        i32::from(self) as u32
    }
}

/// The window and `N` words after the NDR record of a message body.
pub(crate) fn window_words<const N: usize>(
    message: &Message<'_>,
) -> Result<(u32, [u32; N]), MigError> {
    let word = |at: usize| -> Result<u32, MigError> {
        message
            .body
            .get(at..at + 4)
            .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .ok_or(MigError::BadArguments)
    };
    let mut words = [0; N];
    for (index, slot) in words.iter_mut().enumerate() {
        *slot = word(12 + 4 * index)?;
    }
    Ok((word(8)?, words))
}

/// NDR, the window and words, as a body.
pub(crate) fn window_body(wid: u32, words: &[u32]) -> Vec<u8> {
    let mut body = ndr_bytes();
    body.extend_from_slice(&wid.to_le_bytes());
    body.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    body
}

/// A request that is a window and typed words.
macro_rules! window_request {
    ($(#[$doc:meta])* $name:ident = $id:literal { $($(#[$fdoc:meta])* $field:ident: $ty:ty),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $name {
            /// The window.
            pub wid: WindowId,
            $($(#[$fdoc])* #[doc = "A word of the request, described on the type."] pub $field: $ty,)*
        }

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);

            #[allow(unused_variables, unused_mut, unused_assignments)]
            fn decode(message: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                const N: usize = <[&str]>::len(&[$(stringify!($field)),*]);
                let (wid, words) = $crate::window::window_words::<N>(message)?;
                let mut at = 0;
                Ok(Self {
                    wid: $crate::WindowId(wid),
                    $($field: {
                        let value = <$ty as $crate::window::Field>::from_word(words[at]);
                        at += 1;
                        value
                    },)*
                })
            }

            #[allow(unused_mut)]
            fn encode(&self) -> Vec<u8> {
                let words: &[u32] = &[$($crate::window::Field::word(self.$field)),*];
                $crate::message::MessageBuilder::request(Self::ID).body(&$crate::window::window_body(self.wid.0, words)).build()
            }
        }
    };
}

/// A request that is only typed words after the NDR record (no window).
macro_rules! words_request {
    ($(#[$doc:meta])* $name:ident = $id:literal { $($(#[$fdoc:meta])* $field:ident: $ty:ty),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $name {
            $($(#[$fdoc])* #[doc = "A word of the request, described on the type."] pub $field: $ty,)*
        }

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);

            #[allow(unused_variables, unused_mut, unused_assignments)]
            fn decode(message: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                const N: usize = 0 $(+ <$ty as $crate::window::Words>::WORDS)*;
                let words = $crate::window::plain_words::<N>(message)?;
                let mut at = 0;
                Ok(Self {
                    $($field: {
                        let value = <$ty as $crate::window::Words>::read(&words[at..]);
                        at += <$ty as $crate::window::Words>::WORDS;
                        value
                    },)*
                })
            }

            fn encode(&self) -> Vec<u8> {
                let mut words: Vec<u32> = Vec::new();
                $($crate::window::Words::write(&self.$field, &mut words);)*
                let mut body = $crate::window::ndr_bytes();
                body.extend(words.iter().flat_map(|word| word.to_le_bytes()));
                $crate::message::MessageBuilder::request(Self::ID).body(&body).build()
            }
        }
    };
}

/// A request that is only a header: no arguments.
macro_rules! bare_request {
    ($(#[$doc:meta])* $name:ident = $id:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name;

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);

            fn decode(_: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                Ok(Self)
            }

            fn encode(&self) -> Vec<u8> {
                $crate::message::MessageBuilder::request(Self::ID).build()
            }
        }
    };
}

/// A request that is only a name, an inline MIG string.
macro_rules! name_request {
    ($(#[$doc:meta])* $name:ident = $id:literal) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name {
            /// The name.
            pub name: String,
        }

        impl $crate::routine::RequestMessage for $name {
            const ID: $crate::MessageId = $crate::MessageId($id);

            fn decode(message: &$crate::message::Message<'_>) -> Result<Self, $crate::message::MigError> {
                Ok(Self { name: $crate::window::key_at(message.body, 8)?.0 })
            }

            fn encode(&self) -> Vec<u8> {
                let mut body = $crate::window::ndr_bytes();
                body.extend($crate::window::inline_string(&self.name));
                $crate::message::MessageBuilder::request(Self::ID).body(&body).build()
            }
        }
    };
}

pub(crate) use {bare_request, name_request, words_request};

/// The NDR record of a little-endian message.
pub(crate) fn ndr_bytes() -> Vec<u8> {
    zerocopy::IntoBytes::as_bytes(&NdrRecord::LITTLE_ENDIAN).to_vec()
}

/// `N` words after the NDR record of a message body.
pub(crate) fn plain_words<const N: usize>(message: &Message<'_>) -> Result<[u32; N], MigError> {
    let mut words = [0; N];
    for (index, slot) in words.iter_mut().enumerate() {
        let at = 8 + 4 * index;
        let bytes = message.body.get(at..at + 4).ok_or(MigError::BadArguments)?;
        *slot = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    Ok(words)
}

/// An inline MIG string: offset 0, the length including a NUL, the bytes padded to four.
pub(crate) fn inline_string(text: &str) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0);
    let mut out = 0u32.to_le_bytes().to_vec();
    out.extend((bytes.len() as u32).to_le_bytes());
    out.extend(&bytes);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

/// A routine whose reply is a status and a fixed number of words: the number is stated once, here, and [`WordsReply`] of
/// the wrong length for the routine does not compile.
pub trait WordsRoutine: RequestMessage {
    /// How many words follow the status in the reply.
    const REPLY_WORDS: usize;
}

macro_rules! words_routines {
    ($($routine:ty = $words:literal),* $(,)?) => {
        $(impl WordsRoutine for $routine {
            const REPLY_WORDS: usize = $words;
        })*
    };
}

/// A reply that is a status and `N` words, for the request `R`, where `N` is the routine's own
/// ([`WordsRoutine::REPLY_WORDS`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordsReply<R: WordsRoutine, const N: usize> {
    /// The words after the status.
    pub words: [u32; N],
    request: std::marker::PhantomData<R>,
}

impl<R: WordsRoutine, const N: usize> WordsReply<R, N> {
    /// A reply with these words; `N` must be the routine's [`WordsRoutine::REPLY_WORDS`], which is checked when this compiles.
    #[must_use]
    pub const fn new(words: [u32; N]) -> Self {
        const { assert!(N == R::REPLY_WORDS) };
        Self {
            words,
            request: std::marker::PhantomData,
        }
    }
}

impl<R: WordsRoutine, const N: usize> ReplyMessage for WordsReply<R, N> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        let mut body = ndr_bytes();
        body.extend_from_slice(&ReturnCode::SUCCESS.0.to_le_bytes());
        body.extend(self.words.iter().flat_map(|word| word.to_le_bytes()));
        MessageBuilder::reply_to(R::ID).body(&body).build()
    }
}

words_request! {
    /// `DoDeferredOrdering` (29368): `SLSDoDeferredOrdering(cid, wid, force, activate, time, event number, activation number)`,
    /// with which the app finishes a click whose ordering the server left to it. 68 bytes and no reply port in any of the 29
    /// samples: the client does not wait and the server never answers. The words are the process serial number (high, low),
    /// `force`, `activate` (both tested against 0 as whole words by the stub), the window, the event's time (unaligned at 52),
    /// its event number and its activation number. In all 29 samples `force` and the event number are 0 (the probe posts
    /// events without numbers), and the activation number is 0 where `activate` is 0 and otherwise counts up (`0xa` to
    /// `0x16`).
    DoDeferredOrdering = 29368 {
        psn: sugarplum_models::ProcessSerialNumber,
        force: u32,
        activate: u32,
        wid: WindowId,
        event_time: HostTime,
        event_number: i32,
        activation_number: u32,
    }
}

window_request! {
    /// `SetWindowLevel` (29212): set a window's level. Request: the window and the level (24 in all 8 requests;
    /// the overlay's `SLSSetWindowLevel`). No reply port in any of its 8 recorded requests: it is never answered.
    SetWindowLevel = 29212 { level: WindowLevel }
}
window_request! {
    /// `GetWindowLevel` (29213): a window's level (283 samples). Reply: [`WordsReply`] of one word, the level (0, 20, 23, 24, 25,
    /// 2147483630, -2147483603, -2147483624 and -2147483626 recorded; the overlay's `SLSGetWindowLevel`).
    GetWindowLevel = 29213 {}
}
/// The most windows one `SetWindowListTags` names: the stub takes a count up to `0x400`.
pub const MAX_LIST_WINDOWS: usize = 0x400;

/// `SetWindowListTags` (29247): set or clear tag bits of a list of windows. Request: the number of windows (1 in all 436
/// samples; the stub takes 1 to `0x400` and a size of `0x30 + 4 * count`), the window ids, the tags as a
/// 64-bit word (low, then high) and a flag, 0 to set and 1 to clear (understood from the recorded values: `0x40 0x2000` and similar
/// with 0, the same bits again with 1). No reply port in any of its 436 recorded
/// requests: it is never answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetWindowListTags {
    /// The windows.
    pub windows: Vec<WindowId>,
    /// The bits to change. Only the low 64 are sent.
    pub tags: WindowTags,
    /// Clear the bits instead of setting them.
    pub clear: bool,
}

impl RequestMessage for SetWindowListTags {
    const ID: MessageId = MessageId(29247);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let word = |at: usize| -> Result<u32, MigError> {
            let bytes = message.body.get(at..at + 4).ok_or(MigError::BadArguments)?;
            Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        };
        let count = word(8)? as usize;
        if !(1..=MAX_LIST_WINDOWS).contains(&count) || message.body.len() != 8 + 4 + 4 * count + 12
        {
            return Err(MigError::BadArguments);
        }
        let windows = (0..count)
            .map(|index| word(12 + 4 * index).map(WindowId))
            .collect::<Result<_, _>>()?;
        let tags = 12 + 4 * count;
        Ok(Self {
            windows,
            tags: WindowTags::read(&[word(tags)?, word(tags + 4)?]),
            clear: word(tags + 8)? & 0xff != 0,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut words = vec![u32::try_from(self.windows.len()).unwrap_or(u32::MAX)];
        words.extend(self.windows.iter().map(|window| window.0));
        self.tags.write(&mut words);
        words.push(u32::from(self.clear));
        let mut body = ndr_bytes();
        body.extend(words.iter().flat_map(|word| word.to_le_bytes()));
        MessageBuilder::request(Self::ID).body(&body).build()
    }
}
window_request! {
    /// `GetWindowTags` (29246): a window's tags (208 samples). Reply: [`WordsReply`] of two words, the 64 low tag bits
    /// (low word first; 0, 0x80000, 0x80001, 0x90000, 0x90401 recorded in the low word).
    GetWindowTags = 29246 {}
}
window_request! {
    /// `SetWindowEventMask` (29251): which events a window receives (159 samples). Request: the window and a 32-bit mask
    /// (`0x5c08`, `0xee5cffde`, `0xee5cfffe`, `0xee5effde`, ...). No reply port in any of its 159 recorded requests: it is
    /// never answered.
    SetWindowEventMask = 29251 { mask: EventMask }
}
/// `SetWindowResolution` (29479): a window's backing scale (80 samples). Request: the window and the scale as an `f32` on the
/// wire (1.0 in 80 of 80; the overlay's `SLSSetWindowResolution` takes an `f64`). No reply port in any of its 80 recorded requests: it is never answered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SetWindowResolution {
    /// The window.
    pub wid: WindowId,
    /// Backing pixels per point.
    pub resolution: PixelScale,
}

impl RequestMessage for SetWindowResolution {
    const ID: MessageId = MessageId(29479);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (wid, words) = window_words::<1>(message)?;
        Ok(Self {
            wid: WindowId(wid),
            resolution: PixelScale::new(f64::from(f32::from_bits(words[0]))),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let wire = f32_of(self.resolution.get());
        MessageBuilder::request(Self::ID)
            .body(&window_body(self.wid.0, &[wire.to_bits()]))
            .build()
    }
}

/// A scale as the wire's `f32`.
const fn f32_of(value: f64) -> f32 {
    value as f32
}

window_request! {
    /// `GetWindowResolution` (29480): a window's backing scale (40 samples). Reply: [`ResolutionReply`].
    GetWindowResolution = 29480 {}
}

/// The reply to [`GetWindowResolution`] (40 bytes): a status and the scale as an `f32` (1.0 in 10 of 10).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolutionReply {
    /// Backing pixels per point.
    pub resolution: PixelScale,
}

impl ReplyMessage for ResolutionReply {
    type Request = GetWindowResolution;

    fn encode(&self) -> Vec<u8> {
        ReplyMessage::encode(&WordsReply::<GetWindowResolution, 1>::new([f32_of(
            self.resolution.get(),
        )
        .to_bits()]))
    }
}

window_request! {
    /// `SetWindowHasAlpha` (29261): whether a window has an alpha channel (8 samples, 1 in 2). Request: the window and a
    /// flag. No reply port in any of its 8 recorded requests: it is never answered. The overlay stores the opposite as `SLSSetWindowOpacity`.
    SetWindowHasAlpha = 29261 { has_alpha: bool }
}
window_request! {
    /// `GetWindowHasAlpha` (29262): the same (48 samples). Reply: a status and a one-byte boolean (the other bytes of
    /// the word are not written: `aaaaaa00` and `aaaaaa01` recorded).
    GetWindowHasAlpha = 29262 {}
}
window_request! {
    /// `GetWindowDepth` (29222): the depth of a window's backing (48 samples). Reply: [`WordsReply`] of one word, 4 in 12
    /// of 12 (recorded constant; not understood: bytes per pixel is the guess that fits a 32-bit backing).
    GetWindowDepth = 29222 {}
}
window_request! {
    /// `WindowIsOrderedIn` (29511): whether a window is on screen (331 samples). Reply: a status and a one-byte boolean.
    WindowIsOrderedIn = 29511 {}
}
window_request! {
    /// `GetWindowShapeBounds` (29259): the bounds of a window's frame on the desktop (207 samples; `0 0 0 0` before the first
    /// shape and `840 60 232 321` after a move and a shape). Reply: [`ShapeBoundsReply`].
    GetWindowShapeBounds = 29259 {}
}

/// The reply to [`GetWindowShapeBounds`] (52 bytes): a status and four words, x and y as `i32`s and the width and height as
/// `u32`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeBoundsReply {
    /// The window's frame on the desktop.
    pub rect: DesktopRect,
}

impl ReplyMessage for ShapeBoundsReply {
    type Request = GetWindowShapeBounds;

    fn encode(&self) -> Vec<u8> {
        let word = |value: i32| u32::from_le_bytes(value.to_le_bytes());
        ReplyMessage::encode(&WordsReply::<GetWindowShapeBounds, 4>::new([
            word(self.rect.origin.x),
            word(self.rect.origin.y),
            self.rect.size.width,
            self.rect.size.height,
        ]))
    }
}

window_request! {
    /// `SetWindowIsOneShot` (29256): a one-shot window is released after its first order out (8 samples, 1 in 2).
    /// No reply port in any of its 8 recorded requests: it is never answered. The meaning is from the name; nothing records its effect.
    SetWindowIsOneShot = 29256 { one_shot: bool }
}
window_request! {
    /// `SetWindowColorProfile` (29452): the color space identifier of a window (8 samples, `0x7ba06ee3`). The same
    /// number `CGColorSpaceGetIdentifier` gives. No reply port in any of its 8 recorded requests: it is never answered.
    SetWindowColorProfile = 29452 { color_space: ColorSpaceId }
}
window_request! {
    /// `GetWindowColorProfile` (29453): the same (32 samples). Reply: [`WordsReply`] of one word, `0xdf7d28d9` in 8 of 8
    /// (the Big Sur VM's default, which `CreateWindow`'s reply also carries).
    GetWindowColorProfile = 29453 {}
}
window_request! {
    /// `PackagesEnableWindowOcclusionNotifications` (29471): ask for occlusion notifications for a window (32 samples, 1
    /// in 8). Reply: a status and a one-byte boolean, false in 8 of 8.
    PackagesEnableWindowOcclusionNotifications = 29471 { enable: bool }
}
window_request! {
    /// `GetWindowMovementGroup` (29387): the windows that move with a window (218 samples). Reply:
    /// [`MovementGroupReply`].
    GetWindowMovementGroup = 29387 {}
}

/// The reply to [`WindowIsOrderedIn`] and [`GetWindowHasAlpha`] and
/// [`PackagesEnableWindowOcclusionNotifications`]: a status and a one-byte boolean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoolReply<R> {
    /// The value.
    pub value: bool,
    request: std::marker::PhantomData<R>,
}

impl<R> BoolReply<R> {
    /// A reply with this value.
    #[must_use]
    pub const fn new(value: bool) -> Self {
        Self {
            value,
            request: std::marker::PhantomData,
        }
    }
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct BoolBody {
    ndr: NdrRecord,
    code: I32,
    value: u8,
    pad: [u8; 3],
}
const _: () = assert!(size_of::<BoolBody>() == 16);

impl<R: RequestMessage> ReplyMessage for BoolReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        let body = BoolBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            code: ReturnCode::SUCCESS.0.into(),
            value: u8::from(self.value),
            pad: [0; 3],
        };
        MessageBuilder::reply_to(R::ID).fixed(&body).build()
    }
}

/// The reply to [`GetWindowMovementGroup`] (56 bytes, complex): the window ids as an out-of-line array of
/// `u32`s, then a word that is the array's length in bytes. Recorded in the four recordings: an empty array in 206
/// of 218 replies and one window in 12. In the 6 of those 12 whose region the dump kept, the window is not the one asked
/// about (0x49 gives 0x4b, 0x4a gives 0x4c). Which windows join a group is not known: the server answers the empty group,
/// provisionally.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovementGroupReply {
    /// The windows.
    pub windows: Vec<WindowId>,
}

impl ReplyMessage for MovementGroupReply {
    type Request = GetWindowMovementGroup;

    fn encode(&self) -> Vec<u8> {
        let bytes: Vec<u8> = self
            .windows
            .iter()
            .flat_map(|window| window.0.to_le_bytes())
            .collect();
        let tail = (bytes.len() as u32).to_le_bytes();
        let mut body = ndr_bytes();
        body.extend_from_slice(&tail);
        MessageBuilder::reply_to(GetWindowMovementGroup::ID)
            .region(&bytes)
            .body(&body)
            .build()
    }
}

// ---------------------------------------------------------------------------------------------- regions

/// `NDR`, the window and the byte count of the region that was sent out of line.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ShapeBody {
    ndr: NdrRecord,
    wid: U32,
    count: U32,
}
const _: () = assert!(size_of::<ShapeBody>() == 16);

fn out_of_line_region<U>(
    message: &Message<'_>,
    index: usize,
    count: u32,
) -> Result<Region<U>, MigError> {
    let bytes = message.region(index).ok_or(MigError::BadArguments)?;
    if bytes.len() != count as usize {
        return Err(MigError::BadArguments);
    }
    Region::decode(bytes).map_err(|_| MigError::BadArguments)
}

/// `SetWindowOpaqueShape` (29225): the part of a window that is opaque (172 samples). Request (complex, one out-of-line
/// region): the window and the region's byte count. The region is `80000000 2 7fffffff` (12 bytes, empty) in 124
/// of 172 and a 68-byte one (a rectangle with rounded corners) in 48. No reply port in any of its 172 recorded requests: it is never answered. Stored on the window; what the renderer
/// does with it is not decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetWindowOpaqueShape {
    /// The window.
    pub wid: WindowId,
    /// The opaque part, in window coordinates.
    pub shape: Region<WindowLocal>,
}

impl RequestMessage for SetWindowOpaqueShape {
    const ID: MessageId = MessageId(29225);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (body, _) =
            ShapeBody::read_from_prefix(message.body).map_err(|_| MigError::BadArguments)?;
        Ok(Self {
            wid: WindowId(body.wid.get()),
            shape: out_of_line_region(message, 0, body.count.get())?,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let bytes = self.shape.encode();
        let body = ShapeBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            wid: self.wid.0.into(),
            count: (bytes.len() as u32).into(),
        };
        MessageBuilder::request(Self::ID)
            .region(&bytes)
            .fixed(&body)
            .build()
    }
}

/// `SetWindowEventShape` (29425): the part of a window that receives events (56 samples). The same layout as
/// [`SetWindowOpaqueShape`]. The recorded regions extend four points beyond the window on every side (`-4 -4`
/// to the window size plus 4), which is the resize margin AppKit asks for. No reply port in any of its 56 recorded requests: it is never answered. Stored on the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetWindowEventShape {
    /// The window.
    pub wid: WindowId,
    /// The event shape, in window coordinates.
    pub shape: Region<WindowLocal>,
}

impl RequestMessage for SetWindowEventShape {
    const ID: MessageId = MessageId(29425);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let opaque = SetWindowOpaqueShape::decode_as(message)?;
        Ok(Self {
            wid: opaque.0,
            shape: opaque.1,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut bytes = SetWindowOpaqueShape {
            wid: self.wid,
            shape: self.shape.clone(),
        }
        .encode();
        bytes[20..24].copy_from_slice(&Self::ID.0.to_le_bytes());
        bytes
    }
}

impl SetWindowOpaqueShape {
    fn decode_as(message: &Message<'_>) -> Result<(WindowId, Region<WindowLocal>), MigError> {
        let this = Self::decode(message)?;
        Ok((this.wid, this.shape))
    }
}

/// `NDR`, the window, two words and the byte counts of the two regions.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ShapeWindowBody {
    ndr: NdrRecord,
    wid: U32,
    mode: U32,
    flag: U32,
    shape_count: U32,
    second_count: U32,
}
const _: () = assert!(size_of::<ShapeWindowBody>() == 28);

/// `ShapeWindow` (29442): set a window's shape (92 samples). Request (complex, two out-of-line regions): the window, two
/// words, and the byte counts of the regions. The first region is the shape in window coordinates: it starts at
/// 0 0 in every sample (`0 0 326 215`, `0 0 232 321`, `0 0 1280 24`), and the window keeps its origin. The second
/// region is empty (size 0) in 92 of 92. The two words are (5, 1) in 84 requests and (1, 0) in 8; neither is understood.
/// Reply: a status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeWindow {
    /// The window.
    pub wid: WindowId,
    /// The shape in window coordinates: it starts at 0 0 in every sample.
    pub shape: Region<WindowLocal>,
    /// Not understood: 1 or 5.
    pub mode: u32,
    /// Not understood: 0, or 1 once.
    pub flag: bool,
}

impl RequestMessage for ShapeWindow {
    const ID: MessageId = MessageId(29442);

    /// Two descriptors that are out-of-line regions whose sizes are the body's counts; anything else is
    /// `MIG_TYPE_ERROR`, as in the stub.
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let [Descriptor::Ool { .. }, Descriptor::Ool { .. }] = message.descriptors[..] else {
            return Err(MigError::TypeError);
        };
        let (body, _) =
            ShapeWindowBody::read_from_prefix(message.body).map_err(|_| MigError::BadArguments)?;
        let sized = |index: usize, count: u32| {
            message
                .region(index)
                .filter(|bytes| bytes.len() == count as usize)
                .ok_or(MigError::TypeError)
        };
        let shape = sized(0, body.shape_count.get())?;
        sized(1, body.second_count.get())?;
        Ok(Self {
            wid: WindowId(body.wid.get()),
            shape: Region::decode(shape).map_err(|_| MigError::BadArguments)?,
            mode: body.mode.get(),
            flag: body.flag.get() & 0xff != 0,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let bytes = self.shape.encode();
        let body = ShapeWindowBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            wid: self.wid.0.into(),
            mode: self.mode.into(),
            flag: u32::from(self.flag).into(),
            shape_count: (bytes.len() as u32).into(),
            second_count: 0.into(),
        };
        MessageBuilder::request(Self::ID)
            .region(&bytes)
            .region(&[])
            .fixed(&body)
            .build()
    }
}

/// `NDR`, then `CreateWindow`'s arguments.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct CreateBody {
    ndr: NdrRecord,
    backing: U32,
    count: U32,
    flags: U32,
    tags: U64,
    extra: U32,
}
const _: () = assert!(size_of::<CreateBody>() == 32);

/// `CreateWindow` (29463): make a window (the first of an app's windows is among its first calls; 80 samples). Request
/// (complex, one out-of-line region): the backing type (2 in 48, 5 in 32; the stub accepts 2, 3 and 5), the region's byte
/// count, a flags word (`0x20d` in 8, `0x94` in 40, 0 in 32; the stub masks it into WSWindowCreate's flags, not
/// understood), a 64-bit tag word (0 in 80 of 80) and a word that goes to `WSCALayerBackingInitialize` (0 in 80 of 80).
/// The region is the window's initial shape, whose bytes the dump kept in 60 samples: with flags `0x94` a 1280x24 rectangle
/// (30 of 40: menu bar windows at their real size), with `0x20d` a 1x1 one (6 of 8) and with 0 the 12-byte encoded empty
/// region (24 of 32). A later `ShapeWindow` sets the real frame of the last two. The stub answers 1000 for a zero-size region (a null address) or bytes that
/// are no region, 1001 for a backing type other than 2, 3 and 5, and `MIG_TYPE_ERROR` for a descriptor that is not one
/// out-of-line region of the body's count; `tests/stub_errors.rs` has each. Reply: [`CreateWindowReply`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateWindow {
    /// The backing type.
    pub backing: BackingType,
    /// The initial shape: empty, 1x1 or 1280x24, at 0 0 in every sample, which does not say what its coordinates are relative
    /// to.
    pub shape: Region<Unestablished>,
    /// Not understood: `0x20d`, `0x94` or 0.
    pub flags: u32,
    /// The initial tags, none in 80 of 80. Only the low 64 are sent.
    pub tags: WindowTags,
    /// Not understood, 0 in 80 of 80.
    pub extra: u32,
}

impl RequestMessage for CreateWindow {
    const ID: MessageId = MessageId(29463);

    /// The checks of the stub, in its order: one descriptor that is an out-of-line region whose size is the body's count
    /// (else `MIG_TYPE_ERROR`), a backing type of 2, 3 or 5 (else status 1001), and a region that is present, not empty and
    /// readable (else status 1000).
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let [Descriptor::Ool { .. }] = message.descriptors[..] else {
            return Err(MigError::TypeError);
        };
        let (body, _) =
            CreateBody::read_from_prefix(message.body).map_err(|_| MigError::BadArguments)?;
        let bytes = message.region(0).ok_or(MigError::TypeError)?;
        if bytes.len() != body.count.get() as usize {
            return Err(MigError::TypeError);
        }
        let backing = body.backing.get();
        if !matches!(backing, 2 | 3 | 5) {
            return Err(MigError::CgIllegalArgument);
        }
        if bytes.is_empty() {
            return Err(MigError::CgFailure);
        }
        Ok(Self {
            backing: BackingType::from(
                i32::try_from(backing).map_err(|_| MigError::CgIllegalArgument)?,
            ),
            shape: Region::decode(bytes).map_err(|_| MigError::CgFailure)?,
            flags: body.flags.get(),
            tags: WindowTags::from_low_u64(body.tags.get()),
            extra: body.extra.get(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let bytes = self.shape.encode();
        let body = CreateBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            backing: (i32::from(self.backing) as u32).into(),
            count: (bytes.len() as u32).into(),
            flags: self.flags.into(),
            tags: self.tags.low_u64().into(),
            extra: self.extra.into(),
        };
        MessageBuilder::request(Self::ID)
            .region(&bytes)
            .fixed(&body)
            .build()
    }
}

/// `NDR`, then `CreateWindow`'s reply fields after its port descriptor.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct CreateReplyBody {
    ndr: NdrRecord,
    wid: U32,
    connection: U32,
    unknown: U32,
    one: U32,
    color_space: U32,
}
const _: () = assert!(size_of::<CreateReplyBody>() == 28);

/// The reply to [`CreateWindow`] (68 bytes, complex): a send right to a memory entry, then the window id, the owner's
/// connection id, a word that is `0x30007` in 80 of 80 and not
/// understood, a word that comes from the window (1 in 80 of 80, probably its resolution as an integer), and the
/// color space identifier (`0xdf7d28d9`, the same number `GetWindowColorProfile` answers). The memory entry is 0x28
/// bytes of the window's state, made with `mach_make_memory_entry_64`; what is in it is not known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreateWindowReply {
    /// The memory entry the relay makes, as the relay's handle.
    pub state: PortHandle,
    /// The new window.
    pub wid: WindowId,
    /// The connection that owns it.
    pub connection: ConnectionId,
    /// Not understood: `0x30007`.
    pub unknown: u32,
    /// Recorded constant 1.
    pub one: u32,
    /// The color space identifier.
    pub color_space: ColorSpaceId,
}

/// The size of the window state page `CreateWindow`'s reply names.
pub const WINDOW_STATE_PAGE_SIZE: u32 = 0x28;

impl ReplyMessage for CreateWindowReply {
    type Request = CreateWindow;

    fn encode(&self) -> Vec<u8> {
        let body = CreateReplyBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            wid: self.wid.0.into(),
            connection: self.connection.0.into(),
            unknown: self.unknown.into(),
            one: self.one.into(),
            color_space: self.color_space.0.into(),
        };
        MessageBuilder::reply_to(CreateWindow::ID)
            .port(self.state, Disposition::MoveSend)
            .fixed(&body)
            .build()
    }
}

// ------------------------------------------------------------------------------------------ properties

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

/// A key: an inline MIG string, `offset` (0), `count` and the bytes padded to four, then the count of bytes that
/// follow out of line.
pub(crate) fn key_at(body: &[u8], at: usize) -> Result<(String, usize), MigError> {
    let word = |at: usize| -> Result<u32, MigError> {
        body.get(at..at + 4)
            .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .ok_or(MigError::BadArguments)
    };
    if word(at)? != 0 {
        return Err(MigError::BadArguments);
    }
    let count = word(at + 4)? as usize;
    let bytes = body
        .get(at + 8..at + 8 + count)
        .ok_or(MigError::BadArguments)?;
    let key = String::from_utf8(bytes.strip_suffix(&[0]).unwrap_or(bytes).to_vec())
        .map_err(|_| MigError::BadArguments)?;
    Ok((key, at + 8 + count.next_multiple_of(4)))
}

/// `SetWindowProperty` (29248): set a named property of a window (24 samples: `kCGSWindowTitle`, `SpacesUnmovable`,
/// `CaptureOnlyEventRegion`, `SetsCursorInBackground`, ...). Request (complex, one out-of-line region): NDR, the window,
/// the key as an inline string (a 4-byte offset that is 0, a length that counts the terminating NUL, the bytes
/// padded to four) and the byte count of the value, which is a binary plist of one object. No reply port in any of its 96 recorded requests: it is never answered.
#[derive(Clone, Debug, PartialEq)]
pub struct SetWindowProperty {
    /// The window.
    pub wid: WindowId,
    /// The key.
    pub key: String,
    /// The value.
    pub value: PropertyValue,
}

impl RequestMessage for SetWindowProperty {
    const ID: MessageId = MessageId(29248);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let wid = message.body.get(8..12).ok_or(MigError::BadArguments)?;
        let (key, at) = key_at(message.body, 12)?;
        let count = message.body.get(at..at + 4).ok_or(MigError::BadArguments)?;
        let count = u32::from_le_bytes([count[0], count[1], count[2], count[3]]) as usize;
        let value = message
            .region(0)
            .filter(|bytes| bytes.len() == count)
            .ok_or(MigError::BadArguments)?;
        Ok(Self {
            wid: WindowId(u32::from_le_bytes([wid[0], wid[1], wid[2], wid[3]])),
            key,
            value: PropertyValue::from_plist(value),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let value = self.value.to_plist();
        let mut key = self.key.as_bytes().to_vec();
        key.push(0);
        let mut body = ndr_bytes();
        body.extend_from_slice(&self.wid.0.to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(&(key.len() as u32).to_le_bytes());
        body.extend_from_slice(&key);
        body.resize(body.len().next_multiple_of(4), 0);
        body.extend_from_slice(&(value.len() as u32).to_le_bytes());
        MessageBuilder::request(Self::ID)
            .region(&value)
            .body(&body)
            .build()
    }
}

/// `DeleteWindowProperty` (29249): remove a property (16 samples, `kCGSActiveWindowLevel`). Request (simple): the window
/// and the key as above. No reply port in any of its 16 recorded requests: it is never answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteWindowProperty {
    /// The window.
    pub wid: WindowId,
    /// The key.
    pub key: String,
}

impl RequestMessage for DeleteWindowProperty {
    const ID: MessageId = MessageId(29249);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let wid = message.body.get(8..12).ok_or(MigError::BadArguments)?;
        let (key, _) = key_at(message.body, 12)?;
        Ok(Self {
            wid: WindowId(u32::from_le_bytes([wid[0], wid[1], wid[2], wid[3]])),
            key,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut key = self.key.as_bytes().to_vec();
        key.push(0);
        let mut body = ndr_bytes();
        body.extend_from_slice(&self.wid.0.to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(&(key.len() as u32).to_le_bytes());
        body.extend_from_slice(&key);
        MessageBuilder::request(Self::ID).body(&body).build()
    }
}

// ---------------------------------------------------------------------------------- the rest of the window routines

window_request! {
    /// `GetWindowOwner` (29270): the connection that owns a window (812 samples). Reply: [`WordsReply`] of three words:
    /// the owner's connection id (understood: it is the id `NewConnectionPort` gave, `0x3333` for Calculator), `0x10000`
    /// and 1 (recorded constants, not understood). An unknown window (`0xffffffff` in 2 samples) gets the status 1000.
    GetWindowOwner = 29270 {}
}
window_request! {
    /// `CopyManagedDisplayForWindow` (29571): the display a window is on (8 samples). Reply: [`WordsReply`] of four
    /// words, all `0xffffffff` in 2 of 2: a 16-byte identifier that means no managed display, as far as the samples go.
    CopyManagedDisplayForWindow = 29571 {}
}
/// `MoveWindowOnMatchingDisplayChangedSeed` (29207): move a window if the display configuration has not changed since
/// `seed` (76 samples, no reply port). Two integer words, the point (`171 157`, `840 60`: after the move the window's
/// bounds are `840 60 232 321`), and the seed, 4 in 19 of 19. The window moves to the point when the seed matches (the
/// overlay's `SLSMoveWindowOnMatchingDisplayChangedSeed` moves whatever the seed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveWindowOnMatchingDisplayChangedSeed {
    /// The window.
    pub wid: WindowId,
    /// Where its top-left corner goes.
    pub point: DesktopPoint,
    /// The display configuration the point was chosen for.
    pub seed: sugarplum_models::DisplayChangedSeed,
}

impl RequestMessage for MoveWindowOnMatchingDisplayChangedSeed {
    const ID: MessageId = MessageId(29207);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (wid, words) = window_words::<3>(message)?;
        let signed = |word: u32| i32::from_le_bytes(word.to_le_bytes());
        Ok(Self {
            wid: WindowId(wid),
            point: DesktopPoint::new(signed(words[0]), signed(words[1])),
            seed: sugarplum_models::DisplayChangedSeed(words[2]),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let word = |value: i32| u32::from_le_bytes(value.to_le_bytes());
        let words = [word(self.point.x), word(self.point.y), self.seed.0];
        MessageBuilder::request(Self::ID)
            .body(&window_body(self.wid.0, &words))
            .build()
    }
}
window_request! {
    /// `SetWindowShadowParametersWithStretch` (29450): seven words (all 0 but the last, 4; 2 samples), stored as sent.
    SetWindowShadowParametersWithStretch = 29450 { w0: u32, w1: u32, w2: u32, w3: u32, w4: u32, w5: u32, w6: u32 }
}
window_request! {
    /// `WindowSetActiveShadowLegacy` (29644): a flag (68 samples, no reply port), stored.
    WindowSetActiveShadowLegacy = 29644 { active: bool }
}
window_request! {
    /// `SetWindowHasKeyAppearance` (29378): whether a window draws as the key window (60 samples, no reply port), stored.
    SetWindowHasKeyAppearance = 29378 { key: bool }
}
window_request! {
    /// `SetWindowHasMainAppearance` (29379): the same for main (48 samples), stored.
    SetWindowHasMainAppearance = 29379 { main: bool }
}

/// `WindowSetShadowProperties` (29224): a window's shadow properties as a binary plist out of line (32 samples). Request:
/// the window and the plist's byte count. Stored as bytes; No reply port in any of its 32 recorded requests: it is never answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowSetShadowProperties {
    /// The window.
    pub wid: WindowId,
    /// The plist.
    pub plist: Vec<u8>,
}

impl RequestMessage for WindowSetShadowProperties {
    const ID: MessageId = MessageId(29224);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (body, _) =
            ShapeBody::read_from_prefix(message.body).map_err(|_| MigError::BadArguments)?;
        let plist = message
            .region(0)
            .filter(|bytes| bytes.len() == body.count.get() as usize)
            .ok_or(MigError::BadArguments)?;
        Ok(Self {
            wid: WindowId(body.wid.get()),
            plist: plist.to_vec(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let body = ShapeBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            wid: self.wid.0.into(),
            count: (self.plist.len() as u32).into(),
        };
        MessageBuilder::request(Self::ID)
            .region(&self.plist)
            .fixed(&body)
            .build()
    }
}

/// `SetWindowCornerMask` (29227): the mask that rounds a window's corners (16 samples, 104 bytes, one out-of-line region).
/// Request: the window, the region's byte count, three more words (`0x17`, `0x17`, `0xf` in 8 samples; the third is `0xf`
/// in all) and four doubles (two pairs of equal values in 12 of 16; in the other 4 all four differ), carried as bytes;
/// the out-of-line bytes are the mask. Stored as sent. No reply port in any of its 16 recorded requests: it is never answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetWindowCornerMask {
    /// The window.
    pub wid: WindowId,
    /// The body after the byte count, as sent.
    pub parameters: Vec<u8>,
    /// The out-of-line mask.
    pub mask: Vec<u8>,
}

impl RequestMessage for SetWindowCornerMask {
    const ID: MessageId = MessageId(29227);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (body, rest) =
            ShapeBody::read_from_prefix(message.body).map_err(|_| MigError::BadArguments)?;
        let mask = message
            .region(0)
            .filter(|bytes| bytes.len() == body.count.get() as usize)
            .ok_or(MigError::BadArguments)?;
        Ok(Self {
            wid: WindowId(body.wid.get()),
            parameters: rest.to_vec(),
            mask: mask.to_vec(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let body = ShapeBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            wid: self.wid.0.into(),
            count: (self.mask.len() as u32).into(),
        };
        MessageBuilder::request(Self::ID)
            .region(&self.mask)
            .fixed(&body)
            .body(&self.parameters)
            .build()
    }
}

/// `SetWindowRegionInline` (29462): set a named region of a window, with the region inline (221 samples: `kPkgDragRegion`,
/// `kPkgButtonRegion` and `kPkgActivationRegion`). Request: the window, the name as an inline string
/// and the region as a byte count and the bytes of [`crate::region`]. No reply port in any of its 221 recorded requests: it is never answered. Stored on the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetWindowRegionInline {
    /// The window.
    pub wid: WindowId,
    /// The region's name.
    pub name: String,
    /// The region, in window coordinates (the `kPkg...` regions: the buttons at 7 6 to 61 22 in a title bar).
    pub region: Region<WindowLocal>,
}

impl RequestMessage for SetWindowRegionInline {
    const ID: MessageId = MessageId(29462);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let wid = plain_words::<1>(message)?[0];
        let (name, at) = key_at(message.body, 12)?;
        let count = message.body.get(at..at + 4).ok_or(MigError::BadArguments)?;
        let count = u32::from_le_bytes([count[0], count[1], count[2], count[3]]) as usize;
        let bytes = message
            .body
            .get(at + 4..at + 4 + count)
            .ok_or(MigError::BadArguments)?;
        Ok(Self {
            wid: WindowId(wid),
            name,
            region: Region::decode(bytes).map_err(|_| MigError::BadArguments)?,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut body = ndr_bytes();
        body.extend(self.wid.0.to_le_bytes());
        body.extend(inline_string(&self.name));
        let region = self.region.encode();
        body.extend((region.len() as u32).to_le_bytes());
        body.extend(region);
        MessageBuilder::request(Self::ID).body(&body).build()
    }
}

/// `DeleteWindowRegion` (29355): remove a named region (447 samples: the names of [`SetWindowRegionInline`], and
/// `kCGSSpecialCommandRegion`, which no request sets). Request: the window and the name. No reply port in any of its 447 recorded requests: it is never answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteWindowRegion {
    /// The window.
    pub wid: WindowId,
    /// The region's name.
    pub name: String,
}

impl RequestMessage for DeleteWindowRegion {
    const ID: MessageId = MessageId(29355);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let wid = plain_words::<1>(message)?[0];
        Ok(Self {
            wid: WindowId(wid),
            name: key_at(message.body, 12)?.0,
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut body = ndr_bytes();
        body.extend(self.wid.0.to_le_bytes());
        body.extend(inline_string(&self.name));
        MessageBuilder::request(Self::ID).body(&body).build()
    }
}

/// `OrderFrontConditionally` (29369): `SLSOrderFrontConditionally(cid, wid, arg)` (20 samples). Request: a process serial
/// number (high 0, low the app's own: `0x2f02f` is TextEdit's in the recording), the window, and a 64-bit
/// event time in nanoseconds, 0 at launch (`docs/internals/events-and-menus.md`). No reply
/// port in any of its 20 recorded requests: it is never answered. The overlay orders the window in front whatever the time; so does the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderFrontConditionally {
    /// The sender's process serial number.
    pub psn: sugarplum_models::ProcessSerialNumber,
    /// The window.
    pub wid: WindowId,
    /// The time of the event that led to the order, or 0 where none did, as at launch.
    pub event_time: HostTime,
}

impl RequestMessage for OrderFrontConditionally {
    const ID: MessageId = MessageId(29369);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let words = plain_words::<5>(message)?;
        Ok(Self {
            psn: sugarplum_models::ProcessSerialNumber {
                high: words[0],
                low: words[1],
            },
            wid: WindowId(words[2]),
            event_time: HostTime::read(&words[3..]),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut words = vec![self.psn.high, self.psn.low, self.wid.0];
        self.event_time.write(&mut words);
        let mut body = ndr_bytes();
        body.extend(words.iter().flat_map(|word| word.to_le_bytes()));
        MessageBuilder::request(Self::ID).body(&body).build()
    }
}

window_request! {
    /// `PackagesSetWindowConstraints` (29607, 44 samples, no reply port): a window's size constraints. The window and twelve
    /// words that are six little-endian `f64`s in the samples (`0x406b8000_00000000` = 220.0, `0x40654000_00000000` = 170.0,
    /// ...: probably minimum and maximum width and height and two more); carried as words and stored.
    PackagesSetWindowConstraints = 29607 { w0: u32, w1: u32, w2: u32, w3: u32, w4: u32, w5: u32, w6: u32, w7: u32, w8: u32, w9: u32, w10: u32, w11: u32 }
}

bare_request! {
    /// `ReorderWindows` (29380): 24 bytes, no arguments (6 samples). What it reorders is not known.
    ReorderWindows = 29380
}

// ------------------------------------------------------------------------------------------------ calls

/// A decoded window routine.
#[derive(Clone, Debug, PartialEq)]
pub enum WindowCall {
    /// [`DoDeferredOrdering`].
    DeferredOrdering(DoDeferredOrdering),
    /// [`CreateWindow`].
    Create(CreateWindow),
    /// [`ShapeWindow`].
    Shape(ShapeWindow),
    /// [`SetWindowOpaqueShape`].
    OpaqueShape(SetWindowOpaqueShape),
    /// [`SetWindowEventShape`].
    EventShape(SetWindowEventShape),
    /// [`GetWindowShapeBounds`].
    ShapeBounds(GetWindowShapeBounds),
    /// [`SetWindowLevel`].
    SetLevel(SetWindowLevel),
    /// [`GetWindowLevel`].
    GetLevel(GetWindowLevel),
    /// [`SetWindowListTags`].
    SetTags(SetWindowListTags),
    /// [`GetWindowTags`].
    GetTags(GetWindowTags),
    /// [`SetWindowEventMask`].
    SetEventMask(SetWindowEventMask),
    /// [`SetWindowResolution`].
    SetResolution(SetWindowResolution),
    /// [`GetWindowResolution`].
    GetResolution(GetWindowResolution),
    /// [`SetWindowHasAlpha`].
    SetHasAlpha(SetWindowHasAlpha),
    /// [`GetWindowHasAlpha`].
    GetHasAlpha(GetWindowHasAlpha),
    /// [`GetWindowDepth`].
    GetDepth(GetWindowDepth),
    /// [`WindowIsOrderedIn`].
    IsOrderedIn(WindowIsOrderedIn),
    /// [`SetWindowIsOneShot`].
    SetOneShot(SetWindowIsOneShot),
    /// [`SetWindowColorProfile`].
    SetColorProfile(SetWindowColorProfile),
    /// [`GetWindowColorProfile`].
    GetColorProfile(GetWindowColorProfile),
    /// [`PackagesEnableWindowOcclusionNotifications`].
    EnableOcclusion(PackagesEnableWindowOcclusionNotifications),
    /// [`GetWindowMovementGroup`].
    MovementGroup(GetWindowMovementGroup),
    /// [`SetWindowProperty`].
    SetProperty(SetWindowProperty),
    /// [`DeleteWindowProperty`].
    DeleteProperty(DeleteWindowProperty),
    /// [`GetWindowOwner`].
    Owner(GetWindowOwner),
    /// [`CopyManagedDisplayForWindow`].
    ManagedDisplay(CopyManagedDisplayForWindow),
    /// [`MoveWindowOnMatchingDisplayChangedSeed`].
    MoveOnSeed(MoveWindowOnMatchingDisplayChangedSeed),
    /// [`SetWindowShadowParametersWithStretch`].
    ShadowParameters(SetWindowShadowParametersWithStretch),
    /// [`WindowSetActiveShadowLegacy`].
    ActiveShadow(WindowSetActiveShadowLegacy),
    /// [`SetWindowHasKeyAppearance`].
    KeyAppearance(SetWindowHasKeyAppearance),
    /// [`SetWindowHasMainAppearance`].
    MainAppearance(SetWindowHasMainAppearance),
    /// [`WindowSetShadowProperties`].
    ShadowProperties(WindowSetShadowProperties),
    /// [`SetWindowCornerMask`].
    CornerMask(SetWindowCornerMask),
    /// [`SetWindowRegionInline`].
    SetRegion(SetWindowRegionInline),
    /// [`DeleteWindowRegion`].
    DeleteRegion(DeleteWindowRegion),
    /// [`OrderFrontConditionally`].
    OrderFront(OrderFrontConditionally),
    /// [`ReorderWindows`].
    Reorder(ReorderWindows),
    /// [`PackagesSetWindowConstraints`].
    Constraints(PackagesSetWindowConstraints),
    /// [`SetMenuBars`].
    MenuBars(SetMenuBars),
}

impl WindowCall {
    /// Decode a request that passed the generic check, or `None` if `id` is not a window routine written here.
    ///
    /// # Errors
    ///
    /// Returns the error the stub would reply when the arguments are wrong.
    pub fn decode(id: MessageId, message: &Message<'_>) -> Option<Result<Self, MigError>> {
        macro_rules! pick {
            ($($ty:ident => $variant:ident),* $(,)?) => {
                match id {
                    $($ty::ID => Some($ty::decode(message).map(Self::$variant)),)*
                    _ => None,
                }
            };
        }
        pick! {
            CreateWindow => Create,
            ShapeWindow => Shape,
            SetWindowOpaqueShape => OpaqueShape,
            SetWindowEventShape => EventShape,
            GetWindowShapeBounds => ShapeBounds,
            SetWindowLevel => SetLevel,
            GetWindowLevel => GetLevel,
            SetWindowListTags => SetTags,
            GetWindowTags => GetTags,
            SetWindowEventMask => SetEventMask,
            SetWindowResolution => SetResolution,
            GetWindowResolution => GetResolution,
            SetWindowHasAlpha => SetHasAlpha,
            GetWindowHasAlpha => GetHasAlpha,
            GetWindowDepth => GetDepth,
            WindowIsOrderedIn => IsOrderedIn,
            SetWindowIsOneShot => SetOneShot,
            SetWindowColorProfile => SetColorProfile,
            GetWindowColorProfile => GetColorProfile,
            PackagesEnableWindowOcclusionNotifications => EnableOcclusion,
            GetWindowMovementGroup => MovementGroup,
            SetWindowProperty => SetProperty,
            DeleteWindowProperty => DeleteProperty,
            GetWindowOwner => Owner,
            CopyManagedDisplayForWindow => ManagedDisplay,
            MoveWindowOnMatchingDisplayChangedSeed => MoveOnSeed,
            SetWindowShadowParametersWithStretch => ShadowParameters,
            WindowSetActiveShadowLegacy => ActiveShadow,
            SetWindowHasKeyAppearance => KeyAppearance,
            SetWindowHasMainAppearance => MainAppearance,
            WindowSetShadowProperties => ShadowProperties,
            SetWindowCornerMask => CornerMask,
            SetWindowRegionInline => SetRegion,
            DeleteWindowRegion => DeleteRegion,
            OrderFrontConditionally => OrderFront,
            ReorderWindows => Reorder,
            PackagesSetWindowConstraints => Constraints,
            SetMenuBars => MenuBars,
            DoDeferredOrdering => DeferredOrdering,
        }
    }
}

impl WindowCall {
    /// The request as the relay forwards it.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Create(r) => r.encode(),
            Self::Shape(r) => r.encode(),
            Self::OpaqueShape(r) => r.encode(),
            Self::EventShape(r) => r.encode(),
            Self::ShapeBounds(r) => r.encode(),
            Self::SetLevel(r) => r.encode(),
            Self::GetLevel(r) => r.encode(),
            Self::SetTags(r) => r.encode(),
            Self::GetTags(r) => r.encode(),
            Self::SetEventMask(r) => r.encode(),
            Self::SetResolution(r) => r.encode(),
            Self::GetResolution(r) => r.encode(),
            Self::SetHasAlpha(r) => r.encode(),
            Self::GetHasAlpha(r) => r.encode(),
            Self::GetDepth(r) => r.encode(),
            Self::IsOrderedIn(r) => r.encode(),
            Self::SetOneShot(r) => r.encode(),
            Self::SetColorProfile(r) => r.encode(),
            Self::GetColorProfile(r) => r.encode(),
            Self::EnableOcclusion(r) => r.encode(),
            Self::MovementGroup(r) => r.encode(),
            Self::SetProperty(r) => r.encode(),
            Self::DeleteProperty(r) => r.encode(),
            Self::Owner(r) => r.encode(),
            Self::ManagedDisplay(r) => r.encode(),
            Self::MoveOnSeed(r) => r.encode(),
            Self::ShadowParameters(r) => r.encode(),
            Self::ActiveShadow(r) => r.encode(),
            Self::KeyAppearance(r) => r.encode(),
            Self::MainAppearance(r) => r.encode(),
            Self::ShadowProperties(r) => r.encode(),
            Self::CornerMask(r) => r.encode(),
            Self::SetRegion(r) => r.encode(),
            Self::DeleteRegion(r) => r.encode(),
            Self::OrderFront(r) => r.encode(),
            Self::Reorder(r) => r.encode(),
            Self::Constraints(r) => r.encode(),
            Self::MenuBars(r) => r.encode(),
            Self::DeferredOrdering(r) => r.encode(),
        }
    }
}

/// The success reply of a routine that returns only its status.
#[must_use]
pub fn done<R: RequestMessage>() -> Vec<u8> {
    ReplyMessage::encode(&StatusReply::<R>::success())
}

words_routines! {
    GetWindowLevel = 1,
    GetWindowResolution = 1,
    GetWindowDepth = 1,
    GetWindowColorProfile = 1,
    GetWindowTags = 2,
    GetWindowOwner = 3,
    GetWindowShapeBounds = 4,
    CopyManagedDisplayForWindow = 4,
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{PortKind, SpaceMask};

    use super::*;
    use crate::request::{Call, decode};

    /// Calculator's window requests from the Big Sur recording `goal27-mig-paired-3`, in the relay's forwarded form
    /// (`harness/macos-probe/mig-fixture.py`); the same file the server's replay test uses.
    const FIXTURE: &str =
        include_str!("../../windowserver-base/tests/fixtures/calculator-windows.txt");

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len() / 2)
            .map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn every_recorded_window_request_decodes_and_encodes_back_to_the_recorded_bytes() {
        let mut seen = std::collections::BTreeSet::new();
        for line in FIXTURE.lines().filter(|line| !line.starts_with('#')) {
            let mut fields = line.split(' ');
            let id = MessageId(fields.next().unwrap().parse().unwrap());
            let request = hex(fields.next().unwrap());
            let decoded =
                decode(PortKind::Connection, id, &request).unwrap_or_else(|e| panic!("{id}: {e}"));
            seen.insert(id.0);
            let again = match decoded {
                Call::Window(call) => call.encode(),
                Call::Connection(call) => call.encode(),
                other => panic!("{id} decoded as {other:?}, not a window or connection call"),
            };
            // The request, byte for byte: what was decoded is what is encoded (the recordings test does this for all of them).
            assert_eq!(again, request, "encode of the decoded {id}");
        }
        // The fixture has every routine this module types but `SetKeyTranslationTable`, whose recorded table the dump cut short.
        assert_eq!(seen.len(), 57, "{seen:?}");
    }

    #[test]
    fn recorded_requests_have_the_fields_the_stubs_read() {
        let find = |wanted: u32| -> Vec<(Vec<u8>, Vec<u8>)> {
            FIXTURE
                .lines()
                .filter(|line| !line.starts_with('#'))
                .filter_map(|line| {
                    let mut fields = line.split(' ');
                    (fields.next().unwrap().parse::<u32>().unwrap() == wanted).then(|| {
                        (
                            hex(fields.next().unwrap()),
                            hex(fields.next().unwrap_or("")),
                        )
                    })
                })
                .collect()
        };
        // Calculator's CreateWindow: buffered backing 2 or 5, an empty region or 1x1, and the reply's recorded words.
        let (request, reply) = &find(29463)[0];
        let Call::Window(WindowCall::Create(create)) =
            decode(PortKind::Connection, CreateWindow::ID, request).unwrap()
        else {
            panic!()
        };
        assert!(
            create
                .shape
                .bounds()
                .is_none_or(|bounds| bounds.width() == 1 && bounds.height() == 1)
        );
        assert_eq!((create.tags.low_u64(), create.extra), (0, 0));
        let message = Message::parse(reply).unwrap();
        assert_eq!(message.header.size, 68);
        assert_eq!(&message.body[16..20], &0x3_0007_u32.to_le_bytes());
        // A reply built here has the recorded size.
        let ours = ReplyMessage::encode(&CreateWindowReply {
            state: PortHandle::memory(0).unwrap(),
            wid: WindowId(0x56),
            connection: ConnectionId(0x1f423),
            unknown: 0x3_0007,
            one: 1,
            color_space: ColorSpaceId(0xdf7d_28d9),
        });
        assert_eq!(Message::parse(&ours).unwrap().header.size, 68);
        assert_eq!(Message::parse(&ours).unwrap().body[..8], message.body[..8]);
        // GetWindowLevel's reply is a status and one word, 40 bytes.
        let reply = ReplyMessage::encode(&WordsReply::<GetWindowLevel, 1>::new([0]));
        assert_eq!(reply.len(), 40);
        // The kCGSWindowTitle property: key and a one-object plist.
        let title = find(29248)[0].0.clone();
        let Call::Window(WindowCall::SetProperty(property)) =
            decode(PortKind::Connection, SetWindowProperty::ID, &title).unwrap()
        else {
            panic!()
        };
        assert_eq!(property.key, "kCGSWindowTitle");
        assert!(matches!(property.value, PropertyValue::String(_)));
    }

    /// A one-object binary plist built by hand around `object`, independent of the writer.
    fn one_object(object: &[u8]) -> Vec<u8> {
        let mut plist = b"bplist00".to_vec();
        plist.extend_from_slice(object);
        let table = plist.len() as u64;
        plist.push(8);
        plist.extend_from_slice(&[0; 6]);
        plist.extend_from_slice(&[1, 1]);
        plist.extend_from_slice(&1u64.to_be_bytes());
        plist.extend_from_slice(&0u64.to_be_bytes());
        plist.extend_from_slice(&table.to_be_bytes());
        plist
    }

    #[test]
    fn plist_values_decode_booleans_reals_and_both_string_kinds() {
        let object = |bytes: &[u8]| PropertyValue::from_plist(&one_object(bytes));
        assert_eq!(object(&[0x09]), PropertyValue::Bool(true));
        assert_eq!(object(&[0x08]), PropertyValue::Bool(false));
        assert_eq!(
            object(&[0x53, b'a', b'b', b'c']),
            PropertyValue::String("abc".into())
        );
        assert_eq!(
            object(&[0x62, 0x00, 0x41, 0x00, 0x42]),
            PropertyValue::String("AB".into())
        );
        let mut real = vec![0x23];
        real.extend_from_slice(&0.236_f64.to_be_bytes());
        assert_eq!(object(&real), PropertyValue::Real(0.236));
        assert_eq!(object(&[0x10, 0x07]), PropertyValue::Real(7.0));
        let negative = [&[0x13][..], &(-7i64).to_be_bytes()].concat();
        assert_eq!(object(&negative), PropertyValue::Real(-7.0));
        // Past `i64::MAX`, which takes a 16-byte integer.
        let unsigned = [&[0x14][..], &(1i128 << 63).to_be_bytes()].concat();
        assert_eq!(object(&unsigned), PropertyValue::Real(2f64.powi(63)));
        // Not a plist, or an object that is not decoded: kept as bytes.
        assert_eq!(
            PropertyValue::from_plist(b"nope"),
            PropertyValue::Other(b"nope".to_vec())
        );
        assert!(matches!(object(&[0xa0]), PropertyValue::Other(_)));
    }

    #[test]
    fn the_recorded_devices_are_a_plist_and_the_display_state_has_its_seed_in_place() {
        use crate::session::{
            RECORDED_DEVICES, RECORDED_DISPLAY_SYSTEM_STATE, display_system_state,
        };
        assert!(RECORDED_DEVICES.starts_with(b"bplist00") && RECORDED_DEVICES.len() == 827);
        assert_eq!(RECORDED_DISPLAY_SYSTEM_STATE.len(), 2534);
        assert_eq!(&RECORDED_DISPLAY_SYSTEM_STATE[4..12], &8u64.to_le_bytes());
        assert_eq!(display_system_state(8), RECORDED_DISPLAY_SYSTEM_STATE);
        let other = display_system_state(0x1_0000_0009);
        assert_eq!(&other[4..12], &0x1_0000_0009_u64.to_le_bytes());
        assert_eq!(other[12..], RECORDED_DISPLAY_SYSTEM_STATE[12..]);
    }

    #[test]
    fn a_tag_list_sends_the_low_64_tags_low_word_first() {
        let mut tags = WindowTags::from_low_u64(0x2000_0000_0040);
        tags.insert(WindowTags::bit(64));
        let request = SetWindowListTags {
            windows: vec![WindowId(7)],
            tags,
            clear: true,
        };
        let bytes = request.encode();
        let message = Message::parse(&bytes).unwrap();
        // After the NDR record: the count, the window, the two tag words and the flag.
        assert_eq!(plain_words(&message).unwrap(), [1, 7, 0x40, 0x2000, 1]);
        assert_eq!(
            SetWindowListTags::decode(&message).unwrap().tags,
            WindowTags::from_low_u64(0x2000_0000_0040)
        );
    }

    #[test]
    fn event_types_without_a_name_survive_a_round_trip() {
        let request = SetWindowEventMask {
            wid: WindowId(7),
            mask: EventMask::from_bits_retain(0xee5c_ffde),
        };
        let bytes = request.encode();
        let message = Message::parse(&bytes).unwrap();
        assert_eq!(plain_words(&message).unwrap(), [7, 0xee5c_ffde]);
        assert_eq!(SetWindowEventMask::decode(&message), Ok(request));
    }

    #[test]
    fn the_routines_the_fixture_lacks_round_trip_too() {
        use crate::connection::{
            AppShowHideOp, CompleteServiceReq, ConnectionCall, CopyColorSpace,
            DequeueHideOrShowServiceReq,
        };
        let windows = [
            WindowCall::Owner(GetWindowOwner { wid: WindowId(7) }),
            WindowCall::IsOrderedIn(WindowIsOrderedIn { wid: WindowId(7) }),
            WindowCall::Reorder(ReorderWindows),
            WindowCall::OrderFront(OrderFrontConditionally {
                psn: sugarplum_models::ProcessSerialNumber {
                    high: 0,
                    low: 0x2f02f,
                },
                wid: WindowId(9),
                event_time: HostTime::from_nanos(0x12_7e19_cb79),
            }),
            WindowCall::SetRegion(SetWindowRegionInline {
                wid: WindowId(3),
                name: "kPkgDragRegion".into(),
                region: Region::from_box(sugarplum_models::WindowBox::new(
                    euclid::point2(0, 0),
                    euclid::point2(1280, 24),
                )),
            }),
            WindowCall::DeleteRegion(DeleteWindowRegion {
                wid: WindowId(3),
                name: "kPkgButtonRegion".into(),
            }),
        ];
        for call in windows {
            let id = Message::parse(&call.encode()).unwrap().header.id;
            let Call::Window(second) = decode(PortKind::Connection, id, &call.encode()).unwrap()
            else {
                panic!()
            };
            assert_eq!(call, second);
        }
        let connection = [
            ConnectionCall::ShowHide(AppShowHideOp {
                op: 7,
                psn: sugarplum_models::ProcessSerialNumber {
                    high: 0,
                    low: 0x33033,
                },
            }),
            ConnectionCall::CompleteService(CompleteServiceReq { id: 0xc, zero: 0 }),
            ConnectionCall::Dequeue(DequeueHideOrShowServiceReq),
            ConnectionCall::ColorSpace(CopyColorSpace {
                id: ColorSpaceId(0x7ba0_6ee3),
            }),
            ConnectionCall::Spaces(crate::connection::CopySpaces {
                mask: SpaceMask(0x0008_0007),
            }),
            ConnectionCall::SpacesForWindows(crate::connection::CopySpacesForWindows {
                mask: SpaceMask(0x0001_0007),
                windows: vec![WindowId(0x41)],
            }),
            ConnectionCall::SessionDictionary(crate::connection::CopySessionClientDictionary {
                audit_session: 100_006,
                uid: 501,
                zero: 0,
            }),
        ];
        for call in connection {
            let id = Message::parse(&call.encode()).unwrap().header.id;
            let port = if id == CopyColorSpace::ID || id.0 == 29016 {
                PortKind::Session
            } else {
                PortKind::Connection
            };
            let Call::Connection(second) = decode(port, id, &call.encode()).unwrap() else {
                panic!()
            };
            assert_eq!(call, second);
        }
        // The recorded color spaces are binary plists of the sizes the replies had.
        assert_eq!(
            crate::connection::recorded_color_space(ColorSpaceId(0x7ba0_6ee3)).map(<[u8]>::len),
            Some(3834)
        );
        assert_eq!(
            crate::connection::recorded_color_space(ColorSpaceId(0xdf7d_28d9)).map(<[u8]>::len),
            Some(61)
        );
    }
}
