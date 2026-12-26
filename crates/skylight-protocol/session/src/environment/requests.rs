//! The requests about the session.

use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::request;

use super::{
    GetAppearanceThemeReply, GetDebugOptionsReply, GetWindowServerTimebaseReply,
    SessionDeathWatchPortReply,
};

request! {
    /// `InitialEnableOfDisplayUpdates` (29810): start showing what the windows draw, which WindowServer holds back when
    /// it starts.
    ///
    /// - **Request:** session port.
    /// - **Reply:** none. The status is always 0.
    /// - **Samples:** 2 in `goal27-mig-dock`.
    ///
    /// Only the first one in WindowServer's lifetime does anything.
    InitialEnableOfDisplayUpdates = 29810 -> ()
}

request! {
    /// `GetAppearanceTheme` (29376): the current appearance.
    ///
    /// - **Client:** `SLSAppearanceThemeForEnvironment`.
    /// - **Reply:** [`GetAppearanceThemeReply`](super::GetAppearanceThemeReply).
    /// - **Samples:** 74.
    GetAppearanceTheme = 29376 -> GetAppearanceThemeReply
}

request! {
    /// `GetSystemUIHasRTLDirection` (29641): whether the system UI is right to left.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 16. The reply is false in all.
    GetSystemUIHasRTLDirection = 29641 -> bool
}

request! {
    /// `ServerMightHaveAcceleration` (29588): whether the server may draw with a GPU.
    ///
    /// - **Client:** `SLSServerMightHaveAcceleration`.
    /// - **Reply:** a boolean.
    /// - **Samples:** 11. The reply is false in all: the reference VM has no GPU.
    ServerMightHaveAcceleration = 29588 -> bool
}

request! {
    /// `GetWindowServerTimebase` (29863): the server's `mach_timebase_info`.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`GetWindowServerTimebaseReply`](super::GetWindowServerTimebaseReply).
    /// - **Samples:** 20.
    GetWindowServerTimebase = 29863 -> GetWindowServerTimebaseReply
}

request! {
    /// `GetDebugOptions` (29803): the server's debug option bits.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`GetDebugOptionsReply`](super::GetDebugOptionsReply).
    /// - **Samples:** 16.
    GetDebugOptions = 29803 -> GetDebugOptionsReply
}

request! {
    /// `SessionDeathWatchPort` (29004): a port that dies when the session ends.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`SessionDeathWatchPortReply`](super::SessionDeathWatchPortReply).
    /// - **Samples:** 16.
    SessionDeathWatchPort = 29004 -> SessionDeathWatchPortReply
}

request! {
    /// `GetDevices` (29655): the input devices, as a serialized list.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply).
    /// - **Samples:** 11.
    GetDevices = 29655 -> ArrayReply<Self>
}
