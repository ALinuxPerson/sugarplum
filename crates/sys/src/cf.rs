//! CoreFoundation ownership, value conversions and custom CF classes.

use crate::coregraphics::srgb;
use crate::darwin::Raw;
use color::{AlphaColor, Srgb};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFBundle, CFData, CFDictionary, CFMachPort, CFMutableDictionary, CFNumber,
    CFRetained, CFString, CFType, CFUUID, Type,
};
use objc2_core_graphics::{CGColor, CGColorRenderingIntent};
use std::ffi::{CStr, c_long, c_void};
use std::marker::PhantomData;
use std::ptr::{NonNull, null_mut};
use std::sync::{Mutex, OnceLock};

unsafe extern "C" {
    /// The class of every constant CFString. Only its address is used.
    static __CFConstantStringClassReference: c_void;
}

/// A CFString laid out at compile time, as clang does for `CFSTR`.
///
/// CoreFoundation never frees one, so retaining and releasing it do nothing. The static that holds it
/// belongs in the `__DATA,__cfstring` section, and its characters in `__TEXT,__cstring`.
#[repr(C)]
pub struct ConstantString {
    class: *const c_void,
    flags: u32,
    bytes: *const u8,
    length: c_long,
}

// SAFETY: the string and its characters are immutable statics.
unsafe impl Sync for ConstantString {}

impl ConstantString {
    /// The flags clang gives a constant string of 8-bit characters.
    const EIGHT_BIT: u32 = 0x7c8;

    /// The string whose characters are `bytes`, up to the NUL that ends them.
    ///
    /// # Panics
    /// If `bytes` is not ASCII or has no NUL at the end, or has one before it. In a static this is a compile error.
    pub const fn new(bytes: &'static [u8]) -> Self {
        assert!(bytes.is_ascii(), "a constant CFString must be ASCII");
        assert!(
            CStr::from_bytes_with_nul(bytes).is_ok(),
            "a constant CFString must end with its only NUL"
        );
        Self {
            class: &raw const __CFConstantStringClassReference,
            flags: Self::EIGHT_BIT,
            bytes: bytes.as_ptr(),
            length: (bytes.len() - 1) as c_long,
        }
    }
}

