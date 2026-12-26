//! How the session replies that `reply!` does not declare are encoded, and the unit of each array reply's count.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::message::{MessageBuilder, status_reply};
use sugarplum_skylight_protocol_base::replies::ArrayRoutine;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

use super::{EventAppUnresponsiveStatusReply, GetDockRectWithReasonReply, SetNotificationsReply};
use crate::requests::{
    EventAppUnresponsiveStatus, GetDevices, GetDisplaySystemState, GetDockRectWithReason,
    SetNotifications,
};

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

// The count is the byte length: 827 in 11 of 11 replies.
impl ArrayRoutine for GetDevices {
    type Array = Plist;
    const BYTES_PER_COUNT: usize = 1;
}

// The count is the byte length: 2534 in 43 replies, 0 in 2430. The array is an encoded `DisplaySystemState`, or empty.
impl ArrayRoutine for GetDisplaySystemState {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = 1;
}
