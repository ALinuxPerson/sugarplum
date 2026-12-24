//! The replies to the requests about Spaces and managed displays.

mod base;
mod impls;

use sugarplum_models::DesktopRect;

pub use base::*;

/// The reply to [`GetRevealedMenuBarBounds`](super::GetRevealedMenuBarBounds), 68 bytes: a status that is always 0 and a rectangle of four `f64`s, which are
/// not aligned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetRevealedMenuBarBoundsReply {
    /// The bar, or `None` for a Space that does not exist: `CGRectNull`, whose origin is infinite and whose size is 0.
    pub bounds: Option<DesktopRect>,
}
