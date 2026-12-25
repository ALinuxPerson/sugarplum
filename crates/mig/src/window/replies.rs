//! The replies to the window requests, and the reply types that other modules share.

mod base;
mod impls;

use euclid::Transform2D;
use sugarplum_models::{
    ColorSpaceId, ConnectionId, Desktop, DesktopRect, PixelScale, WindowId, WindowLocal,
    WindowPoint,
};

use super::SnappingEdges;
use super::requests::CreateWindow;
use crate::macros::reply;

pub use base::*;

/// A reply that is a status and `N` words, for the request `R`, where `N` is the routine's own
/// ([`WordsRoutine::REPLY_WORDS`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordsReply<R: WordsRoutine, const N: usize> {
    /// The words after the status.
    pub words: [u32; N],
    request: std::marker::PhantomData<R>,
}

/// A window under a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundWindow {
    /// The window.
    pub wid: WindowId,
    /// The connection that owns it, or 0.
    pub owner: ConnectionId,
    /// The point in the window's coordinates.
    pub point: WindowPoint,
}

/// The reply to [`FindWindow`](super::FindWindow), 52 bytes: a status of 0, the point, the window and its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FindWindowReply(
    /// The window, or `None` for none: window 0 of connection 0, with the least `i32` for both coordinates.
    pub Option<FoundWindow>,
);

/// The reply to [`GetWindowResolution`](super::GetWindowResolution) (40 bytes): a status and the scale as an `f32` (1.0 in 10 of 10).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolutionReply {
    /// Backing pixels per point.
    pub resolution: PixelScale,
}

/// The reply to [`GetWindowShapeBounds`](super::GetWindowShapeBounds) (52 bytes): a status and four words, x and y as `i32`s and the width and height as
/// `u32`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeBoundsReply {
    /// The window's frame on the desktop.
    pub rect: DesktopRect,
}

/// The reply to [`GetWindowTransform`](super::GetWindowTransform) (64 bytes): a status, the options and the transform as six
/// `f32`s in the order of a `CGAffineTransform`.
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

/// The reply to [`WindowIsOrderedIn`](super::WindowIsOrderedIn) and [`GetWindowHasAlpha`](super::GetWindowHasAlpha) and
/// [`PackagesEnableWindowOcclusionNotifications`](super::PackagesEnableWindowOcclusionNotifications): a status and a one-byte boolean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoolReply<R> {
    /// The value.
    pub value: bool,
    request: std::marker::PhantomData<R>,
}

/// The reply to [`GetWindowMovementGroup`](super::GetWindowMovementGroup) (56 bytes, complex): the window ids as an out-of-line array of
/// `u32`s, then a word that is the array's length in bytes. Recorded in the four recordings: an empty array in 206
/// of 218 replies and one window in 12. In the 6 of those 12 whose region the dump kept, the window is not the one asked
/// about (0x49 gives 0x4b, 0x4a gives 0x4c). Which windows join a group is not known: the server answers the empty group,
/// provisionally.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovementGroupReply {
    /// The windows.
    pub windows: Vec<WindowId>,
}

reply! {
    /// The reply to [`CreateWindow`](super::CreateWindow) (68 bytes, complex): a send right to a memory entry, then the window id, the owner's
    /// connection id, a word that is `0x30007` in 80 of 80 and not
    /// understood, a word that comes from the window (1 in 80 of 80, probably its resolution as an integer), and the
    /// color space identifier (`0xdf7d28d9`, the same number `GetWindowColorProfile` answers). The memory entry is 0x28
    /// bytes of the window's state, made with `mach_make_memory_entry_64`; what is in it is not known.
    CreateWindowReply for CreateWindow, 68 bytes
    ports {
        /// The memory entry the relay makes, as the relay's handle.
        state: MoveSend,
    }
    body {
        /// The new window.
        wid: WindowId,
        /// The connection that owns it.
        connection: ConnectionId,
        /// Not understood: `0x30007`.
        unknown: u32,
        /// Recorded constant 1.
        one: u32,
        /// The color space identifier.
        color_space: ColorSpaceId,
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

/// The reply to [`GetWindowSnappingRects2`](super::GetWindowSnappingRects2), 208 bytes for two rectangles and one display:
/// a status of 0, the rectangles, their edges, how many there are, the displays, how many there are, and the window's
/// frame. Each list has its length in front, the edges have their own, and a rectangle is four `f64`s that are not aligned.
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
