//! Owned and borrowed references to libxpc objects.

use block2::{Block, RcBlock};
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::runtime::Bool;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::marker::PhantomData;
use std::ptr::{NonNull, null, null_mut};

pub type Raw = *mut c_void;
pub type Callback = extern "C" fn(Raw, Raw, Raw);

// These declarations match the Darwin SDK.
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
    fn xpc_connection_create_mach_service(
        name: *const c_char,
        queue: &DispatchQueue,
        flags: u64,
    ) -> Raw;
    fn xpc_connection_create_from_endpoint(endpoint: Raw) -> Raw;
    fn xpc_connection_set_target_queue(connection: Raw, queue: &DispatchQueue);
    fn xpc_connection_get_pid(connection: Raw) -> c_int;
    fn xpc_connection_cancel(connection: Raw);
    fn xpc_connection_resume(connection: Raw);
    fn xpc_connection_send_message(connection: Raw, message: Raw);
    fn xpc_connection_set_event_handler(connection: Raw, handler: &Block<dyn Fn(Raw)>);
    fn xpc_connection_send_message_with_reply(
        connection: Raw,
        message: Raw,
        queue: &DispatchQueue,
        handler: &Block<dyn Fn(Raw)>,
    );
    // The applier returns a C `bool`, which shares `Bool`'s one-byte ABI on x86_64.
    fn xpc_dictionary_apply(
        dictionary: Raw,
        applier: &Block<dyn Fn(*const c_char, Raw) -> Bool>,
    ) -> bool;
    fn xpc_get_type(object: Raw) -> *const c_void;
    fn xpc_copy_description(object: Raw) -> *mut c_char;

    // The SDK's XPC_TYPE_* and XPC_ERROR_* macros are the addresses of these
    // globals. Their contents are never read.
    static _xpc_type_dictionary: u8;
    static _xpc_type_connection: u8;
    static _xpc_type_endpoint: u8;
    static _xpc_type_error: u8;
    static _xpc_error_connection_invalid: u8;
}

/// Longest description kept, matching the removed C daemon's `LOG_DESC_MAX`.
pub const DESCRIPTION_MAX: usize = 512;

fn truncate_description(text: String) -> String {
    truncate_to(text, DESCRIPTION_MAX)
}

