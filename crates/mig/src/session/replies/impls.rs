//! How the session replies are encoded, and the unit of each array reply's count.

use sugarplum_models::ReturnCode;

use super::base::bool_reply;
use super::raw::{ArrayBody, DockBody, QwordBody, TwoWordsBody, WordBody};
use super::{
    ArrayReply, ArrayRoutine, GetAppearanceThemeReply, GetDebugOptionsReply,
    GetDockRectWithReasonReply, GetSpaceManagementModeReply, GetSystemUIHasRTLDirectionReply,
    GetWindowServerTimebaseReply, ServerMightHaveAccelerationReply, SessionDeathWatchPortReply,
    SetNotificationsReply, StatusReply,
};
use crate::message::{Disposition, MessageBuilder, status_reply};
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::requests::{
    GetAppearanceTheme, GetDebugOptions, GetDevices, GetDisplaySystemState, GetDockRectWithReason,
    GetSpaceManagementMode, GetSystemUIHasRTLDirection, GetWindowServerTimebase,
    ServerMightHaveAcceleration, SessionDeathWatchPort, SetNotifications,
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

impl ReplyMessage for SetNotificationsReply {
    type Request = SetNotifications;

    fn encode(&self) -> Vec<u8> {
        if self.status != ReturnCode::SUCCESS {
            return status_reply(SetNotifications::ID, self.status);
        }
        MessageBuilder::reply_to(SetNotifications::ID)
            .fixed(&WordBody::from(self))
            .build()
    }
}

impl ReplyMessage for GetAppearanceThemeReply {
    type Request = GetAppearanceTheme;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetAppearanceTheme::ID)
            .fixed(&WordBody::from(self))
            .build()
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

impl ReplyMessage for GetSpaceManagementModeReply {
    type Request = GetSpaceManagementMode;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetSpaceManagementMode::ID)
            .fixed(&QwordBody::from(self))
            .build()
    }
}

impl ReplyMessage for GetDockRectWithReasonReply {
    type Request = GetDockRectWithReason;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetDockRectWithReason::ID)
            .fixed(&DockBody::from(self))
            .build()
    }
}

impl ReplyMessage for GetWindowServerTimebaseReply {
    type Request = GetWindowServerTimebase;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetWindowServerTimebase::ID)
            .fixed(&TwoWordsBody::from(self))
            .build()
    }
}

impl ReplyMessage for GetDebugOptionsReply {
    type Request = GetDebugOptions;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetDebugOptions::ID)
            .fixed(&WordBody::from(self))
            .build()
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

impl<R> ArrayReply<R> {
    /// A reply with these bytes.
    #[must_use]
    pub const fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            request: std::marker::PhantomData,
        }
    }
}

impl<R: ArrayRoutine> ReplyMessage for ArrayReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(R::ID)
            .region(&self.bytes)
            .fixed(&ArrayBody::from(self))
            .build()
    }
}

// The count is the byte length: 827 in 11 of 11 replies.
impl ArrayRoutine for GetDevices {
    const BYTES_PER_COUNT: usize = 1;
}

// The count is the byte length: 2534 in 43 replies, 0 in 2430.
impl ArrayRoutine for GetDisplaySystemState {
    const BYTES_PER_COUNT: usize = 1;
}
