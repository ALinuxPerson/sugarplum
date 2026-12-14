use std::ptr::null_mut;
use sugarplum_models::{BackingType, CgError, OrderPlace, WindowId, WindowLevel};
use sugarplum_skylight::window::{self, ShapeCoordinates, TagChange};
use sugarplum_sys::{
    cf, coregraphics,
    darwin::{Point, Raw, Rect, Size},
    quartzcore::CaContext,
};

use super::{logging::with_logging, skylight, write_out};

#[allow(unsafe_code)]
unsafe fn create(backing: i32, x: f32, y: f32, region: Raw, id: *mut u32) -> i32 {
    with_logging(|| {
        // SAFETY: the caller passes null or a live CGSRegion.
        let bounds = unsafe { coregraphics::region_bounds(region) };
        let Some(created) = skylight().create_window(
            BackingType(backing),
            Point {
                x: x.into(),
                y: y.into(),
            },
            bounds,
        ) else {
            return CgError::Failure.code();
        };
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(id, created.0) };
        0
    })
}

#[allow(unsafe_code)]
unsafe fn shape(id: u32, x: f32, y: f32, region: Raw, coordinates: ShapeCoordinates) -> i32 {
    with_logging(|| {
        // SAFETY: the caller passes null or a live CGSRegion.
        let bounds = unsafe { coregraphics::region_bounds(region) };
        skylight().shape_window(
            WindowId(id),
            bounds,
            Point {
                x: x.into(),
                y: y.into(),
            },
            coordinates,
        );
        0
    })
}

fn tag_bytes(bits: u32) -> usize {
    match bits {
        0 => 0,
        1..=7 => 4,
        _ => ((bits / 8) as usize).min(16),
    }
}

#[allow(unsafe_code)]
unsafe fn update_tags(id: u32, tags: *const u64, bits: u32, change: TagChange) -> i32 {
    if !tags.is_null() {
        // The private callers pass bit counts and may supply an unaligned
        // buffer. The byte view keeps the maximum read at two u64 words.
        // SAFETY: `tags` is non-null and holds `bits` bits, of which at most 128 are read.
        let bytes = unsafe { std::slice::from_raw_parts(tags.cast::<u8>(), tag_bytes(bits)) };
        skylight().update_window_tags(WindowId(id), bytes, change);
    }
    0
}

