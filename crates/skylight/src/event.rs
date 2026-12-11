//! Big Sur's CF-backed native event object and Mach wake-up queue.

use crate::event_queue::EventQueue;
use crate::input::EventData;
use a4d_sys::cf;
use a4d_sys::darwin::{self, Raw};
use std::ffi::CString;
use std::ptr::null_mut;
use std::sync::{Mutex, OnceLock};

const CF_RUNTIME_BASE_BYTES: usize = 16;
const WAKE_ID: i32 = 0x41515545;
// CF allocations are 16-byte aligned, so the payload after the header is too.
const _: () = assert!(std::mem::align_of::<Payload>() <= CF_RUNTIME_BASE_BYTES);

static TYPE_ID: OnceLock<usize> = OnceLock::new();
static PORT: Mutex<Port> = Mutex::new(Port {
    number: 0,
    queue: EventQueue::new(),
});
type Payload = Mutex<EventData>;

struct Port {
    number: u32,
    queue: EventQueue<cf::Object>,
}

#[allow(unsafe_code)]
fn payload(object: Raw) -> *mut Payload {
    // Big Sur's CFRuntimeBase occupies 16 bytes in the Intel ABI; the
    // CoreFoundation runtime's extra area begins at that offset.
    unsafe { object.cast::<u8>().add(CF_RUNTIME_BASE_BYTES).cast() }
}

#[allow(unsafe_code)]
extern "C" fn finalize(object: Raw) {
    unsafe { payload(object).drop_in_place() };
}

extern "C" fn describe(object: Raw) -> Raw {
    #[allow(unsafe_code)]
    let text = unsafe {
        with_data(object, |event| {
            format!(
                "<CGEvent {object:p} type={} flags={:#x}>",
                event.kind, event.flags
            )
        })
    };
    let text = text.and_then(|text| CString::new(text).ok());
    text.as_deref()
        .and_then(cf::string)
        .map_or(null_mut(), cf::Object::into_raw)
}

#[allow(unsafe_code)]
pub fn type_id() -> usize {
    *TYPE_ID.get_or_init(|| unsafe { darwin::a4d_register_cf_type(finalize, describe) })
}

#[allow(unsafe_code)]
pub fn create(data: EventData) -> Option<cf::Object> {
    let id = type_id();
    if id == 0 {
        return None;
    }
    let object = unsafe {
        darwin::_CFRuntimeCreateInstance(
            null_mut(),
            id,
            std::mem::size_of::<Payload>() as isize,
            null_mut(),
        )
    };
    let object = unsafe { cf::Object::from_owned(object) }?;
    unsafe { payload(object.as_raw()).write(Mutex::new(data)) };
    Some(object)
}

/// Access the live event passed by a SkyLight caller. The CF type check prevents
/// interpreting a stock framework event as our private payload.
///
/// # Safety
/// `object` must be null or a live CoreFoundation object.
#[allow(unsafe_code)]
pub unsafe fn with_data<T>(object: Raw, modify: impl FnOnce(&mut EventData) -> T) -> Option<T> {
    if unsafe { cf::type_id(object) } != Some(type_id()) {
        return None;
    }
    let storage = unsafe { &*payload(object) };
    let mut data = storage.lock().unwrap_or_else(|poison| poison.into_inner());
    Some(modify(&mut data))
}

fn send_wake(port: u32) {
    if !darwin::mach_port_wake(port, WAKE_ID) {
        tracing::warn!(port, "event wake send failed");
        PORT.lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .queue
            .wake_failed();
    }
}

pub fn event_port(cid: i32) -> Option<u32> {
    let (port, wake) = {
        let mut state = PORT.lock().unwrap_or_else(|poison| poison.into_inner());
        let mut wake = false;
        if state.number == 0 {
            state.number = darwin::mach_port_create();
            if state.number == 0 {
                return None;
            }
            wake = state.queue.attached();
            tracing::info!(cid, port = state.number, "SLSGetEventPort");
        }
        (state.number, wake)
    };
    if wake {
        send_wake(port);
    }
    Some(port)
}

pub fn enqueue(data: EventData) -> bool {
    let Some(event) = create(data) else {
        return false;
    };
    let (port, depth, wake) = {
        let mut state = PORT.lock().unwrap_or_else(|poison| poison.into_inner());
        let (depth, wake) = state.queue.push(event);
        (state.number, depth, wake)
    };
    if depth.is_multiple_of(512) {
        tracing::warn!(depth, "native event queue reader is not draining");
    }
    if wake && port != 0 {
        send_wake(port);
    }
    true
}

pub fn dequeue() -> Option<cf::Object> {
    PORT.lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .queue
        .pop()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(unsafe_code)]
    fn payload_lives_as_long_as_the_cf_instance() {
        let mut data = EventData::new(10, 42);
        data.set_integer(9, 5);
        data.set_double(2, 0.5);
        data.set_unicode(&[0x61, 0x62]);
        let event = create(data).expect("CGEvent instance");
        let second = event.clone();
        drop(event);
        let read = unsafe {
            with_data(second.as_raw(), |event| {
                event.flags = 0x100;
                (
                    event.kind,
                    event.timestamp,
                    event.integer(9),
                    event.double(2),
                    event.unicode().to_vec(),
                )
            })
        };
        assert_eq!(read, Some((10, 42, 5, 0.5, vec![0x61, 0x62])));
        assert_eq!(unsafe { cf::type_id(second.as_raw()) }, Some(type_id()));
        let description = unsafe { cf::Object::from_owned(describe(second.as_raw())) };
        let description = description.and_then(|text| unsafe { cf::read_string(text.as_raw()) });
        assert!(description.is_some_and(|text| text.ends_with("type=10 flags=0x100>")));
    }

    #[test]
    #[allow(unsafe_code)]
    fn other_cf_objects_are_not_events() {
        let string = cf::string(c"not an event").expect("CFString");
        assert!(unsafe { with_data(string.as_raw(), |_| ()) }.is_none());
        assert!(unsafe { with_data(null_mut(), |_| ()) }.is_none());
    }

    /// Receive one pending message on `port` and return its ID.
    #[allow(unsafe_code)]
    fn receive(port: u32) -> Option<i32> {
        use mach2::message::*;
        #[repr(C)]
        struct Message {
            header: mach_msg_header_t,
            trailer: [u8; 64],
        }
        let mut message: Message = unsafe { std::mem::zeroed() };
        let status = unsafe {
            mach_msg(
                &mut message.header,
                MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                0,
                std::mem::size_of::<Message>() as u32,
                port,
                0,
                0,
            )
        };
        (status == 0).then_some(message.header.msgh_id)
    }

    // The queue is process-wide, so one test covers its whole lifecycle.
    #[test]
    #[allow(unsafe_code)]
    fn queued_events_wake_the_port_and_arrive_in_order() {
        let kind = |event: cf::Object| unsafe { with_data(event.as_raw(), |data| data.kind) };

        // Input can arrive before HIToolbox asks for the port.
        assert!(enqueue(EventData::new(1, 0)));
        assert!(enqueue(EventData::new(2, 0)));
        let port = event_port(0x10001).expect("event port");
        assert_eq!(event_port(0x10001), Some(port));
        assert_eq!(receive(port), Some(WAKE_ID));
        assert_eq!(receive(port), None);

        assert_eq!(dequeue().and_then(kind), Some(1));
        assert_eq!(dequeue().and_then(kind), Some(2));
        assert!(dequeue().is_none());

        assert!(enqueue(EventData::new(5, 0)));
        assert_eq!(receive(port), Some(WAKE_ID));
        assert_eq!(dequeue().and_then(kind), Some(5));
    }
}
