//! The requests of the routines every client calls after it has a connection, and of the session-wide ones.

mod base;
mod impls;

use euclid::Rect;
use sugarplum_models::{Desktop, DockOrientation, DockReason, Pid, ProcessSerialNumber};
use sugarplum_skylight_protocol_base::body::{InlineBytes, List, LossyText, MAX_NAME};
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::request;

use super::display_state::DisplayStateSeed;
use super::{GestureMask, NotifyKind, ProcessNotificationMask, Word};
use crate::replies::{
    EventAppUnresponsiveStatusReply, GetAppearanceThemeReply, GetDebugOptionsReply,
    GetDockRectWithReasonReply, GetSpaceManagementModeReply, GetWindowServerTimebaseReply,
    SessionDeathWatchPortReply, SetNotificationsReply,
};

use base::{MAX_BROADCAST, MAX_KINDS};

// ---------------------------------------------------------------- interests, stored on the connection

request! {
    /// `SetProcessNotifyInterests` (29578): the notification kinds this client wants for its process.
    ///
    /// - **Request:** simple: NDR, one `u32` option, the count, then the kinds.
    /// - **Reply:** a status.
    /// - **Samples:** 192, each of 18 to 26 kinds. The option is 0 in 68 and 2 in 124, and is not understood.
    ///
    /// The kinds are Big Sur's numbers and not decoded.
    ///
    /// The recordings have no `rep` for it (the stub probably leaves through a tail jump), but the requests carry a
    /// reply port (remote disposition 0x12), the table gives it `max_reply_size` 36, and `_XSetProcessNotifyInterests`
    /// stores a return code and the NDR record in the reply on every path out and never returns `MIG_NO_REPLY`
    /// (0xfffffecf appears in no `_X` stub, only in `_CGXHandleMessage`).
    #[derive(Eq)]
    SetProcessNotifyInterests = 29578 -> () {
        /// Not understood: 0 or 2 in the recordings.
        option: Word,
        /// The kinds, in the order sent.
        kinds: Vec<NotifyKind> as List<MAX_KINDS>,
    }
}

request! {
    /// `SetConnectionNotifyInterests` (29579): the notification kinds this connection wants.
    ///
    /// - **Request:** simple: NDR, the count, then the kinds.
    /// - **Reply:** a status.
    /// - **Samples:** 688, each of 1 to 24 kinds, the same lists growing one kind at a time. The status is 0 in all
    ///   that were decoded.
    #[derive(Eq)]
    SetConnectionNotifyInterests = 29579 -> () {
        /// The kinds, in the order sent.
        kinds: Vec<NotifyKind> as List<MAX_KINDS>,
    }
}

request! {
    /// `SetGestureEventSubmask` (29451): which gesture events this connection wants, as a 64-bit mask.
    ///
    /// - **Request:** simple, 40 bytes: NDR and the mask as one little-endian `u64`.
    /// - **Reply:** none.
    /// - **Samples:** 954. The high word is 0, `0x20000000`, `0x60000000`, `0x60000001`, `0x68000001` or `0x68000081`,
    ///   and the low word 0 to `0x410120`.
    ///
    /// The mask is carried, not decoded.
    #[derive(Copy, Eq)]
    SetGestureEventSubmask = 29451 -> () {
        /// The submask.
        mask: GestureMask,
    }
}

request! {
    /// `SetNotifications` (29319): change the notification bits of this connection for one process.
    ///
    /// - **Request:** simple, 48 bytes: NDR, a process serial number, the bits to set and the bits to clear.
    /// - **Reply:** [`SetNotificationsReply`](super::SetNotificationsReply), with status -600 (`procNotFound`) for an
    ///   unknown process and -50 for a process of another connection.
    /// - **Samples:** 95, and all replies agree with the formula below.
    ///
    /// The stub computes `new = (set & 0x24d01e) | ((!clear | 0xffdb2fe1) & old)` over the connection's word
    /// (disassembly of `_XSetNotifications`) and replies with the new word. The word starts as `0x10`, which the first
    /// recorded reply shows (set `0xd000` gave `0xd010`). Each bit asks for the process notifications of one kind
    /// (`connection::event_stream::ProcessNotification::interest`), of which only the ones about the key focus
    /// are known.
    #[derive(Copy, Eq)]
    SetNotifications = 29319 -> SetNotificationsReply {
        /// The process.
        psn: ProcessSerialNumber,
        /// Bits to set, masked to the ones the stub allows.
        set: ProcessNotificationMask,
        /// Bits to clear.
        clear: ProcessNotificationMask,
    }
}