/// A `CFStringRef` to a [`ConstantString`], for exporting as data.
#[repr(transparent)]
pub struct ConstantStringRef(&'static ConstantString);

impl ConstantStringRef {
    /// A reference to `string`.
    pub const fn new(string: &'static ConstantString) -> Self {
        Self(string)
    }

    /// The string's address, which stays valid for the life of the process.
    pub const fn as_raw(&self) -> Raw {
        std::ptr::from_ref(self.0).cast_mut().cast()
    }
}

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

    /// Hand this reference to the caller, who must release it.
    pub fn into_raw(self) -> Raw {
        CFRetained::into_raw(self.0).as_ptr().cast()
    }

    /// The object's CF type ID.
    pub fn type_id(&self) -> usize {
        objc2_core_foundation::CFGetTypeID(Some(&self.0))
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

/// A new CFData holding `bytes`.
pub fn data(bytes: &[u8]) -> Object {
    Object(CFData::from_bytes(bytes).into())
}

/// A new 32-bit CFNumber.
pub fn number(n: i32) -> Object {
    Object(CFNumber::new_i32(n).into())
}

/// A new 64-bit CFNumber.
pub fn number_i64(n: i64) -> Object {
    Object(CFNumber::new_i64(n).into())
}

/// A new 64-bit floating-point CFNumber.
pub fn number_f64(n: f64) -> Object {
    Object(CFNumber::new_f64(n).into())
}

/// The CFBoolean for `value`.
pub fn boolean(value: bool) -> Object {
    Object(CFBoolean::new(value).retain().into())
}

/// A new CFUUID with the given bytes, or `None` if it cannot be allocated.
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

/// Copy the integers of an array of CFNumbers. Returns `None` for null, another
/// CF type or an element that is not a number.
///
/// # Safety
/// `object` must be null or a live CF object.
pub unsafe fn read_i64_array(object: Raw) -> Option<Vec<i64>> {
    // SAFETY: the caller's contract, for the duration of this call.
    let object = unsafe { borrow(object) }?;
    let array = object.downcast_ref::<CFArray>()?;
    (0..array.count())
        .map(|index| {
            // SAFETY: the index is in bounds.
            let item = unsafe { array.value_at_index(index) };
            // SAFETY: the array holds live CF objects.
            let item = unsafe { borrow(item.cast_mut()) }?;
            item.downcast_ref::<CFNumber>()?.as_i64()
        })
        .collect()
}

/// The integer value of a CFNumber, or `None` for null or another type.
///
/// # Safety
/// `object` must be null or a live CF object.
pub unsafe fn read_i64(object: Raw) -> Option<i64> {
    // SAFETY: the caller's contract, for the duration of this call.
    let object = unsafe { borrow(object) }?;
    object.downcast_ref::<CFNumber>()?.as_i64()
}

/// The value of a CFBoolean, or `None` for null or another type.
///
/// # Safety
/// `object` must be null or a live CF object.
pub unsafe fn read_bool(object: Raw) -> Option<bool> {
    // SAFETY: the caller's contract, for the duration of this call.
    let object = unsafe { borrow(object) }?;
    Some(object.downcast_ref::<CFBoolean>()?.as_bool())
}

/// The bytes of a CFUUID, or `None` for null or another type.
///
/// # Safety
/// `object` must be null or a live CF object.
pub unsafe fn read_uuid(object: Raw) -> Option<[u8; 16]> {
    // SAFETY: the caller's contract, for the duration of this call.
    let object = unsafe { borrow(object) }?;
    let b = object.downcast_ref::<CFUUID>()?.uuid_bytes();
    Some([
        b.byte0, b.byte1, b.byte2, b.byte3, b.byte4, b.byte5, b.byte6, b.byte7, b.byte8, b.byte9,
        b.byte10, b.byte11, b.byte12, b.byte13, b.byte14, b.byte15,
    ])
}

/// The value of a CFNumber as a double, or `None` for null or another type.
///
/// # Safety
/// `object` must be null or a live CF object.
pub unsafe fn read_f64(object: Raw) -> Option<f64> {
    // SAFETY: the caller's contract, for the duration of this call.
    let object = unsafe { borrow(object) }?;
    object.downcast_ref::<CFNumber>()?.as_f64()
}

/// The element count of an array, or `None` for null or another type.
///
/// # Safety
/// `object` must be null or a live CF object.
pub unsafe fn array_count(object: Raw) -> Option<usize> {
    // SAFETY: the caller's contract, for the duration of this call.
    let object = unsafe { borrow(object) }?;
    Some(object.downcast_ref::<CFArray>()?.count() as usize)
}

/// Borrow the element at `index` of an array, or null.
///
/// # Safety
/// `object` must be null or a live CF object.
pub unsafe fn array_item(object: Raw, index: usize) -> Raw {
    // SAFETY: the caller's contract, for the duration of this call.
    let object = unsafe { borrow(object) };
    let Some(array) = object.and_then(|object| object.downcast_ref::<CFArray>()) else {
        return null_mut();
    };
    if index < array.count() as usize {
        // SAFETY: the index is in bounds.
        unsafe { array.value_at_index(index as isize) }.cast_mut()
    } else {
        null_mut()
    }
}

/// Borrow the value stored under a string key of a dictionary, or null.
///
/// # Safety
/// `object` must be null or a live CF object.
pub unsafe fn dictionary_value(object: Raw, key: &str) -> Raw {
    // SAFETY: the caller's contract, for the duration of this call.
    let object = unsafe { borrow(object) };
    let Some(dictionary) = object.and_then(|object| object.downcast_ref::<CFDictionary>()) else {
        return null_mut();
    };
    let key = CFString::from_str(key);
    let key_ptr = CFRetained::as_ptr(&key).as_ptr().cast_const().cast();
    // SAFETY: the key is a live CFString for the call.
    unsafe { dictionary.value(key_ptr) }.cast_mut()
}

/// A CGColor of any color space, in sRGB. A color already in sRGB keeps its components (as `f32`), and
/// CoreGraphics converts any other. `None` for null, another CF type, or a color CoreGraphics can't
/// convert.
///
/// # Safety
/// `object` must be null or a live CF object.
pub unsafe fn read_color(object: Raw) -> Option<AlphaColor<Srgb>> {
    // SAFETY: the caller's contract, for the duration of this call.
    let object = unsafe { borrow(object) }?;
    let color = object.downcast_ref::<CGColor>()?;
    let srgb = srgb()?;
    let color = if CGColor::color_space(Some(color)).as_ref() == Some(&srgb) {
        color.retain()
    } else {
        let intent = CGColorRenderingIntent::RenderingIntentDefault;
        // SAFETY: the options are the only argument with a requirement, and there are none.
        unsafe {
            CGColor::new_copy_by_matching_to_color_space(Some(&srgb), intent, Some(color), None)
        }?
    };
    let count = CGColor::number_of_components(Some(&color));
    let components = CGColor::components(Some(&color));
    if components.is_null() {
        return None;
    }
    // SAFETY: CoreGraphics returns `count` components that live as long as `color`, which this
    // function holds.
    let components = unsafe { std::slice::from_raw_parts(components, count) };
    let components: [f64; 4] = components.try_into().ok()?;
    Some(AlphaColor::new(components.map(|value| value as f32)))
}

/// A new array of the given objects.
pub fn array(items: &[&Object]) -> Object {
    let items: Vec<&CFType> = items.iter().map(|item| &*item.0).collect();
    let array = CFArray::from_objects(&items);
    Object(AsRef::<CFType>::as_ref(&*array).retain())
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

/// A CFMachPort for `port`, without a callback.
pub fn mach_port(port: u32) -> Option<Object> {
    let mut free = 0;
    // SAFETY: a null callback and context are allowed, and `free` is a valid out pointer.
    let value = unsafe { CFMachPort::with_port(None, port, None, null_mut(), &mut free) };
    value.map(|value| Object(value.into()))
}

/// A boolean Info.plist value as AppKit reads it: a CFBoolean, a nonzero CFNumber, or a string that
/// starts with Y, y, T, t or a digit 1 to 9.
fn flag_value(value: &CFType) -> bool {
    if let Some(boolean) = value.downcast_ref::<CFBoolean>() {
        return boolean.as_bool();
    }
    if let Some(number) = value.downcast_ref::<CFNumber>() {
        return number.as_i64().is_some_and(|number| number != 0);
    }
    value.downcast_ref::<CFString>().is_some_and(|text| {
        matches!(
            text.to_string().trim_start().chars().next(),
            Some('Y' | 'y' | 'T' | 't' | '1'..='9')
        )
    })
}

/// Whether the main bundle's Info.plist sets `key` to a true value. False without a main bundle.
pub fn main_bundle_flag(key: &str) -> bool {
    let key = CFString::from_str(key);
    CFBundle::main_bundle()
        .and_then(|bundle| bundle.value_for_info_dictionary_key(Some(&key)))
        .is_some_and(|value| flag_value(&value))
}

/// The size of CoreFoundation's `CFRuntimeBase` in the Intel ABI. A custom
/// class's storage starts after it.
const RUNTIME_BASE_BYTES: usize = 16;

unsafe extern "C" {
    fn sugarplum_register_cf_type(
        finalize: extern "C" fn(Raw),
        describe: extern "C" fn(Raw) -> Raw,
    ) -> usize;
    fn _CFRuntimeCreateInstance(
        allocator: Raw,
        type_id: usize,
        extra_bytes: isize,
        category: Raw,
    ) -> Raw;
}

/// The Rust value a custom CF class's instances carry.
pub trait Payload: Send + 'static {
    /// The text CoreFoundation shows for the instance at `address`.
    fn describe(&self, address: *const std::ffi::c_void) -> String;
}

/// A CF class whose instances each hold a `T` behind a lock.
///
/// The class is registered on first use and stays for the process.
pub struct Class<T> {
    id: OnceLock<usize>,
    payload: PhantomData<fn() -> T>,
}

impl<T: Payload> Default for Class<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Payload> Class<T> {
    /// A class that is not registered yet.
    pub const fn new() -> Self {
        // CF allocations are 16-byte aligned, so the payload after the header is too.
        const { assert!(std::mem::align_of::<Mutex<T>>() <= RUNTIME_BASE_BYTES) };
        Self {
            id: OnceLock::new(),
            payload: PhantomData,
        }
    }

    /// The class's CF type ID, or 0 if it could not be registered.
    pub fn type_id(&self) -> usize {
        *self.id.get_or_init(|| {
            // SAFETY: both callbacks match the version-zero class signatures and
            // are only ever called with instances of this class.
            unsafe { sugarplum_register_cf_type(Self::finalize, Self::describe) }
        })
    }

    /// The payload storage of an instance of this class.
    ///
    /// # Safety
    /// `object` must be an instance of a `Class<T>`.
    const unsafe fn storage(object: Raw) -> *mut Mutex<T> {
        // SAFETY: the instance was allocated with room for the payload after the base.
        unsafe { object.cast::<u8>().add(RUNTIME_BASE_BYTES) }.cast()
    }

    extern "C" fn finalize(object: Raw) {
        // SAFETY: CoreFoundation passes an instance of this class.
        let storage = unsafe { Self::storage(object) };
        // SAFETY: `create` initialized the payload, and no reference to the
        // instance remains.
        unsafe { storage.drop_in_place() };
    }

    extern "C" fn describe(object: Raw) -> Raw {
        // SAFETY: CoreFoundation passes an instance of this class.
        let storage = unsafe { Self::storage(object) };
        // SAFETY: the payload lives as long as the instance.
        let storage = unsafe { &*storage };
        let data = storage.lock().unwrap_or_else(|poison| poison.into_inner());
        string(&data.describe(object)).into_raw()
    }

    /// A new instance holding `value`.
    pub fn create(&self, value: T) -> Option<Object> {
        let id = self.type_id();
        if id == 0 {
            return None;
        }
        let size = std::mem::size_of::<Mutex<T>>() as isize;
        // SAFETY: `id` is a registered class, and the default allocator and a
        // null category are allowed.
        let object = unsafe { _CFRuntimeCreateInstance(null_mut(), id, size, null_mut()) };
        // SAFETY: the create function returns null or a +1 reference.
        let object = unsafe { Object::from_owned(object) }?;
        // SAFETY: `object` is a new instance of this class.
        let storage = unsafe { Self::storage(object.as_raw()) };
        // SAFETY: the storage is uninitialized, aligned and nobody else holds it yet.
        unsafe { storage.write(Mutex::new(value)) };
        Some(object)
    }

    /// Access an instance's value. `None` for an object of another CF type.
    pub fn with<R>(&self, object: &Object, access: impl FnOnce(&mut T) -> R) -> Option<R> {
        let id = self.type_id();
        if id == 0 || object.type_id() != id {
            return None;
        }
        // SAFETY: only this class has this type ID, so the object is one of its instances.
        let storage = unsafe { Self::storage(object.as_raw()) };
        // SAFETY: the payload lives as long as the instance, which `object` retains.
        let storage = unsafe { &*storage };
        let mut data = storage.lock().unwrap_or_else(|poison| poison.into_inner());
        Some(access(&mut data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// # Safety
    /// `object` must be null or a live CF object.
    unsafe fn text(object: Raw) -> Option<String> {
        // SAFETY: the caller's contract.
        unsafe { read_string(object) }
    }

    fn integers(object: Raw) -> Option<Vec<i64>> {
        // SAFETY: every caller passes a live object or null.
        unsafe { read_i64_array(object) }
    }

    /// The components `read_color` gives for a color.
    fn srgb_components(color: &CGColor) -> Option<[f32; 4]> {
        let object = Object::from_retained(AsRef::<CFType>::as_ref(color).retain());
        // SAFETY: `object` holds a live color.
        unsafe { read_color(object.as_raw()) }.map(|color| color.components)
    }

    #[test]
    fn an_srgb_color_reads_back_unchanged() {
        let components = [0.0, 0.439_215_7, 0.960_784_3, 0.25];
        let [red, green, blue, alpha] = components.map(f64::from);
        let color = CGColor::new_srgb(red, green, blue, alpha);
        assert_eq!(srgb_components(&color), Some(components));
        // The comparison that keeps such a color away from the conversion.
        assert_eq!(CGColor::color_space(Some(&color)), srgb());
    }

    #[test]
    fn colors_of_other_spaces_are_converted_to_srgb() {
        // Each differs from the color's own components by more than the tolerance.
        for (color, expected) in [
            (
                CGColor::new_generic_rgb(0.0, 0.5, 0.75, 0.5),
                [0.0, 0.576, 0.796, 0.5],
            ),
            (
                CGColor::new_generic_gray(0.5, 0.5),
                [0.572, 0.572, 0.572, 0.5],
            ),
        ] {
            let converted = srgb_components(&color).expect("converts");
            for (got, want) in converted.into_iter().zip(expected) {
                assert!((got - want).abs() < 0.01, "{converted:?}, not {expected:?}");
            }
        }
    }

    #[test]
    fn only_colors_are_read_as_colors() {
        let read = |object| {
            // SAFETY: both callers below pass a live object or null.
            unsafe { read_color(object) }
        };
        assert!(read(string("red").as_raw()).is_none());
        assert!(read(null_mut()).is_none());
    }

    #[test]
    fn plist_flags_follow_appkit() {
        assert!(flag_value(&boolean(true).0));
        assert!(!flag_value(&boolean(false).0));
        assert!(flag_value(&number(1).0));
        assert!(!flag_value(&number(0).0));
        for yes in ["YES", "yes", "1", "true"] {
            assert!(flag_value(&string(yes).0), "{yes}");
        }
        for no in ["NO", "0", "", "false"] {
            assert!(!flag_value(&string(no).0), "{no}");
        }
    }

    #[test]
    fn collections_hold_what_they_are_given() {
        let strings = array(&[&string("a"), &string("b")]);
        let head = first(&strings).expect("first element");
        // SAFETY: `head` is live.
        assert_eq!(unsafe { text(head.as_raw()) }.as_deref(), Some("a"));
        assert!(first(&array(&[])).is_none());
        assert!(first(&string("not an array")).is_none());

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
    fn integer_arrays_round_trip() {
        let (a, b) = (number_i64(1 << 40), number(-7));
        let numbers = array(&[&a, &b]);
        assert_eq!(integers(numbers.as_raw()), Some(vec![1 << 40, -7]));
        assert_eq!(integers(array(&[]).as_raw()), Some(vec![]));
        assert_eq!(integers(array(&[&string("x")]).as_raw()), None);
        assert_eq!(integers(string("x").as_raw()), None);
        assert_eq!(integers(null_mut()), None);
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

    struct Note(String);

    impl Payload for Note {
        fn describe(&self, _: *const std::ffi::c_void) -> String {
            self.0.clone()
        }
    }

    #[test]
    fn a_custom_class_holds_its_value_and_rejects_other_objects() {
        static CLASS: Class<Note> = Class::new();
        static OTHER: Class<Note> = Class::new();
        let note = CLASS.create(Note("hello".into())).expect("instance");
        let second = note.clone();
        drop(note);
        CLASS.with(&second, |note| note.0.push('!'));
        assert_eq!(
            CLASS.with(&second, |note| note.0.clone()),
            Some("hello!".into())
        );
        assert!(OTHER.with(&second, |_| ()).is_none());
        assert!(CLASS.with(&string("not a note"), |_| ()).is_none());
        let description = Class::<Note>::describe(second.as_raw());
        // SAFETY: `describe` returns a +1 CFString.
        let description = unsafe { Object::from_owned(description) }.expect("description");
        // SAFETY: `description` is live.
        assert_eq!(unsafe { text(description.as_raw()) }, Some("hello!".into()));
    }
}
