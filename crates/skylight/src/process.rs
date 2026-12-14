//! Process serial number helpers backed by Big Sur LaunchServices.

use sugarplum_models::Pid;
use sugarplum_sys::launchservices::{self, Asn};

/// `ProcessSerialNumber` as Carbon and SkyLight lay it out.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProcessSerialNumber {
    /// High word.
    pub high: u32,
    /// Low word.
    pub low: u32,
}

/// Low word of `kCurrentProcess`.
pub const CURRENT_PROCESS: u32 = 2;

/// `procNotFound` (-600) returned by `SLPSGetCurrentProcess` and `SLPSGetFrontProcess`.
pub const PROC_NOT_FOUND: i32 = -600;

/// Compare two process serial numbers via Big Sur `_LSCompareASNsLong`.
pub fn equal(a: ProcessSerialNumber, b: ProcessSerialNumber) -> bool {
    equal_with(a, b, |a, b| {
        launchservices::same_process((a.high, a.low), (b.high, b.low)).ok()
    })
}

fn equal_with(
    a: ProcessSerialNumber,
    b: ProcessSerialNumber,
    compare: impl FnOnce(ProcessSerialNumber, ProcessSerialNumber) -> Option<bool>,
) -> bool {
    compare(a, b).unwrap_or(a == b)
}

/// Resolve the calling process's serial number via LaunchServices, mirroring
/// Big Sur `__SLPSGetCurrentProcess` (`0x7fff24d35dec`).
pub fn current() -> Option<ProcessSerialNumber> {
    let asn = Asn::current().ok()??.registered().ok()??;
    let (_, high, low) = asn.parts().ok()?;
    (low != 0).then_some(ProcessSerialNumber { high, low })
}

/// Resolve the frontmost process's serial number via LaunchServices, mirroring
/// Big Sur `__SLPSGetFrontProcess` (`0x7fff24d35f92`).
pub fn front() -> Option<ProcessSerialNumber> {
    let (ok, high, low) = Asn::front().ok()??.parts().ok()?;
    ok.then_some(ProcessSerialNumber { high, low })
}

/// Ask LaunchServices to make `psn` frontmost. Returns `None` if LaunchServices
/// is not loaded.
pub fn set_front(psn: ProcessSerialNumber) -> Option<i32> {
    if psn.high == 0 && psn.low == CURRENT_PROCESS {
        crate::appkit::set_current_front()
    } else {
        launchservices::set_front_process(psn.high, psn.low).ok()
    }
}

/// Resolve the Darwin PID for a process serial number via LaunchServices.
pub fn pid_for_psn(psn: ProcessSerialNumber) -> Option<Pid> {
    let pid = Asn::new(psn.high, psn.low).ok()??.pid().ok()??;
    u32::try_from(pid).ok().filter(|&pid| pid > 0).map(Pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_without_launchservices_matches_both_psn_fields() {
        // LaunchServices can resolve aliases in its session. Only the fallback
        // promises a field-by-field comparison for synthetic PSNs.
        let a = ProcessSerialNumber {
            high: 0,
            low: 0x2002,
        };
        let b = ProcessSerialNumber {
            high: 0,
            low: 0x2002,
        };
        let diff_low = ProcessSerialNumber {
            high: 0,
            low: 0x3003,
        };
        let diff_high = ProcessSerialNumber {
            high: 1,
            low: 0x2002,
        };
        let self_psn = ProcessSerialNumber {
            high: 0,
            low: CURRENT_PROCESS,
        };

        let unavailable = |_, _| None;
        assert!(equal_with(a, b, unavailable));
        assert!(!equal_with(a, diff_low, unavailable));
        assert!(!equal_with(a, diff_high, unavailable));
        assert!(equal_with(self_psn, self_psn, unavailable));
    }

    #[test]
    fn equal_uses_launchservices_result_when_available() {
        let compare = |a: ProcessSerialNumber, b: ProcessSerialNumber| {
            Some((a.high, a.low, b.high, b.low) == (0, 2, 1, 0x2002))
        };

        let current = ProcessSerialNumber {
            high: 0,
            low: CURRENT_PROCESS,
        };
        let registered = ProcessSerialNumber {
            high: 1,
            low: 0x2002,
        };
        assert!(equal_with(current, registered, compare));
        assert!(!equal_with(registered, registered, compare));
    }
}
