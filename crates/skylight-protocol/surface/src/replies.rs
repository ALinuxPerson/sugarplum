//! The replies to the surface requests.

use sugarplum_models::SurfaceId;
use sugarplum_skylight_protocol_base::reply;

use super::requests::AddSurface;

reply! {
    /// The reply to [`AddSurface`](super::AddSurface): the new surface.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the surface.
    AddSurfaceReply for AddSurface, 40 bytes
    status body {
        /// The new surface, whose number no other surface of the session has.
        surface: SurfaceId,
    }
}
