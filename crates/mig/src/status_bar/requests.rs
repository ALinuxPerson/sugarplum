//! The requests about the menu bar and its status items, and the enum that decodes them.

use sugarplum_models::WindowId;

use crate::body::{LossyText, MAX_NAME};
use crate::macros::{calls, request};
use crate::spaces::DisplayIdentifier;

calls! {
    /// A decoded question about the menu bar or its status items.
    StatusBarCall {
        PreferredPosition(SystemStatusBarGetWindowPreferredPosition),
        MenuBarExists(MenuBarExists),
        UsesRtlLayout(GetMenuBarUsesRTLLayoutOnDisplayLegacy),
        Metrics(CopySystemStatusBarMetrics),
    }
}

request! {
    /// `SystemStatusBarGetWindowPreferredPosition` (29274, 13 samples): how far from the right end of the bar a status item
    /// wants to be. Reply: [`PreferredPositionReply`](super::PreferredPositionReply), or status 1001 for a window that does not
    /// exist or is no status item.
    #[derive(Copy, Eq)]
    SystemStatusBarGetWindowPreferredPosition = 29274 {
        /// The item's window.
        wid: WindowId,
    }
}

request! {
    /// `MenuBarExists` (29370, 2 samples): whether the session has a menu bar. Reply:
    /// [`MenuBarExistsReply`](super::MenuBarExistsReply).
    MenuBarExists = 29370
}

request! {
    /// `GetMenuBarUsesRTLLayoutOnDisplayLegacy` (29639, 7 samples of 80 bytes): whether the menu bar of a display is laid out
    /// from right to left. Reply: [`BoolReply`](crate::window::BoolReply), false in every sample, or status 1001 for a display
    /// that does not exist.
    #[derive(Eq)]
    GetMenuBarUsesRTLLayoutOnDisplayLegacy = 29639 {
        /// The display: [`DisplayUuid::MAIN`](sugarplum_models::DisplayUuid::MAIN) in every sample.
        display: DisplayIdentifier as LossyText<MAX_NAME>,
    }
}

request! {
    /// `CopySystemStatusBarMetrics` (29700, 11 samples): which displays have a status bar and how it looks on each. Reply:
    /// [`ArrayReply`](crate::session::ArrayReply) of a property list ([`status_bar_metrics`](super::status_bar_metrics)), whose
    /// count is its length in bytes.
    CopySystemStatusBarMetrics = 29700
}
