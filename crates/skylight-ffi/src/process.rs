use sugarplum_models::{CgError, FrontOptions, Pid, WindowId};
use sugarplum_skylight::process::{self, CURRENT_PROCESS, PROC_NOT_FOUND, ProcessSerialNumber};

use super::{logging::with_logging, skylight, write_out};

// Apple's CoreGraphics re-exports CPS process helpers to SkyLight's SLPS
// exports, and WindowServer tells LaunchServices about front process changes
// before LaunchServices notifies apps that gained and lost the menu bar.
abi! {
    // Big Sur 20G1443 at 0x7fff24d35f5a compares two PSNs via _LSCompareASNsLong.
    fn _SLPSEqualProcess(a: *const ProcessSerialNumber, b: *const ProcessSerialNumber) -> bool {
        // SAFETY: the pointer is null or points to the caller's value.
        let (Some(a), Some(b)) = (unsafe { a.as_ref() }, unsafe { b.as_ref() }) else {
            return false;
        };
        process::equal(*a, *b)
    }

    // Big Sur 20G1443 at 0x7fff24d35f88 jumps directly to _SLPSEqualProcess.
    fn SLPSEqualProcess(a: *const ProcessSerialNumber, b: *const ProcessSerialNumber) -> bool {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { _SLPSEqualProcess(a, b) }
    }

    // Big Sur 20G1443 at 0x7fff24d35dec resolves the calling process's PSN.
    fn _SLPSGetCurrentProcess(psn: *mut ProcessSerialNumber) -> i32 {
        if psn.is_null() {
            return PROC_NOT_FOUND;
        }
        match process::current() {
            Some(value) => {
                // SAFETY: the out-pointer is null or the caller's storage for this value.
                unsafe { write_out(psn, value) };
                0
            }
            None => {
                // SAFETY: the out-pointer is null or the caller's storage for this value.
                unsafe { write_out(psn, ProcessSerialNumber::default()) };
                PROC_NOT_FOUND
            }
        }
    }

    // Big Sur 20G1443 at 0x7fff24d35e71 jumps directly to _SLPSGetCurrentProcess.
    fn SLPSGetCurrentProcess(psn: *mut ProcessSerialNumber) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { _SLPSGetCurrentProcess(psn) }
    }

    // Big Sur 20G1443 at 0x7fff24d35f92 resolves the frontmost process's PSN.
    fn _SLPSGetFrontProcess(psn: *mut ProcessSerialNumber) -> i32 {
        if psn.is_null() {
            return PROC_NOT_FOUND;
        }
        match process::front() {
            Some(value) => {
                // SAFETY: the out-pointer is null or the caller's storage for this value.
                unsafe { write_out(psn, value) };
                0
            }
            None => PROC_NOT_FOUND,
        }
    }

    // Big Sur 20G1443 at 0x7fff24d35fef jumps directly to _SLPSGetFrontProcess.
    fn SLPSGetFrontProcess(psn: *mut ProcessSerialNumber) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { _SLPSGetFrontProcess(psn) }
    }

    // Big Sur 20G1443 at 0x7fff24d36152 clears esi and edx, then jumps
    // to the options variant with the caller's PSN pointer unchanged.
    fn SLPSSetFrontProcess(psn: *const ProcessSerialNumber) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { _SLPSSetFrontProcessWithOptions(psn, WindowId::NONE, 0) }
    }

    // Big Sur 20G1443 at 0x7fff24d36148 jumps directly to _SLPSSetFrontProcessWithOptions.
    fn SLPSSetFrontProcessWithOptions(
        psn: *const ProcessSerialNumber,
        window: WindowId,
        options: u32,
    ) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { _SLPSSetFrontProcessWithOptions(psn, window, options) }
    }

    fn _SLPSSetFrontProcessWithOptions(
        psn: *const ProcessSerialNumber,
        window: WindowId,
        options: u32,
    ) -> i32 {
        with_logging(|| {
            // SAFETY: the pointer is null or points to the caller's value.
            let Some(psn) = (unsafe { psn.as_ref() }) else {
                return CgError::IllegalArgument.code();
            };
            // LaunchServices learns of the change first, as it does from WindowServer on macOS.
            // `None` means it is not loaded. WindowServer is told either way, and whatever status
            // LaunchServices gave: on Big Sur no request was refused, and an app with no window yet
            // still becomes the front app.
            let status = process::set_front(*psn);
            let target = if psn.high == 0 && psn.low == CURRENT_PROCESS {
                Some(Pid::current())
            } else {
                process::pid_for_psn(*psn)
            };
            tracing::info!(
                high = psn.high,
                low = psn.low,
                window = window.0,
                options,
                ?status,
                pid = target.map(|pid| pid.0),
                "set front process"
            );
            // WindowServer answers with the activation, for this process or another.
            if let Some(pid) = target {
                skylight().activate_pid(pid, FrontOptions::from_bits_retain(options));
            }
            0
        })
    }
}
