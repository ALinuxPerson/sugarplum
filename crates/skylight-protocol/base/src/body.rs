//! A message body, field by field: what the stubs read after the NDR record, and how it is written.
//!
//! [`BodyReader`] reads a request's fields in order and [`MessageBuilder`] has the matching method for each:
//!
//! | Read | Write | On the wire |
//! | --- | --- | --- |
//! | [`BodyReader::new`] | [`MessageBuilder::ndr`] | the NDR record, whose contents are not checked |
//! | [`BodyReader::value`] | [`MessageBuilder::value`] | one [`Words`] value |
//! | [`BodyReader::fixed`] | [`MessageBuilder::fixed`] | one `zerocopy` type, without an NDR record of its own |
//! | [`BodyReader::list`] | [`MessageBuilder::list`] | a count, then that many [`Words`] values |
//! | [`BodyReader::bytes`] | [`MessageBuilder::bytes`] | a count, then that many bytes, padded to four |
//! | [`BodyReader::string`] | [`MessageBuilder::string`] | an offset word, then counted bytes with a NUL in them |
//! | [`BodyReader::region`] | [`MessageBuilder::counted_region`] | a count, whose bytes are in the next out-of-line descriptor |
//!
//! # Codecs
//!
//! A [`Codec`] is the way one field of a request is laid out, for the `request!` macro, which most requests are declared
//! with:
//!
//! | Codec | Field | On the wire |
//! | --- | --- | --- |
//! | [`Plain`] | [`Words`] | its words |
//! | [`Text`], [`Name`] | [`String`] | an inline string, refused if it is not UTF-8 |
//! | [`LossyText`] | [`String`] | an inline string, with U+FFFD for what is not UTF-8 |
//! | [`List`] | [`Vec`] of [`Words`] | a count, then the values |
//! | [`InlineBytes`] | [`Vec<u8>`] | counted bytes, padded to four |
//! | [`InlineRegion`] | [`Region`] | counted bytes, padded to four |
//! | [`OutOfLine`] | [`Vec<u8>`] and types made from it, such as [`Plist`](crate::formats::plist::Plist), [`Region`], `window::PropertyValue` | a count, whose bytes are out of line |
//! | [`OutOfLineList`] | [`Vec`] of [`Field`] | a count, whose words are out of line |
//!
//! # Descriptors
//!
//! Every stub that takes descriptors refuses a request by the same three rules, in this order:
//!
//! 1. A message that is not complex, has another number of descriptors than the routine, or has the wrong size is
//!    `MIG_BAD_ARGUMENTS`.
//! 2. A descriptor of another kind than the routine's is `MIG_TYPE_ERROR`: one that is not out-of-line memory, or not a port
//!    sent with `MOVE_SEND`.
//! 3. An out-of-line region whose size is not the count in the body is `MIG_TYPE_ERROR`.
//!
//! [`BodyReader::with_regions`] and [`BodyReader::with_ports`] check the descriptors of rules 1 and 2, and
//! [`BodyReader::finish`] the message's size and rule 3. What a region holds is the routine's own business, so a decoder
//! looks at that last.
//!
//! A stub refuses a request that is not exactly as long as its fields say, so a decoder ends with
//! [`BodyReader::finish`]. The rules are from the disassembly of the server stubs in SkyLight 20G1443;
//! `meta/tests/stub_errors.rs` names the stubs and tests each rule.

use euclid::{Rect, Transform2D};
use sugarplum_models::{
    AppearanceTheme, ColorSpaceId, ConnectionId, ContextId, DesktopPoint, DesktopRect,
    DisplayChangedSeed, DisplayId, DisplayUuid, DockOrientation, DockReason, EventFlags, EventMask,
    GroupOrdering, HostTime, KeyFocusId, KeyFocusOptions, OrderMode, Pid, PixelScale, PortHandle,
    ProcessSerialNumber, SpaceId, SpaceMask, SpaceType, Stride, StructuralRegionId,
    StructuralRegionType, SurfaceId, SymbolicHotKey, TransformPlacement, UpdateSeed,
    VirtualKeycode, WindowId, WindowLevel, WindowRole, WindowTags,
};
use zerocopy::FromBytes;
use zerocopy::little_endian::{F64, U32, U64};

use crate::formats::region::Region;
use crate::message::{Descriptor, Disposition, Message, MessageBuilder, MigError, NdrRecord};
use crate::wire;

