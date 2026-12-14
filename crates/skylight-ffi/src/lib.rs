//! Intel Big Sur C ABI for the Rust SkyLight implementation.

#![cfg(target_os = "macos")]

use a4d_skylight::{SkyLight, runtime};
use std::ffi::{CStr, c_char};
use std::sync::LazyLock;
use sugarplum_protocol::Frame;

macro_rules! abi {
    ($(fn $name:ident($($args:tt)*) $(-> $ret:ty)? $body:block)*) => {
        $(
            #[allow(unsafe_code)]
            #[unsafe(no_mangle)]
            unsafe extern "C" fn $name($($args)*) $(-> $ret)? $body
        )*
    };
}

/// The process's SkyLight state, the only one there is.
static SKYLIGHT: LazyLock<SkyLight> = LazyLock::new(SkyLight::new);

fn skylight() -> &'static SkyLight {
    &SKYLIGHT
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

abi! {
    fn SLSMainConnectionID() -> u32 {
        logging::with_logging(|| skylight().main_connection_id()).0
    }
    fn _SLSDefaultConnection() -> u32 {
        unsafe { SLSMainConnectionID() }
    }
    fn SLSServerIsConnected() -> i32 {
        1
    }
    fn SLSGetDenyWindowServerConnections() -> i32 { 0 }
    fn SLSServerMightHaveAcceleration() -> i32 { 0 }

    fn aqua_appkit_open_application() {
        logging::with_logging(runtime::open_application);
    }
    fn aqua_appkit_post_input(message: Frame, x: f64, y: f64) {
        logging::with_logging(|| skylight().direct_input(message, x, y));
    }
    fn aqua_appkit_schedule_repaint() {
        logging::with_logging(|| skylight().schedule_repaint());
    }
    fn aqua_appkit_set_active(active: i32) {
        logging::with_logging(|| skylight().request_activation(active != 0));
    }
    fn aqua_appkit_set_keyboard_layout(name: *const c_char) {
        let name = if name.is_null() { String::new() } else {
            unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned()
        };
        logging::with_logging(|| skylight().request_layout(name));
    }
    fn aqua_repaint_layer_windows() {
        logging::with_logging(|| skylight().repaint_windows());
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
    SLSTransactionSystemStatusBarSetSelectedContentFrame,
);
