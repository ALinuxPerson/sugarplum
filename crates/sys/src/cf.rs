//! CoreFoundation reference ownership.

use std::ffi::c_void;
use std::ptr::NonNull;

#[allow(unsafe_code)]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

/// Release one CoreFoundation reference.
///
/// # Safety
/// The caller must own a live CoreFoundation reference and give up that ownership.
#[allow(unsafe_code)]
pub unsafe fn release(object: NonNull<c_void>) {
    unsafe { CFRelease(object.as_ptr()) };
}
