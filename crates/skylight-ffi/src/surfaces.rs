//! CoreAnimation surface C ABI over `sugarplum_skylight::window`. Dock draws through
//! `CAContext` layer trees bound to window surfaces (CoreGraphics' `CGS*`
//! names re-export these `SLS*` functions).
//!
//! Each signature cites the Big Sur 20G1443 x86_64 dyld shared cache address.
//! All return a CGError: 0 success, 1000 failure, 1001 illegal argument.

use sugarplum_models::{
    CgError, ConnectionId, ContextId, OrderPlace, PixelScale, SurfaceId, SurfacePlace, WindowId,
};
use sugarplum_skylight::{surface, window::Binding};
use sugarplum_sys::darwin::{Raw, Rect};

use super::{logging::with_logging, skylight, write_out};

const MAX_WINDOW_LIST: i32 = 0x400;
/// `SLSOrderWindowListWithOperation`'s placement in front of every window.
const PLACE_FRONT: i32 = 2;

/// `SLSBindSurface`'s kind for a `CAContext`; kind 1 names a window.
const BIND_CONTEXT: i32 = 4;

const fn status(result: Result<(), surface::Error>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(_) => CgError::Failure.code(),
    }
}

macro_rules! debug {
    ($($fields:tt)*) => {
        with_logging(|| tracing::debug!($($fields)*))
    };
}

