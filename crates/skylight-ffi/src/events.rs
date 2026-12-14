use a4d_skylight::{
    event,
    input::{EventData, UNICODE_MAX},
    runtime,
};
use a4d_sys::{
    cf,
    darwin::{self, Point, Raw},
};
use std::ptr::null_mut;
use sugarplum_models::{CgError, ConnectionId, MouseButton};

use super::{logging::with_logging, write_out};

fn new_event(data: EventData) -> Raw {
    event::create(data).map_or(null_mut(), cf::Object::into_raw)
}

macro_rules! accessor {
    ($get:ident, $set:ident, $field:ident, $ty:ty) => {
        abi! {
            fn $get(object: Raw) -> $ty {
                unsafe { event::with_data(object, |value| value.$field) }.unwrap_or_default()
            }
            fn $set(object: Raw, new_value: $ty) {
                unsafe { event::with_data(object, |value| value.$field = new_value) };
            }
        }
    };
}

accessor!(SLEventGetType, SLEventSetType, kind, u32);
accessor!(SLEventGetLocation, SLEventSetLocation, location, Point);
accessor!(
    SLEventGetWindowLocation,
    SLEventSetWindowLocation,
    window_location,
    Point
);
accessor!(SLEventGetFlags, SLEventSetFlags, flags, u64);
accessor!(SLEventGetTimestamp, SLEventSetTimestamp, timestamp, u64);

abi! {
    fn SLEventGetTypeID() -> usize { event::type_id() }
    fn SLEventCreate(_: Raw) -> Raw {
        new_event(EventData::new(0, darwin::mach_time_ns()))
    }
    fn SLEventCreateCopy(source: Raw) -> Raw {
        unsafe { event::with_data(source, |data| data.clone()) }.map_or(null_mut(), new_event)
    }
    fn SLEventCreateMouseEvent(_: Raw, kind: u32, point: Point, button: u32) -> Raw {
        let mut data = EventData::new(kind, darwin::mach_time_ns());
        data.location = point;
        data.set_integer(3, button.into());
        new_event(data)
    }
    fn SLEventCreateKeyboardEvent(_: Raw, code: u16, down: bool) -> Raw {
        let mut data = EventData::new(if down { 10 } else { 11 }, darwin::mach_time_ns());
        data.set_integer(9, code.into());
        new_event(data)
    }
    fn SLEventGetUnflippedLocation(object: Raw) -> Point {
        unsafe { event::with_data(object, |event| Point {
            x: event.location.x,
            y: f64::from(with_logging(runtime::display_config).height) - event.location.y,
        }) }.unwrap_or_default()
    }
    fn SLEventGetIntegerValueField(object: Raw, field: u32) -> i64 {
        unsafe { event::with_data(object, |event| event.integer(field)) }.unwrap_or(0)
    }
    fn SLEventSetIntegerValueField(object: Raw, field: u32, value: i64) {
        unsafe { event::with_data(object, |event| event.set_integer(field, value)) };
    }
    fn SLEventGetDoubleValueField(object: Raw, field: u32) -> f64 {
        unsafe { event::with_data(object, |event| event.double(field)) }.unwrap_or(0.0)
    }
    fn SLEventSetDoubleValueField(object: Raw, field: u32, value: f64) {
        unsafe { event::with_data(object, |event| event.set_double(field, value)) };
    }
    fn SLEventKeyboardGetUnicodeString(object: Raw, maximum: usize, actual: *mut usize, buffer: *mut u16) {
        let length = unsafe { event::with_data(object, |event| {
            let text = event.unicode();
            if !buffer.is_null() {
                std::ptr::copy_nonoverlapping(text.as_ptr(), buffer, text.len().min(maximum));
            }
            text.len()
        }) }.unwrap_or(0);
        unsafe { write_out(actual, length) };
    }
    fn SLEventKeyboardSetUnicodeString(object: Raw, length: usize, buffer: *const u16) {
        let text = if buffer.is_null() { &[] }
            else { unsafe { std::slice::from_raw_parts(buffer, length.min(UNICODE_MAX)) } };
        unsafe { event::with_data(object, |event| event.set_unicode(text)) };
    }
    fn SLEventCopyIOHIDEvent(_: Raw) -> Raw { null_mut() }
    fn SLEventGetEventRecord(_: Raw) -> Raw { null_mut() }
    fn SLEventPost(_: u32, _: Raw) {}
    fn SLEventCreateNextEvent(_: i32) -> Raw {
        event::dequeue().map_or(null_mut(), cf::Object::into_raw)
    }
    fn SLSGetEventPort(cid: i32, port: *mut u32) -> i32 {
        if port.is_null() { return CgError::Failure.code(); }
        let Some(number) = with_logging(|| event::event_port(ConnectionId(cid.cast_unsigned()))) else { return CgError::Failure.code(); };
        unsafe { port.write(number) };
        0
    }
    fn SLEventSourceButtonState(_: i32, button: u32) -> bool {
        MouseButton::try_from(button)
            .is_ok_and(|button| with_logging(|| runtime::button_pressed(button)))
    }
}
