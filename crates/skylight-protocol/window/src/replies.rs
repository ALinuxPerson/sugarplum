//! The replies to the window requests.

mod base;
mod impls;

use euclid::Transform2D;
use sugarplum_models::{
    ColorSpaceId, ConnectionId, Desktop, DesktopRect, DisplayUuid, PixelScale, WindowId,
    WindowLevel, WindowLocal, WindowPoint, WindowTags,
};
use sugarplum_skylight_protocol_base::reply;

use super::SnappingEdges;
use super::requests::{
    CopyManagedDisplayForWindow, CreateWindow, GetWindowColorProfile, GetWindowLevel,
    GetWindowOwner, GetWindowRightHolder, GetWindowTags,
};

pub use base::*;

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

/// The reply to [`FindWindow`](super::FindWindow): the window under the point.
///
/// - **Layout:** 52 bytes: a status of 0, the point, the window and its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FindWindowReply(
    /// The window, or `None` for none: window 0 of connection 0, with the least `i32` for both coordinates.
    pub Option<FoundWindow>,
);

/// The reply to [`GetWindowResolution`](super::GetWindowResolution): the window's backing scale.
///
/// - **Layout:** 40 bytes: a status and the scale as an `f32`.
/// - **Samples:** 40, and the scale is 1.0 in all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolutionReply {
    /// Backing pixels per point.
    pub resolution: PixelScale,
}

/// The reply to [`GetWindowShapeBounds`](super::GetWindowShapeBounds): the window's frame.
///
/// - **Layout:** 52 bytes: a status and four words, x and y as `i32`s and the width and height as `u32`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeBoundsReply {
    /// The window's frame on the desktop.
    pub rect: DesktopRect,
}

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

/// The reply to [`GetWindowMovementGroup`](super::GetWindowMovementGroup): the windows of the group.
///
/// - **Layout:** 56 bytes, complex: the window ids as an out-of-line array of `u32`s, then a word that is the array's
///   length in bytes.
/// - **Samples:** 218: an empty array in 206 and one window in 12. In the 6 of those 12 whose region the dump kept, the
///   window is not the one asked about (0x49 gives 0x4b, 0x4a gives 0x4c).
///
/// Which windows join a group is not known: the server answers the empty group, provisionally.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovementGroupReply {
    /// The windows.
    pub windows: Vec<WindowId>,
}

/// The reply to [`GetWindowOrderingGroup`](super::GetWindowOrderingGroup): the windows of the group.
///
/// - **Layout:** 56 bytes, complex: the window ids as an out-of-line array of `u32`s, then a word that is the array's
///   length in bytes.
/// - **Samples:** 88, and 12 in `goal27-mig-status-items`, which are all empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderingGroupReply {
    /// The whole group of the window, itself included, from the top one to the bottom one. Nothing for a window in no group.
    pub windows: Vec<WindowId>,
}

reply! {
    /// The reply to [`CreateWindow`](super::CreateWindow): the new window and a memory entry with its state.
    ///
    /// - **Layout:** 68 bytes, complex: a send right to the memory entry, then the window id, the owner's connection
    ///   id, a word that is not understood, a word that comes from the window (probably its resolution as an integer)
    ///   and the color space identifier.
    /// - **Samples:** 80. The word that is not understood is `0x30007`, and the one after it 1, in all. The color space
    ///   is `0xdf7d28d9`, the same number `GetWindowColorProfile` answers.
    ///
    /// The memory entry is 0x28 bytes of the window's state, made with `mach_make_memory_entry_64`; what is in it is
    /// not known.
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

reply! {
    /// The reply to [`GetWindowLevel`](super::GetWindowLevel): the window's level.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the level as an `i32`.
    GetWindowLevelReply for GetWindowLevel, 40 bytes
    status body {
        /// The level.
        level: WindowLevel,
    }
}

reply! {
    /// The reply to [`GetWindowTags`](super::GetWindowTags): the window's tags.
    ///
    /// - **Layout:** 44 bytes: a status of 0 and the low 64 tag bits, low word first.
    GetWindowTagsReply for GetWindowTags, 44 bytes
    status body {
        /// The tags. Only the low 64 are sent, as in every message.
        tags: WindowTags,
    }
}

reply! {
    /// The reply to [`GetWindowColorProfile`](super::GetWindowColorProfile): the window's color space.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the identifier.
    GetWindowColorProfileReply for GetWindowColorProfile, 40 bytes
    status body {
        /// The color space's identifier.
        color_space: ColorSpaceId,
    }
}

reply! {
    /// The reply to [`GetWindowRightHolder`](super::GetWindowRightHolder): who has the right.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the connection.
    GetWindowRightHolderReply for GetWindowRightHolder, 40 bytes
    status body {
        /// The connection that has it.
        holder: ConnectionId,
    }
}

reply! {
    /// The reply to [`GetWindowOwner`](super::GetWindowOwner): the window's owner.
    ///
    /// - **Layout:** 48 bytes: a status of 0, the owner, the access bits and the sharing state.
    /// - **Samples:** 810. The access bits are `0x10000` and the sharing state is 1 in all.
    GetWindowOwnerReply for GetWindowOwner, 48 bytes
    status body {
        /// The connection that owns it, 0 for WindowServer's own.
        owner: ConnectionId,
        /// What the caller may do with the window.
        access: u32,
        /// The window's sharing state.
        sharing: u32,
    }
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