/// The longest name, with its NUL, that a stub takes in a property, region, cursor or application request: each compares
/// the string's count with `0x80` (`cmp edx, 0x80; ja` in `__XSetWindowProperty`).
pub const MAX_NAME: usize = 0x80;

/// One word of a request or reply, as the type it carries.
pub trait Field: Copy {
    /// Read the word.
    fn from_word(word: u32) -> Self;
    /// The word.
    fn word(self) -> u32;
}

/// A request field of one or more words, as the type it carries: every [`Field`] is one word, and a process serial number,
/// an event's time, a structural region id, a Space id or a window's tags are two, and a display's UUID is four.
pub trait Words: Sized {
    /// How many words the field takes.
    const WORDS: usize;
    /// Read the field's words from `body`.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the body ends before the field does.
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError>;
    /// Append the field's words to `message`.
    #[must_use]
    fn write(self, message: MessageBuilder) -> MessageBuilder;
}

impl<T: Field> Words for T {
    const WORDS: usize = 1;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.fixed::<U32>().map(|word| Self::from_word(word.get()))
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.fixed(&U32::new(self.word()))
    }
}

/// Values of one word each.
impl<T: Field, const N: usize> Words for [T; N] {
    const WORDS: usize = N;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        let words: [U32; N] = body.fixed()?;
        Ok(words.map(|word| T::from_word(word.get())))
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.fixed(&self.map(|value| U32::new(value.word())))
    }
}

/// A point: x, then y.
impl Words for DesktopPoint {
    const WORDS: usize = 2;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value::<[i32; 2]>().map(Self::from)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.to_array())
    }
}

/// A rectangle: x, y, the width and the height.
impl<T: Field, U> Words for Rect<T, U> {
    const WORDS: usize = 4;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        let [x, y, width, height] = body.value()?;
        Ok(Self::new(
            euclid::point2(x, y),
            euclid::size2(width, height),
        ))
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        let Self { origin, size } = self;
        message.value([origin.x, origin.y, size.width, size.height])
    }
}

/// A transform: its six numbers in the order of a `CGAffineTransform`.
impl<Src, Dst> Words for Transform2D<f32, Src, Dst> {
    const WORDS: usize = 6;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value().map(Self::from_array)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.to_array())
    }
}

/// A process serial number: the high word, then the low.
impl Words for ProcessSerialNumber {
    const WORDS: usize = 2;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        Ok(Self {
            high: body.value()?,
            low: body.value()?,
        })
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.high).value(self.low)
    }
}

/// A 64-bit value: its low word, then its high.
impl Words for u64 {
    const WORDS: usize = 2;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.fixed::<U64>().map(U64::get)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.fixed(&U64::new(self))
    }
}

/// An event's time: its nanoseconds as a `u64`.
impl Words for HostTime {
    const WORDS: usize = u64::WORDS;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value().map(Self::from_nanos)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.as_nanos())
    }
}

wire!(newtype u64: StructuralRegionId, SpaceId);

impl Words for WindowRole {
    const WORDS: usize = u64::WORDS;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value::<u64>().map(Self::from)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(u64::from(self))
    }
}

/// A Space's type, as an `i32`. Any other number than those of the types is refused.
impl Words for SpaceType {
    const WORDS: usize = 1;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        Self::try_from(body.value::<i32>()?).map_err(|_| MigError::BadArguments)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(i32::from(self))
    }
}

/// A display's UUID: its 16 bytes, in the order it is written.
impl Words for DisplayUuid {
    const WORDS: usize = 4;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.fixed().map(Self::from_bytes)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.fixed(&self.into_bytes())
    }
}

