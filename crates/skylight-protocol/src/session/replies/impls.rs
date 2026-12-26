//! How the session replies that `reply!` does not declare are encoded, and the unit of each array reply's count.

use sugarplum_models::ReturnCode;

use super::{
    ArrayReply, ArrayRoutine, EventAppUnresponsiveStatusReply, GetDockRectWithReasonReply,
    SetNotificationsReply, StatusReply,
};
use crate::formats::plist::Plist;
use crate::message::{MessageBuilder, status_reply};
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::requests::{
    EventAppUnresponsiveStatus, GetDevices, GetDisplaySystemState, GetDockRectWithReason,
    SetNotifications,
};

impl<R> StatusReply<R> {
    /// A reply with this status.
    #[must_use]
    pub const fn new(code: ReturnCode) -> Self {
        Self(code, std::marker::PhantomData)
    }

    /// The reply for success.
    #[must_use]
    pub const fn success() -> Self {
        Self::new(ReturnCode::SUCCESS)
    }
}

impl<R: RequestMessage> ReplyMessage for StatusReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        status_reply(R::ID, self.0)
    }
}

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

impl<R: ArrayRoutine> ArrayReply<R> {
    /// A reply with this array.
    #[must_use]
    pub const fn new(array: R::Array) -> Self {
        Self { array }
    }
}

impl<R: ArrayRoutine> ReplyMessage for ArrayReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        let bytes = self.array.as_ref();
        MessageBuilder::reply_to(R::ID)
            .region(bytes)
            .ndr()
            .value((bytes.len() / R::BYTES_PER_COUNT) as u32)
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
