//! The replies that routines of several groups have in common: a status alone, or with some words, a boolean or an
//! out-of-line array.

use std::marker::PhantomData;

use sugarplum_models::ReturnCode;
use zerocopy::little_endian::U32;

use crate::message::{MessageBuilder, status_reply};
use crate::routine::{Reply, ReplyMessage, RequestMessage};

/// The reply of the routines that return only their status: success.
///
/// - **Layout:** 36 bytes: the status.
impl<R: RequestMessage> Reply<R> for () {
    fn payload(&self) -> Option<Vec<u8>> {
        Some(status_reply(R::ID, ReturnCode::SUCCESS))
    }
}

/// The reply of the routines that return a boolean, such as `WindowIsOrderedIn` and `GetWindowHasAlpha`.
///
/// - **Layout:** 40 bytes: a status of 0 and a one-byte boolean. The three bytes after it are 0.
impl<R: RequestMessage> Reply<R> for bool {
    fn payload(&self) -> Option<Vec<u8>> {
        let reply = MessageBuilder::reply_to(R::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(*self)
            .build();
        Some(reply)
    }
}

/// For a routine that sends nothing back, not even a status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoReply;

impl<R> Reply<R> for NoReply {
    fn payload(&self) -> Option<Vec<u8>> {
        None
    }
}

/// The reply of the routines that return only their status.
///
/// - **Layout:** 36 bytes: the status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusReply<R>(pub ReturnCode, PhantomData<R>);

impl<R> StatusReply<R> {
    /// A reply with this status.
    #[must_use]
    pub const fn new(code: ReturnCode) -> Self {
        Self(code, PhantomData)
    }

    /// The reply for success.
    #[must_use]
    pub const fn success() -> Self {
        Self::new(ReturnCode::SUCCESS)
    }
}

impl<R: RequestMessage> ReplyMessage for StatusReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        status_reply(R::ID, self.0)
    }
}

/// The success reply of a routine that returns only its status.
#[must_use]
pub fn done<R: RequestMessage>() -> Vec<u8> {
    ReplyMessage::encode(&StatusReply::<R>::success())
}

/// A routine whose reply is a status and a fixed number of words: the number is stated once, here, and a [`WordsReply`]
/// of the wrong length for the routine does not compile.
pub trait WordsRoutine: RequestMessage {
    /// How many words follow the status in the reply.
    const REPLY_WORDS: usize;
}

/// The reply of the routines that return a status and `N` words, for the request `R`, where `N` is the routine's own
/// ([`WordsRoutine::REPLY_WORDS`]).
///
/// - **Layout:** 36 bytes and 4 for each word: a status and the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordsReply<R: WordsRoutine, const N: usize> {
    /// The words after the status.
    pub words: [u32; N],
    request: PhantomData<R>,
}

impl<R: WordsRoutine, const N: usize> WordsReply<R, N> {
    /// A reply with these words; `N` must be the routine's [`WordsRoutine::REPLY_WORDS`], which is checked when this compiles.
    #[must_use]
    pub const fn new(words: [u32; N]) -> Self {
        const { assert!(N == R::REPLY_WORDS) };
        Self {
            words,
            request: PhantomData,
        }
    }
}

impl<R: WordsRoutine, const N: usize> ReplyMessage for WordsReply<R, N> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(R::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .fixed(&self.words.map(U32::new))
            .build()
    }
}

/// The reply of the routines that return a boolean, such as `WindowIsOrderedIn`, `GetWindowHasAlpha` and
/// `PackagesEnableWindowOcclusionNotifications`.
///
/// - **Layout:** 40 bytes: a status and a one-byte boolean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoolReply<R> {
    /// The value.
    pub value: bool,
    request: PhantomData<R>,
}

impl<R> BoolReply<R> {
    /// A reply with this value.
    #[must_use]
    pub const fn new(value: bool) -> Self {
        Self {
            value,
            request: PhantomData,
        }
    }
}

impl<R: RequestMessage> ReplyMessage for BoolReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(R::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(self.value)
            .build()
    }
}

/// A boolean reply for the request `R`.
#[must_use]
pub fn bool_reply<R: RequestMessage>(value: bool) -> Vec<u8> {
    ReplyMessage::encode(&BoolReply::<R>::new(value))
}

/// A routine whose reply is an out-of-line array and a count ([`ArrayReply`]). Big Sur counts bytes in some of
/// these replies and elements in others, so each routine states its own unit.
pub trait ArrayRoutine: RequestMessage {
    /// What the array is: a [`Plist`](crate::formats::plist::Plist), a type over one, or `Vec<u8>` for any other format,
    /// encoded.
    type Array: AsRef<[u8]>;
    /// How many bytes of the array one unit of the reply's count stands for: 1 where the count is the byte length, the size
    /// of an element where it is the number of elements.
    const BYTES_PER_COUNT: usize;
}

/// The reply of the routines that return an out-of-line array.
///
/// - **Layout:** 56 bytes, complex: one out-of-line descriptor, the NDR record and the array's length in the routine's
///   own unit ([`ArrayRoutine::BYTES_PER_COUNT`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrayReply<R: ArrayRoutine> {
    /// The array, possibly empty.
    pub array: R::Array,
}

impl<R: ArrayRoutine> ArrayReply<R> {
    /// A reply with this array.
    #[must_use]
    pub const fn new(array: R::Array) -> Self {
        Self { array }
    }
}

impl<R: ArrayRoutine> ReplyMessage for ArrayReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        let bytes = self.array.as_ref();
        MessageBuilder::reply_to(R::ID)
            .region(bytes)
            .ndr()
            .value((bytes.len() / R::BYTES_PER_COUNT) as u32)
            .build()
    }
}

/// An array reply for the request `R`.
#[must_use]
pub fn array_reply<R: ArrayRoutine>(array: R::Array) -> Vec<u8> {
    ReplyMessage::encode(&ArrayReply::<R>::new(array))
}
