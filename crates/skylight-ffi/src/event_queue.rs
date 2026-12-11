use a4d_skylight::event_queue::EventQueue;
use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};
use std::sync::Mutex;

static EVENTS: Mutex<EventQueue<Event>> = Mutex::new(EventQueue::new());

struct Event(NonNull<c_void>);

// An event in the queue owns a CF reference. Its producer gives up mutable
// access before queueing it and the consumer takes ownership when popping it.
#[allow(unsafe_code)]
unsafe impl Send for Event {}

impl Drop for Event {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // The producer transferred one owned CoreFoundation reference.
        unsafe { a4d_sys::cf::release(self.0) };
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "C" fn a4d_skylight_queue_push(event: *mut c_void) -> bool {
    let Some(event) = NonNull::new(event).map(Event) else {
        return false;
    };
    let Ok(mut queue) = EVENTS.lock() else {
        return false;
    };
    let (depth, wake) = queue.push(event);
    if depth.is_multiple_of(512) {
        super::logging::with_logging(|| {
            tracing::warn!(depth, "native event queue reader is not draining");
        });
    }
    wake
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "C" fn a4d_skylight_queue_attached() -> bool {
    EVENTS.lock().is_ok_and(|mut queue| queue.attached())
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "C" fn a4d_skylight_queue_wake_failed() {
    if let Ok(mut queue) = EVENTS.lock() {
        queue.wake_failed();
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "C" fn SLEventCreateNextEvent(_: i32) -> *mut c_void {
    let Ok(mut queue) = EVENTS.lock() else {
        return null_mut();
    };
    let Some(event) = queue.pop() else {
        return null_mut();
    };
    let pointer = event.0.as_ptr();
    // The public Create API transfers ownership of the CF reference to HIToolbox.
    std::mem::forget(event);
    pointer
}
