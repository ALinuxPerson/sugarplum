//! The replies to the requests about Spaces and managed displays.

mod base;
mod impls;

use sugarplum_models::{DesktopRect, SpaceId, SpaceType, SpaceUuid};
use sugarplum_skylight_protocol_base::reply;

use super::requests::SpaceCreate;

pub use base::*;

reply! {
    /// The reply to [`SpaceCreate`](super::SpaceCreate): the new Space.
    ///
    /// - **Layout:** 44 bytes: a status of 0 and the Space.
    SpaceCreateReply for SpaceCreate, 44 bytes
    status body {
        /// The new Space.
        space: SpaceId,
    }
}

/// A Space as [`managed_displays`] describes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManagedSpace {
    /// The Space.
    pub id: SpaceId,
    /// Its type.
    pub kind: SpaceType,
    /// Its UUID, which the first user Space does not have.
    pub uuid: Option<SpaceUuid>,
}

/// The reply to [`GetRevealedMenuBarBounds`](super::GetRevealedMenuBarBounds): where the menu bar is.
///
/// - **Layout:** 68 bytes: a status that is always 0 and a rectangle of four `f64`s, which are not aligned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetRevealedMenuBarBoundsReply {
    /// The bar, or `None` for a Space that does not exist: `CGRectNull`, whose origin is infinite and whose size is 0.
    pub bounds: Option<DesktopRect>,
}
