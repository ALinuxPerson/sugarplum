//! Structural regions: the hit-test and tracking areas clients add to their windows, and the ids they reserve for them.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::body::{BodyReader, Words};
use sugarplum_skylight_protocol_base::message::{MessageBuilder, MigError};

pub use replies::*;
pub use requests::*;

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

#[cfg(test)]
mod tests;
