//! Intel Big Sur C ABI for the Rust SkyLight implementation.
#![allow(non_snake_case)]
#![cfg(target_os = "macos")]

use std::ffi::{CStr, c_char};
use std::sync::LazyLock;
use sugarplum_models::ConnectionId;
use sugarplum_skylight::SkyLight;

macro_rules! abi {
    ($(fn $name:ident($($args:tt)*) $(-> $ret:ty)? $body:block)*) => {
        $(
            // Every export is an ordinary `fn`, whether or not its body is constant.
            #[allow(unsafe_code, clippy::missing_const_for_fn)]
            #[unsafe(no_mangle)]
            unsafe extern "C" fn $name($($args)*) $(-> $ret)? {
                // One debug line per call under `sugarplum_skylight_ffi::calls`, free when it is off.
                $crate::logging::trace_call(stringify!($name));
                $body
            }
        )*
    };
}

/// The process's SkyLight state, the only one there is.
static SKYLIGHT: LazyLock<SkyLight> = LazyLock::new(SkyLight::new);

fn skylight() -> &'static SkyLight {
    &SKYLIGHT
}

mod constants;
mod display;
mod events;
mod logging;
mod menu_bar;
mod process;
mod spaces;
mod surfaces;
mod windows;

// Private ABI out pointers may be null. Stores use the exact caller ABI width
// and avoid borrowing two potentially aliased output pointers simultaneously.
#[allow(unsafe_code)]
unsafe fn write_out<T>(target: *mut T, value: T) {
    if !target.is_null() {
        // SAFETY: `target` is non-null, and the caller provides storage for a `T`.
        unsafe { target.write(value) };
    }
}

abi! {
    fn SLSMainConnectionID() -> ConnectionId {
        logging::with_logging(|| skylight().main_connection_id())
    }
    fn _SLSDefaultConnection() -> ConnectionId {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { SLSMainConnectionID() }
    }
    fn SLSServerIsConnected() -> i32 {
        1
    }
    fn SLSGetDenyWindowServerConnections() -> i32 { 0 }
    // Big Sur: a one-byte bool (0x7fff24b55970).
    fn SLSServerMightHaveAcceleration() -> u8 { 0 }

    fn aqua_appkit_schedule_repaint() {
        logging::with_logging(|| skylight().schedule_repaint());
    }
    fn aqua_appkit_set_active(active: i32) {
        logging::with_logging(|| skylight().request_activation(active != 0));
    }
    fn aqua_appkit_set_keyboard_layout(name: *const c_char) {
        let name = if name.is_null() { String::new() } else {
            // SAFETY: `name` is non-null and NUL-terminated.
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
                    logging::with_logging(|| tracing::debug!(target: "sugarplum_skylight_ffi::stubs", symbol = stringify!($name), "STUB"));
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
