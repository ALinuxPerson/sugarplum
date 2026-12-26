//! The requests about the events of a window.

use sugarplum_models::{DesktopPoint, EventMask, OrderMode, WindowId};
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::request;

use super::FindWindowReply;

request! {
    /// `SetMouseFocusWindow` (29288): name the window that has the mouse.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 12.
    ///
    /// Calculator does this with its menu window when a menu opens. What the server uses it for is not understood.
    #[derive(Copy, Eq)]
    SetMouseFocusWindow = 29288 -> () {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `FindWindow` (29214): the front window under a point.
    ///
    /// - **Client:** `SLSFindWindowAndOwner`.
    /// - **Reply:** [`FindWindowReply`](super::FindWindowReply).
    /// - **Samples:** 7.
    #[derive(Copy, Eq)]
    FindWindow = 29214 -> FindWindowReply {
        /// Where to start, with [`relation`](Self::relation), or [`WindowId::NONE`] for the front, as in every sample.
        start: WindowId,
        /// [`OrderPlace::Below`](sugarplum_models::OrderPlace::Below) to leave out [`start`](Self::start) and the windows in
        /// front of it, or anything else to start at it. 1 in every sample.
        relation: OrderMode,
        /// The point.
        point: DesktopPoint,
        /// Not understood: 0 in every sample. The server passes it to the test of each window.
        flag_a: bool,
        /// Not understood: 0 in every sample. The server passes it to the test of each window.
        flag_b: bool,
    }
}

request! {
    /// `WindowRoutingRecordsForScreenLocation` (29604): who gets an event at a point.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a property list, see
    ///   [`routing_records`](super::routing_records), or status 1000 if there is no window at the point.
    /// - **Samples:** 45.
    #[derive(Copy, Eq)]
    WindowRoutingRecordsForScreenLocation = 29604 -> ArrayReply<Self> {
        /// The point.
        point: DesktopPoint,
    }
}

request! {
    /// `SetWindowEventMask` (29251): which events a window receives.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 159, with masks such as `0x5c08`, `0xee5cffde`, `0xee5cfffe` and `0xee5effde`.
    #[derive(Copy)]
    SetWindowEventMask = 29251 -> () {
        /// The window.
        wid: WindowId,
        /// The events the window receives.
        mask: EventMask,
    }
}

request! {
    /// `PackagesEnableWindowOcclusionNotifications` (29471): ask for occlusion notifications for a window.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 32, and the reply is false in all.
    #[derive(Copy)]
    PackagesEnableWindowOcclusionNotifications = 29471 -> bool {
        /// The window.
        wid: WindowId,
        /// Whether to enable them: 1 in every sample.
        enable: bool,
    }
}

request! {
    /// `WindowSetTrustedForObscuring` (29679): say that a window may cover others without counting as something that
    /// hides them.
    ///
    /// - **Reply:** none. The status is 1001 for a window that does not exist and 1002 for a process without the
    ///   entitlement.
    /// - **Samples:** 2 in `goal27-mig-dock`. Dock says it of one window.
    ///
    /// What it changes is not understood.
    #[derive(Copy, Eq)]
    WindowSetTrustedForObscuring = 29679 -> () {
        /// The window.
        wid: WindowId,
        /// Whether it is trusted, true in every sample.
        trusted: bool,
    }
}
