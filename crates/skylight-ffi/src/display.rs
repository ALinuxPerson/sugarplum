use a4d_skylight::display::DISPLAY;
use std::ffi::c_void;

#[repr(C)]
pub struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

// Callers provide writable storage for each non-null out pointer. Each write
// ends before the next pointer is used, so callers may alias the out pointers.
#[allow(unsafe_code)]
unsafe fn write_out<T>(target: *mut T, value: T) {
    if !target.is_null() {
        unsafe { target.write(value) };
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn SLMainDisplayID() -> u32 {
    super::exports::initialize_display();
    DISPLAY.id
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn SLSMainDisplayID() -> u32 {
    SLMainDisplayID()
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn SLSDisplayChangedSeed() -> u32 {
    1
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn SLSGetNumberOfDisplays() -> u32 {
    super::exports::initialize_display();
    1
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SLSGetActiveDisplayList(
    max: u32,
    displays: *mut u32,
    count: *mut u32,
) -> i32 {
    super::exports::initialize_display();
    if max > 0 {
        unsafe { write_out(displays, DISPLAY.id) };
    }
    unsafe { write_out(count, 1) };
    0
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SLSGetOnlineDisplayList(
    max: u32,
    displays: *mut u32,
    count: *mut u32,
) -> i32 {
    unsafe { SLSGetActiveDisplayList(max, displays, count) }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SLGetDisplaysWithRect(
    _: Rect,
    max: u32,
    displays: *mut u32,
    count: *mut u32,
) -> i32 {
    unsafe { SLSGetActiveDisplayList(max, displays, count) }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn SLDisplayBounds(_: u32) -> Rect {
    super::exports::initialize_display();
    Rect {
        x: 0.0,
        y: 0.0,
        width: DISPLAY.width.into(),
        height: DISPLAY.height.into(),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SLSGetDisplayBounds(display: u32, rect: *mut Rect) -> i32 {
    unsafe { write_out(rect, SLDisplayBounds(display)) };
    0
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SLSGetDockRectWithOrientation(
    _: u32,
    rect: *mut Rect,
    orientation: *mut i32,
    reason: *mut i32,
) -> i32 {
    super::exports::initialize_display();
    let dock = Rect {
        x: 0.0,
        y: DISPLAY.height.into(),
        width: DISPLAY.width.into(),
        height: 0.0,
    };
    unsafe {
        write_out(rect, dock);
        write_out(orientation, 2);
        write_out(reason, 0);
    }
    0
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SLSGetCurrentDisplayMode(_: u32, mode: *mut i32) -> i32 {
    super::exports::initialize_display();
    unsafe { write_out(mode, 0) };
    0
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SLSGetDisplayModeDescriptionOfLength(
    _: u32,
    _: i32,
    description: *mut c_void,
    length: u32,
) -> i32 {
    super::exports::initialize_display();
    if description.is_null() {
        return 1000;
    }
    let length = length as usize;
    let bytes = DISPLAY.mode_description(length);
    // The ABI requires caller storage for at least the number of bytes copied.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), description.cast(), length.min(bytes.len()))
    };
    0
}
