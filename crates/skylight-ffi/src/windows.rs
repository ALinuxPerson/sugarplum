use std::ptr::null_mut;
use std::sync::atomic::{AtomicU64, Ordering};
use sugarplum_models::{
    BackingType, CgError, ConnectionId, OrderPlace, WindowId, WindowLevel, WindowTags,
    activation_tag,
};
use sugarplum_protocol::FadeProperty;
use sugarplum_skylight::window::{self, ShapeCoordinates, TagChange};
use sugarplum_sys::{
    cf, coregraphics,
    darwin::{Point, Raw, Rect, Size},
    quartzcore::CaContext,
};

use super::{logging::with_logging, skylight, write_out};

fn tag_bytes(bits: u32) -> usize {
    match bits {
        0 => 0,
        1..=7 => 4,
        _ => ((bits / 8) as usize).min(16),
    }
}

/// The fade property a `SLSSetWindowProperty` key and value set, if it is one. `flag` is the value as a
/// CFBoolean (missing counts as false) and `seconds` as a CFNumber. HIToolbox sets `FadeDuration` to
/// 0.236 and `FadeOnOrderOut` to true before it orders a menu out, and back to false after.
fn fade_property(key: &str, flag: Option<bool>, seconds: Option<f64>) -> Option<FadeProperty> {
    match key {
        "FadeOnOrderOut" => Some(FadeProperty::OnOrderOut(flag.unwrap_or(false))),
        "FadeDuration" => {
            // Over a minute is not a fade; clamp so the conversion is exact.
            let millis = (seconds? * 1000.0).round().clamp(0.0, 60_000.0);
            Some(FadeProperty::DurationMs(millis as u32))
        }
        _ => None,
    }
}

/// Diagnostic only: how many times each export that asks WindowServer for the pointer has been
/// called, so a poll loop shows in `sugarplum_skylight::input_trace` without a line per call.
static CURSOR_LOCATION_CALLS: AtomicU64 = AtomicU64::new(0);
static POINTER_POSITION_CALLS: AtomicU64 = AtomicU64::new(0);

/// Log the first call of an export that asks for the pointer, then every 50th, with the count.
fn trace_pointer_request(function: &'static str, calls: &AtomicU64) {
    let count = calls.fetch_add(1, Ordering::Relaxed) + 1;
    if count == 1 || count.is_multiple_of(50) {
        with_logging(|| {
            tracing::debug!(
                target: "sugarplum_skylight::input_trace",
                function,
                count,
                "pointer position requested"
            );
        });
    }
}

/// The order mode a transaction stores: Big Sur's `SLSTransactionOrderWindow` keeps only the low byte of its
/// `mode` argument, so -1 (below) may arrive as 255 and still mean below.
fn transaction_order_place(mode: i32) -> OrderPlace {
    OrderPlace::from(i32::from(mode.to_le_bytes()[0].cast_signed()))
}

/// What Big Sur's internal `set_or_clear_tag` does for the activation setters: tag bit `bit` is set
/// or cleared, and window 0 is an illegal argument.
fn set_activation_tag(id: WindowId, bit: u8, set: bool) -> i32 {
    if id == WindowId::NONE {
        return CgError::IllegalArgument.code();
    }
    let change = if set {
        TagChange::Set
    } else {
        TagChange::Clear
    };
    skylight().update_window_tags(id, WindowTags::bit(bit), change);
    CgError::Success.code()
}

