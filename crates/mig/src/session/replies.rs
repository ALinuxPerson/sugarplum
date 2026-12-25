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
use super::{ProcessNotificationMask, UnresponsiveFlags, Word};
use crate::macros::reply;

pub use base::*;

/// The reply of the routines that return only their status.
///
/// - **Layout:** 36 bytes: the status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusReply<R>(pub ReturnCode, std::marker::PhantomData<R>);

/// The reply to [`SetNotifications`](super::SetNotifications): the connection's new word.
///
/// - **Layout:** 40 bytes: the status and the word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetNotificationsReply {
    /// The status, 0 or an `OSStatus`.
    pub status: ReturnCode,
    /// The connection's word after the request.
    pub word: ProcessNotificationMask,
}

reply! {
    /// The reply to
    /// [`PackagesEnableConnectionWindowModificationNotifications`](super::PackagesEnableConnectionWindowModificationNotifications):
    /// whether the connection's modification time (a `double`) is still zero, which it is until a window is modified.
    ///
    /// - **Layout:** 40 bytes: a status and a boolean.
    /// - **Samples:** 34, and the boolean is true in all.
    PackagesEnableConnectionWindowModificationNotificationsReply
        for PackagesEnableConnectionWindowModificationNotifications, 40 bytes
    status body {
        /// The boolean.
        value: bool,
    }
}

reply! {
    /// The reply to
    /// [`PackagesEnableConnectionOcclusionNotifications`](super::PackagesEnableConnectionOcclusionNotifications):
    /// whether the connection's occlusion state word is nonzero, which it is not until a window is occluded.
    ///
    /// - **Layout:** 40 bytes: a status and a boolean.
    /// - **Samples:** 68, and the boolean is false in all.
    PackagesEnableConnectionOcclusionNotificationsReply
        for PackagesEnableConnectionOcclusionNotifications, 40 bytes
    status body {
        /// The boolean.
        value: bool,
    }
}

reply! {
    /// The reply to [`GetAppearanceTheme`](super::GetAppearanceTheme): the theme.
    ///
    /// - **Layout:** 40 bytes: a status and the theme number.
    /// - **Samples:** 74, and the theme is 0 (light) in all.
    ///
    /// The Rust overlay's `SLSAppearanceThemeForEnvironment` answers 0 too.
    GetAppearanceThemeReply for GetAppearanceTheme, 40 bytes
    status body {
        /// The theme.
        theme: AppearanceTheme,
    }
}

reply! {
    /// The reply to [`GetSystemUIHasRTLDirection`](super::GetSystemUIHasRTLDirection): whether the system UI is right
    /// to left.
    ///
    /// - **Layout:** 40 bytes: a status and a boolean.
    /// - **Samples:** 16, and the boolean is false in all.
    GetSystemUIHasRTLDirectionReply for GetSystemUIHasRTLDirection, 40 bytes
    status body {
        /// Whether it is.
        rtl: bool,
    }
}

reply! {
    /// The reply to [`ServerMightHaveAcceleration`](super::ServerMightHaveAcceleration): whether the server may draw
    /// with a GPU.
    ///
    /// - **Layout:** 40 bytes: a status and a boolean.
    /// - **Samples:** 11, and the boolean is false in all: the reference VM has no GPU.
    ///
    /// The Rust overlay's `SLSServerMightHaveAcceleration` answers 0.
    ServerMightHaveAccelerationReply for ServerMightHaveAcceleration, 40 bytes
    status body {
        /// Whether it may.
        accelerated: bool,
    }
}

reply! {
    /// The reply to [`GetSpaceManagementMode`](super::GetSpaceManagementMode): the mode.
    ///
    /// - **Layout:** 44 bytes: a status and the mode as a `u64`.
    /// - **Samples:** 35, and the mode is 1 in all.
    ///
    /// The Rust overlay's `SLSGetSpaceManagementMode` returns the same `u64`, from `protocol::spaces::MANAGEMENT_MODE`.
    GetSpaceManagementModeReply for GetSpaceManagementMode, 44 bytes
    status body {
        /// The mode.
        mode: u64,
    }
}

/// The reply to [`GetDockRectWithReason`](super::GetDockRectWithReason): where the Dock is and why.
///
/// - **Layout:** 60 bytes: a status, the rectangle as four `f32` (x, y, width, height), the reason and the orientation.
///   The order of the last two is the one the overlay's `SLSGetDockRectWithOrientation` documents.
/// - **Samples:** 34. The reason is 5 in all, and the orientation is 2 (the bottom) in the 17 that were decoded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetDockRectWithReasonReply {
    /// The Dock's bounds in points.
    pub rect: Rect<f32, Desktop>,
    /// Why it has them.
    pub reason: DockReason,
    /// Which edge it is on.
    pub orientation: DockOrientation,
}

/// The reply to [`EventAppUnresponsiveStatus`](super::EventAppUnresponsiveStatus): for how long the app has not taken
/// its events, and how it is doing.
///
/// - **Layout:** 44 bytes: a status of 0, a number of seconds as an `f32` and a flags word.
/// - **Samples:** 4 in `goal27-mig-dock`, and both are 0 in all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventAppUnresponsiveStatusReply {
    /// For how long the app has not taken its events, or 0 if it does.
    pub unresponsive_for: Duration,
    /// How it is doing.
    pub flags: UnresponsiveFlags,
}

reply! {
    /// The reply to [`GetWindowServerTimebase`](super::GetWindowServerTimebase): the timebase.
    ///
    /// - **Layout:** 44 bytes: a status, then the numerator and the denominator.
    /// - **Samples:** 20, and both are 1 in all, an Intel Mac's timebase.
    GetWindowServerTimebaseReply for GetWindowServerTimebase, 44 bytes
    status body {
        /// `mach_timebase_info.numer`.
        numerator: u32,
        /// `mach_timebase_info.denom`.
        denominator: u32,
    }
}

reply! {
    /// The reply to [`GetDebugOptions`](super::GetDebugOptions): the option bits.
    ///
    /// - **Layout:** 40 bytes: a status and the option word.
    /// - **Samples:** 16, and the word is 0 in all.
    GetDebugOptionsReply for GetDebugOptions, 40 bytes
    status body {
        /// The option bits.
        options: Word,
    }
}

reply! {
    /// The reply to [`SessionDeathWatchPort`](super::SessionDeathWatchPort): the port that dies with the session.
    ///
    /// - **Layout:** 40 bytes, complex: one port descriptor, `MAKE_SEND`.
    /// - **Samples:** 16.
    ///
    /// Big Sur's is a port of the session. The relay's session port dies with the relay, which ends the session here,
    /// so that is what the server names.
    SessionDeathWatchPortReply for SessionDeathWatchPort, 40 bytes
    ports {
        /// The port the client holds a send right to.
        port: MakeSend,
    }
}

/// The reply of the routines that return an out-of-line array.
///
/// - **Layout:** 56 bytes, complex: one out-of-line descriptor, the NDR record and the array's length in the routine's
///   own unit ([`ArrayRoutine::BYTES_PER_COUNT`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrayReply<R: ArrayRoutine> {
    /// The array, possibly empty.
    pub array: R::Array,
}
