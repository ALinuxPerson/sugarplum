//! Replies and their bodies.

mod raw;

use sugarplum_models::{ConnectionId, DisplayConfig, Seq};

use crate::{Decode, Encode, Frame, Header};

/// The body of a successful reply. The request decides which one to read.
pub trait ReplyBody: Encode + Decode {}

/// The body of the reply to [`ClientMessage::Present`](crate::ClientMessage::Present).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connected {
    /// The socket's ID.
    pub connection: ConnectionId,
    /// The session's display mode.
    pub display: DisplayConfig,
}

impl ReplyBody for Connected {}

/// The answer to a request, read as the [`ReplyBody`] that request calls for.
#[derive(Clone, Copy, Debug)]
pub struct Reply(pub(crate) Frame);

impl Reply {
    /// A successful reply.
    pub fn new(seq: Seq, body: &impl ReplyBody) -> Self {
        let mut reply = Self::empty(seq);
        body.encode_into(&mut reply.0);
        reply
    }

    /// A successful reply with no body.
    pub fn empty(seq: Seq) -> Self {
        Self(Frame::new(Header {
            seq,
            ..Header::default()
        }))
    }

    /// A reply to a request that failed.
    pub fn failed(seq: Seq) -> Self {
        let mut reply = Self::empty(seq);
        reply.0.arg0.set(sugarplum_models::CgError::Failure.code());
        reply
    }

    /// The request this answers.
    #[inline]
    pub const fn seq(&self) -> Seq {
        Seq(self.0.seq.get())
    }

    /// The body, or `None` if the request failed.
    pub fn body<R: ReplyBody>(&self) -> Option<R> {
        (self.0.arg0.get() == 0)
            .then(|| R::decode(&self.0).ok())
            .flatten()
    }
}