/// The low 64 tag bits, which are all a message has room for, as a `u64`.
impl Words for WindowTags {
    const WORDS: usize = u64::WORDS;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value().map(Self::from_low_u64)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.low_u64())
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
/// An `f32` on the wire.
impl Field for PixelScale {
    fn from_word(word: u32) -> Self {
        Self::new(f64::from(f32::from_word(word)))
    }
    fn word(self) -> u32 {
        (self.get() as f32).word()
    }
}
/// A flag is its low byte: the other three are not initialized.
impl Field for bool {
    fn from_word(word: u32) -> Self {
        word & 0xff != 0
    }
    fn word(self) -> u32 {
        u32::from(self)
    }
}
/// A Mac virtual key code is the low half of its word, which is all the stubs read.
impl Field for VirtualKeycode {
    fn from_word(word: u32) -> Self {
        Self(word as u16)
    }
    fn word(self) -> u32 {
        self.0.into()
    }
}
impl Field for OrderMode {
    fn from_word(word: u32) -> Self {
        i32::from_word(word).into()
    }
    fn word(self) -> u32 {
        i32::from(self).word()
    }
}
impl Field for GroupOrdering {
    fn from_word(word: u32) -> Self {
        i32::from_word(word).into()
    }
    fn word(self) -> u32 {
        i32::from(self).word()
    }
}
impl Field for DockOrientation {
    fn from_word(word: u32) -> Self {
        i32::from_word(word).into()
    }
    fn word(self) -> u32 {
        i32::from(self).word()
    }
}
wire!(newtype Field:
    AppearanceTheme,
    Pid,
    ConnectionId,
    DisplayId,
    DisplayChangedSeed,
    DockReason,
    KeyFocusId,
    UpdateSeed,
    ColorSpaceId,
    ContextId,
    SurfaceId,
    SymbolicHotKey,
    Stride,
    TransformPlacement,
    WindowId,
);
wire!(bitflags Field: EventFlags, EventMask, KeyFocusOptions, SpaceMask);
impl Field for StructuralRegionType {
    fn from_word(word: u32) -> Self {
        Self::from(word)
    }
    fn word(self) -> u32 {
        self.into()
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

/// Reads the fields of a message body in order, from after the NDR record.
#[derive(Clone, Debug)]
pub struct BodyReader<'a> {
    rest: &'a [u8],
    /// The out-of-line regions no field has taken yet: `None` for one that is not inside the message's blob.
    regions: std::vec::IntoIter<Option<&'a [u8]>>,
    /// Whether a region's size was not its count.
    mismatched: bool,
}

impl<'a> BodyReader<'a> {
    /// A reader at the first field of `message`, which has no descriptors. The NDR record before the field is skipped:
    /// nothing reads its contents.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the message has descriptors or no room for an NDR record.
    pub fn new(message: &Message<'a>) -> Result<Self, MigError> {
        Self::with_regions(message, 0)
    }

    /// A reader at the first field of `message`, whose descriptors are `count` out-of-line regions for
    /// [`region`](Self::region) to take.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the message has another number of descriptors or no room for an NDR record, and
    /// [`MigError::TypeError`] if a descriptor is not out-of-line memory.
    pub fn with_regions(message: &Message<'a>, count: usize) -> Result<Self, MigError> {
        Self::with_descriptors(message, count, |descriptor| {
            matches!(descriptor, Descriptor::Ool { .. })
        })
    }

    /// The ports of `message`, whose descriptors are `N` send rights, and a reader at its first field.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the message has another number of descriptors or no room for an NDR record, and
    /// [`MigError::TypeError`] if a descriptor is not a port sent with `MOVE_SEND`.
    pub fn with_ports<const N: usize>(
        message: &Message<'a>,
    ) -> Result<([PortHandle; N], Self), MigError> {
        let body = Self::with_descriptors(message, N, |descriptor| {
            matches!(
                descriptor,
                Descriptor::Port {
                    disposition: Disposition::MoveSend,
                    ..
                }
            )
        })?;
        // Every descriptor is a port, so none is null here that was not sent as null.
        let ports = std::array::from_fn(|index| message.port(index).unwrap_or(PortHandle::NULL));
        Ok((ports, body))
    }

    /// A reader at the first field of a message with `count` descriptors that are all `wanted`.
    fn with_descriptors(
        message: &Message<'a>,
        count: usize,
        wanted: impl Fn(&Descriptor) -> bool,
    ) -> Result<Self, MigError> {
        if message.descriptors.len() != count {
            return Err(MigError::BadArguments);
        }
        if !message.descriptors.iter().all(wanted) {
            return Err(MigError::TypeError);
        }
        let regions: Vec<_> = (0..count).map(|index| message.region(index)).collect();
        let mut body = Self {
            rest: message.body,
            regions: regions.into_iter(),
            mismatched: false,
        };
        body.fixed::<NdrRecord>()?;
        Ok(body)
    }

    /// The next field, as a type with a fixed layout.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the body ends before the field does.
    pub fn fixed<T: FromBytes>(&mut self) -> Result<T, MigError> {
        let (value, rest) = T::read_from_prefix(self.rest).map_err(|_| MigError::BadArguments)?;
        self.rest = rest;
        Ok(value)
    }

