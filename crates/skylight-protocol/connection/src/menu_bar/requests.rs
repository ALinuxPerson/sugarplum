//! The requests about the menu bar.

use sugarplum_skylight_protocol_base::request;

request! {
    /// `InterruptMenuBarReveal` (29628): stop the animation that shows a hidden menu bar.
    ///
    /// - **Request:** 24 bytes, no arguments.
    /// - **Reply:** none.
    /// - **Samples:** 6 in `goal27-mig-status-items`.
    ///
    /// The meaning is from the name.
    InterruptMenuBarReveal = 29628 -> ()
}
