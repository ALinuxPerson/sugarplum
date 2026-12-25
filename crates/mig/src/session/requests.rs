//! The requests of the routines every client calls after it has a connection, and of the session-wide ones.

mod base;
mod impls;

use euclid::Rect;
use sugarplum_models::{Desktop, DockOrientation, DockReason, Pid, ProcessSerialNumber};

use super::display_state::DisplayStateSeed;
use super::{GestureMask, NotifyKind, Word};
use crate::body::{InlineBytes, List, LossyText, MAX_NAME};
use crate::macros::request;

use base::{MAX_BROADCAST, MAX_KINDS};

// ---------------------------------------------------------------- interests, stored on the connection

request! {
    /// `SetProcessNotifyInterests` (29578): the notification kinds this client wants for its process.
    ///
    /// Request (simple): NDR, one `u32` option, the count, then the kinds. 18 to 26 kinds in 192 recorded
    /// requests; the kinds are Big Sur's numbers and not decoded. The option was 0 in 68 of them and 2 in 124, and is not
    /// understood. Reply: a bare status, 36 bytes ([`StatusReply`](super::StatusReply)). The recordings have no `rep` for it
    /// (the stub probably leaves through a tail jump), but the requests carry a reply port (remote disposition 0x12), the
    /// table gives it `max_reply_size` 36, and `_XSetProcessNotifyInterests` stores a return code and the NDR record in the
    /// reply on every path out and never returns `MIG_NO_REPLY` (0xfffffecf appears in no `_X` stub, only in `_CGXHandleMessage`).
    #[derive(Eq)]
    SetProcessNotifyInterests = 29578 {
        /// Not understood: 0 or 2 in the recordings.
        option: Word,
        /// The kinds, in the order sent.
        kinds: Vec<NotifyKind> as List<MAX_KINDS>,
    }
}

request! {
    /// `SetConnectionNotifyInterests` (29579): the notification kinds this connection wants.
    ///
    /// Request (simple): NDR, the count, then the kinds: 1 to 24 kinds in 179 recorded requests, the same lists
    /// growing one kind at a time. Reply: a status, 0 in 179 of 179.
    #[derive(Eq)]
    SetConnectionNotifyInterests = 29579 {
        /// The kinds, in the order sent.
        kinds: Vec<NotifyKind> as List<MAX_KINDS>,
    }
}

request! {
    /// `SetGestureEventSubmask` (29451): which gesture events this connection wants, as a 64-bit mask.
    ///
    /// Request (simple, 40 bytes): NDR and the mask as one little-endian `u64`: 954 recorded requests, the high word
    /// 0, `0x20000000`, `0x60000000`, `0x60000001`, `0x68000001` or `0x68000081` and the low word 0 to `0x410120`. The mask is
    /// carried, not decoded.
    /// No reply port in any of its 954 recorded requests: it is never answered.
    #[derive(Copy, Eq)]
    SetGestureEventSubmask = 29451 {
        /// The submask.
        mask: GestureMask,
    }
}

request! {
    /// `SetNotifications` (29319): change the notification bits of this connection for one process.
    ///
    /// Request (simple, 48 bytes): NDR, a process serial number, the bits to set and the bits to clear. The stub
    /// computes `new = (set & 0x24d01e) | ((!clear | 0xffdb2fe1) & old)` over the connection's word (disassembly of
    /// `_XSetNotifications`) and replies with the new word. The word starts as `0x10`, which the first recorded
    /// reply shows (set `0xd000` gave `0xd010`); all 47 recorded replies agree with the formula. What the bits mean is
    /// not known. An unknown process gets status -600 (`procNotFound`), a process of another connection -50.
    #[derive(Copy, Eq)]
    SetNotifications = 29319 {
        /// The process.
        psn: ProcessSerialNumber,
        /// Bits to set, masked to the ones the stub allows.
        set: Word,
        /// Bits to clear.
        clear: Word,
    }
}