    /// The next field, as the type its words carry.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the body ends before the field does.
    pub fn value<T: Words>(&mut self) -> Result<T, MigError> {
        T::read(self)
    }

    /// A list: a count of at most `max`, then that many values.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the count is larger than `max` or the body ends before the list does.
    pub fn list<T: Words>(&mut self, max: usize) -> Result<Vec<T>, MigError> {
        let count = self.count(max)?;
        if count > self.rest.len() / (T::WORDS * size_of::<U32>()) {
            return Err(MigError::BadArguments);
        }
        (0..count).map(|_| self.value()).collect()
    }

    /// Inline bytes: a count of at most `max`, then that many bytes and their padding to four.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the count is larger than `max` or the body ends before the padding does.
    pub fn bytes(&mut self, max: usize) -> Result<&'a [u8], MigError> {
        let count = self.count(max)?;
        self.padded(count).map(|padded| &padded[..count])
    }

    /// An inline string: an offset word, which no stub reads, then a count of at most `max` and that many bytes, padded to
    /// four. The count includes the NUL. The string ends at the first NUL, which may be in the padding.
    ///
    /// The stubs look for the NUL up to the end of the message or of the longest string, so they also take one from the
    /// fields that follow. This is stricter on purpose: only a malformed message can tell.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the count is larger than `max`, the body ends before the padding does, or the
    /// padded bytes have no NUL.
    pub fn string(&mut self, max: usize) -> Result<InlineString<'a>, MigError> {
        let _offset: u32 = self.value()?;
        let count = self.count(max)?;
        let padded = self.padded(count)?;
        let end = padded
            .iter()
            .position(|&byte| byte == 0)
            .ok_or(MigError::BadArguments)?;
        Ok(InlineString(&padded[..end]))
    }

    /// The next out-of-line region, whose size the next field counts in units of `unit` bytes. A size that is not a multiple
    /// of `unit` is rounded down, as the stub of `CopySpacesForWindows` does.
    ///
    /// A region of another size reads as no bytes and is refused by [`finish`](Self::finish), because the stubs compare the
    /// message's size first. So call `finish` before refusing a region for what it holds.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the body ends before the count does.
    pub fn region(&mut self, unit: usize) -> Result<&'a [u8], MigError> {
        let count = self.value::<u32>()? as usize;
        let bytes = self
            .regions
            .next()
            .flatten()
            .filter(|bytes| bytes.len() / unit == count);
        self.mismatched |= bytes.is_none();
        Ok(bytes.unwrap_or_default())
    }

    /// End the body: a stub refuses a request that is longer than its fields, and one with a region that is not as long as
    /// its count.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if any bytes are left, and then [`MigError::TypeError`] if the size of a
    /// [`region`](Self::region) was not its count.
    pub fn finish(self) -> Result<(), MigError> {
        if !self.rest.is_empty() {
            Err(MigError::BadArguments)
        } else if self.mismatched {
            Err(MigError::TypeError)
        } else {
            Ok(())
        }
    }

    /// A count that is at most `max`.
    fn count(&mut self, max: usize) -> Result<usize, MigError> {
        let count = self.value::<u32>()? as usize;
        if count > max {
            return Err(MigError::BadArguments);
        }
        Ok(count)
    }

    /// The next `count` bytes with their padding to four.
    fn padded(&mut self, count: usize) -> Result<&'a [u8], MigError> {
        // `None` for a count so large that padding it overflows.
        let (padded, rest) = count
            .checked_next_multiple_of(size_of::<U32>())
            .and_then(|len| self.rest.split_at_checked(len))
            .ok_or(MigError::BadArguments)?;
        self.rest = rest;
        Ok(padded)
    }
}

/// An inline string as [`BodyReader::string`] reads it: the bytes up to the first NUL. The caller picks how they become text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InlineString<'a>(&'a [u8]);

impl InlineString<'_> {
    /// The text, for a name the server looks things up by.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the bytes are not UTF-8.
    pub fn to_utf8(self) -> Result<String, MigError> {
        str::from_utf8(self.0)
            .map(str::to_owned)
            .map_err(|_| MigError::BadArguments)
    }

    /// The text with U+FFFD for what is not UTF-8, for a name that is only shown or logged and must not refuse the request.
    #[must_use]
    pub fn to_lossy(self) -> String {
        String::from_utf8_lossy(self.0).into_owned()
    }
}

