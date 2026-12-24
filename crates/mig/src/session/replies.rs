//! The replies to the session requests, and the reply types that other modules share.

mod base;
mod impls;
mod raw;

use sugarplum_models::{DesktopRect, DockOrientation, DockReason, PortHandle, ReturnCode};

use super::Word;
use super::requests::{
    PackagesEnableConnectionOcclusionNotifications,
    PackagesEnableConnectionWindowModificationNotifications,
};
use crate::raw::bool_reply;
use crate::routine::{ReplyMessage, RequestMessage};

use base::switch_reply;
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

switch_reply!(PackagesEnableConnectionWindowModificationNotificationsReply for PackagesEnableConnectionWindowModificationNotifications);

switch_reply!(PackagesEnableConnectionOcclusionNotificationsReply for PackagesEnableConnectionOcclusionNotifications);

/// The reply to [`GetAppearanceTheme`](super::GetAppearanceTheme) (40 bytes): a status and the theme number, 0 in 36 of 36 replies (light).
/// The Rust overlay's `SLSAppearanceThemeForEnvironment` answers 0 too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetAppearanceThemeReply {
    /// The theme.
    pub theme: Word,
}

/// The reply to [`GetSystemUIHasRTLDirection`](super::GetSystemUIHasRTLDirection) (40 bytes): a status and a boolean, false in 8 of 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSystemUIHasRTLDirectionReply {
    /// Whether it is.
    pub rtl: bool,
}

/// The reply to [`ServerMightHaveAcceleration`](super::ServerMightHaveAcceleration) (40 bytes): a status and a boolean, false in 6 of 6 on the
/// reference VM, which has no GPU. The Rust overlay's `SLSServerMightHaveAcceleration` answers 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerMightHaveAccelerationReply {
    /// Whether it may.
    pub accelerated: bool,
}

/// The reply to [`GetSpaceManagementMode`](super::GetSpaceManagementMode) (44 bytes): a status and the mode as a `u64`, 1 in 17 of 17. The
/// Rust overlay's `SLSGetSpaceManagementMode` returns the same `u64`, from `protocol::spaces::MANAGEMENT_MODE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSpaceManagementModeReply {
    /// The mode.
    pub mode: u64,
}

/// The reply to [`GetDockRectWithReason`](super::GetDockRectWithReason) (60 bytes): a status, the rectangle as four `f32` (x, y, width,
/// height), the reason (5 in 17 of 17) and the orientation (2, the bottom, in 17 of 17). The order of the last
/// two is the one the overlay's `SLSGetDockRectWithOrientation` documents (reason, then orientation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetDockRectWithReasonReply {
    /// The Dock's bounds.
    pub rect: DesktopRect,
    /// Why it has them.
    pub reason: DockReason,
    /// Which edge it is on.
    pub orientation: DockOrientation,
}

/// The reply to [`GetWindowServerTimebase`](super::GetWindowServerTimebase) (44 bytes): a status, then numerator and denominator, 1 and 1 in 10
/// of 10 (an Intel Mac's timebase).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetWindowServerTimebaseReply {
    /// `mach_timebase_info.numer`.
    pub numerator: u32,
    /// `mach_timebase_info.denom`.
    pub denominator: u32,
}

/// The reply to [`GetDebugOptions`](super::GetDebugOptions) (40 bytes): a status and the option word, 0 in 8 of 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetDebugOptionsReply {
    /// The option bits.
    pub options: Word,
}

/// The reply to [`SessionDeathWatchPort`](super::SessionDeathWatchPort) (40 bytes, complex): one port descriptor, `MAKE_SEND` in 8 of 8. Big
/// Sur's is a port of the session; the relay's session port dies with the relay, which ends the session here, so
/// that is what the server names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionDeathWatchPortReply {
    /// The port the client holds a send right to.
    pub port: PortHandle,
}

/// The reply of the routines that return an out-of-line array (56 bytes): one out-of-line descriptor, the NDR record and
/// the array's length in the routine's own unit ([`ArrayRoutine::BYTES_PER_COUNT`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrayReply<R> {
    /// The bytes, possibly none.
    pub bytes: Vec<u8>,
    request: std::marker::PhantomData<R>,
}
