//! Process serial number helpers backed by Big Sur LaunchServices.

use a4d_sys::{cf, darwin};
use darwin::Raw;
use std::ptr::null_mut;
use sugarplum_models::Pid;

/// `ProcessSerialNumber` as Carbon and SkyLight lay it out.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProcessSerialNumber {
    pub high: u32,
    pub low: u32,
}

/// `kLSDefaultSessionID`.
const CURRENT_SESSION: i32 = -2;

/// Low word of `kCurrentProcess`.
pub const CURRENT_PROCESS: u32 = 2;

/// `procNotFound` (-600) returned by `SLPSGetCurrentProcess` and `SLPSGetFrontProcess`.
pub const PROC_NOT_FOUND: i32 = -600;

type CompareAsnsLong = unsafe extern "C" fn(i32, u32, u32, u32, u32) -> i32;

/// Compare two process serial numbers via Big Sur `_LSCompareASNsLong`.
#[allow(unsafe_code)]
pub fn equal(a: ProcessSerialNumber, b: ProcessSerialNumber) -> bool {
    // SAFETY: `_LSCompareASNsLong` takes session ID and two (high, low) PSN pairs
    // and returns 0 when the ASNs refer to the same process (Big Sur 0x7fff2082e276).
    let compare = unsafe { a4d_sys::darwin_fn!(c"_LSCompareASNsLong", CompareAsnsLong) };
    equal_with(a, b, compare)
}

#[allow(unsafe_code)]
fn equal_with(
    a: ProcessSerialNumber,
    b: ProcessSerialNumber,
    compare: Option<CompareAsnsLong>,
) -> bool {
    let Some(compare) = compare else {
        return a == b;
    };
    // SAFETY: The resolved LaunchServices comparator accepts these integers by value.
    unsafe { compare(CURRENT_SESSION, a.high, a.low, b.high, b.low) == 0 }
}

/// Resolve the calling process's serial number via LaunchServices, mirroring
/// Big Sur `__SLPSGetCurrentProcess` (`0x7fff24d35dec`).
#[allow(unsafe_code)]
pub fn current() -> Option<ProcessSerialNumber> {
    type CurrentApplicationAsn = unsafe extern "C" fn() -> Raw;
    type CopyApplicationInfoItem = unsafe extern "C" fn(i32, Raw, Raw) -> Raw;
    type ExtractHighAndLow = unsafe extern "C" fn(Raw, *mut u32, *mut u32) -> bool;

    // SAFETY: Signatures match Big Sur 20G1443 LaunchServices exports.
    // `_LSGetCurrentApplicationASN` returns a borrowed ASN; `_LSCopyApplicationInformationItem`
    // returns an owned CF object wrapped in `cf::Object::from_owned` for release on drop.
    unsafe {
        let get_current =
            a4d_sys::darwin_fn!(c"_LSGetCurrentApplicationASN", CurrentApplicationAsn)?;
        let copy_info = a4d_sys::darwin_fn!(
            c"_LSCopyApplicationInformationItem",
            CopyApplicationInfoItem
        )?;
        let extract = a4d_sys::darwin_fn!(c"_LSASNExtractHighAndLowParts", ExtractHighAndLow)?;
        let k_ls_asn_key = *darwin::symbol(c"_kLSASNKey")?.cast::<Raw>().as_ptr();
        if k_ls_asn_key.is_null() {
            return None;
        }
        let current_asn = get_current();
        if current_asn.is_null() {
            return None;
        }
        let asn = cf::Object::from_owned(copy_info(CURRENT_SESSION, current_asn, k_ls_asn_key))?;
        let mut psn = ProcessSerialNumber::default();
        extract(asn.as_raw(), &mut psn.high, &mut psn.low);
        (psn.low != 0).then_some(psn)
    }
}

