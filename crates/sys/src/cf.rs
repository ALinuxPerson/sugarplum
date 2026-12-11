//! CoreFoundation ownership and the typed adapters used by SkyLight.

use crate::darwin::Raw;
use objc2_core_foundation::{
    CFArray, CFData, CFMachPort, CFMutableDictionary, CFNumber, CFNumberType, CFRetained,
    CFRunLoop, CFString, CFType, CFUUID, kCFBooleanTrue, kCFTypeArrayCallBacks,
    kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks,
};
use std::ffi::{CStr, c_void};
use std::ptr::{NonNull, null, null_mut};

#[derive(Clone)]
pub struct Object(CFRetained<CFType>);

// Only refcount operations are exposed on shared handles. Mutable CF objects
// are used by the owner or require separate synchronization.
#[allow(unsafe_code)]
unsafe impl Send for Object {}

#[allow(unsafe_code)]
impl Object {
    /// Take over a reference the caller owns.
    ///
    /// # Safety
    /// `object` must be null or a CF object carrying a +1 reference.
    pub unsafe fn from_owned(object: Raw) -> Option<Self> {
        NonNull::new(object.cast()).map(|object| Self(unsafe { CFRetained::from_raw(object) }))
    }

    /// Add a reference to a borrowed object.
    ///
    /// # Safety
    /// `object` must be null or a live CF object.
    pub unsafe fn retain(object: Raw) -> Option<Self> {
        NonNull::new(object.cast()).map(|object| Self(unsafe { CFRetained::retain(object) }))
    }

    pub fn as_raw(&self) -> Raw {
        CFRetained::as_ptr(&self.0).as_ptr().cast()
    }

    pub fn into_raw(self) -> Raw {
        CFRetained::into_raw(self.0).as_ptr().cast()
    }
}

/// Release a reference owned by the caller.
///
/// # Safety
/// `object` must be a CF object carrying a +1 reference.
#[allow(unsafe_code)]
pub unsafe fn release(object: NonNull<c_void>) {
    drop(unsafe { CFRetained::<CFType>::from_raw(object.cast()) });
}

#[allow(unsafe_code)]
pub fn string(text: &CStr) -> Option<Object> {
    const UTF8: u32 = 0x0800_0100;
    unsafe { CFString::with_c_string(None, text.as_ptr(), UTF8) }.map(|value| Object(value.into()))
}

/// Copy a CFString. Returns `None` for null or another CF type.
///
/// # Safety
/// `object` must be null or a live CF object.
#[allow(unsafe_code)]
pub unsafe fn read_string(object: Raw) -> Option<String> {
    let object = unsafe { object.cast::<CFType>().as_ref() }?;
    object.downcast_ref::<CFString>().map(ToString::to_string)
}

/// Copy the bytes of a nonempty CFData.
///
/// # Safety
/// `object` must be null or a live CF object.
#[allow(unsafe_code)]
pub unsafe fn copy_data(object: Raw) -> Option<Vec<u8>> {
    let object = unsafe { object.cast::<CFType>().as_ref() }?;
    let data = object.downcast_ref::<CFData>()?;
    let length = data.length();
    if length <= 0 {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(data.byte_ptr(), length as usize) }.to_vec())
}

#[allow(unsafe_code)]
pub fn number(n: i32) -> Option<Object> {
    unsafe {
        CFNumber::new(
            None,
            CFNumberType::SInt32Type,
            std::ptr::from_ref(&n).cast(),
        )
    }
    .map(|value| Object(value.into()))
}

pub fn uuid(bytes: [u8; 16]) -> Option<Object> {
    let [a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p] = bytes;
    CFUUID::with_bytes(None, a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p)
        .map(|value| Object(value.into()))
}

#[allow(unsafe_code)]
pub fn boolean_true() -> Raw {
    unsafe { kCFBooleanTrue }.map_or(null_mut(), |value| {
        std::ptr::from_ref(value).cast_mut().cast()
    })
}

#[allow(unsafe_code)]
pub fn dictionary() -> Option<Object> {
    unsafe {
        CFMutableDictionary::new(
            None,
            0,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        )
    }
    .map(|value| Object(unsafe { CFRetained::cast_unchecked(value) }))
}

/// Set a dictionary entry, ignoring a null key or value.
///
/// # Safety
/// `dictionary` must be a mutable dictionary, and a non-null key and value must
/// be live objects accepted by its callbacks.
#[allow(unsafe_code)]
pub unsafe fn insert(dictionary: &Object, key: Raw, value: Raw) {
    if !key.is_null() && !value.is_null() {
        unsafe {
            CFMutableDictionary::set_value(
                dictionary.as_raw().cast::<CFMutableDictionary>().as_ref(),
                key,
                value,
            )
        };
    }
}

#[allow(unsafe_code)]
pub fn array(value: Option<&Object>) -> Option<Object> {
    let mut object = value.map_or(null(), |value| value.as_raw().cast_const());
    let values = if value.is_some() {
        &raw mut object
    } else {
        null_mut()
    };
    unsafe {
        CFArray::new(
            None,
            values,
            isize::from(value.is_some()),
            &raw const kCFTypeArrayCallBacks,
        )
    }
    .map(|value| Object(value.into()))
}

/// Borrow the first element, or null when the array is empty.
///
/// # Safety
/// `array` must be a CFArray.
#[allow(unsafe_code)]
pub unsafe fn first(array: &Object) -> Raw {
    let array = unsafe { &*array.as_raw().cast::<CFArray>() };
    if array.count() > 0 {
        unsafe { array.value_at_index(0) }.cast_mut()
    } else {
        null_mut()
    }
}

#[allow(unsafe_code)]
pub fn mach_port(port: u32) -> Option<Object> {
    let mut free = 0;
    // A null callback and context mirror the WindowServer compatibility port.
    unsafe { CFMachPort::with_port(None, port, None, null_mut(), &mut free) }
        .map(|value| Object(value.into()))
}

/// Spin a named AppKit run loop mode, supplied by the Objective-C caller.
///
/// # Safety
/// `mode` must be null or a live CFString.
#[allow(unsafe_code)]
pub unsafe fn run_mode(mode: Raw, timeout: f64) {
    CFRunLoop::run_in_mode(unsafe { mode.cast::<CFString>().as_ref() }, timeout, false);
}

pub fn stop_main() {
    if let Some(run_loop) = CFRunLoop::main() {
        run_loop.stop();
    }
}

/// Read an object's CF type, or `None` for null.
///
/// # Safety
/// `object` must be null or a live CF object.
#[allow(unsafe_code)]
pub unsafe fn type_id(object: Raw) -> Option<usize> {
    unsafe { object.cast::<CFType>().as_ref() }
        .map(|value| objc2_core_foundation::CFGetTypeID(Some(value)))
}
