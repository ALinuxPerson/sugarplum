//! The requests about the menu bar, and the enum that decodes them.

mod impls;

use sugarplum_models::{HostTime, SpaceId};
use sugarplum_skylight_protocol_base::body::{LossyText, MAX_NAME};
use sugarplum_skylight_protocol_base::fields::DisplayIdentifier;
use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::{calls, request};

use super::{GetRevealedMenuBarBoundsReply, MenuBar, MenuBarAttributes, MenuBarExistsReply};

calls! {
    /// A decoded routine about the menu bar.
    MenuBarCall -> MenuBarReply {
        MenuBars(SetMenuBars),
        InterruptMenuBar(InterruptMenuBarReveal),
        AutohideEnabled(GetMenuBarAutohideEnabled),
        MenuBarBounds(GetRevealedMenuBarBounds),
        ActiveMenuBarDisplay(SetActiveMenuBarDisplayIdentifier),
        MenuBarDisplay(CopyActiveMenuBarDisplayIdentifier),
        MenuBarExists(MenuBarExists),
        UsesRtlLayout(GetMenuBarUsesRTLLayoutOnDisplayLegacy),
    }
}

/// `SetMenuBars` (29490): the app's menu bars.
///
/// - **Client:** `SLSSetMenuBars`.
/// - **Request:** 112 bytes, complex: one out-of-line array of 116-byte bars, then the NDR record, the number of bars
///   and the attributes.
/// - **Reply:** none.
/// - **Samples:** 42, of which 32 have the array of bars.
#[derive(Clone, Debug, PartialEq)]
pub struct SetMenuBars {
    /// The bars: one in every sample.
    pub bars: Vec<MenuBar>,
    /// What applies to all of them.
    pub attributes: MenuBarAttributes,
}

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

request! {
    /// `GetMenuBarAutohideEnabled` (29374): whether the menu bar hides itself.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 4, and 5 in `goal27-mig-dock`. The reply is false in all.
    GetMenuBarAutohideEnabled = 29374 -> bool
}

request! {
    /// `GetRevealedMenuBarBounds` (29568): where the menu bar of a Space is when it is shown.
    ///
    /// - **Reply:** [`GetRevealedMenuBarBoundsReply`](super::GetRevealedMenuBarBoundsReply).
    /// - **Samples:** 3 in `goal27-mig-menu3`.
    #[derive(Copy, Eq)]
    GetRevealedMenuBarBounds = 29568 -> GetRevealedMenuBarBoundsReply {
        /// The Space.
        space: SpaceId,
    }
}

request! {
    /// `SetActiveMenuBarDisplayIdentifier` (29567): make the display with the menu the user opened the active one,
    /// whose bar is not dimmed.
    ///
    /// - **Request:** 88 bytes in every sample: the identifier is an inline string.
    /// - **Reply:** none.
    /// - **Samples:** 3 in `goal27-mig-menu3`.
    #[derive(Eq)]
    SetActiveMenuBarDisplayIdentifier = 29567 -> () {
        /// The display: [`DisplayUuid::MAIN`] in every sample.
        display: DisplayIdentifier as LossyText<MAX_NAME>,
        /// When it became active. The server ignores a request older than the last one it took.
        time: HostTime,
    }
}

request! {
    /// `CopyActiveMenuBarDisplayIdentifier` (29566): the display whose menu bar is the active one.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a property list that is its
    ///   UUID as a string ([`display_identifier`](super::display_identifier)), whose count is its length in bytes.
    /// - **Samples:** 1 in `goal27-mig-dock`.
    CopyActiveMenuBarDisplayIdentifier = 29566 -> ArrayReply<Self>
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
