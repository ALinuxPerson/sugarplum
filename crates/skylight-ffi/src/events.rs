use std::ptr::null_mut;
use std::sync::atomic::{AtomicU8, Ordering};
use sugarplum_models::{CgError, ConnectionId, EventMask, HostTime, MouseButton};
use sugarplum_protocol::background;
use sugarplum_skylight::input::{EventData, UNICODE_MAX, button_query, modifier_query};
use sugarplum_sys::{
    cf,
    coregraphics::{self, CGEventFlags, EventField, EventKind},
    darwin::{self, Point, Raw},
};

use super::{logging::with_logging, skylight, write_out};

/// Diagnostic only: the last answer each state call gave per button or key (0 not yet asked, 1 no,
/// 2 yes), so `sugarplum_skylight::input_trace` shows what HIToolbox read and when it changed, without
/// a line per poll. Slots 0..8 are `SLEventSourceButtonState`, 8..16 `SLSInputButtonState` and 16..21
/// `SLSInputModifierKeyState`. Nothing reads these for any other purpose.
static LAST_ANSWERS: [AtomicU8; 21] = [const { AtomicU8::new(0) }; 21];

/// Log an answer of a state call at debug if it differs from the previous one for the same slot.
fn trace_answer(function: &'static str, slot: usize, index: usize, answer: bool) {
    let now = 1 + u8::from(answer);
    if LAST_ANSWERS[slot].swap(now, Ordering::Relaxed) != now {
        with_logging(|| {
            tracing::debug!(
                target: "sugarplum_skylight::input_trace",
                function,
                index,
                answer,
                "state call answer changed"
            );
        });
    }
}

/// Diagnostic only: when the app dequeues a left button press or release, log whether it is active
/// and the numbers of its key and main windows (0 for none) next to the event's window, under
/// `sugarplum_skylight::input_trace`. The app reads events on its main thread, where AppKit may be
/// asked; anywhere else nothing is logged. Plain getters only.
fn trace_app_windows(event: &cf::Object) {
    let Some((kind, window)) = skylight()
        .events
        .with_data(event, |data| (data.kind, data.integer(EventField::Window)))
    else {
        return;
    };
    if !matches!(kind, EventKind::LeftMouseDown | EventKind::LeftMouseUp) {
        return;
    }
    if darwin::main_thread() {
        log_app_windows(kind, window);
    } else {
        // AppKit is only asked on the main thread: do it there at the next chance.
        sugarplum_skylight::runtime::on_main(
            move || log_app_windows(kind, window),
            darwin::RunLoopModes::Common,
        );
    }
}

/// Log the app's activation and key and main windows. Main thread only.
fn log_app_windows(kind: EventKind, window: i64) {
    with_logging(|| {
        if !tracing::enabled!(target: "sugarplum_skylight::input_trace", tracing::Level::DEBUG) {
            return;
        }
        let Some(app) = sugarplum_sys::appkit::Application::shared() else {
            return;
        };
        let number =
            |window: Option<sugarplum_sys::appkit::Window>| window.map_or(0, |w| w.number());
        tracing::debug!(
            target: "sugarplum_skylight::input_trace",
            ?kind,
            event_window = window,
            active = app.is_active(),
            key_window = number(app.key_window()),
            main_window = number(app.main_window()),
            "app windows at button event"
        );
    });
}

fn new_event(data: EventData) -> Raw {
    skylight()
        .events
        .create(data)
        .map_or(null_mut(), cf::Object::into_raw)
}

/// Access the event a caller passed, if it is one of ours.
///
/// # Safety
/// `object` must be null or a live CoreFoundation object.
#[allow(unsafe_code)]
unsafe fn with_event<T>(object: Raw, access: impl FnOnce(&mut EventData) -> T) -> Option<T> {
    // SAFETY: the caller's contract.
    let object = unsafe { cf::Object::retain(object) }?;
    skylight().events.with_data(&object, access)
}

/// The rectangles of a background event shape: none for a null region.
///
/// # Safety
/// `shape` must be null or a live CGSRegion.
#[allow(unsafe_code)]
unsafe fn shape_rects(shape: Raw) -> Vec<darwin::Rect> {
    static WARNED: std::sync::Once = std::sync::Once::new();

    // SAFETY: the caller's contract.
    if let Some(rects) = unsafe { coregraphics::RegionRects::new(shape) } {
        return rects.take(background::MAX_RECTS).collect();
    }

    if !shape.is_null() {
        WARNED.call_once(|| {
            tracing::warn!("CGSRegionEnumerator is unavailable; using region bounds")
        });
    }

    // SAFETY: the caller's contract.
    unsafe { coregraphics::region_bounds(shape) }
        .into_iter()
        .collect()
}

