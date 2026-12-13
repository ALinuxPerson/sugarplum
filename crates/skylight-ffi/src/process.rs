use a4d_skylight::{runtime, set_current_front};
use a4d_sys::darwin::{self, Raw};

use super::logging::with_logging;

/// `ProcessSerialNumber` as Carbon lays it out.
#[repr(C)]
struct ProcessSerialNumber {
    high: u32,
    low: u32,
}

/// `kLSDefaultSessionID`.
const CURRENT_SESSION: i32 = -2;

/// The low word of the `kCurrentProcess` serial number.
const CURRENT_PROCESS: u32 = 2;

type SetFrontApplication = unsafe extern "C" fn(i32, u32, u32, Raw) -> i32;

// The signatures are read from the Big Sur shared cache. `None` means
// LaunchServices is not loaded.
#[allow(unsafe_code)]
unsafe fn set_front(psn: &ProcessSerialNumber) -> Option<i32> {
    if psn.high == 0 && psn.low == CURRENT_PROCESS {
        set_current_front()
    } else {
        let set = darwin::symbol(c"_LSSetFrontApplicationLong")?;
        unsafe {
            let set: SetFrontApplication = std::mem::transmute(set.as_ptr());
            Some(set(
                CURRENT_SESSION,
                psn.high,
                psn.low,
                std::ptr::null_mut(),
            ))
        }
    }
}

// Apple's WindowServer tells LaunchServices about a front process change, and
// launchservicesd then notifies the apps that gained and lost the menu bar.
abi! {
    // Big Sur 20G1443 at 0x7fff24d36152 clears esi and edx, then jumps
    // to the options variant with the caller's PSN pointer unchanged.
    fn SLPSSetFrontProcess(psn: *const ProcessSerialNumber) -> i32 {
        unsafe { _SLPSSetFrontProcessWithOptions(psn, 0, 0) }
    }

    fn _SLPSSetFrontProcessWithOptions(psn: *const ProcessSerialNumber, window: u32, options: u32) -> i32 {
        with_logging(|| {
            let Some(psn) = (unsafe { psn.as_ref() }) else {
                return 1001;
            };
            let Some(status) = (unsafe { set_front(psn) }) else {
                return 0;
            };
            tracing::info!(high = psn.high, low = psn.low, window, options, status, "set front process");
            // The compositor activates an app once it maps a window, so activate
            // the app's own process here as WindowServer would.
            if psn.high == 0 && psn.low == CURRENT_PROCESS {
                runtime::request_activation(true);
            }
            0
        })
    }
}
