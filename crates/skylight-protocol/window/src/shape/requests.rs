//! The requests about the shape of a window.

mod helpers;
mod impls;

use sugarplum_models::{WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::body::{InlineRegion, Name, OutOfLine};
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::request;

use super::ShapeBoundsReply;
use helpers::MAX_INLINE_REGION;

request! {
    /// `GetWindowShapeBounds` (29259): the bounds of a window's frame on the desktop.
    ///
    /// - **Reply:** [`ShapeBoundsReply`](super::ShapeBoundsReply).
    /// - **Samples:** 207: `0 0 0 0` before the first shape, and `840 60 232 321` after a move and a shape.
    #[derive(Copy)]
    GetWindowShapeBounds = 29259 -> ShapeBoundsReply {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `SetWindowOpaqueShape` (29225): the part of a window that is opaque.
    ///
    /// - **Request:** complex, one out-of-line region: the window and the region's byte count.
    /// - **Reply:** none.
    /// - **Samples:** 172. The region is `80000000 2 7fffffff` (12 bytes, empty) in 124 and a 68-byte one (a rectangle
    ///   with rounded corners) in 48.
    ///
    /// Stored on the window; what the renderer does with it is not decided.
    #[derive(Eq)]
    SetWindowOpaqueShape = 29225 -> () {
        /// The window.
        wid: WindowId,
        /// The opaque part, in window coordinates.
        shape: Region<WindowLocal> as OutOfLine,
    }
}

request! {
    /// `SetWindowEventShape` (29425): the part of a window that receives events.
    ///
    /// - **Request:** the same layout as [`SetWindowOpaqueShape`].
    /// - **Reply:** none.
    /// - **Samples:** 56. The regions extend four points beyond the window on every side (`-4 -4` to the window size
    ///   plus 4), which is the resize margin AppKit asks for.
    ///
    /// Stored on the window.
    #[derive(Eq)]
    SetWindowEventShape = 29425 -> () {
        /// The window.
        wid: WindowId,
        /// The event shape, in window coordinates.
        shape: Region<WindowLocal> as OutOfLine,
    }
}

/// `ShapeWindow` (29442): set a window's shape.
///
/// - **Request:** complex, two out-of-line regions: the window, two words, and the byte counts of the regions. The
///   first region is the shape in window coordinates.
/// - **Reply:** a status.
/// - **Samples:** 92. The shape starts at 0 0 in all (`0 0 326 215`, `0 0 232 321`, `0 0 1280 24`), and the window
///   keeps its origin. The second region is empty (size 0) in all. The two words are (5, 1) in 84 and (1, 0) in 8;
///   neither is understood.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeWindow {
    /// The window.
    pub wid: WindowId,
    /// The shape in window coordinates: it starts at 0 0 in every sample.
    pub shape: Region<WindowLocal>,
    /// Not understood: 1 or 5.
    pub mode: u32,
    /// Not understood: 0, or 1 once.
    pub flag: bool,
}

/// `SetWindowCornerMask` (29227): the mask that rounds a window's corners.
///
/// - **Request:** 104 bytes, complex, one out-of-line region that is the mask: the window, the region's byte count,
///   three more words and four doubles, carried as bytes.
/// - **Reply:** none.
/// - **Samples:** 16. The three words are `0x17`, `0x17`, `0xf` in 8, and the third is `0xf` in all. The doubles are
///   two pairs of equal values in 12, and all four differ in the other 4.
///
/// Stored as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetWindowCornerMask {
    /// The window.
    pub wid: WindowId,
    /// The body after the byte count, as sent.
    pub parameters: Vec<u8>,
    /// The out-of-line mask.
    pub mask: Vec<u8>,
}

request! {
    /// `SetWindowRegionInline` (29462): set a named region of a window, with the region inline.
    ///
    /// - **Request:** the window, the name as an inline string and the region as a byte count and the bytes of
    ///   [`sugarplum_skylight_protocol_base::formats::region`].
    /// - **Reply:** none.
    /// - **Samples:** 221, of `kPkgDragRegion`, `kPkgButtonRegion` and `kPkgActivationRegion`.
    ///
    /// Stored on the window.
    #[derive(Eq)]
    SetWindowRegionInline = 29462 -> () {
        /// The window.
        wid: WindowId,
        /// The region's name.
        name: String as Name,
        /// The region, in window coordinates (the `kPkg...` regions: the buttons at 7 6 to 61 22 in a title bar).
        region: Region<WindowLocal> as InlineRegion<MAX_INLINE_REGION>,
    }
}

request! {
    /// `DeleteWindowRegion` (29355): remove a named region.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 447, of the names of [`SetWindowRegionInline`] and of `kCGSSpecialCommandRegion`, which no
    ///   request sets.
    #[derive(Eq)]
    DeleteWindowRegion = 29355 -> () {
        /// The window.
        wid: WindowId,
        /// The region's name.
        name: String as Name,
    }
}
