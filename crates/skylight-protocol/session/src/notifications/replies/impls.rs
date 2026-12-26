//! How the hand-written replies about notifications are encoded.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol_base::message::{MessageBuilder, status_reply};
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::SetNotificationsReply;
use crate::SetNotifications;

/// Without the word if the status is not success.
impl ReplyMessage for SetNotificationsReply {
    type Request = SetNotifications;

    fn encode(&self) -> Vec<u8> {
        if self.status != ReturnCode::SUCCESS {
            return status_reply(SetNotifications::ID, self.status);
        }
        MessageBuilder::reply_to(SetNotifications::ID)
            .ndr()
            .value(self.status.0)
            .value(self.word)
            .build()
    }
}