request! {
    /// `PackagesEnableConnectionWindowModificationNotifications` (29472): switch on notifications that a window
    /// of this connection was modified. The stub sets bit 1 of the connection's flag byte to the request's flag
    /// (byte at offset 32), and replies whether the connection's modification time (a `double`) is still zero: true
    /// until a window is modified, and 1 in 17 of 17 recorded replies. All 17 requests had flag 1.
    #[derive(Copy, Eq)]
    PackagesEnableConnectionWindowModificationNotifications = 29472 {
        /// The flag word: 1 in every recorded request.
        enable: Word,
    }
}

request! {
    /// `PackagesEnableConnectionOcclusionNotifications` (29470): switch on occlusion notifications for this
    /// connection. The stub sets bit 0 of the connection's flag byte to the request's flag, and replies whether the
    /// connection's occlusion state word is nonzero: false until a window is occluded, and 0 in 34 of 34 recorded
    /// replies. All 34 requests had flag 1.
    #[derive(Copy, Eq)]
    PackagesEnableConnectionOcclusionNotifications = 29470 {
        /// The flag word: 1 in every recorded request.
        enable: Word,
    }
}

// ---------------------------------------------------------------- processes

request! {
    /// `CreateApplication` (29483): the client registers its process with the server.
    ///
    /// Request (simple): NDR; a process serial number (high 0 in 9 of 9, low the number later calls use); words
    /// `0x186a6`, `0x2030` and 3 (the same in 9 of 9; not understood); the client's pid (the stub compares it with the
    /// connection's); the application's name as an inline string, whose offset word is 0 in 9 of 9; and three
    /// trailing words (0, 0 and `0x10` in 9 of 9; not understood). Reply: a status, 0 in 9 of 9.
    #[derive(Eq)]
    CreateApplication = 29483 {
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
    /// Request (simple, 48 bytes): NDR, the process serial number (`CreateApplication`'s), a flags word and a signed
    /// word that the stub passes to `_CPXSetFrontProcess` as the window number: both 0 in 10 of 10. Reply: a status,
    /// 0 in 10 of 10; our server answers an unknown process number with -600 (`procNotFound`), which no recording shows.
    #[derive(Copy, Eq)]
    SetFrontProcess = 29318 {
        /// The process.
        psn: ProcessSerialNumber,
        /// Options: the `_SLPSSetFrontProcessWithOptions` option bits, 0 in the recordings.
        options: Word,
        /// The window number, 0 in the recordings.
        window: Word,
    }
}

request! {
    /// `EventAppUnresponsiveStatus` (29407, 34 samples and 24 in `goal27-mig-dock`): whether an app has stopped taking its
    /// events, and for how long. Reply: [`EventAppUnresponsiveStatusReply`](super::EventAppUnresponsiveStatusReply), or
    /// status 1001 for a process with no application, which is what loginwindow gets in the 34 samples and 20 others: it
    /// asks about each process just before that one's [`CreateApplication`].
    #[derive(Copy, Eq)]
    EventAppUnresponsiveStatus = 29407 {
        /// The process.
        psn: ProcessSerialNumber,
    }
}

// ---------------------------------------------------------------- the Dock

request! {
    /// `SetUniversalOwner` (29201, 2 samples in `goal27-mig-dock`): make this connection the session's universal owner,
    /// which has every right on every window and is the only one that may send a [`PostBroadcastNotification`]. Dock is it.
    /// Reply: a status, 1002 for a process without the entitlement and 1000 while another connection is the universal owner.
    SetUniversalOwner = 29201
}

request! {
    /// `SetDockRectWithReason` (29446, 4 samples in `goal27-mig-dock`, no reply port): where the Dock is and why, which
    /// [`GetDockRectWithReason`] returns.
    #[derive(Copy)]
    SetDockRectWithReason = 29446 {
        /// The Dock's bounds in points: (46, 727, 1188, 73) in a sample.
        rect: Rect<f32, Desktop>,
        /// Why it has them: 5 in every sample.
        reason: DockReason,
        /// Which edge it is on: the bottom in every sample.
        orientation: DockOrientation,
    }
}

request! {
    /// `PostBroadcastNotification` (29322, 7 samples in `goal27-mig-dock`, no reply port): send a notification to every
    /// connection of the session. The status is 1000 for a sender that is not the [universal owner](SetUniversalOwner) and
    /// for a kind that is none of [`NotifyKind::BROADCASTS`].
    #[derive(Eq)]
    PostBroadcastNotification = 29322 {
        /// What it is about.
        kind: NotifyKind,
        /// What it carries, as sent: 4 bytes for 1200 and 1202, and 24 for 1201.
        payload: Vec<u8> as InlineBytes<MAX_BROADCAST>,
    }
}

request! {
    /// `InitialEnableOfDisplayUpdates` (29810, session port, 2 samples in `goal27-mig-dock`, no reply port): start showing
    /// what the windows draw, which WindowServer holds back when it starts. Only the first one in its lifetime does anything.
    /// The status is always 0.
    InitialEnableOfDisplayUpdates = 29810
}

// ---------------------------------------------------------------- questions answered from state

request! {
    /// `GetAppearanceTheme` (29376): the current appearance. Reply: [`GetAppearanceThemeReply`](super::GetAppearanceThemeReply).
    GetAppearanceTheme = 29376
}

request! {
    /// `GetSystemUIHasRTLDirection` (29641): whether the system UI is right to left.
    GetSystemUIHasRTLDirection = 29641
}

request! {
    /// `ServerMightHaveAcceleration` (29588): whether the server may draw with a GPU.
    ServerMightHaveAcceleration = 29588
}

request! {
    /// `GetSpaceManagementMode` (29555): whether Spaces are managed per display.
    GetSpaceManagementMode = 29555
}

request! {
    /// `GetDockRectWithReason` (29447): where the Dock is and why. The client's `SLSGetDockRectWithOrientation`.
    GetDockRectWithReason = 29447
}

request! {
    /// `GetMenuBarAutohideEnabled` (29374, 4 samples and 5 in `goal27-mig-dock`): whether the menu bar hides itself. Reply:
    /// [`BoolReply`](crate::window::BoolReply), false in every sample.
    GetMenuBarAutohideEnabled = 29374
}

// ---------------------------------------------------------------- session-wide queries

request! {
    /// `GetWindowServerTimebase` (29863): the server's `mach_timebase_info`.
    GetWindowServerTimebase = 29863
}

request! {
    /// `GetDebugOptions` (29803): the server's debug option bits.
    GetDebugOptions = 29803
}

request! {
    /// `SessionDeathWatchPort` (29004): a port that dies when the session ends.
    SessionDeathWatchPort = 29004
}

request! {
    /// `GetDevices` (29655): the input devices, as a serialized list. Reply: [`ArrayReply`](super::ArrayReply).
    GetDevices = 29655
}

request! {
    /// `GetDisplaySystemState` (32003): the display system's state, asked 2473 times in the four recordings.
    ///
    /// Request (simple, 40 bytes): NDR and the 64-bit seed of the state the client has cached. SkyLight's
    /// `get_current_display_system_state` sends `cached->seed` (0 when it has none; it is the value at wire offset 4 of
    /// the state it decoded) and, in the recordings, the seed is 0 in 43 requests and 8 in the other 2430. Reply
    /// ([`ArrayReply`](super::ArrayReply), 56 bytes): complex with one out-of-line region and its byte count. Recorded: the 43 with seed 0 got
    /// 2534 bytes (the serialized state, identical in the 23 whose region the dump kept), the other 2430 got address 0, size 0
    /// and count 0, meaning "unchanged". The client's decode: a reply whose region is empty returns its cached state, which
    /// is NULL when it has none, so with an empty answer it asks again on every use; a non-empty one is a
    /// [`DisplaySystemState`](super::display_state::DisplaySystemState).
    #[derive(Copy, Eq)]
    GetDisplaySystemState = 32003 {
        /// The client's cached seed: 0 in 43 requests and 8 in 2430.
        seed: DisplayStateSeed,
    }
}
