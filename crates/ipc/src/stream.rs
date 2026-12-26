//! Messages as bytes on a stream, and cutting the stream into messages again, without doing the I/O.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::mach::MAX_PAYLOAD_LEN;

/// Bytes in the length before a message.
const PREFIX_LEN: usize = size_of::<u32>();

/// The most bytes a message may have, without its length: the longest payload and what goes with it.
pub const MAX_MESSAGE_LEN: usize = MAX_PAYLOAD_LEN + 64;

/// Append a message to `out` as it goes on the stream.
///
/// # Panics
///
/// Panics if the message is of a type that has no such form, which the messages of this crate always have.
pub fn encode<M: Serialize>(message: &M, out: &mut Vec<u8>) {
    let start = out.len();
    let mut bytes = std::mem::take(out);
    bytes.extend([0; PREFIX_LEN]);
    *out = postcard::to_extend(message, bytes).expect("a message can always be encoded");
    let body = start + PREFIX_LEN;
    let length = u32::try_from(out.len() - body).expect("a message is shorter than 4 GiB");
    out[start..body].copy_from_slice(&length.to_le_bytes());
}

/// Why a stream cannot be read any further. The connection should be closed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// The length before a message is over [`MAX_MESSAGE_LEN`].
    #[error("a message of {0} bytes is too long")]
    TooLong(usize),
    /// The bytes are no message: they end too early, or have a variant or value there is none of.
    #[error("not a message: {0}")]
    Invalid(#[from] postcard::Error),
    /// The message ends before its bytes do.
    #[error("{0} bytes too many in a message")]
    Trailing(usize),
}

/// Buffers received bytes until they make whole messages.
#[derive(Debug, Default)]
pub struct MessageDecoder {
    buffer: Vec<u8>,
    consumed: usize,
}

impl MessageDecoder {
    /// Add bytes as they arrive.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.drain(..self.consumed);
        self.consumed = 0;
        self.buffer.extend_from_slice(bytes);
    }

    /// The next message, or `None` until more bytes arrive.
    ///
    /// # Errors
    ///
    /// Returns an error for bytes that are no message, and for a length that is too long as soon as it has arrived.
    pub fn next_message<M: DeserializeOwned>(&mut self) -> Result<Option<M>, DecodeError> {
        let Some((prefix, rest)) = self.buffer[self.consumed..].split_first_chunk::<PREFIX_LEN>()
        else {
            return Ok(None);
        };
        let length = u32::from_le_bytes(*prefix) as usize;
        if length > MAX_MESSAGE_LEN {
            return Err(DecodeError::TooLong(length));
        }
        let Some(bytes) = rest.get(..length) else {
            return Ok(None);
        };
        let (message, trailing) = postcard::take_from_bytes(bytes)?;
        if !trailing.is_empty() {
            return Err(DecodeError::Trailing(trailing.len()));
        }
        self.consumed += PREFIX_LEN + length;
        Ok(Some(message))
    }
}
