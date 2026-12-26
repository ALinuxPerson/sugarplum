//! How the hand-written replies about applications are encoded.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::EventAppUnresponsiveStatusReply;
use crate::EventAppUnresponsiveStatus;

impl ReplyMessage for EventAppUnresponsiveStatusReply {
    type Request = EventAppUnresponsiveStatus;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(EventAppUnresponsiveStatus::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(self.unresponsive_for.as_secs_f32())
            .value(self.flags)
            .build()
    }
}
