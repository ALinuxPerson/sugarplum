use a4d_skylight::{
    bitmap,
    display::{DISPLAY, VirtualDisplay},
};
use a4d_sys::{
    cf,
    darwin::{Point, Raw, Rect, Size},
};
use std::ptr::null_mut;
use std::sync::{Mutex, Once};

use super::{initialize_display, write_out};

static DISPLAYS_IDLE_LOGGED: Once = Once::new();
static SERVER_PORT_LOGGED: Once = Once::new();
static WINDOW_SERVER_PORT: Mutex<Option<(u32, cf::Object)>> = Mutex::new(None);

/// The shared compatibility port: its name and CFMachPort, created once. A failed
/// creation is retried by the next call.
fn window_server_port() -> Option<(u32, cf::Object)> {
    let mut port = WINDOW_SERVER_PORT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if port.is_none() {
        let name = a4d_sys::darwin::mach_port_create();
        if name != 0 {
            *port = cf::mach_port(name).map(|object| (name, object));
        }
    }
    port.clone()
}

fn raw(object: Option<cf::Object>) -> Raw {
    object.map_or(null_mut(), cf::Object::into_raw)
}

abi! {
    fn SLMainDisplayID() -> u32 {
        initialize_display();
        DISPLAY.id
    }
    fn SLSMainDisplayID() -> u32 { unsafe { SLMainDisplayID() } }
    fn SLSDisplayChangedSeed() -> u32 { 1 }
    fn SLSGetNumberOfDisplays() -> u32 { initialize_display(); 1 }
    fn SLSGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        initialize_display();
        unsafe {
            if max > 0 { write_out(displays, DISPLAY.id); }
            write_out(count, 1);
        }
        0
    }
    fn SLSGetOnlineDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        unsafe { SLSGetActiveDisplayList(max, displays, count) }
    }
    // Big Sur: (u32 max, u32 *displays, u32 *count) -> i32 (0); 0x7fff24d04be6. The count is
    // written only if the pointer is non-null.
    fn SLGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        unsafe { SLSGetActiveDisplayList(max, displays, count) }
    }
    // Big Sur: same ABI as SLGetActiveDisplayList; 0x7fff24d04c37.
    fn SLGetOnlineDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        unsafe { SLSGetOnlineDisplayList(max, displays, count) }
    }
    fn SLGetDisplaysWithPoint(point: Point, max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        if (0.0..f64::from(DISPLAY.width)).contains(&point.x)
            && (0.0..f64::from(DISPLAY.height)).contains(&point.y) {
            unsafe { SLSGetActiveDisplayList(max, displays, count) }
        } else {
            unsafe { write_out(count, 0) };
            0
        }
    }
    fn SLGetDisplaysWithRect(_: Rect, max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        unsafe { SLSGetActiveDisplayList(max, displays, count) }
    }
    fn SLDisplayIsActive(id: u32) -> u32 { u32::from(id == DISPLAY.id) }
    fn SLDisplayBounds(_: u32) -> Rect {
        initialize_display();
        Rect {
            origin: Point::default(),
            size: Size { width: DISPLAY.width.into(), height: DISPLAY.height.into() },
        }
    }
    fn SLSGetDisplayBounds(display: u32, rect: *mut Rect) -> i32 {
        unsafe { write_out(rect, SLDisplayBounds(display)) };
        0
    }
    fn SLSGetDockRectWithOrientation(_: u32, rect: *mut Rect, orientation: *mut i32, reason: *mut i32) -> i32 {
        initialize_display();
        let dock = Rect {
            origin: Point { x: 0.0, y: DISPLAY.height.into() },
            size: Size { width: DISPLAY.width.into(), height: 0.0 },
        };
        unsafe {
            write_out(rect, dock);
            write_out(orientation, 2);
            write_out(reason, 0);
        }
        0
    }
    fn SLSGetCurrentDisplayMode(_: u32, mode: *mut i32) -> i32 {
        initialize_display();
        unsafe { write_out(mode, 0) };
        0
    }
    fn SLSGetDisplayModeDescriptionOfLength(_: u32, _: i32, description: Raw, length: u32) -> i32 {
        initialize_display();
        if description.is_null() { return 1000; }
        let length = length as usize;
        let bytes = DISPLAY.mode_description(length);
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), description.cast(), length.min(bytes.len())) };
        0
    }
    fn SLDisplayCopyAllDisplayModes(_: u32, _: Raw) -> Raw {
        initialize_display();
        cf::array(&[&cf::number(0)]).into_raw()
    }
    fn SLDisplayModeGetIOFlags(_: Raw) -> u32 { (1 << 25) | 7 }
    fn SLDisplayModeGetPixelsWide(_: Raw) -> usize { initialize_display(); DISPLAY.width as usize }
    fn SLDisplayModeGetPixelsHigh(_: Raw) -> usize { initialize_display(); DISPLAY.height as usize }
    fn SLSDisplayGetCurrentHeadroom(_: u32) -> f32 { 1.0 }
    fn SLSDisplayGetPotentialHeadroom(_: u32) -> f32 { 1.0 }
    fn SLSDisplayGetReferenceHeadroom(_: u32) -> f32 { 1.0 }
    fn SLSDisplayManagerRequestDisplaysIdle() -> i32 {
        DISPLAYS_IDLE_LOGGED.call_once(|| {
            crate::logging::with_logging(|| tracing::debug!("SLSDisplayManagerRequestDisplaysIdle ignored"));
        });
        0
    }
    fn SLSCopyDisplayUUID(display: u32, destination: *mut Raw) -> i32 {
        initialize_display();
        if destination.is_null() { return 1000; }
        let uuid = raw(cf::uuid(VirtualDisplay::uuid_bytes(display)));
        unsafe { destination.write(uuid) };
        if uuid.is_null() { 1000 } else { 0 }
    }
    fn SLSGetDisplayDepth(_: u32, depth: *mut i32) -> i32 {
        initialize_display();
        unsafe { write_out(depth, 4) };
        0
    }
    fn SLDisplayCopyColorSpace(_: u32) -> Raw {
        initialize_display();
        raw(bitmap::color_space())
    }
    fn SLSCopyDisplayColorSpace(display: u32, destination: *mut Raw) -> i32 {
        if destination.is_null() { return 1000; }
        let color_space = unsafe { SLDisplayCopyColorSpace(display) };
        unsafe { destination.write(color_space) };
        if color_space.is_null() { 1000 } else { 0 }
    }
    fn SLSCopyWindowColorSpace(_: u32, _: u32, destination: *mut Raw) -> i32 {
        unsafe { SLSCopyDisplayColorSpace(DISPLAY.id, destination) }
    }
    fn SLSessionCopyCurrentDictionary() -> Raw {
        initialize_display();
        a4d_skylight::runtime::session_dictionary().into_raw()
    }
    fn SLSServerPort() -> u32 {
        initialize_display();
        let name = window_server_port().map_or(0, |(name, _)| name);
        SERVER_PORT_LOGGED.call_once(|| {
            crate::logging::with_logging(|| tracing::debug!(port = name, "SLSServerPort"));
        });
        name
    }
    fn SLWindowServerCFMachPort() -> Raw {
        initialize_display();
        raw(window_server_port().map(|(_, object)| object))
    }
}
