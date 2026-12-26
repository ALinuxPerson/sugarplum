//! The replies to the requests about Spaces and managed displays.

mod helpers;
mod impls;

use sugarplum_models::{DesktopRect, SpaceId, SpaceType, SpaceUuid};
use sugarplum_skylight_protocol_base::reply;

use super::requests::{ManagedDisplayGetCurrentSpace, SpaceCreate, SpaceGetType};

pub use helpers::*;

/// The reply to [`SpaceCopyName`](super::SpaceCopyName): the Space's name.
///
/// - **Layout:** 44 bytes and the name with its NUL, padded to four: a status of 0 and the name as an inline string.
/// - **Samples:** 22, each of 48 bytes for an empty name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceCopyNameReply {
    /// The name. One too long for the server's buffer (0x400 bytes with the NUL) is cut where it is written.
    pub name: String,
}

reply! {
    /// The reply to [`SpaceGetType`](super::SpaceGetType): the Space's type.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the type.
    SpaceGetTypeReply for SpaceGetType, 40 bytes
    status body {
        /// The type.
        kind: SpaceType,
    }
}

reply! {
    /// The reply to [`ManagedDisplayGetCurrentSpace`](super::ManagedDisplayGetCurrentSpace): the Space the display shows.
    ///
    /// - **Layout:** 44 bytes: a status of 0 and the Space.
    ManagedDisplayGetCurrentSpaceReply for ManagedDisplayGetCurrentSpace, 44 bytes
    status body {
        /// The Space.
        space: SpaceId,
    }
}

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