macro_rules! accessor {
    ($get:ident, $set:ident, $field:ident, $ty:ty) => {
        abi! {
            fn $get(object: Raw) -> $ty {
                // SAFETY: the caller passes null or a live CoreFoundation object.
                let value = unsafe { with_event(object, |value| value.$field) };
                with_logging(|| tracing::debug!(getter = stringify!($get), ?value, "event getter"));
                value.unwrap_or_default()
            }
            fn $set(object: Raw, new_value: $ty) {
                // SAFETY: the caller passes null or a live CoreFoundation object.
                unsafe { with_event(object, |value| value.$field = new_value) };
            }
        }
    };
}

accessor!(SLEventGetLocation, SLEventSetLocation, location, Point);
accessor!(
    SLEventGetWindowLocation,
    SLEventSetWindowLocation,
    window_location,
    Point
);

abi! {
    fn SLEventGetTimestamp(object: Raw) -> u64 {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        let value = unsafe { with_event(object, |event| event.timestamp.as_nanos()) };
        with_logging(|| tracing::debug!(getter = "SLEventGetTimestamp", ?value, "event getter"));
        value.unwrap_or_default()
    }
    fn SLEventSetTimestamp(object: Raw, nanos: u64) {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        unsafe { with_event(object, |event| event.timestamp = HostTime::from_nanos(nanos)) };
    }
    fn SLEventGetFlags(object: Raw) -> CGEventFlags {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        unsafe { with_event(object, |event| event.flags) }.unwrap_or_else(CGEventFlags::empty)
    }
    fn SLEventSetFlags(object: Raw, flags: CGEventFlags) {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        unsafe { with_event(object, |event| event.flags = flags) };
    }
    fn SLEventGetTypeID() -> usize { skylight().events.type_id() }
    fn SLEventCreate(_: Raw) -> Raw {
        new_event(EventData::new(EventKind::Null, darwin::host_time()))
    }
    fn SLEventGetType(object: Raw) -> u32 {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        unsafe { with_event(object, |value| value.kind.into()) }.unwrap_or_default()
    }
    fn SLEventSetType(object: Raw, kind: u32) {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        unsafe { with_event(object, |value| value.kind = EventKind::from(kind)) };
    }
    fn SLEventCreateCopy(source: Raw) -> Raw {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        unsafe { with_event(source, |data| data.clone()) }.map_or(null_mut(), new_event)
    }
    fn SLEventCreateMouseEvent(_: Raw, kind: u32, point: Point, button: u32) -> Raw {
        let mut data = EventData::new(EventKind::from(kind), darwin::host_time());
        data.location = point;
        data.set_integer(EventField::ButtonNumber, button.into());
        new_event(data)
    }
    fn SLEventCreateKeyboardEvent(_: Raw, code: u16, down: bool) -> Raw {
        let kind = if down { EventKind::KeyDown } else { EventKind::KeyUp };
        let mut data = EventData::new(kind, darwin::host_time());
        data.set_integer(EventField::Keycode, code.into());
        new_event(data)
    }
    fn SLEventGetUnflippedLocation(object: Raw) -> Point {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        unsafe { with_event(object, |event| Point {
            x: event.location.x,
            y: f64::from(with_logging(|| skylight().display_config()).size.height) - event.location.y,
        }) }.unwrap_or_default()
    }
    fn SLEventGetIntegerValueField(object: Raw, field: u32) -> i64 {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        let value = unsafe { with_event(object, |event| event.integer(field)) };
        with_logging(|| tracing::debug!(field, ?value, "SLEventGetIntegerValueField"));
        value.unwrap_or(0)
    }
    fn SLEventSetIntegerValueField(object: Raw, field: u32, value: i64) {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        unsafe { with_event(object, |event| event.set_integer(field, value)) };
    }
    fn SLEventGetDoubleValueField(object: Raw, field: u32) -> f64 {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        let value = unsafe { with_event(object, |event| event.double(field)) };
        with_logging(|| tracing::debug!(field, ?value, "SLEventGetDoubleValueField"));
        value.unwrap_or(0.0)
    }
    fn SLEventSetDoubleValueField(object: Raw, field: u32, value: f64) {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        unsafe { with_event(object, |event| event.set_double(field, value)) };
    }
    fn SLEventKeyboardGetUnicodeString(object: Raw, maximum: usize, actual: *mut usize, buffer: *mut u16) {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        let text = unsafe { with_event(object, |event| event.unicode().to_vec()) }.unwrap_or_default();
        let length = text.len();
        if !buffer.is_null() {
            // SAFETY: `buffer` holds `maximum` units and does not overlap our copy.
            unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), buffer, length.min(maximum)) };
        }
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(actual, length) };
    }
    fn SLEventKeyboardSetUnicodeString(object: Raw, length: usize, buffer: *const u16) {
        let text = if buffer.is_null() { &[] }
            // SAFETY: `buffer` is non-null and holds `length` UTF-16 units.
            else { unsafe { std::slice::from_raw_parts(buffer, length.min(UNICODE_MAX)) } };
        // SAFETY: the caller passes null or a live CoreFoundation object.
        unsafe { with_event(object, |event| event.set_unicode(text)) };
    }
    fn SLEventCopyIOHIDEvent(_: Raw) -> Raw { null_mut() }
    fn SLEventGetEventRecord(_: Raw) -> Raw { null_mut() }
    fn SLEventPost(_: u32, _: Raw) {}
    fn SLEventCreateNextEvent(_: i32) -> Raw {
        let event = with_logging(|| skylight().events.dequeue());
        if let Some(event) = &event {
            trace_app_windows(event);
        }
        event.map_or(null_mut(), cf::Object::into_raw)
    }
    fn SLSGetEventPort(cid: i32, port: *mut u32) -> i32 {
        if port.is_null() { return CgError::Failure.code(); }
        let Some(number) = with_logging(|| skylight().events.port(ConnectionId(cid.cast_unsigned()))) else { return CgError::Failure.code(); };
        // SAFETY: checked non-null above; the caller owns this storage.
        unsafe { port.write(number) };
        0
    }
    fn SLSSetBackgroundEventMaskAndShape(cid: i32, mask: u32, shape: Raw) -> i32 {
        with_logging(|| {
            // Without Apple's enumerator, a region's bounds stand in for its rectangles.
            // SAFETY: the caller passes null or a live CGSRegion.
            let rects = unsafe { shape_rects(shape) };
            tracing::debug!(cid, mask = format_args!("{mask:#x}"), ?rects, "SLSSetBackgroundEventMaskAndShape");
            skylight().set_background_events(cid.cast_unsigned(), EventMask::from_bits_retain(mask), Some(rects));
        });
        0
    }
    fn SLSSetBackgroundEventMask(cid: i32, mask: u32) -> i32 {
        with_logging(|| {
            tracing::debug!(cid, mask = format_args!("{mask:#x}"), "SLSSetBackgroundEventMask");
            skylight().set_background_events(cid.cast_unsigned(), EventMask::from_bits_retain(mask), None);
        });
        0
    }
    fn SLSGetBackgroundEventMask(cid: i32, mask: *mut u32) -> i32 {
        let value = with_logging(|| skylight().background_event_mask(cid.cast_unsigned()));
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(mask, value.bits()) };
        0
    }
    fn SLEventSourceButtonState(_: i32, button: u32) -> bool {
        MouseButton::try_from(button).is_ok_and(|button| {
            let pressed = skylight().button_pressed(button);
            trace_answer("SLEventSourceButtonState", button.index(), button.index(), pressed);
            pressed
        })
    }
    // Big Sur returns only `al` (`setne al`) for both. Each answers from the state WindowServer pushed.
    fn SLSInputButtonState(kind: u32, button: u32) -> bool {
        button_query(kind, button).is_some_and(|button| {
            let pressed = skylight().button_pressed(button);
            trace_answer("SLSInputButtonState", 8 + button.index(), button.index(), pressed);
            pressed
        })
    }
    fn SLSInputModifierKeyState(kind: u32, key: i32) -> bool {
        modifier_query(kind, key).is_some_and(|key| {
            let index = usize::try_from(i32::from(key)).unwrap_or_default();
            let active = skylight().modifier_active(key);
            trace_answer("SLSInputModifierKeyState", 16 + index, index, active);
            active
        })
    }
}