fn truncate_to(mut text: String, max: usize) -> String {
    let total = text.len();
    if total <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text.push_str(&format!("... (truncated {total} bytes)"));
    text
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

    /// Human-readable dump of the object, truncated to `DESCRIPTION_MAX` bytes.
    pub fn description(self) -> String {
        let pointer = unsafe { xpc_copy_description(self.raw()) };
        if pointer.is_null() {
            return String::new();
        }
        // SAFETY: libxpc returns a NUL-terminated malloc'd string that the caller owns.
        let text = unsafe { CStr::from_ptr(pointer) }
            .to_string_lossy()
            .into_owned();
        unsafe { libc::free(pointer.cast()) };
        truncate_description(text)
    }

    pub fn kind(self) -> Kind {
        let is = |pointer: *const c_void, global: *const u8| std::ptr::eq(pointer, global.cast());
        let kind = unsafe { xpc_get_type(self.raw()) };
        if is(kind, &raw const _xpc_type_dictionary) {
            Kind::Dictionary
        } else if is(kind, &raw const _xpc_type_connection) {
            Kind::Connection
        } else if is(kind, &raw const _xpc_type_endpoint) {
            Kind::Endpoint
        } else if is(self.raw(), &raw const _xpc_error_connection_invalid) {
            Kind::ConnectionInvalid
        } else if is(kind, &raw const _xpc_type_error) {
            Kind::Error
        } else {
            Kind::Other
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
    pub fn description(self) -> String {
        self.0.description()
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
        let destination = self.raw();
        let copy = RcBlock::new(move |key: *const c_char, value: Raw| {
            // XPC applies this synchronously with a live value and a valid key.
            unsafe { xpc_dictionary_set_value(destination, key, value) };
            Bool::YES
        });
        unsafe { xpc_dictionary_apply(other.raw(), &copy) };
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

pub struct SerialQueue(DispatchRetained<DispatchQueue>);

#[derive(Clone, Copy)]
pub struct Connection<'a>(Borrowed<'a>);

// Each operation requires a live connection. XPC copies a handler block and
// keeps it as long as the handler is installed.
#[allow(unsafe_code)]
impl<'a> Connection<'a> {
    pub fn from_object(object: Borrowed<'a>) -> Option<Self> {
        (object.kind() == Kind::Connection).then_some(Self(object))
    }
    pub fn listen(name: &CStr, queue: &SerialQueue) -> Option<Owned> {
        unsafe {
            Owned::from_create(xpc_connection_create_mach_service(
                name.as_ptr(),
                &queue.0,
                1,
            ))
        }
    }
    pub fn connect(name: &CStr, queue: &SerialQueue) -> Option<Owned> {
        unsafe {
            Owned::from_create(xpc_connection_create_mach_service(
                name.as_ptr(),
                &queue.0,
                0,
            ))
        }
    }

    /// Invoke a process-long callback with borrowed XPC references.
    pub fn send_with_reply(self, message: Dictionary<'_>, queue: &SerialQueue, callback: Callback) {
        let connection = self.0.raw();
        let handler = RcBlock::new(move |reply: Raw| callback(null_mut(), connection, reply));
        unsafe {
            xpc_connection_send_message_with_reply(connection, message.raw(), &queue.0, &handler)
        };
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
        unsafe { xpc_connection_set_target_queue(self.0.raw(), &queue.0) };
    }
    /// Install a callback for this connection.
    ///
    /// # Safety
    /// The context and callback must remain valid for every invocation, and the
    /// callback must handle borrowed XPC references without unwinding.
    pub unsafe fn set_handler(self, callback: Callback, context: Raw) {
        let connection = self.0.raw();
        // The block doesn't retain the connection: XPC owns the block, and
        // only calls it while the connection is alive.
        let handler = RcBlock::new(move |event: Raw| callback(context, connection, event));
        unsafe { xpc_connection_set_event_handler(connection, &handler) };
    }
}

impl Owned {
    pub fn connection(&self) -> Connection<'_> {
        Connection::from_object(self.borrow()).expect("expected an XPC connection")
    }
}

impl SerialQueue {
    pub fn new(label: &str) -> Self {
        Self(DispatchQueue::new(label, None))
    }
}

/// Transfer control to libdispatch until process exit.
pub fn dispatch_forever() -> ! {
    dispatch2::dispatch_main()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;
    use std::sync::mpsc::{Sender, channel};
    use std::time::Duration;

    #[allow(unsafe_code)]
    unsafe extern "C" {
        fn xpc_connection_create(name: *const c_char, queue: Raw) -> Raw;
        fn xpc_endpoint_create(connection: Raw) -> Raw;
    }

    static REPLIES: OnceLock<Sender<u64>> = OnceLock::new();

    #[allow(unsafe_code)]
    extern "C" fn accept(context: Raw, _: Raw, event: Raw) {
        let peer = unsafe { Borrowed::from_raw(event) }.and_then(Connection::from_object);
        if let Some(peer) = peer {
            unsafe { peer.set_handler(answer, context) };
            peer.resume();
        }
    }

    #[allow(unsafe_code)]
    extern "C" fn answer(_: Raw, _: Raw, event: Raw) {
        let Some(message) = unsafe { Borrowed::from_raw(event) }.and_then(Dictionary::from_object)
        else {
            return;
        };
        let peer = message.remote().and_then(Connection::from_object);
        if let (Some(reply), Some(peer)) = (message.reply(), peer) {
            reply
                .dictionary()
                .set_uint(c"answer", message.uint(c"question") + 1);
            peer.send(reply.dictionary());
        }
    }

    #[allow(unsafe_code)]
    extern "C" fn on_reply(_: Raw, _: Raw, reply: Raw) {
        let reply = unsafe { Borrowed::from_raw(reply) }.and_then(Dictionary::from_object);
        let value = reply.map_or(0, |reply| reply.uint(c"answer"));
        if let Some(replies) = REPLIES.get() {
            let _ = replies.send(value);
        }
    }

    #[allow(unsafe_code)]
    extern "C" fn watch_invalidation(context: Raw, _: Raw, event: Raw) {
        // The test leaks the sender, so it outlives the connection.
        let invalidated = unsafe { &*context.cast::<Sender<()>>() };
        if unsafe { Borrowed::from_raw(event) }
            .is_some_and(|event| event.kind() == Kind::ConnectionInvalid)
        {
            let _ = invalidated.send(());
        }
    }

    #[test]
    fn description_names_every_key() {
        let source = Dictionary::create();
        source.dictionary().set_string(c"name", c"aqua");
        source.dictionary().set_int(c"count", 3);
        let text = source.dictionary().description();
        assert!(text.contains("name"), "{text}");
        assert!(text.contains("count"), "{text}");
        assert!(text.contains("aqua"), "{text}");
    }

    #[test]
    fn long_descriptions_are_cut_on_a_char_boundary() {
        let text = truncate_to("aé".repeat(10), 4);
        assert_eq!(text, "aéa... (truncated 30 bytes)");
        assert_eq!(truncate_to("short".into(), 8), "short");
    }

    #[test]
    fn copies_carry_every_entry() {
        let source = Dictionary::create();
        source.dictionary().set_uint(c"id", 7);
        source.dictionary().set_string(c"name", c"aqua");
        let copy = source.dictionary().copy();
        assert!(copy.borrow().kind() == Kind::Dictionary);
        assert_eq!(copy.dictionary().uint(c"id"), 7);
        assert!(copy.dictionary().is_string(c"name", c"aqua"));
    }

    #[test]
    #[allow(unsafe_code)]
    fn messages_replies_and_invalidation_reach_their_callbacks() {
        let timeout = Duration::from_secs(5);
        let (replies, answers) = channel();
        REPLIES.set(replies).expect("one reply channel");
        let (invalidated, invalidations) = channel::<()>();
        let context = Box::into_raw(Box::new(invalidated)).cast();
        let queue = SerialQueue::new("org.aqua4darling.test");

        let listener = Owned::from_create(unsafe { xpc_connection_create(null(), null_mut()) })
            .expect("anonymous listener");
        unsafe { listener.connection().set_handler(accept, null_mut()) };
        listener.connection().resume();
        let endpoint = Owned::from_create(unsafe { xpc_endpoint_create(listener.borrow().raw()) })
            .expect("endpoint");

        let client = Connection::from_endpoint(endpoint.borrow()).expect("client");
        client.connection().set_queue(&queue);
        unsafe { client.connection().set_handler(watch_invalidation, context) };
        client.connection().resume();

        let request = Dictionary::create();
        request.dictionary().set_uint(c"question", 41);
        client
            .connection()
            .send_with_reply(request.dictionary(), &queue, on_reply);
        assert_eq!(answers.recv_timeout(timeout), Ok(42));

        client.connection().cancel();
        assert_eq!(invalidations.recv_timeout(timeout), Ok(()));
        listener.connection().cancel();
    }
}
