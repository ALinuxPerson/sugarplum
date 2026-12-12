//! Intel Big Sur C ABI for the Rust SkyLight implementation.

#![cfg(target_os = "macos")]

use a4d_base::AquaIpcMsg;
use a4d_skylight::{runtime, window};
use std::ffi::{CStr, c_char};

macro_rules! abi {
    ($(fn $name:ident($($args:tt)*) $(-> $ret:ty)? $body:block)*) => {
        $(
            #[allow(unsafe_code)]
            #[unsafe(no_mangle)]
            unsafe extern "C" fn $name($($args)*) $(-> $ret)? $body
        )*
    };
}

mod display;
mod events;
mod logging;
mod process;
mod spaces;
mod surfaces;
mod windows;

// Private ABI out pointers may be null. Stores use the exact caller ABI width
// and avoid borrowing two potentially aliased output pointers simultaneously.
#[allow(unsafe_code)]
unsafe fn write_out<T>(target: *mut T, value: T) {
    if !target.is_null() {
        unsafe { target.write(value) };
    }
}

fn initialize_display() {
    logging::with_logging(runtime::initialize);
}

abi! {
    fn SLSMainConnectionID() -> u32 {
        initialize_display();
        a4d_skylight::main_connection_id()
    }
    fn _SLSDefaultConnection() -> u32 {
        unsafe { SLSMainConnectionID() }
    }
    fn SLSServerIsConnected() -> i32 {
        initialize_display();
        1
    }
    fn SLSGetDenyWindowServerConnections() -> i32 { 0 }
    fn SLSServerMightHaveAcceleration() -> i32 { 0 }

    fn aqua_appkit_open_application() {
        logging::with_logging(runtime::open_application);
    }
    fn aqua_appkit_post_input(message: AquaIpcMsg, x: f64, y: f64) {
        logging::with_logging(|| runtime::direct_input(message, x, y));
    }
    fn aqua_appkit_schedule_repaint() {
        logging::with_logging(a4d_skylight::schedule_repaint);
    }
    fn aqua_appkit_set_active(active: i32) {
        logging::with_logging(|| runtime::request_activation(active != 0));
    }
    fn aqua_appkit_set_keyboard_layout(name: *const c_char) {
        let name = if name.is_null() { String::new() } else {
            unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned()
        };
        logging::with_logging(|| runtime::request_layout(name));
    }
    fn aqua_repaint_layer_windows() {
        logging::with_logging(window::repaint);
    }
}

// These exports intentionally preserve the zero-return compatibility stubs.
macro_rules! stub {
    ($($name:ident),* $(,)?) => {
        abi! {
            $(fn $name() -> std::ffi::c_long {
                if std::env::var_os("A4D_SKYLIGHT_STUB_VERBOSE").is_some() {
                    logging::with_logging(|| tracing::info!(symbol = stringify!($name), "STUB"));
                }
                0
            })*
        }
    };
}

stub!(
    SLSCoordinatedLocalNotificationCenter,
    SLSCopyCoordinatedDistributedNotificationFencePort,
    SLSCopySystemStatusBarMetrics,
    SLSDisplayGetCurrentVBLDeltaInNanoseconds,
    SLSDisplayGetPreferHDR10,
    SLSDisplayGetPriorVBLTimeInNanoseconds,
    SLSHWCaptureWindowListInRectWithSeed,
    SLSSpaceClientDrivenMoveSpacersToPointFenced,
    SLSTileSpaceMoveSpacersForSizeFenced,
    SLSTransactionSystemStatusBarRegisterReplicantWindow,
    SLSTransactionSystemStatusBarRegisterSortedWindow,
    SLSTransactionSystemStatusBarSetSelectedContentFrame,
    SLSTransactionSystemStatusBarUnregisterWindow,
);
