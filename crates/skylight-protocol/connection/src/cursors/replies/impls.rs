//! How the hand-written replies about cursors are encoded.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol_base::message::MessageBuilder;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::GetCursorScaleReply;
use crate::GetCursorScale;

impl ReplyMessage for GetCursorScaleReply {
    type Request = GetCursorScale;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetCursorScale::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(self.scale)
            .build()
    }
}
