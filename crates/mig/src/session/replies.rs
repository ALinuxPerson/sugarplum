//! The replies to the session requests, and the reply types that other modules share.

mod base;
mod impls;

use std::time::Duration;

use euclid::Rect;
use sugarplum_models::{AppearanceTheme, Desktop, DockOrientation, DockReason, ReturnCode};

use super::requests::{
    GetAppearanceTheme, GetDebugOptions, GetSpaceManagementMode, GetSystemUIHasRTLDirection,
    GetWindowServerTimebase, PackagesEnableConnectionOcclusionNotifications,
    PackagesEnableConnectionWindowModificationNotifications, ServerMightHaveAcceleration,
    SessionDeathWatchPort,
};
use super::{UnresponsiveFlags, Word};
use crate::macros::reply;

pub use base::*;

/// The reply of a routine that returns only its status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusReply<R>(pub ReturnCode, std::marker::PhantomData<R>);

/// The reply to [`SetNotifications`](super::SetNotifications) (40 bytes): the status and the connection's new word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetNotificationsReply {
    /// The status, 0 or an `OSStatus`.
    pub status: ReturnCode,
    /// The connection's word after the request.
    pub word: Word,
}

reply! {
    /// The reply: a status and a boolean (40 bytes), as described on the request.
    PackagesEnableConnectionWindowModificationNotificationsReply
        for PackagesEnableConnectionWindowModificationNotifications, 40 bytes
    status body {
        /// The boolean.
        value: bool,
    }
}

reply! {
    /// The reply: a status and a boolean (40 bytes), as described on the request.
    PackagesEnableConnectionOcclusionNotificationsReply
        for PackagesEnableConnectionOcclusionNotifications, 40 bytes
    status body {
        /// The boolean.
        value: bool,
    }
}

reply! {
    /// The reply to [`GetAppearanceTheme`](super::GetAppearanceTheme) (40 bytes): a status and the theme number, 0 in 36 of 36 replies (light).
    /// The Rust overlay's `SLSAppearanceThemeForEnvironment` answers 0 too.
    GetAppearanceThemeReply for GetAppearanceTheme, 40 bytes
    status body {
        /// The theme.
        theme: AppearanceTheme,
    }
}

reply! {
    /// The reply to [`GetSystemUIHasRTLDirection`](super::GetSystemUIHasRTLDirection) (40 bytes): a status and a boolean, false in 8 of 8.
    GetSystemUIHasRTLDirectionReply for GetSystemUIHasRTLDirection, 40 bytes
    status body {
        /// Whether it is.
        rtl: bool,
    }
}

reply! {
    /// The reply to [`ServerMightHaveAcceleration`](super::ServerMightHaveAcceleration) (40 bytes): a status and a boolean, false in 6 of 6 on the
    /// reference VM, which has no GPU. The Rust overlay's `SLSServerMightHaveAcceleration` answers 0.
    ServerMightHaveAccelerationReply for ServerMightHaveAcceleration, 40 bytes
    status body {
        /// Whether it may.
        accelerated: bool,
    }
}

reply! {
    /// The reply to [`GetSpaceManagementMode`](super::GetSpaceManagementMode) (44 bytes): a status and the mode as a `u64`, 1 in 17 of 17. The
    /// Rust overlay's `SLSGetSpaceManagementMode` returns the same `u64`, from `protocol::spaces::MANAGEMENT_MODE`.
    GetSpaceManagementModeReply for GetSpaceManagementMode, 44 bytes
    status body {
        /// The mode.
        mode: u64,
    }
}

/// The reply to [`GetDockRectWithReason`](super::GetDockRectWithReason) (60 bytes): a status, the rectangle as four `f32` (x, y, width,
/// height), the reason (5 in 17 of 17) and the orientation (2, the bottom, in 17 of 17). The order of the last
/// two is the one the overlay's `SLSGetDockRectWithOrientation` documents (reason, then orientation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetDockRectWithReasonReply {
    /// The Dock's bounds in points.
    pub rect: Rect<f32, Desktop>,
    /// Why it has them.
    pub reason: DockReason,
    /// Which edge it is on.
    pub orientation: DockOrientation,
}

/// The reply to [`EventAppUnresponsiveStatus`](super::EventAppUnresponsiveStatus) (44 bytes): a status of 0, a number of
/// seconds as an `f32` and a flags word, both 0 in 4 of 4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventAppUnresponsiveStatusReply {
    /// For how long the app has not taken its events, or 0 if it does.
    pub unresponsive_for: Duration,
    /// How it is doing.
    pub flags: UnresponsiveFlags,
}

reply! {
    /// The reply to [`GetWindowServerTimebase`](super::GetWindowServerTimebase) (44 bytes): a status, then numerator and denominator, 1 and 1 in 10
    /// of 10 (an Intel Mac's timebase).
    GetWindowServerTimebaseReply for GetWindowServerTimebase, 44 bytes
    status body {
        /// `mach_timebase_info.numer`.
        numerator: u32,
        /// `mach_timebase_info.denom`.
        denominator: u32,
    }
}

reply! {
    /// The reply to [`GetDebugOptions`](super::GetDebugOptions) (40 bytes): a status and the option word, 0 in 8 of 8.
    GetDebugOptionsReply for GetDebugOptions, 40 bytes
    status body {
        /// The option bits.
        options: Word,
    }
}

reply! {
    /// The reply to [`SessionDeathWatchPort`](super::SessionDeathWatchPort) (40 bytes, complex): one port descriptor, `MAKE_SEND` in 8 of 8. Big
    /// Sur's is a port of the session; the relay's session port dies with the relay, which ends the session here, so
    /// that is what the server names.
    SessionDeathWatchPortReply for SessionDeathWatchPort, 40 bytes
    ports {
        /// The port the client holds a send right to.
        port: MakeSend,
    }
}

/// The reply of the routines that return an out-of-line array (56 bytes): one out-of-line descriptor, the NDR record and
/// the array's length in the routine's own unit ([`ArrayRoutine::BYTES_PER_COUNT`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrayReply<R: ArrayRoutine> {
    /// The array, possibly empty.
    pub array: R::Array,
}
