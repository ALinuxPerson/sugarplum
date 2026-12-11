//! Owned and borrowed references to libxpc objects.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::marker::PhantomData;
use std::ptr::{NonNull, null, null_mut};

pub type Raw = *mut c_void;
pub type Callback = extern "C" fn(Raw, Raw, Raw);

// These declarations match the Darwin SDK. The block adapter forwards borrowed pointers.
#[allow(unsafe_code)]
unsafe extern "C" {
    fn xpc_release(object: Raw);
    fn xpc_retain(object: Raw) -> Raw;
    fn xpc_dictionary_create(keys: *const *const c_char, values: *const Raw, count: usize) -> Raw;
    fn xpc_dictionary_create_reply(message: Raw) -> Raw;
    fn xpc_dictionary_get_remote_connection(message: Raw) -> Raw;
    fn xpc_dictionary_get_value(message: Raw, key: *const c_char) -> Raw;
    fn xpc_dictionary_get_array(message: Raw, key: *const c_char) -> Raw;
    fn xpc_dictionary_get_string(message: Raw, key: *const c_char) -> *const c_char;
    fn xpc_dictionary_get_uint64(message: Raw, key: *const c_char) -> u64;
    fn xpc_dictionary_get_int64(message: Raw, key: *const c_char) -> i64;
    fn xpc_dictionary_get_bool(message: Raw, key: *const c_char) -> bool;
    fn xpc_dictionary_set_value(message: Raw, key: *const c_char, value: Raw);
    fn xpc_dictionary_set_bool(message: Raw, key: *const c_char, value: bool);
    fn xpc_dictionary_set_int64(message: Raw, key: *const c_char, value: i64);
    fn xpc_dictionary_set_uint64(message: Raw, key: *const c_char, value: u64);
    fn xpc_dictionary_set_double(message: Raw, key: *const c_char, value: f64);
    fn xpc_dictionary_set_string(message: Raw, key: *const c_char, value: *const c_char);
    fn xpc_dictionary_set_uuid(message: Raw, key: *const c_char, value: *const u8);
    fn xpc_array_get_count(array: Raw) -> usize;
    fn xpc_array_get_uint64(array: Raw, index: usize) -> u64;
    fn xpc_connection_create_mach_service(name: *const c_char, queue: Raw, flags: u64) -> Raw;
    fn xpc_connection_create_from_endpoint(endpoint: Raw) -> Raw;
    fn xpc_connection_set_target_queue(connection: Raw, queue: Raw);
    fn xpc_connection_get_pid(connection: Raw) -> c_int;
    fn xpc_connection_cancel(connection: Raw);
    fn xpc_connection_resume(connection: Raw);
    fn xpc_connection_send_message(connection: Raw, message: Raw);
    fn dispatch_queue_create(label: *const c_char, attr: Raw) -> Raw;
    fn dispatch_main() -> !;
    fn a4d_xpc_send_reply(connection: Raw, request: Raw, queue: Raw, callback: Callback);
    fn a4d_xpc_handle(connection: Raw, callback: Callback, context: Raw);
    fn a4d_xpc_kind(object: Raw) -> c_int;
    fn a4d_xpc_apply(
        dictionary: Raw,
        callback: extern "C" fn(Raw, *const c_char, Raw) -> bool,
        context: Raw,
    );
}

#[derive(Clone, Copy)]
pub struct Borrowed<'a>(NonNull<c_void>, PhantomData<&'a c_void>);

pub struct Owned(NonNull<c_void>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dictionary,
    Connection,
    Endpoint,
    ConnectionInvalid,
    Error,
    Other,
}

// libxpc accepts live objects of the documented type. The wrappers preserve
// the callback/owner lifetimes and check object kinds at untyped boundaries.
#[allow(unsafe_code)]
impl<'a> Borrowed<'a> {
    /// The pointer must identify a live XPC object throughout the returned lifetime.
    ///
    /// # Safety
    /// Callers must bound the lifetime to the owner or the XPC callback.
    pub unsafe fn from_raw(raw: Raw) -> Option<Self> {
        NonNull::new(raw).map(|ptr| Self(ptr, PhantomData))
    }

    pub fn raw(self) -> Raw {
        self.0.as_ptr()
    }

    pub fn retain(self) -> Owned {
        unsafe { Owned::from_create(xpc_retain(self.raw())).expect("XPC retain returned null") }
    }

