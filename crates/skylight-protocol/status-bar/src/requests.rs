//! The requests about the menu bar and its status items, and the enum that decodes them.

use sugarplum_models::WindowId;
use sugarplum_skylight_protocol_base::body::{LossyText, MAX_NAME};
use sugarplum_skylight_protocol_base::fields::DisplayIdentifier;
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::{calls, request};

use crate::replies::{MenuBarExistsReply, PreferredPositionReply};

calls! {
    /// A decoded question about the menu bar or its status items.
    StatusBarCall -> StatusBarReply {
        PreferredPosition(SystemStatusBarGetWindowPreferredPosition),
        MenuBarExists(MenuBarExists),
        UsesRtlLayout(GetMenuBarUsesRTLLayoutOnDisplayLegacy),
        Metrics(CopySystemStatusBarMetrics),
    }
}

request! {
    /// `SystemStatusBarGetWindowPreferredPosition` (29274): how far from the right end of the bar a status item wants
    /// to be.
    ///
    /// - **Reply:** [`PreferredPositionReply`](super::PreferredPositionReply), or status 1001 for a window that does
    ///   not exist or is no status item.
    /// - **Samples:** 13 in `goal27-mig-status-items`.
    #[derive(Copy, Eq)]
    SystemStatusBarGetWindowPreferredPosition = 29274 -> PreferredPositionReply {
        /// The item's window.
        wid: WindowId,
    }
}

request! {
    /// `MenuBarExists` (29370): whether the session has a menu bar.
    ///
    /// - **Reply:** [`MenuBarExistsReply`](super::MenuBarExistsReply).
    /// - **Samples:** 2 in `goal27-mig-status-items`.
    MenuBarExists = 29370 -> MenuBarExistsReply
}

request! {
    /// `GetMenuBarUsesRTLLayoutOnDisplayLegacy` (29639): whether the menu bar of a display is laid out from right to
    /// left.
    ///
    /// - **Request:** 80 bytes in every sample.
    /// - **Reply:** a boolean, or status 1001 for a display that
    ///   does not exist.
    /// - **Samples:** 7 in `goal27-mig-status-items`. The reply is false in all.
    #[derive(Eq)]
    GetMenuBarUsesRTLLayoutOnDisplayLegacy = 29639 -> bool {
        /// The display: [`DisplayUuid::MAIN`](sugarplum_models::DisplayUuid::MAIN) in every sample.
        display: DisplayIdentifier as LossyText<MAX_NAME>,
    }
}

request! {
    /// `CopySystemStatusBarMetrics` (29700): which displays have a status bar and how it looks on each.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a property list
    ///   ([`status_bar_metrics`](super::status_bar_metrics)), whose count is its length in bytes.
    /// - **Samples:** 11 in `goal27-mig-status-items`.
    CopySystemStatusBarMetrics = 29700 -> ArrayReply<Self>
}
