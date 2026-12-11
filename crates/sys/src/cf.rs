//! CoreFoundation ownership and the typed adapters used by SkyLight.

use crate::darwin::Raw;
use objc2_core_foundation::{
    CFArray, CFBoolean, CFData, CFMachPort, CFMutableDictionary, CFNumber, CFRetained, CFRunLoop,
    CFString, CFType, CFUUID, Type,
};
use std::ptr::{NonNull, null_mut};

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

pub fn string(text: &str) -> Object {
    Object(CFString::from_str(text).into())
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
    (!data.is_empty()).then(|| data.to_vec())
}

pub fn number(n: i32) -> Object {
    Object(CFNumber::new_i32(n).into())
}

pub fn boolean(value: bool) -> Object {
    Object(CFBoolean::new(value).retain().into())
}

pub fn uuid(bytes: [u8; 16]) -> Option<Object> {
    let [a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p] = bytes;
    CFUUID::with_bytes(None, a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p)
        .map(|value| Object(value.into()))
}

/// A mutable dictionary holding the given keys and values.
pub fn dictionary(entries: &[(&Object, &Object)]) -> Object {
    let dictionary = CFMutableDictionary::<CFType, CFType>::empty();
    for (key, value) in entries {
        dictionary.set(&key.0, &value.0);
    }
    Object(AsRef::<CFType>::as_ref(&*dictionary).retain())
}

pub fn array(items: &[&Object]) -> Object {
    let items: Vec<&CFType> = items.iter().map(|item| &*item.0).collect();
    let array = CFArray::from_objects(&items);
    Object(AsRef::<CFType>::as_ref(&*array).retain())
}

/// Borrow an array's first element, or null if it is empty or not an array.
#[allow(unsafe_code)]
pub fn first(array: &Object) -> Raw {
    match array.0.downcast_ref::<CFArray>() {
        // The index is in bounds.
        Some(array) if array.count() > 0 => unsafe { array.value_at_index(0) }.cast_mut(),
        _ => null_mut(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_foundation::CFDictionary;

    #[test]
    #[allow(unsafe_code)]
    fn collections_hold_what_they_are_given() {
        let strings = array(&[&string("a"), &string("b")]);
        assert_eq!(
            unsafe { read_string(first(&strings)) }.as_deref(),
            Some("a")
        );
        assert!(first(&array(&[])).is_null());
        assert!(first(&string("not an array")).is_null());

        let entries = dictionary(&[
            (&string("one"), &number(1)),
            (&string("yes"), &boolean(true)),
        ]);
        let entries = entries
            .0
            .downcast_ref::<CFDictionary>()
            .expect("dictionary");
        assert_eq!(entries.count(), 2);
    }

    #[test]
    #[allow(unsafe_code)]
    fn only_nonempty_data_is_copied() {
        let copy = |bytes: &[u8]| {
            let data = Object(CFData::from_bytes(bytes).into());
            unsafe { copy_data(data.as_raw()) }
        };
        assert_eq!(copy(b"uchr"), Some(b"uchr".to_vec()));
        assert_eq!(copy(b""), None);
    }
}