request! {
    /// `PackagesEnableConnectionWindowModificationNotifications` (29472): switch on notifications that a window of this
    /// connection was modified.
    ///
    /// - **Reply:** a boolean: whether the connection's modification time (a `double`) is still zero, which it is until a
    ///   window is modified.
    /// - **Samples:** 34, all with flag 1. The reply is true in all.
    ///
    /// The stub sets bit 1 of the connection's flag byte (at offset 32) to the request's flag.
    #[derive(Copy, Eq)]
    PackagesEnableConnectionWindowModificationNotifications = 29472 -> bool {
        /// The flag word: 1 in every recorded request.
        enable: Word,
    }
}

request! {
    /// `PackagesEnableConnectionOcclusionNotifications` (29470): switch on occlusion notifications for this connection.
    ///
    /// - **Reply:** a boolean: whether the connection's occlusion state word is nonzero, which it is not until a window is
    ///   occluded.
    /// - **Samples:** 68, all with flag 1. The reply is false in all.
    ///
    /// The stub sets bit 0 of the connection's flag byte to the request's flag.
    #[derive(Copy, Eq)]
    PackagesEnableConnectionOcclusionNotifications = 29470 -> bool {
        /// The flag word: 1 in every recorded request.
        enable: Word,
    }
}

// ---------------------------------------------------------------- processes

request! {
    /// `CreateApplication` (29483): the client registers its process with the server.
    ///
    /// - **Request:** simple: NDR; a process serial number (the low word is the number later calls use); three words
    ///   that are not understood; the client's pid (the stub compares it with the connection's); the application's name
    ///   as an inline string; and three trailing words that are not understood.
    /// - **Reply:** a status.
    /// - **Samples:** 34. The words before the pid are `0x186a6`, `0x2030` and 3 in all. In the 9 decoded in full, the
    ///   high word of the serial number and the string's offset word are 0, the trailing words are 0, 0 and `0x10`, and
    ///   the status is 0.
    #[derive(Eq)]
    CreateApplication = 29483 -> () {
        /// The number the client chose.
        psn: ProcessSerialNumber,
        /// The three recorded constants before the pid.
        constants: [Word; 3],
        /// The client's pid.
        pid: Pid,
        /// The name, as the client sends it.
        name: String as LossyText<MAX_NAME>,
        /// The three trailing words.
        trailer: [Word; 3],
    }
}

request! {
    /// `SetFrontProcess` (29318): make a process the front one.
    ///
    /// - **Request:** simple, 48 bytes: NDR, the process serial number (`CreateApplication`'s), a flags word and a
    ///   signed word that the stub passes to `_CPXSetFrontProcess` as the window number.
    /// - **Reply:** a status. Our server answers an unknown process number with -600 (`procNotFound`), which no
    ///   recording shows.
    /// - **Samples:** 10. The flags, the window number and the status are 0 in all.
    #[derive(Copy, Eq)]
    SetFrontProcess = 29318 -> () {
        /// The process.
        psn: ProcessSerialNumber,
        /// Options: the `_SLPSSetFrontProcessWithOptions` option bits, 0 in the recordings.
        options: Word,
        /// The window number, 0 in the recordings.
        window: Word,
    }
}

request! {
    /// `EventAppUnresponsiveStatus` (29407): whether an app has stopped taking its events, and for how long.
    ///
    /// - **Reply:** [`EventAppUnresponsiveStatusReply`](super::EventAppUnresponsiveStatusReply), or status 1001 for a
    ///   process with no application.
    /// - **Samples:** 34, and 24 in `goal27-mig-dock`. loginwindow gets status 1001 in the 34 and in 20 of the others:
    ///   it asks about each process just before that one's [`CreateApplication`].
    #[derive(Copy, Eq)]
    EventAppUnresponsiveStatus = 29407 -> EventAppUnresponsiveStatusReply {
        /// The process.
        psn: ProcessSerialNumber,
    }
}

