//! CoreAnimation surface C ABI over `a4d_skylight::window`. Dock draws through
//! `CAContext` layer trees bound to window surfaces (CoreGraphics' `CGS*`
//! names re-export these `SLS*` functions).
//!
//! Each signature cites the Big Sur 20G1443 x86_64 dyld shared cache address.
//! All return a CGError: 0 success, 1000 failure, 1001 illegal argument.

use a4d_skylight::window;
use a4d_sys::darwin::{Raw, Rect};
use std::sync::atomic::{AtomicU32, Ordering};
use sugarplum_models::{CgError, OrderPlace, SurfaceId, SurfacePlace, WindowId};

use super::{logging::with_logging, write_out};

const MAX_WINDOW_LIST: i32 = 0x400;

static NEXT_CONTEXT_ID: AtomicU32 = AtomicU32::new(1);

fn status(ok: bool) -> i32 {
    if ok { 0 } else { CgError::Failure.code() }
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
            unsafe {
                write_out(context_id, 0);
                write_out(port, 0);
            }
            return CgError::Failure.code();
        }
        // SAFETY: both pointers are non-null and QuartzCore passes its own fields.
        let (incoming, assigned) = unsafe {
            let incoming = context_id.read();
            let assigned = if incoming != 0 {
                incoming
            } else {
                NEXT_CONTEXT_ID.fetch_add(1, Ordering::Relaxed).max(1)
            };
            context_id.write(assigned);
            port.write(0);
            (incoming, assigned)
        };
        debug!(cid, incoming, assigned, "SLSCreateLayerContext");
        0
    }
    // Big Sur: (u32 cid, u32 wid, u32 *sid) -> i32; 0x7fff24b4e2c1.
    fn SLSAddSurface(cid: u32, wid: u32, surface: *mut u32) -> i32 {
        if surface.is_null() {
            return CgError::Failure.code();
        }
        let id = with_logging(|| window::add_surface(WindowId(wid)));
        unsafe { write_out(surface, id.unwrap_or(SurfaceId::NONE).0) };
        debug!(cid, wid, sid = id.map_or(0, |id| id.0), "SLSAddSurface");
        status(id.is_some())
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid) -> i32; 0x7fff24b4e91e.
    fn SLSRemoveSurface(cid: u32, wid: u32, surface: u32) -> i32 {
        debug!(cid, wid, sid = surface, "SLSRemoveSurface");
        status(with_logging(|| window::remove_surface(WindowId(wid), SurfaceId(surface))))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, CGRect bounds) -> i32; 0x7fff24b504f3.
    // The 32-byte CGRect is passed by value on the stack. Bounds are
    // window-relative with a top-left origin, in points.
    fn SLSSetSurfaceBounds(cid: u32, wid: u32, surface: u32, bounds: Rect) -> i32 {
        debug!(cid, wid, sid = surface, ?bounds, "SLSSetSurfaceBounds");
        status(with_logging(|| window::set_surface_bounds(WindowId(wid), SurfaceId(surface), bounds)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, CGRect *out) -> i32; 0x7fff24b50602.
    fn SLSGetSurfaceBounds(_: u32, wid: u32, surface: u32, out: *mut Rect) -> i32 {
        match with_logging(|| window::surface_bounds(WindowId(wid), SurfaceId(surface))) {
            Some(bounds) => {
                unsafe { write_out(out, bounds) };
                0
            }
            None => CgError::Failure.code(),
        }
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, bool opaque) -> i32; 0x7fff24b50e4e.
    fn SLSSetSurfaceOpacity(cid: u32, wid: u32, surface: u32, opaque: u8) -> i32 {
        debug!(cid, wid, sid = surface, opaque, "SLSSetSurfaceOpacity");
        status(with_logging(|| window::set_surface_opaque(WindowId(wid), SurfaceId(surface), opaque != 0)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, uint8_t *out) -> i32; 0x7fff24b50efa.
    fn SLSGetSurfaceOpacity(_: u32, wid: u32, surface: u32, out: *mut u8) -> i32 {
        match with_logging(|| window::surface_opaque(WindowId(wid), SurfaceId(surface))) {
            Some(opaque) => {
                unsafe { write_out(out, u8::from(opaque)) };
                0
            }
            None => CgError::Failure.code(),
        }
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, double scale in xmm0) -> i32; 0x7fff24b550ce.
    fn SLSSetSurfaceResolution(cid: u32, wid: u32, surface: u32, scale: f64) -> i32 {
        debug!(cid, wid, sid = surface, scale, "SLSSetSurfaceResolution");
        status(with_logging(|| window::set_surface_resolution(WindowId(wid), SurfaceId(surface), scale)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, double *out) -> i32; 0x7fff24b55252.
    fn SLSGetSurfaceResolution(_: u32, wid: u32, surface: u32, out: *mut f64) -> i32 {
        match with_logging(|| window::surface_resolution(WindowId(wid), SurfaceId(surface))) {
            Some(scale) => {
                unsafe { write_out(out, scale) };
                0
            }
            None => CgError::Failure.code(),
        }
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, CFStringRef key, CFTypeRef value) -> i32; 0x7fff24b4e590.
    // Accepted and ignored.
    fn SLSSetSurfaceProperty(cid: u32, wid: u32, surface: u32, key: Raw, _: Raw) -> i32 {
        let key = unsafe { a4d_sys::cf::read_string(key) };
        debug!(cid, wid, sid = surface, ?key, "SLSSetSurfaceProperty ignored");
        0
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, i32 kind, i32 flags, u32 target) -> i32; 0x7fff24b4ef13.
    // Kind 4 binds the CAContext with id `target`; 0 unbinds. Kind 1 names a window.
    fn SLSBindSurface(cid: u32, wid: u32, surface: u32, kind: i32, flags: i32, target: u32) -> i32 {
        debug!(cid, wid, sid = surface, kind, flags, target, "SLSBindSurface");
        status(with_logging(|| window::bind_surface(WindowId(wid), SurfaceId(surface), kind, target)))
    }
    // Big Sur: (u32 cid, u32 wid, u32 sid, i32 place, u32 relative) -> i32; 0x7fff24b4f67b.
    // Place 1 is above `relative` (0 is topmost), -1 below it (0 is bottommost), 0 orders out.
    fn SLSOrderSurface(cid: u32, wid: u32, surface: u32, place: i32, relative: u32) -> i32 {
        debug!(cid, wid, sid = surface, place, relative, "SLSOrderSurface");
        let Ok(place) = SurfacePlace::try_from(place) else {
            return CgError::Failure.code();
        };
        let (surface, relative) = (SurfaceId(surface), SurfaceId(relative));
        status(with_logging(|| window::order_surface(WindowId(wid), surface, place, relative)))
    }
    // Big Sur: (u32 cid, const u32 *wids, i32 place, u32 relative, i32 count) -> i32; 0x7fff24b4738c.
    // Place 2 becomes place 1 relative to 0. One window is SLSOrderWindow.
    fn SLSOrderWindowListWithOperation(_: u32, ids: *const u32, place: i32,
        relative: u32, count: i32) -> i32 {
        let (place, relative) = if place == 2 {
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
        with_logging(|| {
            for i in 0..count as usize {
                // SAFETY: the caller passes `count` window ids.
                let id = unsafe { ids.add(i).read() };
                window::order(WindowId(id), place, relative);
            }
        });
        0
    }
}
