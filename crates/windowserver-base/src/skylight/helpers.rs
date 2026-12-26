//! What the handlers of several groups use: what an answer is, how it is built, and how one is logged that no
//! [`Handler`](crate::skylight::handler::Handler) gives.

use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::replies::{WordsReply, WordsRoutine};
use sugarplum_skylight_protocol::request::Call;
use sugarplum_skylight_protocol::routine::ReplyMessage;

use crate::skylight::handler::Outcome;
use crate::skylight::{connection, window};

/// A handler's answer: a reply payload, nothing for a routine that has no reply, or the error the error reply
/// carries.
pub(super) type Answer = Result<Option<Vec<u8>>, MigError>;

impl Outcome {
    /// The outcome of a call that is not logged by [`run`](crate::skylight::handler::run), which its handler states.
    pub(super) const fn of(call: &Call) -> Option<Self> {
        match call {
            Call::Window(call) => Some(window::helpers::outcome(call)),
            Call::Connection(call) => Some(connection::helpers::outcome(call)),
            _ => None,
        }
    }
}

/// The answer that carries a reply.
pub(super) const fn reply(bytes: Vec<u8>) -> Answer {
    Ok(Some(bytes))
}

/// The answer of a routine whose reply is a success status and `N` words.
pub(super) fn words<R: WordsRoutine, const N: usize>(words: [u32; N]) -> Answer {
    reply(ReplyMessage::encode(&WordsReply::<R, N>::new(words)))
}