abi! {
    // Big Sur NSCGSStatusItemMark releases the transaction after commit.
    // Our window operations are immediate, but each transaction still needs
    // a distinct CF object with Create ownership.
    fn SLSTransactionCreate(_: u32) -> Raw {
        cf::dictionary(&[]).into_raw()
    }
    fn SLSTransactionSystemStatusBarRegisterSortedWindow(
        _: Raw, id: u32, _: i32, _: Raw, _: i32, _: i32, _: f32, _: u32
    ) -> i32 {
        with_logging(|| skylight().set_status_item(WindowId(id), true));
        0
    }
    fn SLSTransactionSystemStatusBarUnregisterWindow(_: Raw, id: u32) -> i32 {
        with_logging(|| skylight().set_status_item(WindowId(id), false));
        0
    }

    fn SLSNewWindow(_: u32, backing: i32, x: f32, y: f32, region: Raw, id: *mut u32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { create(backing, x, y, region, id) }
    }
    fn SLSNewWindowWithOpaqueShape(_: u32, backing: i32, region: Raw, _: Raw,
        _: u32, _: *const u64, x: f32, y: f32, _: u32, id: *mut u32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { create(backing, x, y, region, id) }
    }
    fn SLSNewWindowWithOpaqueShapeAndContext(_: u32, backing: i32, region: Raw, _: Raw,
        _: u32, _: *const u64, x: f32, y: f32, _: u32, id: *mut u32, _: Raw) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { create(backing, x, y, region, id) }
    }
    fn SLSOrderWindow(_: u32, id: u32, place: i32, relative: u32) -> i32 {
        with_logging(|| skylight().order_window(WindowId(id), OrderPlace::from(place), WindowId(relative)));
        0
    }
    fn SLSOrderWindowList(_: u32, ids: *const u32, places: *const i32,
        relatives: *const u32, count: u32) -> i32 {
        if count == 0 || ids.is_null() || places.is_null() || relatives.is_null() {
            return CgError::Failure.code();
        }
        // Big Sur 0x7fff24b4709e receives three parallel arrays of `count` 32-bit values.
        let count = count as usize;
        // SAFETY: the caller passes `count` window ids in a non-null array.
        let ids = unsafe { std::slice::from_raw_parts(ids, count) };
        // SAFETY: as above, for `count` placements.
        let places = unsafe { std::slice::from_raw_parts(places, count) };
        // SAFETY: as above, for `count` relative windows.
        let relatives = unsafe { std::slice::from_raw_parts(relatives, count) };
        with_logging(|| {
            for ((&id, &place), &relative) in ids.iter().zip(places).zip(relatives) {
                skylight().order_window(WindowId(id), OrderPlace::from(place), WindowId(relative));
            }
        });
        0
    }
    fn SLSOrderFrontConditionally(cid: u32, id: u32, _: u64) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { SLSOrderWindow(cid, id, 1, 0) }
    }
    fn SLSSetWindowTitle(_: u32, id: u32, title: Raw) -> i32 {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        let title = unsafe { cf::read_string(title) }.unwrap_or_default();
        with_logging(|| skylight().set_window_title(WindowId(id), &title));
        0
    }
    fn SLSMoveWindow(_: u32, id: u32, point: *const Point) -> i32 {
        // SAFETY: the pointer is null or points to the caller's value.
        with_logging(|| skylight().move_window(WindowId(id), unsafe { point.as_ref() }.copied()));
        0
    }
    fn SLSMoveWindowOnMatchingDisplayChangedSeed(cid: u32, id: u32, point: *const Point, _: u32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { SLSMoveWindow(cid, id, point) }
    }
    fn SLSGetWindowBounds(_: u32, id: u32, bounds: *mut Rect) -> i32 {
        let Some(rect) = with_logging(|| skylight().window_bounds(WindowId(id))) else {
            return CgError::Failure.code();
        };
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(bounds, rect) };
        0
    }
    fn SLSGetWindowSize(id: u32) -> Size {
        with_logging(|| skylight().window_bounds(WindowId(id))).map_or(window::DEFAULT_SIZE, |rect| rect.size)
    }
    fn SLSGetCurrentCursorLocation(_: u32, point: *mut Point) -> i32 {
        // Big Sur writes a CGPoint (two doubles).
        let position = with_logging(|| skylight().pointer_position()).unwrap_or_default();
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(point, position) };
        0
    }
    fn SLSFindWindowAndOwner(_: u32, _: u32, _: u32, _: u8, point: *const Point,
        local: *mut Point, wid: *mut u32, owner: *mut u32) -> i32 {
        // Big Sur 20G1443, 0x7fff24b47d12: CGPoint in/out and two 32-bit IDs.
        // SAFETY: the pointer is null or points to the caller's value.
        let Some(point) = (unsafe { point.as_ref() }).copied() else {
            return CgError::Failure.code();
        };
        let Some((id, connection, relative)) = with_logging(|| skylight().window_at(point)) else {
            return CgError::Failure.code();
        };
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(local, relative) };
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(wid, id.0) };
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(owner, connection.0) };
        0
    }
    fn SLSCurrentInputPointerPosition() -> Point {
        with_logging(|| skylight().pointer_position()).unwrap_or_default()
    }
    fn SLSReleaseWindow(_: u32, id: u32) -> i32 {
        with_logging(|| skylight().release_window(WindowId(id)));
        0
    }
    fn SLSSetWindowShape(_: u32, id: u32, x: f32, y: f32, region: Raw) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { shape(id, x, y, region, ShapeCoordinates::Screen) }
    }
    fn SLSSetWindowShapeWithWeighting(_: u32, id: u32, x: f32, y: f32, region: Raw, _: i32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { shape(id, x, y, region, ShapeCoordinates::Screen) }
    }
    fn SLSSetWindowShapeInWindowCoordinates(_: u32, id: u32, x: f32, y: f32, region: Raw) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { shape(id, x, y, region, ShapeCoordinates::Window) }
    }
    fn SLSShapeWindowInWindowCoordinates(_: u32, id: u32, region: Raw, _: Raw, _: Raw, _: i32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { shape(id, 0.0, 0.0, region, ShapeCoordinates::Window) }
    }
    fn SLSWindowIsOrderedIn(_: u32, id: u32, ordered: *mut u8) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(ordered, skylight().window_is_ordered(WindowId(id)).into()) };
        0
    }
    fn SLSGetWindowType(_: u32, id: u32, backing: *mut i32) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(backing, skylight().window_backing_type(WindowId(id)).0) };
        0
    }
    fn SLSGetWindowOpacity(_: u32, id: u32, opaque: *mut u8) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(opaque, skylight().window_opaque(WindowId(id)).into()) };
        0
    }
    fn SLSSetWindowOpacity(_: u32, id: u32, opaque: u8) -> i32 {
        skylight().set_window_opaque(WindowId(id), opaque != 0);
        0
    }
    fn SLSGetWindowLevel(_: u32, id: u32, level: *mut i32) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(level, skylight().window_level(WindowId(id)).0) };
        0
    }
    fn SLSSetWindowLevel(_: u32, id: u32, level: i32) -> i32 {
        skylight().set_window_level(WindowId(id), WindowLevel(level));
        0
    }
    fn SLSGetWindowResolution(_: u32, id: u32, resolution: *mut f64) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(resolution, skylight().window_resolution(WindowId(id))) };
        0
    }
    fn SLSSetWindowResolution(_: u32, id: u32, resolution: f64) -> i32 {
        skylight().set_window_resolution(WindowId(id), resolution);
        0
    }
    fn SLSGetWindowTags(_: u32, id: u32, tags: *mut u64, bits: u32) -> i32 {
        if !tags.is_null() {
            let value = skylight().window_tags(WindowId(id)).0;
            // SAFETY: `tags` is non-null with room for `bits` bits, of which at most 128 are written.
            unsafe { std::ptr::copy_nonoverlapping(value.as_ptr(), tags.cast::<u8>(), tag_bytes(bits)) };
        }
        0
    }
    fn SLSSetWindowTags(_: u32, id: u32, tags: *const u64, bits: u32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { update_tags(id, tags, bits, TagChange::Set) }
    }
    fn SLSClearWindowTags(_: u32, id: u32, tags: *const u64, bits: u32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { update_tags(id, tags, bits, TagChange::Clear) }
    }
    fn SLWindowContextCreate(_: u32, id: u32, _: Raw) -> Raw {
        with_logging(|| skylight().window_bitmap_context(WindowId(id))).map_or(null_mut(), cf::Object::into_raw)
    }
    fn SLSSetWindowLayerContext(_: u32, id: u32, context: Raw) -> i32 {
        // SAFETY: the caller passes null or a live CAContext.
        skylight().set_window_layer(WindowId(id), unsafe { CaContext::retain(context) });
        0
    }
    fn SLSFlushWindowContentRegion(_: u32, id: u32, _: Raw) -> i32 {
        with_logging(|| skylight().flush_window(WindowId(id)));
        0
    }
    fn SLSFlushWindow(cid: u32, id: u32, region: Raw) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { SLSFlushWindowContentRegion(cid, id, region) }
    }
    fn SLSReenableUpdateTokenWithSeed(_: u32, _: u32, seed: *mut u32) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(seed, 1) };
        with_logging(|| skylight().schedule_repaint());
        0
    }
}
