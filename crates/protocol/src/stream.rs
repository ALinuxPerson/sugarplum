//! Cutting a byte stream into frames and their payloads, without doing the I/O.

use crate::spaces::MAX_PAYLOAD_LEN;
use crate::{Decode, DecodeError, FRAME_LEN, Frame};

/// A message that may be followed by payload bytes on the stream.
pub trait Message: Decode {
    /// How many bytes follow the frame.
    fn payload_len(&self) -> usize {
        0
    }

    /// The longest payload this message may announce. A longer one cannot be trusted.
    fn max_payload_len(&self) -> usize {
        MAX_PAYLOAD_LEN
    }
}

/// One frame and its payload.
#[derive(Debug)]
pub struct Packet<M> {
    /// The frame as received.
    pub frame: Frame,
    /// What it says. A frame that is not a message has no payload.
    pub message: Result<M, DecodeError>,
    /// The bytes that followed it.
    pub payload: Vec<u8>,
}

/// The peer announced a payload longer than any message has, so the stream
/// cannot be trusted any further.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("payload of {0} bytes is too large")]
pub struct PayloadTooLarge(pub usize);

/// Buffers received bytes until they make whole packets.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buffer: Vec<u8>,
    consumed: usize,
}

impl FrameDecoder {
    /// Add bytes as they arrive.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.drain(..self.consumed);
        self.consumed = 0;
        self.buffer.extend_from_slice(bytes);
    }

    /// The next complete packet, or `None` until more bytes arrive.
    ///
    /// # Errors
    ///
    /// Returns [`PayloadTooLarge`] for an impossible payload length. The
    /// connection should be closed.
    pub fn next_packet<M: Message>(&mut self) -> Result<Option<Packet<M>>, PayloadTooLarge> {
        let Some((bytes, rest)) = self.buffer[self.consumed..].split_first_chunk::<FRAME_LEN>()
        else {
            return Ok(None);
        };
        let frame = Frame::from(*bytes);
        let message = M::decode(&frame);
        let length = message.as_ref().map_or(0, Message::payload_len);
        let limit = message
            .as_ref()
            .map_or(MAX_PAYLOAD_LEN, Message::max_payload_len);
        if length > limit {
            return Err(PayloadTooLarge(length));
        }
        let Some(payload) = rest.get(..length) else {
            return Ok(None);
        };
        let payload = payload.to_vec();
        self.consumed += FRAME_LEN + length;
        Ok(Some(Packet {
            frame,
            message,
            payload,
        }))
    }
}
