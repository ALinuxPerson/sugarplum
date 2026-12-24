//! The connection-level request that is decoded by hand, and the checks of a hot key's modifiers and of a pressure
//! configuration.

use sugarplum_models::{EventFlags, MessageId};

use super::{ReenableUpdateForConnectionSync, SetHotKey, TrackingRegionSetForceConfig};
use crate::body::BodyReader;
use crate::connection::KeyEquivalent;
use crate::message::{Disposition, Message, MessageBuilder, MigError};
use crate::plist::Value;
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

impl TrackingRegionSetForceConfig {
    /// Whether the server takes the configuration: nothing, or a dictionary with 1 for `Version` and, for `Behaviors`, an array
    /// of dictionaries that each have a number for `BehaviorID` (`_mthid_unserializeGestureConfiguration` in
    /// MultitouchSupport). That function also reads property lists that are not binary, which no client sends.
    #[must_use]
    pub fn has_valid_configuration(&self) -> bool {
        fn is_configuration(value: &Value) -> bool {
            let entry = |key| value.as_dictionary()?.get(key);
            let is_behavior = |behavior: &Value| {
                let id = behavior.as_dictionary().and_then(|it| it.get("BehaviorID"));
                matches!(id, Some(Value::Integer(_) | Value::Real(_)))
            };
            entry("Version").and_then(Value::as_signed_integer) == Some(1)
                && entry("Behaviors")
                    .and_then(Value::as_array)
                    .is_some_and(|behaviors| behaviors.iter().all(is_behavior))
        }
        self.configuration.is_empty()
            || self
                .configuration
                .read()
                .is_some_and(|value| is_configuration(&value))
    }
}
