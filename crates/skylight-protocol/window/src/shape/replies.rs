//! The replies to the requests about the shape of a window.

mod impls;

use sugarplum_models::DesktopRect;

/// The reply to [`GetWindowShapeBounds`](super::GetWindowShapeBounds): the window's frame.
///
/// - **Layout:** 52 bytes: a status and four words, x and y as `i32`s and the width and height as `u32`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeBoundsReply {
    /// The window's frame on the desktop.
    pub rect: DesktopRect,
}
