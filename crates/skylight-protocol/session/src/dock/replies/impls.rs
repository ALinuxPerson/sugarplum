//! How the hand-written replies about the Dock are encoded.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::GetDockRectWithReasonReply;
use crate::GetDockRectWithReason;

impl ReplyMessage for GetDockRectWithReasonReply {
    type Request = GetDockRectWithReason;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetDockRectWithReason::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(self.rect)
            .value(self.reason)
            .value(self.orientation)
            .build()
    }
}
