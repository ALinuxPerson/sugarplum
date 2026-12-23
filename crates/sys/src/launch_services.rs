//! LaunchServices' private call that says which app is in front.
//!
//! The Mach relay makes it and must start whether or not the framework is there, so nothing links it: the library is
//! loaded by the first call. The signature matches the Big Sur 20G1443 export.

use std::ffi::{CStr, c_void};
use std::ptr::null;

use sugarplum_models::{ProcessSerialNumber, ReturnCode};

use crate::Unavailable;
use crate::late::late_bound;

/// The library, by its real path: Darling's dyld takes an image from the Big Sur cache only for the exact path it was told.
const LIBRARY: &CStr = c"/System/Library/Frameworks/CoreServices.framework/Versions/A/Frameworks/LaunchServices.framework/Versions/A/LaunchServices";

/// `kLSDefaultSessionID`. LaunchServices turns it into the caller's own session if that has graphics access, and leaves the
/// choice to the daemon if not (`NormalizeLSSessionID`, 0x7fff208289b7).
const DEFAULT_SESSION: i32 = -2;

late_bound! {
    set_front_application_long = c"_LSSetFrontApplicationLong":
        unsafe extern "C" fn(i32, u32, u32, *const c_void) -> i32;
}

/// Why LaunchServices could not be called.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The library did not load. This is what dyld says about it.
    #[error("LaunchServices did not load: {0}")]
    NotLoaded(String),
    /// The library, which may be Darling's own, does not have the call.
    #[error(transparent)]
    Unavailable(#[from] Unavailable),
}

/// Tell LaunchServices that the app with this serial number is in front (`_LSSetFrontApplicationLong`, 0x7fff20987161), and
/// return its status. This is a synchronous request to `launchservicesd`, so it can block.
///
/// # Errors
///
/// If LaunchServices cannot be loaded or lacks the call.
pub fn set_front_application(psn: ProcessSerialNumber) -> Result<ReturnCode, Error> {
    load()?;
    let set = set_front_application_long()?;
    // SAFETY: the integers are passed by value, and a null options dictionary is allowed.
    let status = unsafe { set(DEFAULT_SESSION, psn.high, psn.low, null()) };
    Ok(ReturnCode(status))
}

/// Load the library, or find it loaded.
fn load() -> Result<(), Error> {
    // SAFETY: the path is NUL-terminated, and the library is a system framework whose initializers any process may run.
    let handle = unsafe { libc::dlopen(LIBRARY.as_ptr(), libc::RTLD_LAZY | libc::RTLD_GLOBAL) };
    if !handle.is_null() {
        return Ok(());
    }
    // SAFETY: takes no arguments.
    let reason = unsafe { libc::dlerror() };
    if reason.is_null() {
        return Err(Error::NotLoaded("no reason given".to_owned()));
    }
    // SAFETY: a non-null result is a NUL-terminated string, which lives until this thread's next dl call.
    let reason = unsafe { CStr::from_ptr(reason) };
    Err(Error::NotLoaded(reason.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The call is found but not made: it would change the front app of the Mac that runs the test.
    #[test]
    fn the_call_is_found_once_the_library_is_loaded() {
        load().unwrap();
        assert!(set_front_application_long().is_ok());
    }
}