/// The fields of a body, each as [`BodyReader`] reads it.
impl MessageBuilder {
    /// Append the NDR record, which comes before the first field.
    #[must_use]
    pub fn ndr(self) -> Self {
        self.fixed(&NdrRecord::LITTLE_ENDIAN)
    }

    /// Append a field as its words.
    #[must_use]
    pub fn value(self, value: impl Words) -> Self {
        value.write(self)
    }

    /// Append a list: the count, then the values.
    #[must_use]
    pub fn list<T: Words + Copy>(self, values: &[T]) -> Self {
        values
            .iter()
            .fold(self.value(values.len() as u32), |message, &value| {
                message.value(value)
            })
    }

    /// Append inline bytes: the count, then the bytes, padded to four.
    #[must_use]
    pub fn bytes(self, bytes: &[u8]) -> Self {
        let padding = bytes.len().next_multiple_of(size_of::<U32>()) - bytes.len();
        self.value(bytes.len() as u32)
            .body(bytes)
            .body(&[0; size_of::<U32>()][..padding])
    }

    /// Append an inline string: an offset word of 0, then the text and its NUL as counted bytes.
    #[must_use]
    pub fn string(self, text: &str) -> Self {
        self.value(0u32).bytes(&[text.as_bytes(), &[0]].concat())
    }

    /// Append an out-of-line region: a descriptor with the bytes, and a count of units of `unit` bytes in the body.
    #[must_use]
    pub fn counted_region(self, bytes: &[u8], unit: usize) -> Self {
        self.region(bytes).value((bytes.len() / unit) as u32)
    }
}

/// A rectangle as four doubles: x, y, the width and the height.
#[must_use]
pub fn double_rect(rect: DesktopRect) -> [F64; 4] {
    [
        rect.origin.x.into(),
        rect.origin.y.into(),
        rect.size.width.into(),
        rect.size.height.into(),
    ]
    .map(F64::new)
}

