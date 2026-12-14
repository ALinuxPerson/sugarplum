//! Big Sur's CF-backed native event object and Mach wake-up queue.

use crate::event_queue::EventQueue;
use crate::input::EventData;
use a4d_sys::{cf, darwin};
use std::sync::Mutex;
use sugarplum_models::ConnectionId;

const WAKE_ID: i32 = 0x41515545;

static CLASS: cf::Class<EventData> = cf::Class::new();
static PORT: Mutex<Port> = Mutex::new(Port {
    number: 0,
    queue: EventQueue::new(),
});

struct Port {
    number: u32,
    queue: EventQueue<cf::Object>,
}

impl cf::Payload for EventData {
    fn describe(&self, address: *const std::ffi::c_void) -> String {
        format!(
            "<CGEvent {address:p} type={} flags={:#x}>",
            u32::from(self.kind),
            self.flags
        )
    }
}

pub fn type_id() -> usize {
    CLASS.type_id()
}

pub fn create(data: EventData) -> Option<cf::Object> {
    CLASS.create(data)
}

/// Access the live event passed by a SkyLight caller. The CF type check prevents
/// interpreting a stock framework event as our private payload.
pub fn with_data<T>(object: &cf::Object, modify: impl FnOnce(&mut EventData) -> T) -> Option<T> {
    CLASS.with(object, modify)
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

pub fn event_port(cid: ConnectionId) -> Option<u32> {
    let (port, wake) = {
        let mut state = PORT.lock().unwrap_or_else(|poison| poison.into_inner());
        let mut wake = false;
        if state.number == 0 {
            state.number = darwin::mach_port_create();
            if state.number == 0 {
                return None;
            }
            wake = state.queue.attached();
            tracing::info!(cid = cid.0, port = state.number, "SLSGetEventPort");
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
    use a4d_sys::coregraphics::EventKind;

    fn event(kind: u32, timestamp: u64) -> EventData {
        EventData::new(EventKind::from(kind), timestamp)
    }

    #[test]
    fn payload_lives_as_long_as_the_cf_instance() {
        let mut data = event(10, 42);
        data.set_integer(9u32, 5);
        data.set_double(2u32, 0.5);
        data.set_unicode(&[0x61, 0x62]);
        let first = create(data).expect("CGEvent instance");
        let second = first.clone();
        drop(first);
        let read = with_data(&second, |event| {
            event.flags = 0x100;
            (
                u32::from(event.kind),
                event.timestamp,
                event.integer(9u32),
                event.double(2u32),
                event.unicode().to_vec(),
            )
        });
        assert_eq!(read, Some((10, 42, 5, 0.5, vec![0x61, 0x62])));
        assert_eq!(second.type_id(), type_id());
        assert!(with_data(&cf::string("not an event"), |_| ()).is_none());
    }

    // The queue is process-wide, so one test covers its whole lifecycle.
    #[test]
    fn queued_events_wake_the_port_and_arrive_in_order() {
        let kind = |object: cf::Object| with_data(&object, |data| u32::from(data.kind));
        let receive = darwin::mach_port_receive;

        // Input can arrive before HIToolbox asks for the port.
        assert!(enqueue(event(1, 0)));
        assert!(enqueue(event(2, 0)));
        let port = event_port(ConnectionId(0x10001)).expect("event port");
        assert_eq!(event_port(ConnectionId(0x10001)), Some(port));
        assert_eq!(receive(port), Some(WAKE_ID));
        assert_eq!(receive(port), None);

        assert_eq!(dequeue().and_then(kind), Some(1));
        assert_eq!(dequeue().and_then(kind), Some(2));
        assert!(dequeue().is_none());

        assert!(enqueue(event(5, 0)));
        assert_eq!(receive(port), Some(WAKE_ID));
        assert_eq!(dequeue().and_then(kind), Some(5));
    }
}
