//! CoreAnimation surface C ABI over `sugarplum_skylight::window`. Dock draws through
//! `CAContext` layer trees bound to window surfaces (CoreGraphics' `CGS*`
//! names re-export these `SLS*` functions).
//!
//! Each signature cites the Big Sur 20G1443 x86_64 dyld shared cache address.
//! All return a CGError: 0 success, 1000 failure, 1001 illegal argument.

use sugarplum_models::{CgError, ContextId, OrderPlace, SurfaceId, SurfacePlace, WindowId};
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
    fn SLSCreateLayerContext(cid: u32, context_id: *mut u32, port: *mut u32) -> i32 {
        if context_id.is_null() || port.is_null() {
            // SAFETY: the out-pointer is null or the caller's storage for this value.
            unsafe { write_out(context_id, 0) };
            // SAFETY: the out-pointer is null or the caller's storage for this value.
            unsafe { write_out(port, 0) };
            return CgError::Failure.code();
        }
        // SAFETY: both pointers are non-null and QuartzCore passes its own fields.
        let incoming = unsafe { context_id.read() };
        let assigned = if incoming != 0 {
            incoming
        } else {
            skylight().next_context_id()
        };
        // SAFETY: as above.
        unsafe { context_id.write(assigned) };
        // SAFETY: as above.
        unsafe { port.write(0) };
        debug!(cid, incoming, assigned, "SLSCreateLayerContext");
        0
    }
    // Big Sur: (u32 cid, u32 wid, u32 *sid) -> i32; 0x7fff24b4e2c1.
    fn SLSAddSurface(cid: u32, wid: u32, surface: *mut u32) -> i32 {
        if surface.is_null() {
            return CgError::Failure.code();
        }
        let id = with_logging(|| skylight().add_surface(WindowId(wid)));
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(surface, id.unwrap_or(SurfaceId::NONE).0) };
        debug!(cid, wid, sid = id.map_or(0, |id| id.0), "SLSAddSurface");
        status(id.map(drop))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid) -> i32; 0x7fff24b4e91e.
    fn SLSRemoveSurface(cid: u32, wid: u32, surface: u32) -> i32 {
        debug!(cid, wid, sid = surface, "SLSRemoveSurface");
        status(with_logging(|| skylight().remove_surface(WindowId(wid), SurfaceId(surface))))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, CGRect bounds) -> i32; 0x7fff24b504f3.
    // The 32-byte CGRect is passed by value on the stack. Bounds are
    // window-relative with a top-left origin, in points.
    fn SLSSetSurfaceBounds(cid: u32, wid: u32, surface: u32, bounds: Rect) -> i32 {
        debug!(cid, wid, sid = surface, ?bounds, "SLSSetSurfaceBounds");
        status(with_logging(|| skylight().set_surface_bounds(WindowId(wid), SurfaceId(surface), bounds)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, CGRect *out) -> i32; 0x7fff24b50602.
    fn SLSGetSurfaceBounds(_: u32, wid: u32, surface: u32, out: *mut Rect) -> i32 {
        match with_logging(|| skylight().surface_bounds(WindowId(wid), SurfaceId(surface))) {
            Ok(bounds) => {
                // SAFETY: the out-pointer is null or the caller's storage for this value.
                unsafe { write_out(out, bounds) };
                0
            }
            Err(_) => CgError::Failure.code(),
        }
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, bool opaque) -> i32; 0x7fff24b50e4e.
    fn SLSSetSurfaceOpacity(cid: u32, wid: u32, surface: u32, opaque: u8) -> i32 {
        debug!(cid, wid, sid = surface, opaque, "SLSSetSurfaceOpacity");
        status(with_logging(|| skylight().set_surface_opaque(WindowId(wid), SurfaceId(surface), opaque != 0)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, uint8_t *out) -> i32; 0x7fff24b50efa.
    fn SLSGetSurfaceOpacity(_: u32, wid: u32, surface: u32, out: *mut u8) -> i32 {
        match with_logging(|| skylight().surface_opaque(WindowId(wid), SurfaceId(surface))) {
            Ok(opaque) => {
                // SAFETY: the out-pointer is null or the caller's storage for this value.
                unsafe { write_out(out, u8::from(opaque)) };
                0
            }
            Err(_) => CgError::Failure.code(),
        }
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, double scale in xmm0) -> i32; 0x7fff24b550ce.
    fn SLSSetSurfaceResolution(cid: u32, wid: u32, surface: u32, scale: f64) -> i32 {
        debug!(cid, wid, sid = surface, scale, "SLSSetSurfaceResolution");
        status(with_logging(|| skylight().set_surface_resolution(WindowId(wid), SurfaceId(surface), scale)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, double *out) -> i32; 0x7fff24b55252.
    fn SLSGetSurfaceResolution(_: u32, wid: u32, surface: u32, out: *mut f64) -> i32 {
        match with_logging(|| skylight().surface_resolution(WindowId(wid), SurfaceId(surface))) {
            Ok(scale) => {
                // SAFETY: the out-pointer is null or the caller's storage for this value.
                unsafe { write_out(out, scale) };
                0
            }
            Err(_) => CgError::Failure.code(),
        }
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, CFStringRef key, CFTypeRef value) -> i32; 0x7fff24b4e590.
    // Accepted and ignored.
    fn SLSSetSurfaceProperty(cid: u32, wid: u32, surface: u32, key: Raw, _: Raw) -> i32 {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        let key = unsafe { sugarplum_sys::cf::read_string(key) };
        debug!(cid, wid, sid = surface, ?key, "SLSSetSurfaceProperty ignored");
        0
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, i32 kind, i32 flags, u32 target) -> i32; 0x7fff24b4ef13.
    // Kind 4 binds the CAContext with id `target`; 0 unbinds. Kind 1 names a window.
    fn SLSBindSurface(cid: u32, wid: u32, surface: u32, kind: i32, flags: i32, target: u32) -> i32 {
        debug!(cid, wid, sid = surface, kind, flags, target, "SLSBindSurface");
        let binding = if kind == BIND_CONTEXT {
            Binding::Context(ContextId(target))
        } else {
            Binding::Unsupported { kind, target }
        };
        status(with_logging(|| skylight().bind_surface(WindowId(wid), SurfaceId(surface), binding)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, i32 place, u32 relative) -> i32; 0x7fff24b4f67b.
    // Place 1 is above `relative` (0 is topmost), -1 below it (0 is bottommost), 0 orders out.
    fn SLSOrderSurface(cid: u32, wid: u32, surface: u32, place: i32, relative: u32) -> i32 {
        debug!(cid, wid, sid = surface, place, relative, "SLSOrderSurface");
        let Ok(place) = SurfacePlace::try_from(place) else {
            return CgError::Failure.code();
        };
        let (surface, relative) = (SurfaceId(surface), SurfaceId(relative));
        status(with_logging(|| skylight().order_surface(WindowId(wid), surface, place, relative)))
    }
    // Big Sur: (u32 cid, const u32 *wids, i32 place, u32 relative, i32 count) -> i32; 0x7fff24b4738c.
    // Place 2 becomes place 1 relative to 0. One window is SLSOrderWindow.
    fn SLSOrderWindowListWithOperation(_: u32, ids: *const u32, place: i32,
        relative: u32, count: i32) -> i32 {
        let (place, relative) = if place == PLACE_FRONT {
            (OrderPlace::Above, WindowId::NONE)
        } else {
            (OrderPlace::from(place), WindowId(relative))
        };
        if ids.is_null() || count == 0 {
            return CgError::Failure.code();
        }
        if !(0..=MAX_WINDOW_LIST).contains(&count) {
            return CgError::IllegalArgument.code();
        }
        // SAFETY: the caller passes `count` window ids in a non-null array.
        let ids = unsafe { std::slice::from_raw_parts(ids, count as usize) };
        with_logging(|| {
            for &id in ids {
                skylight().order_window(WindowId(id), place, relative);
            }
        });
        0
    }
}
