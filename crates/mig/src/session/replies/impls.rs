//! How the session replies without a raw body are encoded, and the unit of each array reply's count.

use sugarplum_models::ReturnCode;

use super::{
    ArrayReply, ArrayRoutine, GetSystemUIHasRTLDirectionReply, ServerMightHaveAccelerationReply,
    SessionDeathWatchPortReply, StatusReply,
};
use crate::formats::plist::Plist;
use crate::message::{Disposition, MessageBuilder, status_reply};
use crate::raw::bool_reply;
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::requests::{
    GetDevices, GetDisplaySystemState, GetSystemUIHasRTLDirection, ServerMightHaveAcceleration,
    SessionDeathWatchPort,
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

impl ReplyMessage for GetSystemUIHasRTLDirectionReply {
    type Request = GetSystemUIHasRTLDirection;

    fn encode(&self) -> Vec<u8> {
        bool_reply(GetSystemUIHasRTLDirection::ID, self.rtl)
    }
}

impl ReplyMessage for ServerMightHaveAccelerationReply {
    type Request = ServerMightHaveAcceleration;

    fn encode(&self) -> Vec<u8> {
        bool_reply(ServerMightHaveAcceleration::ID, self.accelerated)
    }
}

impl ReplyMessage for SessionDeathWatchPortReply {
    type Request = SessionDeathWatchPort;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(SessionDeathWatchPort::ID)
            .port(self.port, Disposition::MakeSend)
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