/// How one field of a request is laid out, for the `request!` macro: what the field is on the wire, where `T` is what it is
/// in the type. A codec is only named, so it has no values.
pub trait Codec<T> {
    /// How many out-of-line regions, and so descriptors, the field has.
    const REGIONS: usize = 0;
    /// Read the field from `body`.
    ///
    /// An out-of-line region of another size than its count reads as no bytes, which must not be an error here: it is
    /// refused at the end of the body ([`BodyReader::region`]).
    ///
    /// # Errors
    ///
    /// Returns the error the stub would reply.
    fn read(body: &mut BodyReader<'_>) -> Result<T, MigError>;
    /// Append the field to `message`.
    #[must_use]
    fn write(value: &T, message: MessageBuilder) -> MessageBuilder;
}

/// [`Codec`] of a fixed number of words, which is a field's if it names no other.
pub enum Plain {}

impl<T: Words + Copy> Codec<T> for Plain {
    fn read(body: &mut BodyReader<'_>) -> Result<T, MigError> {
        body.value()
    }
    fn write(value: &T, message: MessageBuilder) -> MessageBuilder {
        message.value(*value)
    }
}

/// [`Codec`] of an inline string of at most `MAX` bytes with its NUL, which must be UTF-8 ([`InlineString::to_utf8`]).
pub enum Text<const MAX: usize> {}

/// [`Codec`] of a name that the server looks things up by.
pub type Name = Text<MAX_NAME>;

impl<const MAX: usize> Codec<String> for Text<MAX> {
    fn read(body: &mut BodyReader<'_>) -> Result<String, MigError> {
        body.string(MAX)?.to_utf8()
    }
    fn write(value: &String, message: MessageBuilder) -> MessageBuilder {
        message.string(value)
    }
}

/// [`Codec`] of an inline string of at most `MAX` bytes with its NUL, whatever its bytes are ([`InlineString::to_lossy`]).
pub enum LossyText<const MAX: usize> {}

impl<const MAX: usize> Codec<String> for LossyText<MAX> {
    fn read(body: &mut BodyReader<'_>) -> Result<String, MigError> {
        Ok(body.string(MAX)?.to_lossy())
    }
    fn write(value: &String, message: MessageBuilder) -> MessageBuilder {
        message.string(value)
    }
}

/// [`Codec`] of a list of at most `MAX` values.
pub enum List<const MAX: usize> {}

impl<T: Words + Copy, const MAX: usize> Codec<Vec<T>> for List<MAX> {
    fn read(body: &mut BodyReader<'_>) -> Result<Vec<T>, MigError> {
        body.list(MAX)
    }
    fn write(value: &Vec<T>, message: MessageBuilder) -> MessageBuilder {
        message.list(value)
    }
}

/// [`Codec`] of at most `MAX` bytes in the body, as they are.
pub enum InlineBytes<const MAX: usize> {}

impl<const MAX: usize> Codec<Vec<u8>> for InlineBytes<MAX> {
    fn read(body: &mut BodyReader<'_>) -> Result<Vec<u8>, MigError> {
        body.bytes(MAX).map(<[u8]>::to_vec)
    }
    fn write(value: &Vec<u8>, message: MessageBuilder) -> MessageBuilder {
        message.bytes(value)
    }
}

/// [`Codec`] of a region of at most `MAX` bytes in the body.
pub enum InlineRegion<const MAX: usize> {}

impl<U, const MAX: usize> Codec<Region<U>> for InlineRegion<MAX> {
    fn read(body: &mut BodyReader<'_>) -> Result<Region<U>, MigError> {
        Region::decode(body.bytes(MAX)?).map_err(|_| MigError::BadArguments)
    }
    fn write(value: &Region<U>, message: MessageBuilder) -> MessageBuilder {
        message.bytes(&value.encode())
    }
}

/// [`Codec`] of out-of-line bytes, whose count is in the body where the field is.
pub enum OutOfLine {}

/// The bytes as they are: `Vec<u8>` itself, and each type that holds any bytes it is given.
impl<T: From<Vec<u8>> + AsRef<[u8]>> Codec<T> for OutOfLine {
    const REGIONS: usize = 1;
    fn read(body: &mut BodyReader<'_>) -> Result<T, MigError> {
        body.region(1).map(|bytes| T::from(bytes.to_vec()))
    }
    fn write(value: &T, message: MessageBuilder) -> MessageBuilder {
        message.counted_region(value.as_ref(), 1)
    }
}

impl<U> Codec<Region<U>> for OutOfLine {
    const REGIONS: usize = 1;
    fn read(body: &mut BodyReader<'_>) -> Result<Region<U>, MigError> {
        Region::decode(body.region(1)?).map_err(|_| MigError::BadArguments)
    }
    fn write(value: &Region<U>, message: MessageBuilder) -> MessageBuilder {
        message.counted_region(&value.encode(), 1)
    }
}

/// [`Codec`] of out-of-line values of one word each, or of Space ids, whose number is in the body where the field is.
pub enum OutOfLineList {}

impl<T: Field> Codec<Vec<T>> for OutOfLineList {
    const REGIONS: usize = 1;
    fn read(body: &mut BodyReader<'_>) -> Result<Vec<T>, MigError> {
        // What is left of a size that is not a multiple of four is not read.
        let (words, _) = body.region(size_of::<U32>())?.as_chunks();
        Ok(words
            .iter()
            .map(|&word| T::from_word(u32::from_le_bytes(word)))
            .collect())
    }
    fn write(value: &Vec<T>, message: MessageBuilder) -> MessageBuilder {
        let bytes: Vec<u8> = value
            .iter()
            .flat_map(|value| value.word().to_le_bytes())
            .collect();
        message.counted_region(&bytes, size_of::<U32>())
    }
}

/// Space ids, of two words each.
impl Codec<Vec<SpaceId>> for OutOfLineList {
    const REGIONS: usize = 1;
    fn read(body: &mut BodyReader<'_>) -> Result<Vec<SpaceId>, MigError> {
        // What is left of a size that is not a multiple of eight is not read.
        let (ids, _) = body.region(size_of::<U64>())?.as_chunks();
        Ok(ids
            .iter()
            .map(|&id| SpaceId(u64::from_le_bytes(id)))
            .collect())
    }
    fn write(value: &Vec<SpaceId>, message: MessageBuilder) -> MessageBuilder {
        let bytes: Vec<u8> = value.iter().flat_map(|id| id.0.to_le_bytes()).collect();
        message.counted_region(&bytes, size_of::<U64>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: sugarplum_models::MessageId = sugarplum_models::MessageId(1);

    /// What `read` makes of a body of `fields` after the NDR record.
    fn read<T>(
        fields: &[u8],
        read: impl FnOnce(&mut BodyReader<'_>) -> Result<T, MigError>,
    ) -> Result<T, MigError> {
        let body = [&[0; 8], fields].concat();
        let mut reader = BodyReader::new(&message(&body))?;
        let value = read(&mut reader)?;
        reader.finish()?;
        Ok(value)
    }

    /// A message with this body, which need not be padded as a built one is.
    fn message(body: &[u8]) -> Message<'_> {
        Message {
            header: crate::message::Header {
                bits: crate::message::Bits::empty(),
                size: 0,
                id: ID,
            },
            descriptors: Vec::new(),
            body,
            blob: &[],
        }
    }

    /// The fields that `write` appends, without the NDR record.
    fn written(write: impl FnOnce(MessageBuilder) -> MessageBuilder) -> Vec<u8> {
        let payload = write(MessageBuilder::request(ID).ndr()).build();
        let body = Message::parse(&payload).unwrap().body;
        assert_eq!(body[..8], [0, 0, 0, 0, 1, 0, 0, 0]);
        body[8..].to_vec()
    }

    /// An inline string field with this offset word, count and bytes.
    fn string(offset: u32, count: u32, bytes: &[u8]) -> Vec<u8> {
        [&offset.to_le_bytes(), &count.to_le_bytes(), bytes].concat()
    }

    #[test]
    fn strings_and_bytes_are_padded_to_four() {
        // The padded length of a text of 0 to 5 bytes, whose NUL is counted.
        for (text, padded) in [
            ("", 4),
            ("a", 4),
            ("ab", 4),
            ("abc", 4),
            ("abcd", 8),
            ("abcde", 8),
        ] {
            let mut want = string(0, text.len() as u32 + 1, text.as_bytes());
            want.resize(8 + padded, 0);
            let fields = written(|message| message.string(text));
            assert_eq!(fields, want, "{text:?}");
            let back = read(&fields, |body| body.string(MAX_NAME)?.to_utf8());
            assert_eq!(back.as_deref(), Ok(text));
        }
        // Bytes of 0 to 5, and a field after them that starts where the padding ends.
        for (len, padded) in [(0, 0), (1, 4), (2, 4), (3, 4), (4, 4), (5, 8)] {
            let bytes = vec![0xee; len];
            let mut want = (len as u32).to_le_bytes().to_vec();
            want.extend(&bytes);
            want.resize(4 + padded, 0);
            want.extend(7u32.to_le_bytes());
            let fields = written(|message| message.bytes(&bytes).value(7u32));
            assert_eq!(fields, want, "{len} bytes");
            let back = read(&fields, |body| Ok((body.bytes(5)?.to_vec(), body.value()?)));
            assert_eq!(back, Ok((bytes, 7u32)));
        }
    }

    #[test]
    fn values_and_lists_have_their_words_in_the_order_of_the_wire() {
        let psn = ProcessSerialNumber { high: 1, low: 2 };
        let time = HostTime::from_nanos(0x4_0000_0003);
        let fields = written(|message| message.value(psn).value(time).list(&[psn, psn]));
        assert_eq!(
            <[U32]>::ref_from_bytes(&fields).unwrap(),
            [1, 2, 3, 4, 2, 1, 2, 1, 2]
        );
        let back = read(&fields, |body| {
            Ok((body.value()?, body.value()?, body.list(2)?))
        });
        assert_eq!(back, Ok((psn, time, vec![psn, psn])));
        // A flag is its low byte: the other three are not initialized.
        assert_eq!(read(&[0, 0xaa, 0xaa, 0xaa], |body| body.value()), Ok(false));
        assert_eq!(read(&[1, 0xaa, 0xaa, 0xaa], |body| body.value()), Ok(true));
    }

    #[test]
    fn a_wrapped_number_and_a_flag_set_are_carried_as_they_are() {
        let pid = Pid(0xffff_fffe);
        let mask = EventMask::from_bits_retain(0x8000_0001);
        let space = SpaceId(0x4_0000_0003);
        let fields = written(|message| message.value(pid).value(mask).value(space));
        assert_eq!(
            <[U32]>::ref_from_bytes(&fields).unwrap(),
            [0xffff_fffe, 0x8000_0001, 3, 4]
        );
        let back = read(&fields, |body| {
            Ok((body.value()?, body.value()?, body.value()?))
        });
        assert_eq!(back, Ok((pid, mask, space)));
    }

    #[test]
    fn a_count_above_the_limit_or_the_bytes_present_is_refused() {
        let bad = MigError::BadArguments;
        for count in [3, 0x4000_0000, 0x8000_0000, u32::MAX] {
            // Two words follow, whatever the count says, and the limit is no help.
            let fields = [count, 1, 2].map(U32::new);
            let fields = zerocopy::IntoBytes::as_bytes(&fields);
            for max in [2, usize::MAX] {
                let list = read(fields, |body| body.list::<u32>(max));
                assert_eq!(list, Err(bad), "a list of {count:#x}");
                let pairs = read(fields, |body| body.list::<u64>(max));
                assert_eq!(pairs, Err(bad), "a list of {count:#x} pairs");
            }
            let long = string(0, count.saturating_add(6), b"abcd\0\0\0\0");
            for max in [MAX_NAME, usize::MAX] {
                assert!(read(&long, |body| body.string(max).map(|_| ())).is_err());
                assert!(read(&long[4..], |body| body.bytes(max).map(|_| ())).is_err());
            }
        }
        // A count at the limit is taken and one above it is not, though its bytes are there.
        let eight = string(0, 8, b"abcdefg\0");
        assert!(read(&eight, |body| body.string(8).map(|_| ())).is_ok());
        assert!(read(&eight[4..], |body| body.bytes(8).map(|_| ())).is_ok());
        assert_eq!(read(&eight, |body| body.string(7).map(|_| ())), Err(bad));
        assert_eq!(
            read(&eight[4..], |body| body.bytes(7).map(|_| ())),
            Err(bad)
        );
        let two = written(|message| message.list(&[1u32, 2]));
        assert_eq!(read(&two, |body| body.list(2)), Ok(vec![1u32, 2]));
        assert_eq!(read(&two, |body| body.list::<u32>(1)), Err(bad));
    }

    #[test]
    fn a_body_that_ends_early_or_late_is_refused() {
        let all = |body: &mut BodyReader<'_>| {
            Ok((
                body.value::<u32>()?,
                body.fixed::<[U32; 2]>()?.map(U32::get),
                body.list::<u32>(4)?,
                body.string(MAX_NAME)?.to_utf8()?,
                body.bytes(8)?.to_vec(),
            ))
        };
        let fields = written(|message| {
            message
                .value(1u32)
                .fixed(&[2, 3].map(U32::new))
                .list(&[4u32, 5])
                .string("name")
                .bytes(b"bytes")
        });
        let whole = (1, [2, 3], vec![4, 5], "name".to_owned(), b"bytes".to_vec());
        assert_eq!(read(&fields, all), Ok(whole));
        // Cut anywhere, inside a field, between two or in the last one's padding.
        for len in 0..fields.len() {
            let cut = read(&fields[..len], all);
            assert_eq!(cut, Err(MigError::BadArguments), "{len} bytes");
        }
        for extra in 1..=4 {
            let long = [&fields[..], &vec![0; extra]].concat();
            assert_eq!(read(&long, all), Err(MigError::BadArguments));
        }
        // No room for the NDR record.
        for len in 0..8 {
            assert!(BodyReader::new(&message(&[0; 8][..len])).is_err());
        }
    }

    #[test]
    fn a_string_ends_at_its_first_nul() {
        let text = |fields: &[u8]| read(fields, |body| body.string(MAX_NAME)?.to_utf8());
        // The offset word is not read.
        assert_eq!(text(&string(9, 3, b"ab\0\0")).as_deref(), Ok("ab"));
        // The NUL is only in the padding.
        assert_eq!(text(&string(0, 3, b"abc\0")).as_deref(), Ok("abc"));
        // There is one in the middle.
        assert_eq!(text(&string(0, 6, b"ab\0cd\0\0\0")).as_deref(), Ok("ab"));
        // There is none, or no bytes to have one.
        for none in [string(0, 4, b"abcd"), string(0, 0, b"")] {
            assert_eq!(text(&none), Err(MigError::BadArguments));
        }
    }

    #[test]
    fn a_string_that_is_not_utf_8_is_refused_or_replaced_as_the_caller_picks() {
        let fields = string(0, 3, b"a\xff\0\0");
        let strict = read(&fields, |body| body.string(MAX_NAME)?.to_utf8());
        assert_eq!(strict, Err(MigError::BadArguments));
        let lossy = read(&fields, |body| Ok(body.string(MAX_NAME)?.to_lossy()));
        assert_eq!(lossy.as_deref(), Ok("a\u{fffd}"));
        // What follows the NUL is not part of the string, so it need not be UTF-8.
        let after = string(0, 4, b"a\0\xff\xff");
        let strict = read(&after, |body| body.string(MAX_NAME)?.to_utf8());
        assert_eq!(strict.as_deref(), Ok("a"));
    }
}
