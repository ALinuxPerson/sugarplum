//! The replies to the requests about the menu bar.

mod helpers;
mod impls;

use sugarplum_models::DesktopRect;
use sugarplum_skylight_protocol_base::reply;

use super::MenuBarExists;

pub use helpers::*;

/// The reply to [`GetRevealedMenuBarBounds`](super::GetRevealedMenuBarBounds): where the menu bar is.
///
/// - **Layout:** 68 bytes: a status that is always 0 and a rectangle of four `f64`s, which are not aligned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetRevealedMenuBarBoundsReply {
    /// The bar, or `None` for a Space that does not exist: `CGRectNull`, whose origin is infinite and whose size is 0.
    pub bounds: Option<DesktopRect>,
}

reply! {
    /// The reply to [`MenuBarExists`](super::MenuBarExists): whether the session has a menu bar.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and a boolean, which is a whole word here.
    MenuBarExistsReply for MenuBarExists, 40 bytes
    status body {
        /// Whether it does: true in both samples.
        exists: bool,
    }
}
