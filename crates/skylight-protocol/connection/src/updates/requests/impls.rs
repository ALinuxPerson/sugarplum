//! The requests about holding back updates that are decoded by hand.

use sugarplum_models::MessageId;
use sugarplum_skylight_protocol_base::body::BodyReader;
use sugarplum_skylight_protocol_base::message::{Disposition, Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::ReenableUpdateForConnectionSync;

impl RequestMessage for ReenableUpdateForConnectionSync {
    const ID: MessageId = MessageId(29238);
    type Reply = ();

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let ([coalescing_port, semaphore], mut body) = BodyReader::with_ports(message)?;
        let seed = body.value()?;
        body.finish()?;
        Ok(Self {
            coalescing_port,
            semaphore,
            seed,
        })
    }

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::request(Self::ID)
            .port(self.coalescing_port, Disposition::MoveSend)
            .port(self.semaphore, Disposition::MoveSend)
            .ndr()
            .value(self.seed)
            .build()
    }
}
