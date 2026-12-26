//! SkyLight's private calls about the windows of this process.
//!
//! The readback library asks them, and is also inserted into processes that never load SkyLight, so nothing links them. The
//! signatures match the Big Sur 20G1443 exports.

use euclid::{Rect, point2, size2};
use sugarplum_models::{ConnectionId, Desktop, PixelScale, ReturnCode, WindowId};

use crate::Unavailable;
use crate::darwin::Rect as CgRect;
use crate::late::late_bound;

late_bound! {
    get_window_bounds = c"SLSGetWindowBounds": unsafe extern "C" fn(u32, u32, *mut CgRect) -> i32;
    get_window_resolution = c"SLSGetWindowResolution": unsafe extern "C" fn(u32, u32, *mut f64) -> i32;
}

/// Why SkyLight did not say something about a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// SkyLight is not loaded.
    #[error(transparent)]
    Unavailable(#[from] Unavailable),
    /// SkyLight returned this status, such as 1000 for a window it does not know.
    #[error("SkyLight returned {}", .0.0)]
    Refused(ReturnCode),
}

/// Where a window of this process is on the desktop, in points (`SLSGetWindowBounds`, 0x7fff24b4b710). SkyLight answers from
/// its own record of the window, without asking WindowServer.
///
/// # Errors
///
/// If SkyLight is not loaded or does not know the window.
pub fn window_bounds(cid: ConnectionId, wid: WindowId) -> Result<Rect<f64, Desktop>, Error> {
    let get = get_window_bounds()?;
    let mut bounds = CgRect::default();
    // SAFETY: the pointer is valid for the write of a `CGRect`, and the rest is passed by value.
    let status = unsafe { get(cid.0, wid.0, &raw mut bounds) };
    accepted(status)?;
    let (origin, size) = (bounds.origin, bounds.size);
    Ok(Rect::new(
        point2(origin.x, origin.y),
        size2(size.width, size.height),
    ))
}

/// The resolution of a window of this process, in pixels per point (`SLSGetWindowResolution`). SkyLight asks WindowServer the
/// first time and keeps the answer.
///
/// # Errors
///
/// If SkyLight is not loaded or does not know the window.
pub fn window_resolution(cid: ConnectionId, wid: WindowId) -> Result<PixelScale, Error> {
    let get = get_window_resolution()?;
    let mut resolution = 0.0;
    // SAFETY: the pointer is valid for the write of a `double`, and the rest is passed by value.
    let status = unsafe { get(cid.0, wid.0, &raw mut resolution) };
    accepted(status)?;
    Ok(PixelScale::new(resolution))
}

const fn accepted(status: i32) -> Result<(), Error> {
    match status {
        0 => Ok(()),
        status => Err(Error::Refused(ReturnCode(status))),
    }
}
