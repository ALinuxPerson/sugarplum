//! The connection-level request that is decoded by hand, and the check of a hot key's modifiers.

use sugarplum_models::{EventFlags, MessageId};

use super::{ReenableUpdateForConnectionSync, SetHotKey};
use crate::body::BodyReader;
use crate::connection::KeyEquivalent;
use crate::message::{Disposition, Message, MessageBuilder, MigError};
use crate::routine::RequestMessage;

impl RequestMessage for ReenableUpdateForConnectionSync {
    const ID: MessageId = MessageId(29238);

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

impl SetHotKey {
    /// Whether the modifiers are ones a hot key can have: any at all, or some of Shift, Control, Option, Command, the numeric
    /// pad and Fn (`and ecx, 0xbe0000` in `__XSetHotKey`).
    #[must_use]
    pub const fn has_valid_modifiers(&self) -> bool {
        const ALLOWED: EventFlags = EventFlags::SHIFT
            .union(EventFlags::CONTROL)
            .union(EventFlags::ALTERNATE)
            .union(EventFlags::COMMAND)
            .union(EventFlags::NUMERIC_PAD)
            .union(EventFlags::SECONDARY_FN);
        let modifiers = self.key.modifiers;
        modifiers.bits() == KeyEquivalent::ANY_MODIFIERS.bits() || ALLOWED.contains(modifiers)
    }
}