    pub fn kind(self) -> Kind {
        match unsafe { a4d_xpc_kind(self.raw()) } {
            1 => Kind::Dictionary,
            2 => Kind::Connection,
            3 => Kind::Endpoint,
            4 => Kind::ConnectionInvalid,
            5 => Kind::Error,
            _ => Kind::Other,
        }
    }
}

impl Owned {
    fn from_create(raw: Raw) -> Option<Self> {
        NonNull::new(raw).map(Self)
    }
    pub fn borrow(&self) -> Borrowed<'_> {
        Borrowed(self.0, PhantomData)
    }
}

impl Drop for Owned {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // The object was obtained via create or an explicit retain.
        unsafe { xpc_release(self.0.as_ptr()) };
    }
}

#[derive(Clone, Copy)]
pub struct Dictionary<'a>(Borrowed<'a>);

// Dictionary operations only receive a type-checked dictionary object, live
// values and NUL-terminated keys. libxpc copies or retains inserted values.
#[allow(unsafe_code)]
impl<'a> Dictionary<'a> {
    pub fn from_object(object: Borrowed<'a>) -> Option<Self> {
        (object.kind() == Kind::Dictionary).then_some(Self(object))
    }

    pub fn create() -> Owned {
        unsafe { Owned::from_create(xpc_dictionary_create(null(), null(), 0)) }
            .expect("XPC dictionary allocation failed")
    }

    pub fn raw(self) -> Raw {
        self.0.raw()
    }
    pub fn reply(self) -> Option<Owned> {
        unsafe { Owned::from_create(xpc_dictionary_create_reply(self.raw())) }
    }
    pub fn remote(self) -> Option<Borrowed<'a>> {
        unsafe { Borrowed::from_raw(xpc_dictionary_get_remote_connection(self.raw())) }
    }
    pub fn value(self, key: &CStr) -> Option<Owned> {
        unsafe { Borrowed::from_raw(xpc_dictionary_get_value(self.raw(), key.as_ptr())) }
            .map(Borrowed::retain)
    }
    pub fn is_string(self, key: &CStr, value: &CStr) -> bool {
        let ptr = unsafe { xpc_dictionary_get_string(self.raw(), key.as_ptr()) };
        !ptr.is_null() && unsafe { CStr::from_ptr(ptr) == value }
    }
    pub fn has_string(self, key: &CStr) -> bool {
        !unsafe { xpc_dictionary_get_string(self.raw(), key.as_ptr()) }.is_null()
    }
    pub fn uint(self, key: &CStr) -> u64 {
        unsafe { xpc_dictionary_get_uint64(self.raw(), key.as_ptr()) }
    }
    pub fn int(self, key: &CStr) -> i64 {
        unsafe { xpc_dictionary_get_int64(self.raw(), key.as_ptr()) }
    }
    pub fn boolean(self, key: &CStr) -> bool {
        unsafe { xpc_dictionary_get_bool(self.raw(), key.as_ptr()) }
    }
    pub fn array(self, key: &CStr) -> Option<impl Iterator<Item = u64> + 'a> {
        let array =
            unsafe { Borrowed::from_raw(xpc_dictionary_get_array(self.raw(), key.as_ptr()))? }
                .retain();
        Some(
            (0..unsafe { xpc_array_get_count(array.borrow().raw()) })
                .map(move |index| unsafe { xpc_array_get_uint64(array.borrow().raw(), index) }),
        )
    }

    pub fn set(self, key: &CStr, value: Borrowed<'_>) {
        unsafe { xpc_dictionary_set_value(self.raw(), key.as_ptr(), value.raw()) };
    }
    pub fn set_bool(self, key: &CStr, value: bool) {
        unsafe { xpc_dictionary_set_bool(self.raw(), key.as_ptr(), value) };
    }
    pub fn set_int(self, key: &CStr, value: i64) {
        unsafe { xpc_dictionary_set_int64(self.raw(), key.as_ptr(), value) };
    }
    pub fn set_uint(self, key: &CStr, value: u64) {
        unsafe { xpc_dictionary_set_uint64(self.raw(), key.as_ptr(), value) };
    }
    pub fn set_double(self, key: &CStr, value: f64) {
        unsafe { xpc_dictionary_set_double(self.raw(), key.as_ptr(), value) };
    }
    pub fn set_string(self, key: &CStr, value: &CStr) {
        unsafe { xpc_dictionary_set_string(self.raw(), key.as_ptr(), value.as_ptr()) };
    }
    pub fn set_uuid(self, key: &CStr, value: &[u8; 16]) {
        unsafe { xpc_dictionary_set_uuid(self.raw(), key.as_ptr(), value.as_ptr()) };
    }

    pub fn merge(self, other: Self) {
        if self.raw() == other.raw() {
            return;
        }
        extern "C" fn copy(destination: Raw, key: *const c_char, value: Raw) -> bool {
            // The apply bridge calls us synchronously with live objects and a valid key.
            unsafe { xpc_dictionary_set_value(destination, key, value) };
            true
        }
        unsafe { a4d_xpc_apply(other.raw(), copy, self.raw()) };
    }

    pub fn copy(self) -> Owned {
        let copy = Self::create();
        copy.dictionary().merge(self);
        copy
    }
}

