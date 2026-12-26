//! The requests about the order of the windows.

use sugarplum_models::{
    GroupOrdering, HostTime, OrderMode, ProcessSerialNumber, WindowId, WindowLevel,
};
use sugarplum_skylight_protocol_base::replies::WordsReply;
use sugarplum_skylight_protocol_base::request;

use super::{GetWindowLevelReply, OrderingGroupReply};

request! {
    /// `DoDeferredOrdering` (29368): finish a click whose ordering the server left to the app.
    ///
    /// - **Client:** `SLSDoDeferredOrdering(cid, wid, force, activate, time, event number, activation number)`.
    /// - **Request:** 68 bytes. The event's time is unaligned, at 52. The stub tests `force` and `activate` against 0
    ///   as whole words.
    /// - **Reply:** none: the client does not wait.
    /// - **Samples:** 29. `force` and the event number are 0 in all (the probe posts events without numbers), and the
    ///   activation number is 0 where `activate` is 0 and otherwise counts up (`0xa` to `0x16`).
    #[derive(Copy)]
    DoDeferredOrdering = 29368 -> () {
        /// The process serial number.
        psn: ProcessSerialNumber,
        /// `force`: the stub only tests it against 0. 0 in every sample.
        force: u32,
        /// `activate`: the stub only tests it against 0.
        activate: u32,
        /// The window.
        wid: WindowId,
        /// The event's time.
        event_time: HostTime,
        /// The event's number, 0 in every sample.
        event_number: i32,
        /// The event's activation number: 0 where `activate` is 0.
        activation_number: u32,
    }
}

request! {
    /// `OrderWindow` (29210): put a window above or below another, or take it off the screen.
    ///
    /// - **Client:** `SLSOrderWindow`.
    /// - **Reply:** a status: 1000 for a window that does not exist or that the sender may not order.
    /// - **Samples:** 5 in `goal27-mig-menu3`, the recording of Calculator's menu, all of a menu being taken off.
    #[derive(Copy, Eq)]
    OrderWindow = 29210 -> () {
        /// The window.
        wid: WindowId,
        /// Where to put it.
        mode: OrderMode,
        /// The window to place it against, or [`WindowId::NONE`].
        relative: WindowId,
    }
}

request! {
    /// `BlockWindowOrdering` (29367): hold back the ordering that a click left pending, if the request is newer than
    /// what the server has done.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word: 1 if it was held back
    ///   and 0 if not.
    /// - **Samples:** 2 in `goal27-mig-menu3`. The number is 0 in both, and so is the reply's word.
    #[derive(Copy, Eq)]
    BlockWindowOrdering = 29367 -> WordsReply<Self, 1> {
        /// The number the server compares with a counter of the session's.
        number: i32,
    }
}

request! {
    /// `SetWindowLevel` (29212): set a window's level.
    ///
    /// - **Client:** `SLSSetWindowLevel`.
    /// - **Reply:** none.
    /// - **Samples:** 8, all of level 24.
    #[derive(Copy)]
    SetWindowLevel = 29212 -> () {
        /// The window.
        wid: WindowId,
        /// The level.
        level: WindowLevel,
    }
}

request! {
    /// `GetWindowLevel` (29213): a window's level.
    ///
    /// - **Client:** `SLSGetWindowLevel`.
    /// - **Reply:** [`GetWindowLevelReply`](super::GetWindowLevelReply).
    /// - **Samples:** 283. The levels are 0, 20, 23, 24, 25, 2147483630, -2147483603, -2147483624 and -2147483626.
    #[derive(Copy)]
    GetWindowLevel = 29213 -> GetWindowLevelReply {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `WindowIsOrderedIn` (29511): whether a window is on screen.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 331.
    #[derive(Copy)]
    WindowIsOrderedIn = 29511 -> bool {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `GetWindowOrderingGroup` (29388): the windows that are ordered together with a window.
    ///
    /// - **Reply:** [`OrderingGroupReply`](super::OrderingGroupReply).
    /// - **Samples:** 88, and 12 in `goal27-mig-status-items`.
    #[derive(Copy, Eq)]
    GetWindowOrderingGroup = 29388 -> OrderingGroupReply {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `AddWindowToWindowOrderingGroup` (29393): attach a window to a parent, with which it is ordered from then on.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 28.
    #[derive(Copy, Eq)]
    AddWindowToWindowOrderingGroup = 29393 -> () {
        /// The window to attach.
        wid: WindowId,
        /// How it sits against the parent: above it in every sample.
        ordering: GroupOrdering,
        /// The parent.
        parent: WindowId,
    }
}

request! {
    /// `RemoveWindowFromWindowOrderingGroup` (29394): detach a window from its parent.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 60, and 4 in `goal27-mig-status-items`, also for windows with no parent.
    #[derive(Copy, Eq)]
    RemoveWindowFromWindowOrderingGroup = 29394 -> () {
        /// The window to detach.
        wid: WindowId,
    }
}

request! {
    /// `OrderFrontConditionally` (29369): put a window in front, by its name unless a newer ordering happened since the
    /// given time.
    ///
    /// - **Client:** `SLSOrderFrontConditionally(cid, wid, arg)`.
    /// - **Request:** a process serial number, the window, and a 64-bit event time in nanoseconds.
    /// - **Reply:** none.
    /// - **Samples:** 20. The high word of the serial number is 0 and the low word is the app's own (`0x2f02f` is
    ///   TextEdit's). The time is 0 at launch (`macos-internals/events-and-menus.md`).
    ///
    /// The server orders the window in front whatever the time.
    #[derive(Copy, Eq)]
    OrderFrontConditionally = 29369 -> () {
        /// The sender's process serial number.
        psn: ProcessSerialNumber,
        /// The window.
        wid: WindowId,
        /// The time of the event that led to the order, or 0 where none did, as at launch.
        event_time: HostTime,
    }
}

request! {
    /// `ReorderWindows` (29380): not understood beyond the name: what it reorders is not known.
    ///
    /// - **Request:** 24 bytes, no arguments.
    /// - **Reply:** none.
    /// - **Samples:** 6.
    ReorderWindows = 29380 -> ()
}