/// Read the prefix supplied by the caller, which may be unaligned.
#[allow(unsafe_code)]
unsafe fn read_window_tags(tags: *const u64, bits: u32) -> Option<WindowTags> {
    if tags.is_null() {
        return None;
    }
    // SAFETY: the caller provides at least tag_bytes(bits) readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(tags.cast::<u8>(), tag_bytes(bits)) };
    Some(WindowTags::from_prefix(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_fade_properties_are_forwarded() {
        assert_eq!(
            fade_property("FadeOnOrderOut", Some(true), None),
            Some(FadeProperty::OnOrderOut(true))
        );
        assert_eq!(
            fade_property("FadeOnOrderOut", None, None),
            Some(FadeProperty::OnOrderOut(false))
        );
        assert_eq!(
            fade_property("FadeDuration", None, Some(0.236)),
            Some(FadeProperty::DurationMs(236))
        );
        assert_eq!(fade_property("FadeDuration", None, None), None);
        assert_eq!(
            fade_property("FadeDuration", None, Some(-1.0)),
            Some(FadeProperty::DurationMs(0))
        );
        assert_eq!(
            fade_property("kCGSActiveWindowLevel", Some(true), Some(1.0)),
            None
        );
        assert_eq!(fade_property("FadeOnOrderIn", Some(true), None), None);
    }

    #[test]
    fn transaction_order_modes_are_signed_bytes() {
        assert_eq!(transaction_order_place(0), OrderPlace::Out);
        assert_eq!(transaction_order_place(1), OrderPlace::Above);
        assert_eq!(transaction_order_place(-1), OrderPlace::Below);
        assert_eq!(transaction_order_place(0xff), OrderPlace::Below);
        assert_eq!(transaction_order_place(0x100), OrderPlace::Out);
    }

    // The transaction object is never read, and nothing here has a server to answer.
    #[test]
    #[allow(unsafe_code, clippy::multiple_unsafe_ops_per_block)]
    fn transaction_operations_accept_unknown_windows_and_commit_returns_success() {
        let unknown = WindowId(0x7fff_fff0);
        // SAFETY: the transaction argument is ignored.
        unsafe {
            SLSTransactionSetWindowLevel(null_mut(), unknown, 101);
            SLSTransactionOrderWindow(null_mut(), unknown, 0, WindowId::NONE);
            assert_eq!(SLSTransactionCommit(null_mut(), 0), 0);
            assert_eq!(SLSTransactionCommit(null_mut(), 1), 0);
        }
    }

    #[test]
    #[allow(unsafe_code)]
    fn tag_decoder_accepts_unaligned_prefixes_and_null() {
        #[repr(align(8))]
        struct Buffer([u8; 17]);

        let buffer = Buffer([0x5a; 17]);
        // SAFETY: the slice begins one byte past an aligned address and has 16 bytes.
        let tags = unsafe { read_window_tags(buffer.0[1..].as_ptr().cast(), 4) };
        assert_eq!(tags, Some(WindowTags::from_prefix(&[0x5a; 4])));
        // SAFETY: a null buffer carries no tag mask.
        let tags = unsafe { read_window_tags(std::ptr::null(), 128) };
        assert_eq!(tags, None);
    }
}

abi! {
    // Big Sur NSCGSStatusItemMark releases the transaction after commit.
    // Our window operations are immediate, but each transaction still needs
    // a distinct CF object with Create ownership.
    fn SLSTransactionCreate(_: ConnectionId) -> Raw {
        cf::dictionary(&[]).into_raw()
    }
    // The window level and order of a transaction are applied at once, as SLSSetWindowLevel and
    // SLSOrderWindow do, because we have no transactions on the server; the commit has nothing left
    // to send. Big Sur serializes each into the transaction (`mode` keeps only its low byte) and
    // returns void. SLSTransactionOrderWindowGroup and SLSTransactionResetWindow stay stock stubs.
    // Prototypes: docs/internals/events-and-menus.md.
    fn SLSTransactionSetWindowLevel(_: Raw, id: WindowId, level: i32) {
        skylight().set_window_level(id, WindowLevel::from(level));
    }
    fn SLSTransactionOrderWindow(_: Raw, id: WindowId, mode: i32, relative: WindowId) {
        with_logging(|| skylight().order_window(id, transaction_order_place(mode), relative));
    }
    fn SLSTransactionCommit(_: Raw, _: u8) -> i32 {
        0
    }
    fn SLSTransactionSystemStatusBarRegisterSortedWindow(
        _: Raw, id: WindowId, _: i32, _: Raw, _: i32, _: i32, _: f32, _: u32
    ) -> i32 {
        with_logging(|| skylight().set_status_item(id, true));
        0
    }
    fn SLSTransactionSystemStatusBarUnregisterWindow(_: Raw, id: WindowId) -> i32 {
        with_logging(|| skylight().set_status_item(id, false));
        0
    }

    fn SLSNewWindow(_: ConnectionId, backing: i32, x: f32, y: f32, region: Raw, id: *mut WindowId) -> i32 {
        let created = with_logging(|| {
            // SAFETY: the caller passes null or a live CGSRegion.
            let region_bounds = unsafe { coregraphics::region_bounds(region) };
            skylight().create_window(
                BackingType::from(backing),
                Point { x: x.into(), y: y.into() },
                region_bounds,
            )
        });
        let Some(created) = created else { return CgError::Failure.code() };
        // SAFETY: the out-pointer is null or the caller's storage for a window ID.
        unsafe { write_out(id, created) };
        CgError::Success.code()
    }
    fn SLSNewWindowWithOpaqueShape(cid: ConnectionId, backing: i32, region: Raw, _: Raw,
        _: u32, _: *const u64, x: f32, y: f32, _: u32, id: *mut WindowId) -> i32 {
        // SAFETY: the region and window ID pointer have the same contract as SLSNewWindow.
        unsafe { SLSNewWindow(cid, backing, x, y, region, id) }
    }
    fn SLSNewWindowWithOpaqueShapeAndContext(cid: ConnectionId, backing: i32, region: Raw, _: Raw,
        _: u32, _: *const u64, x: f32, y: f32, _: u32, id: *mut WindowId, _: Raw) -> i32 {
        // SAFETY: the region and window ID pointer have the same contract as SLSNewWindow.
        unsafe { SLSNewWindow(cid, backing, x, y, region, id) }
    }
    fn SLSOrderWindow(_: ConnectionId, id: WindowId, place: i32, relative: WindowId) -> i32 {
        with_logging(|| skylight().order_window(id, OrderPlace::from(place), relative));
        0
    }
    fn SLSOrderWindowList(_: ConnectionId, ids: *const WindowId, places: *const i32,
        relatives: *const WindowId, count: u32) -> i32 {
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
                skylight().order_window(id, OrderPlace::from(place), relative);
            }
        });
        0
    }
    fn SLSOrderFrontConditionally(_: ConnectionId, id: WindowId, _: u64) -> i32 {
        with_logging(|| skylight().order_front_conditionally(id));
        0
    }
    fn SLSSetWindowTitle(_: ConnectionId, id: WindowId, title: Raw) -> i32 {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        let title = unsafe { cf::read_string(title) }.unwrap_or_default();
        with_logging(|| skylight().set_window_title(id, &title));
        0
    }
    fn SLSMoveWindow(_: ConnectionId, id: WindowId, point: *const Point) -> i32 {
        // SAFETY: the pointer is null or points to the caller's value.
        with_logging(|| skylight().move_window(id, unsafe { point.as_ref() }.copied()));
        0
    }
    fn SLSMoveWindowOnMatchingDisplayChangedSeed(cid: ConnectionId, id: WindowId, point: *const Point, _: u32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { SLSMoveWindow(cid, id, point) }
    }
    fn SLSGetWindowBounds(_: ConnectionId, id: WindowId, bounds: *mut Rect) -> i32 {
        let Some(rect) = with_logging(|| skylight().window_bounds(id)) else {
            return CgError::Failure.code();
        };
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(bounds, rect) };
        0
    }
    fn SLSGetWindowSize(id: WindowId) -> Size {
        with_logging(|| skylight().window_bounds(id)).map_or(window::DEFAULT_SIZE, |rect| rect.size)
    }
    fn SLSGetCurrentCursorLocation(_: u32, point: *mut Point) -> i32 {
        // Big Sur writes a CGPoint (two doubles).
        trace_pointer_request("SLSGetCurrentCursorLocation", &CURSOR_LOCATION_CALLS);
        let position = with_logging(|| skylight().pointer_position()).unwrap_or_default();
        with_logging(|| tracing::debug!(?position, "SLSGetCurrentCursorLocation"));
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(point, position) };
        0
    }
    fn SLSFindWindowAndOwner(_: ConnectionId, _: u32, _: u32, _: u8, point: *const Point,
        local: *mut Point, wid: *mut WindowId, owner: *mut ConnectionId) -> i32 {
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
        unsafe { write_out(wid, id) };
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(owner, connection) };
        0
    }
    fn SLSCurrentInputPointerPosition() -> Point {
        trace_pointer_request("SLSCurrentInputPointerPosition", &POINTER_POSITION_CALLS);
        with_logging(|| skylight().pointer_position()).unwrap_or_default()
    }
    fn SLSReleaseWindow(_: ConnectionId, id: WindowId) -> i32 {
        with_logging(|| skylight().release_window(id));
        0
    }
    fn SLSSetWindowShape(_: ConnectionId, id: WindowId, x: f32, y: f32, region: Raw) -> i32 {
        with_logging(|| {
            // SAFETY: the caller passes null or a live CGSRegion.
            let bounds = unsafe { coregraphics::region_bounds(region) };
            skylight().shape_window(id, bounds, Point { x: x.into(), y: y.into() }, ShapeCoordinates::Screen);
        });
        0
    }
    fn SLSSetWindowShapeWithWeighting(cid: ConnectionId, id: WindowId, x: f32, y: f32, region: Raw, _: i32) -> i32 {
        // SAFETY: this export has the same region pointer contract as SLSSetWindowShape.
        unsafe { SLSSetWindowShape(cid, id, x, y, region) }
    }
    fn SLSSetWindowShapeInWindowCoordinates(_: ConnectionId, id: WindowId, x: f32, y: f32, region: Raw) -> i32 {
        with_logging(|| {
            // SAFETY: the caller passes null or a live CGSRegion.
            let bounds = unsafe { coregraphics::region_bounds(region) };
            skylight().shape_window(id, bounds, Point { x: x.into(), y: y.into() }, ShapeCoordinates::Window);
        });
        0
    }
    fn SLSShapeWindowInWindowCoordinates(cid: ConnectionId, id: WindowId, region: Raw, _: Raw, _: Raw, _: i32) -> i32 {
        // SAFETY: this export has the same region pointer contract as SLSSetWindowShapeInWindowCoordinates.
        unsafe { SLSSetWindowShapeInWindowCoordinates(cid, id, 0.0, 0.0, region) }
    }
    fn SLSWindowIsOrderedIn(_: ConnectionId, id: WindowId, ordered: *mut u8) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(ordered, skylight().window_is_ordered(id).into()) };
        0
    }
    fn SLSGetWindowType(_: ConnectionId, id: WindowId, backing: *mut i32) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(backing, skylight().window_backing_type(id).into()) };
        0
    }
    fn SLSGetWindowOpacity(_: ConnectionId, id: WindowId, opaque: *mut u8) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(opaque, skylight().window_opaque(id).into()) };
        0
    }
    fn SLSSetWindowOpacity(_: ConnectionId, id: WindowId, opaque: u8) -> i32 {
        skylight().set_window_opaque(id, opaque != 0);
        0
    }
    fn SLSGetWindowLevel(_: ConnectionId, id: WindowId, level: *mut i32) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(level, skylight().window_level(id).into()) };
        0
    }
    fn SLSSetWindowLevel(_: ConnectionId, id: WindowId, level: i32) -> i32 {
        skylight().set_window_level(id, WindowLevel::from(level));
        0
    }
    fn SLSGetWindowResolution(_: ConnectionId, id: WindowId, resolution: *mut f64) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(resolution, skylight().window_resolution(id)) };
        0
    }
    // Big Sur 20G1443, 0x7fff24b4a916: (int cid, uint32 wid, CFStringRef key, CFTypeRef value) -> int,
    // 0x3e8 for a bad connection or window. The value may be NULL. Only the fade properties HIToolbox
    // sets around a menu's order-out are used; every other key does nothing and returns 0, as the
    // stock stub does. `FadeOnOrderIn` is not used yet.
    fn SLSSetWindowProperty(_: ConnectionId, id: WindowId, key: Raw, value: Raw) -> i32 {
        // SAFETY: the caller passes null or live CoreFoundation objects.
        let Some(key) = (unsafe { cf::read_string(key) }) else {
            return 0;
        };
        // SAFETY: as above.
        let flag = unsafe { cf::read_bool(value) };
        // SAFETY: as above.
        let seconds = unsafe { cf::read_f64(value) };
        if let Some(property) = fade_property(&key, flag, seconds) {
            with_logging(|| skylight().set_window_fade(id, property));
        }
        0
    }
    fn SLSSetWindowResolution(_: ConnectionId, id: WindowId, resolution: f64) -> i32 {
        skylight().set_window_resolution(id, resolution);
        0
    }
    fn SLSGetWindowTags(_: ConnectionId, id: WindowId, tags: *mut u64, bits: u32) -> i32 {
        if !tags.is_null() {
            let value = skylight().window_tags(id).0;
            // SAFETY: `tags` is non-null with room for `bits` bits, of which at most 128 are written.
            unsafe { std::ptr::copy_nonoverlapping(value.as_ptr(), tags.cast::<u8>(), tag_bytes(bits)) };
        }
        0
    }
    fn SLSSetWindowTags(_: ConnectionId, id: WindowId, tags: *const u64, bits: u32) -> i32 {
        // SAFETY: tags is null or points to at least tag_bytes(bits) readable bytes.
        if let Some(tags) = unsafe { read_window_tags(tags, bits) } {
            skylight().update_window_tags(id, tags, TagChange::Set);
        }
        0
    }
    fn SLSClearWindowTags(_: ConnectionId, id: WindowId, tags: *const u64, bits: u32) -> i32 {
        // SAFETY: tags is null or points to at least tag_bytes(bits) readable bytes.
        if let Some(tags) = unsafe { read_window_tags(tags, bits) } {
            skylight().update_window_tags(id, tags, TagChange::Clear);
        }
        0
    }
    // Big Sur 20G1443: the five activation setters below are (int cid, uint32 wid, bool) -> int, each a
    // jump to an internal set_or_clear_tag(cid, wid, bit, bool). That returns 1001
    // (kCGErrorIllegalArgument) for window 0; otherwise it calls SLSSetWindowTags (true) or
    // SLSClearWindowTags (false) with the 64-bit buffer `1 << bit` and returns their status.
    // SLSSetAvoidsActivation: bit 15. Apple's also tells LaunchServices when the
    // bit changes for a background-only or UI-element app; that part is left out.
    fn SLSSetAvoidsActivation(_: ConnectionId, id: WindowId, set: bool) -> i32 {
        set_activation_tag(id, activation_tag::AVOIDS_ACTIVATION, set)
    }
    // Big Sur 20G1443: bit 16, set on every NSWindowStyleMaskNonactivatingPanel panel. The server
    // keeps a click on such a window from activating its app.
    fn SLSSetPreventsActivation(_: ConnectionId, id: WindowId, set: bool) -> i32 {
        set_activation_tag(id, activation_tag::PREVENTS_ACTIVATION, set)
    }
    // Big Sur 20G1443: bit 19. Stored by the server; a click does not act on it yet.
    fn SLSSetDeferOrdering(_: ConnectionId, id: WindowId, set: bool) -> i32 {
        set_activation_tag(id, activation_tag::DEFER_ORDERING, set)
    }
    // Big Sur 20G1443: bit 20. Stored by the server; a click does not act on it yet.
    fn SLSSetDeferActivation(_: ConnectionId, id: WindowId, set: bool) -> i32 {
        set_activation_tag(id, activation_tag::DEFER_ACTIVATION, set)
    }
    // Big Sur 20G1443: bit 21. Stored by the server; a click does not act on it yet.
    fn SLSSetIgnoreAsFrontWindow(_: ConnectionId, id: WindowId, set: bool) -> i32 {
        set_activation_tag(id, activation_tag::IGNORE_AS_FRONT_WINDOW, set)
    }
    // Big Sur 20G1443: (int cid, uint32 wid, uint8 a, uint8 b, uint64 timestamp, uint32 c, uint32 d) -> int;
    // `d` is on the stack. Apple's sends WindowServer a message and returns whatever its mach_msg left
    // in eax; this returns 0. AppKit calls it while handling a mouse down in an inactive app's window
    // (a = b = 0, `c` counting up per call) to ask for the click activation WindowServer would
    // otherwise do at the mouse up.
    fn SLSDoDeferredOrdering(_: ConnectionId, id: WindowId, _: u8, _: u8, _: u64, _: u32, _: u32) -> i32 {
        with_logging(|| skylight().do_deferred_ordering(id));
        0
    }
    fn SLWindowContextCreate(_: ConnectionId, id: WindowId, _: Raw) -> Raw {
        with_logging(|| skylight().window_bitmap_context(id)).map_or(null_mut(), cf::Object::into_raw)
    }
    fn SLSSetWindowLayerContext(_: ConnectionId, id: WindowId, context: Raw) -> i32 {
        // SAFETY: the caller passes null or a live CAContext.
        skylight().set_window_layer(id, unsafe { CaContext::retain(context) });
        0
    }
    fn SLSFlushWindowContentRegion(_: ConnectionId, id: WindowId, _: Raw) -> i32 {
        with_logging(|| skylight().flush_window(id));
        0
    }
    fn SLSFlushWindow(cid: ConnectionId, id: WindowId, region: Raw) -> i32 {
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
