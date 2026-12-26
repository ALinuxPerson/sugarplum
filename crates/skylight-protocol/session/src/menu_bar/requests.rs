//! The requests about the menu bar.

use sugarplum_skylight_protocol_base::request;

request! {
    /// `GetMenuBarAutohideEnabled` (29374): whether the menu bar hides itself.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 4, and 5 in `goal27-mig-dock`. The reply is false in all.
    GetMenuBarAutohideEnabled = 29374 -> bool
}