#[cfg(test)]
#[allow(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    clippy::undocumented_unsafe_blocks
)]
mod tests {
    use super::*;

    // None of these ask WindowServer, so they need no server.
    #[test]
    fn state_calls_answer_zero_without_asking_for_what_they_do_not_track() {
        unsafe {
            for button in [0, 7, 8, 31, 32, u32::MAX] {
                assert!(!SLSInputButtonState(0, button));
                assert!(!SLSInputButtonState(2, button));
            }
            for button in [8, 31, 32, u32::MAX] {
                assert!(!SLSInputButtonState(1, button));
            }
            for kind in [0, 0x8000_0000] {
                for key in [5, 6, 7, 8, 9, 13, -1, i32::MAX, i32::MIN] {
                    assert!(!SLSInputModifierKeyState(kind, key));
                }
            }
            for key in 0..5 {
                assert!(!SLSInputModifierKeyState(1, key));
                assert!(!SLSInputModifierKeyState(0x8000_0001, key));
            }
        }
    }

    // The answers come from the state WindowServer pushed. Only the left button and Command are set here,
    // which the zero-answer test above never asks about with a kind that counts.
    #[test]
    fn state_calls_answer_from_the_pushed_state() {
        use sugarplum_models::Modifiers;
        skylight()
            .input_state
            .set(MouseButton::Left.mask(), Modifiers::LEFT_COMMAND);
        unsafe {
            assert!(SLSInputButtonState(1, 0));
            assert!(!SLSInputButtonState(1, 1));
            assert!(!SLSInputButtonState(0, 0));
            assert!(SLEventSourceButtonState(0, 0));
            assert!(SLSInputModifierKeyState(0, 4));
            assert!(SLSInputModifierKeyState(0x8000_0000, 4));
            assert!(!SLSInputModifierKeyState(0, 1));
            assert!(!SLSInputModifierKeyState(1, 4));
        }
    }
}