abi! {
    // Big Sur: (u32 cid, u32 *context_id, mach_port_t *port) -> i32; 0x7fff24b54027.
    // QuartzCore calls it with &impl->contextId and &impl->port and drops the
    // CAContext on a nonzero result. The real call returns `cid` for the
    // capability probe cid 0x21cef90; we return 1000 so QuartzCore stays local.
    fn SLSCreateLayerContext(cid: ConnectionId, context_id: *mut ContextId, port: *mut u32) -> i32 {
        if context_id.is_null() || port.is_null() {
            // SAFETY: the out-pointer is null or the caller's storage for this value.
            unsafe { write_out(context_id, ContextId::default()) };
            // SAFETY: the out-pointer is null or the caller's storage for this value.
            unsafe { write_out(port, 0) };
            return CgError::Failure.code();
        }
        // SAFETY: both pointers are non-null and QuartzCore passes its own fields.
        let incoming = unsafe { context_id.read() };
        let assigned = if incoming != ContextId::default() {
            incoming
        } else {
            ContextId(skylight().next_context_id())
        };
        // SAFETY: as above.
        unsafe { context_id.write(assigned) };
        // SAFETY: as above.
        unsafe { port.write(0) };
        debug!(cid = cid.0, incoming = incoming.0, assigned = assigned.0, "SLSCreateLayerContext");
        0
    }
    // Big Sur: (u32 cid, u32 wid, u32 *sid) -> i32; 0x7fff24b4e2c1.
    fn SLSAddSurface(cid: ConnectionId, wid: WindowId, surface: *mut SurfaceId) -> i32 {
        if surface.is_null() {
            return CgError::Failure.code();
        }
        let id = with_logging(|| skylight().add_surface(wid));
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(surface, id.unwrap_or(SurfaceId::NONE)) };
        debug!(cid = cid.0, wid = wid.0, sid = id.map_or(0, |id| id.0), "SLSAddSurface");
        status(id.map(drop))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid) -> i32; 0x7fff24b4e91e.
    fn SLSRemoveSurface(cid: ConnectionId, wid: WindowId, surface: SurfaceId) -> i32 {
        debug!(cid = cid.0, wid = wid.0, sid = surface.0, "SLSRemoveSurface");
        status(with_logging(|| skylight().remove_surface(wid, surface)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, CGRect bounds) -> i32; 0x7fff24b504f3.
    // The 32-byte CGRect is passed by value on the stack. Bounds are
    // window-relative with a top-left origin, in points.
    fn SLSSetSurfaceBounds(cid: ConnectionId, wid: WindowId, surface: SurfaceId, bounds: Rect) -> i32 {
        debug!(cid = cid.0, wid = wid.0, sid = surface.0, ?bounds, "SLSSetSurfaceBounds");
        status(with_logging(|| skylight().set_surface_bounds(wid, surface, bounds)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, CGRect *out) -> i32; 0x7fff24b50602.
    fn SLSGetSurfaceBounds(_: ConnectionId, wid: WindowId, surface: SurfaceId, out: *mut Rect) -> i32 {
        match with_logging(|| skylight().surface_bounds(wid, surface)) {
            Ok(bounds) => {
                // SAFETY: the out-pointer is null or the caller's storage for this value.
                unsafe { write_out(out, bounds) };
                0
            }
            Err(_) => CgError::Failure.code(),
        }
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, bool opaque) -> i32; 0x7fff24b50e4e.
    fn SLSSetSurfaceOpacity(cid: ConnectionId, wid: WindowId, surface: SurfaceId, opaque: u8) -> i32 {
        debug!(cid = cid.0, wid = wid.0, sid = surface.0, opaque, "SLSSetSurfaceOpacity");
        status(with_logging(|| skylight().set_surface_opaque(wid, surface, opaque != 0)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, uint8_t *out) -> i32; 0x7fff24b50efa.
    fn SLSGetSurfaceOpacity(_: ConnectionId, wid: WindowId, surface: SurfaceId, out: *mut u8) -> i32 {
        match with_logging(|| skylight().surface_opaque(wid, surface)) {
            Ok(opaque) => {
                // SAFETY: the out-pointer is null or the caller's storage for this value.
                unsafe { write_out(out, u8::from(opaque)) };
                0
            }
            Err(_) => CgError::Failure.code(),
        }
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, double scale in xmm0) -> i32; 0x7fff24b550ce.
    fn SLSSetSurfaceResolution(cid: ConnectionId, wid: WindowId, surface: SurfaceId, scale: f64) -> i32 {
        debug!(cid = cid.0, wid = wid.0, sid = surface.0, scale, "SLSSetSurfaceResolution");
        status(with_logging(|| skylight().set_surface_resolution(wid, surface, PixelScale::new(scale))))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, double *out) -> i32; 0x7fff24b55252.
    fn SLSGetSurfaceResolution(_: ConnectionId, wid: WindowId, surface: SurfaceId, out: *mut f64) -> i32 {
        match with_logging(|| skylight().surface_resolution(wid, surface)) {
            Ok(scale) => {
                // SAFETY: the out-pointer is null or the caller's storage for this value.
                unsafe { write_out(out, scale.get()) };
                0
            }
            Err(_) => CgError::Failure.code(),
        }
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, CFStringRef key, CFTypeRef value) -> i32; 0x7fff24b4e590.
    // Accepted and ignored.
    fn SLSSetSurfaceProperty(cid: ConnectionId, wid: WindowId, surface: SurfaceId, key: Raw, _: Raw) -> i32 {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        let key = unsafe { sugarplum_sys::cf::read_string(key) };
        debug!(cid = cid.0, wid = wid.0, sid = surface.0, ?key, "SLSSetSurfaceProperty ignored");
        0
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, i32 kind, i32 flags, u32 target) -> i32; 0x7fff24b4ef13.
    // Kind 4 binds the CAContext with id `target`; 0 unbinds. Kind 1 names a window.
    fn SLSBindSurface(cid: ConnectionId, wid: WindowId, surface: SurfaceId, kind: i32, flags: i32, target: u32) -> i32 {
        debug!(cid = cid.0, wid = wid.0, sid = surface.0, kind, flags, target, "SLSBindSurface");
        let binding = if kind == BIND_CONTEXT {
            Binding::Context(ContextId(target))
        } else {
            Binding::Unsupported { kind, target }
        };
        status(with_logging(|| skylight().bind_surface(wid, surface, binding)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, i32 place, u32 relative) -> i32; 0x7fff24b4f67b.
    // Place 1 is above `relative` (0 is topmost), -1 below it (0 is bottommost), 0 orders out.
    fn SLSOrderSurface(cid: ConnectionId, wid: WindowId, surface: SurfaceId, place: i32, relative: SurfaceId) -> i32 {
        debug!(cid = cid.0, wid = wid.0, sid = surface.0, place, relative = relative.0, "SLSOrderSurface");
        let Ok(place) = SurfacePlace::try_from(place) else {
            return CgError::Failure.code();
        };
        status(with_logging(|| skylight().order_surface(wid, surface, place, relative)))
    }
    // Big Sur: (u32 cid, const u32 *wids, i32 place, u32 relative, i32 count) -> i32; 0x7fff24b4738c.
    // Place 2 becomes place 1 relative to 0. One window is SLSOrderWindow.
    fn SLSOrderWindowListWithOperation(_: ConnectionId, ids: *const WindowId, place: i32,
        relative: WindowId, count: i32) -> i32 {
        // Mode 3 and the other refused modes return 1001 below, after the argument checks.
        let order = OrderPlace::try_from(place);
        let (place, relative) = if place == PLACE_FRONT {
            (Ok(OrderPlace::Above), WindowId::NONE)
        } else {
            (order, relative)
        };
        if ids.is_null() || count == 0 {
            return CgError::Failure.code();
        }
        if !(0..=MAX_WINDOW_LIST).contains(&count) {
            return CgError::IllegalArgument.code();
        }
        let Ok(place) = place else {
            return CgError::IllegalArgument.code();
        };
        // SAFETY: the caller passes `count` window ids in a non-null array.
        let ids = unsafe { std::slice::from_raw_parts(ids, count as usize) };
        with_logging(|| {
            for &id in ids {
                skylight().order_window(id, place, relative);
            }
        });
        0
    }
}