/// Resolve the frontmost process's serial number via LaunchServices, mirroring
/// Big Sur `__SLPSGetFrontProcess` (`0x7fff24d35f92`).
#[allow(unsafe_code)]
pub fn front() -> Option<ProcessSerialNumber> {
    type CopyFrontApplication = unsafe extern "C" fn(i32) -> Raw;
    type ExtractHighAndLow = unsafe extern "C" fn(Raw, *mut u32, *mut u32) -> bool;

    // SAFETY: Signatures match Big Sur 20G1443 LaunchServices exports.
    // `_LSCopyFrontApplication` returns a +1 CF object released via `cf::Object::from_owned`.
    unsafe {
        let copy_front = a4d_sys::darwin_fn!(c"_LSCopyFrontApplication", CopyFrontApplication)?;
        let extract = a4d_sys::darwin_fn!(c"_LSASNExtractHighAndLowParts", ExtractHighAndLow)?;
        let asn = cf::Object::from_owned(copy_front(CURRENT_SESSION))?;
        let mut psn = ProcessSerialNumber::default();
        let ok = extract(asn.as_raw(), &mut psn.high, &mut psn.low);
        ok.then_some(psn)
    }
}

/// Ask LaunchServices to make `psn` frontmost. Returns `None` if LaunchServices
/// is not loaded.
#[allow(unsafe_code)]
pub fn set_front(psn: ProcessSerialNumber) -> Option<i32> {
    if psn.high == 0 && psn.low == CURRENT_PROCESS {
        crate::appkit::set_current_front()
    } else {
        type SetFrontApplication = unsafe extern "C" fn(i32, u32, u32, Raw) -> i32;
        // SAFETY: `_LSSetFrontApplicationLong` signature matches Big Sur 20G1443
        // (`0x7fff20987161`): `(LSSessionID, uint32_t high, uint32_t low, CFDictionaryRef)`.
        unsafe {
            let set = a4d_sys::darwin_fn!(c"_LSSetFrontApplicationLong", SetFrontApplication)?;
            Some(set(CURRENT_SESSION, psn.high, psn.low, null_mut()))
        }
    }
}

/// Resolve the Darwin PID for a process serial number via LaunchServices.
#[allow(unsafe_code)]
pub fn pid_for_psn(psn: ProcessSerialNumber) -> Option<Pid> {
    type AsnCreate = unsafe extern "C" fn(Raw, u32, u32) -> Raw;
    type CopyApplicationInfoItem = unsafe extern "C" fn(i32, Raw, Raw) -> Raw;

    // SAFETY: Signatures match Big Sur 20G1443 LaunchServices exports.
    // `_LSASNCreate` and `_LSCopyApplicationInformationItem` return +1 CF objects
    // wrapped in `cf::Object::from_owned` for release on drop.
    unsafe {
        let asn_create = a4d_sys::darwin_fn!(c"_LSASNCreate", AsnCreate)?;
        let copy_info = a4d_sys::darwin_fn!(
            c"_LSCopyApplicationInformationItem",
            CopyApplicationInfoItem
        )?;
        let k_ls_pid_key = *darwin::symbol(c"_kLSPIDKey")?.cast::<Raw>().as_ptr();
        if k_ls_pid_key.is_null() {
            return None;
        }
        let asn = cf::Object::from_owned(asn_create(null_mut(), psn.high, psn.low))?;
        let pid_obj =
            cf::Object::from_owned(copy_info(CURRENT_SESSION, asn.as_raw(), k_ls_pid_key))?;
        let pid = cf::read_i64(pid_obj.as_raw())?;
        u32::try_from(pid).ok().filter(|&p| p > 0).map(Pid)
    }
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

        assert!(equal_with(a, b, None));
        assert!(!equal_with(a, diff_low, None));
        assert!(!equal_with(a, diff_high, None));
        assert!(equal_with(self_psn, self_psn, None));
    }

    #[test]
    fn equal_uses_launchservices_result_when_available() {
        extern "C" fn compare(
            session: i32,
            a_high: u32,
            a_low: u32,
            b_high: u32,
            b_low: u32,
        ) -> i32 {
            if (session, a_high, a_low, b_high, b_low) == (-2, 0, 2, 1, 0x2002) {
                return 0;
            }
            -1
        }

        let current = ProcessSerialNumber {
            high: 0,
            low: CURRENT_PROCESS,
        };
        let registered = ProcessSerialNumber {
            high: 1,
            low: 0x2002,
        };
        assert!(equal_with(current, registered, Some(compare)));
        assert!(!equal_with(registered, registered, Some(compare)));
    }
}
