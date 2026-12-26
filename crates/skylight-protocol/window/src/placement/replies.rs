//! The replies to the requests about the place of a window.

mod helpers;
mod impls;

use euclid::Transform2D;
use sugarplum_models::{Desktop, DesktopRect, DisplayUuid, WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::reply;

use super::{CopyManagedDisplayForWindow, SnappingEdges};

pub use helpers::*;

/// The reply to [`GetWindowTransform`](super::GetWindowTransform): the transform the request asked for.
///
/// - **Layout:** 64 bytes: a status, the options and the transform as six `f32`s in the order of a `CGAffineTransform`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowTransformReply {
    /// The window's main transform, from desktop points to the window's; the options are 0. The one of a window at rest is
    /// the translation by minus the window's origin.
    Main(Transform2D<f32, Desktop, WindowLocal>),
    /// The transform stored for a placement: options 0 and the identity if there is none.
    Stored {
        /// Not understood: the options the transform was set with, as sent.
        options: u32,
        /// From a point of the picture to the point of the window that is shown there, as it was sent.
        transform: Transform2D<f32, WindowLocal, WindowLocal>,
    },
}

/// The reply to [`GetWindowMovementGroup`](super::GetWindowMovementGroup): the windows attached to the one asked about.
///
/// - **Layout:** 56 bytes, complex: the window ids as an out-of-line array of `u32`s, then a word that is the array's
///   length in bytes.
/// - **Samples:** 218: an empty array in 206 and one window in 12. In the 6 of those 12 whose region the dump kept, the
///   window is the one that [`AddWindowToWindowMovementGroup`](super::AddWindowToWindowMovementGroup) attached to the one
///   asked about (0x49 gives 0x4b, 0x4a gives 0x4c).
///
/// The window itself is not in the reply, and neither are those attached to the ones that are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovementGroupReply {
    /// The windows, in the order they were attached.
    pub windows: Vec<WindowId>,
}

reply! {
    /// The reply to [`CopyManagedDisplayForWindow`](super::CopyManagedDisplayForWindow): the window's display.
    ///
    /// - **Layout:** 52 bytes: a status of 0 and the display's UUID.
    /// - **Samples:** 8. Every byte of the UUID is `0xff` in all, which means no managed display, as far as the samples go.
    CopyManagedDisplayForWindowReply for CopyManagedDisplayForWindow, 52 bytes
    status body {
        /// The display.
        display: DisplayUuid,
    }
}

/// A rectangle a window can snap to, and at which edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnappingRect {
    /// The rectangle: a window's, or the Dock's.
    pub rect: DesktopRect,
    /// Its edges: all four in every sample. The server leaves out those of a partly covered window that something covers.
    pub edges: SnappingEdges,
}

/// The reply to [`GetWindowSnappingRects2`](super::GetWindowSnappingRects2): the rectangles and displays the window can
/// snap to, and its frame.
///
/// - **Layout:** 96 bytes, 40 for each rectangle and 32 for each display: a status of 0, the rectangles, their edges,
///   how many there are, the displays, how many there are, and the window's frame. Each list has its length in front,
///   the edges have their own, and a rectangle is four `f64`s that are not aligned.
/// - **Samples:** 4, each of 208 bytes for two rectangles and one display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetWindowSnappingRects2Reply {
    /// The rectangles.
    pub rects: Vec<SnappingRect>,
    /// How many rectangles there are, with those the request had no room for.
    pub total_rects: u64,
    /// The displays' frames.
    pub screens: Vec<DesktopRect>,
    /// How many displays there are, with those the request had no room for.
    pub total_screens: u64,
    /// The window's own frame, or `None` if it does not exist: the bits of all four are 1 then, and there is no rectangle.
    pub bounds: Option<DesktopRect>,
}
