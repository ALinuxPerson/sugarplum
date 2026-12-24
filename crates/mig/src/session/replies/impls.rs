//! How the session replies are encoded, and the unit of each array reply's count.

use sugarplum_models::ReturnCode;
use zerocopy::little_endian::{F32, I32, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::base::bool_reply;
use super::{
    ArrayReply, ArrayRoutine, GetAppearanceThemeReply, GetDebugOptionsReply,
    GetDockRectWithReasonReply, GetSpaceManagementModeReply, GetSystemUIHasRTLDirectionReply,
    GetWindowServerTimebaseReply, ServerMightHaveAccelerationReply, SessionDeathWatchPortReply,
    SetNotificationsReply, StatusReply,
};
use crate::message::{Disposition, MessageBuilder, NdrRecord, status_reply};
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

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct WordBody {
    ndr: NdrRecord,
    ret_code: I32,
    value: U32,
}
const _: () = assert!(size_of::<WordBody>() == 16);

impl ReplyMessage for SetNotificationsReply {
    type Request = SetNotifications;

    fn encode(&self) -> Vec<u8> {
        if self.status != ReturnCode::SUCCESS {
            return status_reply(SetNotifications::ID, self.status);
        }
        let body = WordBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: self.status.0.into(),
            value: self.word.0.into(),
        };
        MessageBuilder::reply_to(SetNotifications::ID)
            .fixed(&body)
            .build()
    }
}

impl ReplyMessage for GetAppearanceThemeReply {
    type Request = GetAppearanceTheme;

    fn encode(&self) -> Vec<u8> {
        let body = WordBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            value: self.theme.0.into(),
        };
        MessageBuilder::reply_to(GetAppearanceTheme::ID)
            .fixed(&body)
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

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct QwordBody {
    ndr: NdrRecord,
    ret_code: I32,
    value: U64,
}
const _: () = assert!(size_of::<QwordBody>() == 20);

impl ReplyMessage for GetSpaceManagementModeReply {
    type Request = GetSpaceManagementMode;

    fn encode(&self) -> Vec<u8> {
        let body = QwordBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            value: self.mode.into(),
        };
        MessageBuilder::reply_to(GetSpaceManagementMode::ID)
            .fixed(&body)
            .build()
    }
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct DockBody {
    ndr: NdrRecord,
    ret_code: I32,
    rect: [F32; 4],
    reason: I32,
    orientation: I32,
}

const _: () = assert!(size_of::<DockBody>() == 36);

impl ReplyMessage for GetDockRectWithReasonReply {
    type Request = GetDockRectWithReason;

    fn encode(&self) -> Vec<u8> {
        let rect = self.rect;
        let body = DockBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            rect: [
                F32::new(rect.origin.x as f32),
                F32::new(rect.origin.y as f32),
                F32::new(rect.size.width as f32),
                F32::new(rect.size.height as f32),
            ],
            reason: self.reason.0.into(),
            orientation: i32::from(self.orientation).into(),
        };
        MessageBuilder::reply_to(GetDockRectWithReason::ID)
            .fixed(&body)
            .build()
    }
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct TwoWordsBody {
    ndr: NdrRecord,
    ret_code: I32,
    first: U32,
    second: U32,
}
const _: () = assert!(size_of::<TwoWordsBody>() == 20);

impl ReplyMessage for GetWindowServerTimebaseReply {
    type Request = GetWindowServerTimebase;

    fn encode(&self) -> Vec<u8> {
        let body = TwoWordsBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            first: self.numerator.into(),
            second: self.denominator.into(),
        };
        MessageBuilder::reply_to(GetWindowServerTimebase::ID)
            .fixed(&body)
            .build()
    }
}

impl ReplyMessage for GetDebugOptionsReply {
    type Request = GetDebugOptions;

    fn encode(&self) -> Vec<u8> {
        let body = WordBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            value: self.options.0.into(),
        };
        MessageBuilder::reply_to(GetDebugOptions::ID)
            .fixed(&body)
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

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ArrayBody {
    ndr: NdrRecord,
    count: U32,
}
const _: () = assert!(size_of::<ArrayBody>() == 12);

impl<R: ArrayRoutine> ReplyMessage for ArrayReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        let body = ArrayBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            count: ((self.bytes.len() / R::BYTES_PER_COUNT) as u32).into(),
        };
        MessageBuilder::reply_to(R::ID)
            .region(&self.bytes)
            .fixed(&body)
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
