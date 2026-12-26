//! The surface requests, and the enum that decodes them.

mod helpers;
mod impls;

use euclid::Rect;
use sugarplum_models::{OrderMode, PixelScale, SurfaceId, WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::{calls, request};

use super::SurfaceContent;
use crate::replies::AddSurfaceReply;

calls! {
    /// A decoded surface routine.
    SurfaceCall -> SurfaceReply {
        Add(AddSurface),
        Remove(RemoveSurface),
        RemoveAll(RemoveAllSurfaces),
        Bind(BindSurface),
        Order(OrderSurface),
        Shape(ShapeSurfaceInline),
        SetOpacity(SetSurfaceOpacity),
        SetResolution(SetSurfaceResolution),
    }
}

request! {
    /// `AddSurface` (29290): give a window another surface, which is not ordered in and shows nothing yet.
    ///
    /// - **Reply:** [`AddSurfaceReply`](super::AddSurfaceReply), or status 1000 for a window the connection may not
    ///   change.
    /// - **Samples:** 7 in `goal27-mig-dock`.
    #[derive(Copy, Eq)]
    AddSurface = 29290 -> AddSurfaceReply {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `RemoveSurface` (29291): remove a surface.
    ///
    /// - **Reply:** a status: 1000 for a window the connection may not change and 0 for a surface that the window does
    ///   not have.
    /// - **Samples:** none.
    #[derive(Copy, Eq)]
    RemoveSurface = 29291 -> () {
        /// The window.
        wid: WindowId,
        /// The surface.
        surface: SurfaceId,
    }
}

request! {
    /// `RemoveAllSurfaces` (29292): remove every surface of a window.
    ///
    /// - **Reply:** a status: 1000 for a window the connection may not change.
    /// - **Samples:** none.
    #[derive(Copy, Eq)]
    RemoveAllSurfaces = 29292 -> () {
        /// The window.
        wid: WindowId,
    }
}

/// `BindSurface` (29293): what a surface shows.
///
/// - **Request:** 52 bytes.
/// - **Reply:** a status: 1000 for a window the connection may not change, 1001 for a surface that the window does not
///   have and for content that does not exist, and 1004 for a window that cannot be shown in another one.
/// - **Samples:** 7 in `goal27-mig-dock`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindSurface {
    /// The window.
    pub wid: WindowId,
    /// The surface.
    pub surface: SurfaceId,
    /// What it shows. Its kind is before the flags on the wire, and its id after them.
    pub content: SurfaceContent,
    /// Not understood: 0 in every sample.
    pub flags: u32,
}

request! {
    /// `OrderSurface` (29295): put a surface above or below another of its window, or take it out.
    ///
    /// - **Reply:** none. The status is 0 whatever the server makes of it.
    /// - **Samples:** 7 in `goal27-mig-dock`.
    #[derive(Copy, Eq)]
    OrderSurface = 29295 -> () {
        /// The window.
        wid: WindowId,
        /// The surface.
        surface: SurfaceId,
        /// Where to. The server knows [`Out`](sugarplum_models::OrderPlace::Out),
        /// [`Above`](sugarplum_models::OrderPlace::Above) and [`Below`](sugarplum_models::OrderPlace::Below), and does
        /// nothing for any other.
        place: OrderMode,
        /// The surface it goes above or below, or 0 for all of them.
        relative: SurfaceId,
    }
}

/// `ShapeSurfaceInline` (29300): where a surface is in its window.
///
/// - **Client:** `SLSSetSurfaceBounds` and `SLSSetSurfaceShape`.
/// - **Request:** 60 bytes and the region's.
/// - **Reply:** none.
/// - **Samples:** 7 in `goal27-mig-dock`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeSurfaceInline {
    /// The window.
    pub wid: WindowId,
    /// The surface.
    pub surface: SurfaceId,
    /// Its bounds. The width and height are signed on the wire.
    pub bounds: Rect<i32, WindowLocal>,
    /// The part of the bounds that is drawn, or `None` (no bytes, as in every sample) for all of it.
    pub shape: Option<Region<WindowLocal>>,
}

request! {
    /// `SetSurfaceOpacity` (29304): whether a surface has no alpha channel.
    ///
    /// - **Reply:** none. The status is 0 whatever the server makes of it.
    /// - **Samples:** 7 in `goal27-mig-dock`.
    #[derive(Copy, Eq)]
    SetSurfaceOpacity = 29304 -> () {
        /// The window.
        wid: WindowId,
        /// The surface.
        surface: SurfaceId,
        /// Whether it is opaque: false in every sample.
        opaque: bool,
    }
}

request! {
    /// `SetSurfaceResolution` (29481): how many pixels of a surface make a point.
    ///
    /// - **Reply:** none. The status is 0 whatever the server makes of it.
    /// - **Samples:** none.
    ///
    /// Dock sends it on a display with a scale of 2.
    #[derive(Copy)]
    SetSurfaceResolution = 29481 -> () {
        /// The window.
        wid: WindowId,
        /// The surface.
        surface: SurfaceId,
        /// An `f32` on the wire. 0 is for 1, and a value that is not from 1 to 16 changes nothing.
        resolution: PixelScale,
    }
}