impl Owned {
    pub fn dictionary(&self) -> Dictionary<'_> {
        Dictionary::from_object(self.borrow()).expect("expected an XPC dictionary")
    }
}

pub struct SerialQueue(NonNull<c_void>);

#[derive(Clone, Copy)]
pub struct Connection<'a>(Borrowed<'a>);

// Each operation requires a live connection. The callback adapter retains
// the native XPC block as long as the handler is installed.
#[allow(unsafe_code)]
impl<'a> Connection<'a> {
    pub fn from_object(object: Borrowed<'a>) -> Option<Self> {
        (object.kind() == Kind::Connection).then_some(Self(object))
    }
    pub fn listen(name: &CStr, queue: &SerialQueue) -> Option<Owned> {
        unsafe {
            Owned::from_create(xpc_connection_create_mach_service(
                name.as_ptr(),
                queue.0.as_ptr(),
                1,
            ))
        }
    }
    pub fn connect(name: &CStr, queue: &SerialQueue) -> Option<Owned> {
        unsafe {
            Owned::from_create(xpc_connection_create_mach_service(
                name.as_ptr(),
                queue.0.as_ptr(),
                0,
            ))
        }
    }

    /// Invoke a process-long callback with borrowed XPC references.
    pub fn send_with_reply(self, message: Dictionary<'_>, queue: &SerialQueue, callback: Callback) {
        unsafe { a4d_xpc_send_reply(self.0.raw(), message.raw(), queue.0.as_ptr(), callback) };
    }

    pub fn from_endpoint(endpoint: Borrowed<'_>) -> Option<Owned> {
        if endpoint.kind() != Kind::Endpoint {
            return None;
        }
        unsafe { Owned::from_create(xpc_connection_create_from_endpoint(endpoint.raw())) }
    }
    pub fn pid(self) -> i32 {
        unsafe { xpc_connection_get_pid(self.0.raw()) }
    }
    pub fn send(self, message: Dictionary<'_>) {
        unsafe { xpc_connection_send_message(self.0.raw(), message.raw()) };
    }
    pub fn resume(self) {
        unsafe { xpc_connection_resume(self.0.raw()) };
    }
    pub fn cancel(self) {
        unsafe { xpc_connection_cancel(self.0.raw()) };
    }
    pub fn set_queue(self, queue: &SerialQueue) {
        unsafe { xpc_connection_set_target_queue(self.0.raw(), queue.0.as_ptr()) };
    }
    /// Install a callback for this connection.
    ///
    /// # Safety
    /// The context and callback must remain valid for every invocation, and the
    /// callback must handle borrowed XPC references without unwinding.
    pub unsafe fn set_handler(self, callback: Callback, context: Raw) {
        unsafe { a4d_xpc_handle(self.0.raw(), callback, context) };
    }
}

impl Owned {
    pub fn connection(&self) -> Connection<'_> {
        Connection::from_object(self.borrow()).expect("expected an XPC connection")
    }
}

impl SerialQueue {
    /// Create a serial dispatch queue for a process-long server.
    #[allow(unsafe_code)]
    pub fn create(label: &CStr) -> Option<Self> {
        NonNull::new(unsafe { dispatch_queue_create(label.as_ptr(), null_mut()) }).map(Self)
    }
}

#[allow(unsafe_code)]
pub fn dispatch_forever() -> ! {
    // Transfers control to libdispatch until process exit.
    unsafe { dispatch_main() }
}
