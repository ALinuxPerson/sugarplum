//! The requests about cursors.

mod helpers;
mod impls;

use euclid::{Point2D, Size2D};
use sugarplum_models::{ConnectionId, Desktop};
use sugarplum_skylight_protocol_base::body::Name;
use sugarplum_skylight_protocol_base::request;

use super::{CursorImage, GetCursorScaleReply};

request! {
    /// `ForceWaitCursorActive` (29327): turn the wait cursor of the connection on or off.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 6 in `goal27-mig-menu3`, all off.
    #[derive(Copy, Eq)]
    ForceWaitCursorActive = 29327 -> () {
        /// Whether it is on.
        active: bool,
    }
}

request! {
    /// `IsCursorRegistered` (29329): whether a cursor name is registered.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 24: `com.apple.coregraphics.Arrow` is true in 16 and `com.apple.coregraphics.IBeam` in 4, and
    ///   `com.apple.cursor.34` is false in 3 and true in 1.
    #[derive(Eq)]
    IsCursorRegistered = 29329 -> bool {
        /// The cursor's name.
        name: String as Name,
    }
}

request! {
    /// `SetRegisteredCursor` (29328): make a registered cursor the current one.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 70.
    #[derive(Eq)]
    SetRegisteredCursor = 29328 -> () {
        /// The cursor's name.
        name: String as Name,
    }
}

/// `RegisterCursorImages` (29493): give a cursor a name, for [`SetRegisteredCursor`] to use it by.
///
/// - **Client:** `SLSRegisterCursorWithImages`, whose arguments the flags are.
/// - **Request:** complex: the pixels are out of line.
/// - **Reply:** [`RegisterCursorImagesReply`](super::RegisterCursorImagesReply), or status 1001 for an image that is
///   not inside the pixels.
/// - **Samples:** 3, and 1 in `goal27-mig-dock`.
///
/// A cursor that had the name is replaced.
#[derive(Clone, Debug, PartialEq)]
pub struct RegisterCursorImages {
    /// The cursor's name, such as `com.apple.cursor.13`. One without a name is not registered.
    pub name: String,
    /// Whether the name is for every connection and outlives this one: true in every sample. Otherwise it is for this
    /// connection alone.
    pub for_session: bool,
    /// Whether the connection takes the cursor at once: true in every sample.
    pub make_current: bool,
    /// Its size in points.
    pub size: Size2D<f32, Desktop>,
    /// The point of it that is at the pointer.
    pub hot_spot: Point2D<f32, Desktop>,
    /// How many frames it has: 1 in every sample.
    pub frames: u32,
    /// How long each frame is shown, in seconds: 0 in every sample.
    pub frame_duration: f32,
    /// Its drawings: at 1 and 2 pixels to a point in every sample.
    pub images: Vec<CursorImage>,
    /// The pixels of all images, four bytes each.
    pub pixels: Vec<u8>,
}

request! {
    /// `ShowCursor` (29817): undo one `HideCursor` of a connection, or all of them.
    ///
    /// - **Request:** session port.
    /// - **Reply:** none. The status is always 0.
    /// - **Samples:** 6 in `goal27-mig-menu3`.
    ///
    /// The server counts a connection's hides.
    #[derive(Copy, Eq)]
    ShowCursor = 29817 -> () {
        /// The connection. Nothing is done for 0 or one that does not exist.
        cid: ConnectionId,
        /// Whether to forget every hide, instead of one: true in every sample.
        force: bool,
    }
}

request! {
    /// `ObscureCursor` (29818): hide the cursor until the pointer moves, as an app does while the user types.
    ///
    /// - **Request:** session port.
    /// - **Reply:** a status: 1001 for connection 0 and one that does not exist.
    /// - **Samples:** 100, and the status is 0 in all.
    #[derive(Copy, Eq)]
    ObscureCursor = 29818 -> () {
        /// The connection that asks. Nothing is hidden for one that may not set the cursor.
        cid: ConnectionId,
    }
}

request! {
    /// `GetCursorScale` (29335): how much larger than normal the user has made the cursor.
    ///
    /// - **Reply:** [`GetCursorScaleReply`](super::GetCursorScaleReply).
    /// - **Samples:** 3, and 1 in `goal27-mig-dock`.
    GetCursorScale = 29335 -> GetCursorScaleReply
}
