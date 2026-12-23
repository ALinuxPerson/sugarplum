//! CoreFoundation ownership and value conversions.

use std::ptr::NonNull;

use objc2_core_foundation::{
    CFArray, CFData, CFMutableDictionary, CFRetained, CFString, CFType, Type,
};

use crate::darwin::Raw;

/// A retained reference to any CF object.
#[derive(Clone)]
pub struct Object(CFRetained<CFType>);

// SAFETY: only refcount operations are exposed on shared handles. Mutable CF
// objects are used by the owner or require separate synchronization.
unsafe impl Send for Object {}

impl Object {
    pub(crate) fn from_retained(object: impl Into<CFRetained<CFType>>) -> Self {
        Self(object.into())
    }

    /// Take over a reference the caller owns.
    ///
    /// # Safety
    /// `object` must be null or a CF object carrying a +1 reference.
    pub unsafe fn from_owned(object: Raw) -> Option<Self> {
        let object = NonNull::new(object.cast())?;
        // SAFETY: the caller hands over one reference to a live object.
        Some(Self(unsafe { CFRetained::from_raw(object) }))
    }

    /// Add a reference to a borrowed object.
    ///
    /// # Safety
    /// `object` must be null or a live CF object.
    pub unsafe fn retain(object: Raw) -> Option<Self> {
        let object = NonNull::new(object.cast())?;
        // SAFETY: the caller guarantees the object is live.
        Some(Self(unsafe { CFRetained::retain(object) }))
    }

    /// The object's address, borrowed from this reference.
    pub fn as_raw(&self) -> Raw {
        CFRetained::as_ptr(&self.0).as_ptr().cast()
    }
}

/// A new CFString holding `text`.
pub fn string(text: &str) -> Object {
    Object(CFString::from_str(text).into())
}

/// Borrow a CF object of any type, or `None` for null.
///
/// # Safety
/// `object` must be null or a CF object that stays live for `'a`.
const unsafe fn borrow<'a>(object: Raw) -> Option<&'a CFType> {
    // SAFETY: the caller guarantees the object is live for `'a`.
    unsafe { object.cast::<CFType>().as_ref() }
}

/// Copy a CFString. Returns `None` for null or another CF type.
///
/// # Safety
/// `object` must be null or a live CF object.
pub unsafe fn read_string(object: Raw) -> Option<String> {
    // SAFETY: the caller's contract, for the duration of this call.
    let object = unsafe { borrow(object) }?;
    object.downcast_ref::<CFString>().map(ToString::to_string)
}

/// Copy the bytes of a nonempty CFData.
///
/// # Safety
/// `object` must be null or a live CF object.
pub unsafe fn copy_data(object: Raw) -> Option<Vec<u8>> {
    // SAFETY: the caller's contract, for the duration of this call.
    let object = unsafe { borrow(object) }?;
    let data = object.downcast_ref::<CFData>()?;
    (!data.is_empty()).then(|| data.to_vec())
}

/// A mutable dictionary holding the given keys and values.
pub fn dictionary(entries: &[(&Object, &Object)]) -> Object {
    let dictionary = CFMutableDictionary::<CFType, CFType>::empty();
    for (key, value) in entries {
        dictionary.set(&key.0, &value.0);
    }
    Object(AsRef::<CFType>::as_ref(&*dictionary).retain())
}

/// An array's elements. Empty for another CF type.
pub fn items(array: &Object) -> Vec<Object> {
    let Some(array) = array.0.downcast_ref::<CFArray>() else {
        return Vec::new();
    };
    (0..array.count())
        .filter_map(|index| {
            // SAFETY: the index is in bounds.
            let item = unsafe { array.value_at_index(index) }.cast_mut();
            // SAFETY: the array holds live CF objects.
            unsafe { Object::retain(item.cast()) }
        })
        .collect()
}

/// An array's first element, or `None` if it is empty or not an array.
pub fn first(array: &Object) -> Option<Object> {
    items(array).into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_foundation::CFDictionary;

    /// # Safety
    /// `object` must be null or a live CF object.
    unsafe fn text(object: Raw) -> Option<String> {
        // SAFETY: the caller's contract.
        unsafe { read_string(object) }
    }

    #[test]
    fn collections_hold_what_they_are_given() {
        let array = |items: &[&Object]| {
            let items: Vec<&CFType> = items.iter().map(|item| &*item.0).collect();
            let array = CFArray::from_objects(&items);
            Object(AsRef::<CFType>::as_ref(&*array).retain())
        };
        let strings = array(&[&string("a"), &string("b")]);
        let head = first(&strings).expect("first element");
        // SAFETY: `head` is live.
        assert_eq!(unsafe { text(head.as_raw()) }.as_deref(), Some("a"));
        assert!(first(&array(&[])).is_none());
        assert!(first(&string("not an array")).is_none());

        let entries = dictionary(&[
            (&string("one"), &string("1")),
            (&string("two"), &string("2")),
        ]);
        let entries = entries
            .0
            .downcast_ref::<CFDictionary>()
            .expect("dictionary");
        assert_eq!(entries.count(), 2);
    }

    #[test]
    fn only_nonempty_data_is_copied() {
        let copy = |bytes: &[u8]| {
            let data = Object(CFData::from_bytes(bytes).into());
            // SAFETY: `data` is live.
            unsafe { copy_data(data.as_raw()) }
        };
        assert_eq!(copy(b"uchr"), Some(b"uchr".to_vec()));
        assert_eq!(copy(b""), None);
    }
}