// ---------------------------------------------------------------- the Dock

request! {
    /// `SetUniversalOwner` (29201): make this connection the session's universal owner, which has every right on every
    /// window and is the only one that may send a [`PostBroadcastNotification`].
    ///
    /// - **Reply:** a status: 1002 for a process without the entitlement and 1000 while another connection is the
    ///   universal owner.
    /// - **Samples:** 2 in `goal27-mig-dock`. Dock is the universal owner.
    SetUniversalOwner = 29201 -> ()
}

request! {
    /// `SetDockRectWithReason` (29446): where the Dock is and why, which [`GetDockRectWithReason`] returns.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 4 in `goal27-mig-dock`.
    #[derive(Copy)]
    SetDockRectWithReason = 29446 -> () {
        /// The Dock's bounds in points: (46, 727, 1188, 73) in a sample.
        rect: Rect<f32, Desktop>,
        /// Why it has them: 5 in every sample.
        reason: DockReason,
        /// Which edge it is on: the bottom in every sample.
        orientation: DockOrientation,
    }
}

request! {
    /// `PostBroadcastNotification` (29322): send a notification to every connection of the session.
    ///
    /// - **Reply:** none. The status is 1000 for a sender that is not the [universal owner](SetUniversalOwner) and for
    ///   a kind that is none of [`NotifyKind::BROADCASTS`].
    /// - **Samples:** 7 in `goal27-mig-dock`.
    #[derive(Eq)]
    PostBroadcastNotification = 29322 -> () {
        /// What it is about.
        kind: NotifyKind,
        /// What it carries, as sent: 4 bytes for 1200 and 1202, and 24 for 1201.
        payload: Vec<u8> as InlineBytes<MAX_BROADCAST>,
    }
}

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

// ---------------------------------------------------------------- questions answered from state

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
    /// `GetSpaceManagementMode` (29555): whether Spaces are managed per display.
    ///
    /// - **Client:** `SLSGetSpaceManagementMode`.
    /// - **Reply:** [`GetSpaceManagementModeReply`](super::GetSpaceManagementModeReply).
    /// - **Samples:** 35.
    GetSpaceManagementMode = 29555 -> GetSpaceManagementModeReply
}

request! {
    /// `GetDockRectWithReason` (29447): where the Dock is and why.
    ///
    /// - **Client:** `SLSGetDockRectWithOrientation`.
    /// - **Reply:** [`GetDockRectWithReasonReply`](super::GetDockRectWithReasonReply).
    /// - **Samples:** 34.
    GetDockRectWithReason = 29447 -> GetDockRectWithReasonReply
}

request! {
    /// `GetMenuBarAutohideEnabled` (29374): whether the menu bar hides itself.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 4, and 5 in `goal27-mig-dock`. The reply is false in all.
    GetMenuBarAutohideEnabled = 29374 -> bool
}

// ---------------------------------------------------------------- session-wide queries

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

request! {
    /// `GetDisplaySystemState` (32003): the display system's state.
    ///
    /// - **Request:** session port, simple, 40 bytes: NDR and the 64-bit seed of the state the client has cached.
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a
    ///   [`DisplaySystemState`](super::display_state::DisplaySystemState), or an empty one that means "unchanged".
    /// - **Samples:** 2473. The 43 with seed 0 got 2534 bytes (the serialized state, identical in the 23 whose region
    ///   the dump kept). The other 2430, with seed 8, got address 0, size 0 and count 0.
    ///
    /// SkyLight's `get_current_display_system_state` sends `cached->seed`, which is 0 when it has none; it is the value
    /// at wire offset 4 of the state it decoded.
    ///
    /// The client's decode: a reply whose region is empty returns its cached state, which is NULL when it has none, so
    /// with an empty answer it asks again on every use.
    #[derive(Copy, Eq)]
    GetDisplaySystemState = 32003 -> ArrayReply<Self> {
        /// The client's cached seed: 0 in 43 requests and 8 in 2430.
        seed: DisplayStateSeed,
    }
}
