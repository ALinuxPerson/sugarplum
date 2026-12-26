//! The requests about the menu bar's status items, and the enum that decodes them.

use sugarplum_models::WindowId;
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::{calls, request};

use crate::replies::PreferredPositionReply;

calls! {
    /// A decoded question about the menu bar's status items.
    StatusBarCall -> StatusBarReply {
        PreferredPosition(SystemStatusBarGetWindowPreferredPosition),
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
    /// `CopySystemStatusBarMetrics` (29700): which displays have a status bar and how it looks on each.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a property list
    ///   ([`status_bar_metrics`](super::status_bar_metrics)), whose count is its length in bytes.
    /// - **Samples:** 11 in `goal27-mig-status-items`.
    CopySystemStatusBarMetrics = 29700 -> ArrayReply<Self>
}
