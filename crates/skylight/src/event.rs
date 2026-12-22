//! Big Sur's CF-backed native event object and Mach wake-up queue.

use crate::event_queue::EventQueue;
use crate::input::EventData;
use crate::lock;
use std::sync::Mutex;
use sugarplum_models::{ConnectionId, MessageId};
use sugarplum_sys::cf;
use sugarplum_sys::mach::{self, PortName};

const WAKE_ID: MessageId = MessageId(0x41515545);

/// The native event class, the queue of events not yet read and the Mach port
/// that wakes their reader.
#[derive(Default)]
pub struct Events {
    class: cf::Class<EventData>,
    port: Mutex<Port>,
}

#[derive(Default)]
struct Port {
    number: u32,
    queue: EventQueue<cf::Object>,
}

impl cf::Payload for EventData {
    fn describe(&self, address: *const std::ffi::c_void) -> String {
        format!(
            "<CGEvent {address:p} type={} flags={:#x}>",
            u32::from(self.kind),
            self.flags.bits()
        )
    }
}

impl Events {
    /// The CF type ID of the events this creates.
    pub fn type_id(&self) -> usize {
        self.class.type_id()
    }

    /// A new CF event holding `data`.
    pub fn create(&self, data: EventData) -> Option<cf::Object> {
        self.class.create(data)
    }

    /// Access the live event passed by a SkyLight caller. The CF type check
    /// prevents interpreting a stock framework event as our private payload.
    pub fn with_data<T>(
        &self,
        object: &cf::Object,
        modify: impl FnOnce(&mut EventData) -> T,
    ) -> Option<T> {
        self.class.with(object, modify)
    }

    /// The Mach port that wakes the event reader, created on the first call.
    pub fn port(&self, cid: ConnectionId) -> Option<u32> {
        let (port, wake) = {
            let mut state = lock(&self.port);
            let mut wake = false;
            if state.number == 0 {
                state.number = mach::allocate_with_send().map_or(0, |port| port.0);
                if state.number == 0 {
                    return None;
                }
                wake = state.queue.attached();
                tracing::info!(cid = cid.0, port = state.number, "SLSGetEventPort");
            }
            (state.number, wake)
        };
        if wake {
            self.send_wake(port);
        }
        Some(port)
    }

    /// Queue an event for the reader and wake it.
    pub fn enqueue(&self, data: EventData) -> bool {
        let Some(event) = self.create(data) else {
            return false;
        };
        let (port, depth, wake) = {
            let mut state = lock(&self.port);
            let (depth, wake) = state.queue.push(event);
            (state.number, depth, wake)
        };
        if depth.is_multiple_of(512) {
            tracing::warn!(depth, "native event queue reader is not draining");
        }
        tracing::debug!(
            target: "sugarplum_skylight::input_trace",
            depth,
            wake,
            port,
            "enqueued"
        );
        if wake && port != 0 {
            self.send_wake(port);
        } else if wake {
            tracing::debug!(
                target: "sugarplum_skylight::input_trace",
                "wake skipped: event port not created yet"
            );
        }
        true
    }

    /// The oldest unread event.
    pub fn dequeue(&self) -> Option<cf::Object> {
        let (event, port) = {
            let mut state = lock(&self.port);
            (state.queue.pop(), state.number)
        };
        let kind = event
            .as_ref()
            .and_then(|object| self.with_data(object, |data| u32::from(data.kind)));
        tracing::debug!(
            target: "sugarplum_skylight::input_trace",
            kind = ?kind,
            port,
            "dequeued"
        );
        event
    }

    fn send_wake(&self, port: u32) {
        if !mach::wake(PortName(port), WAKE_ID) {
            tracing::warn!(port, "event wake send failed");
            lock(&self.port).queue.wake_failed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::HostTime;
    use sugarplum_sys::coregraphics::EventKind;

    fn event(kind: u32, timestamp: HostTime) -> EventData {
        EventData::new(EventKind::from(kind), timestamp)
    }

    #[test]
    fn payload_lives_as_long_as_the_cf_instance() {
        let events = Events::default();
        let mut data = event(10, HostTime::from_nanos(42));
        data.set_integer(9u32, 5);
        data.set_double(2u32, 0.5);
        data.set_unicode(&[0x61, 0x62]);
        let first = events.create(data).expect("CGEvent instance");
        let second = first.clone();
        drop(first);
        let read = events.with_data(&second, |event| {
            event.flags = sugarplum_sys::coregraphics::CGEventFlags::MaskNonCoalesced;
            (
                u32::from(event.kind),
                event.timestamp.as_nanos(),
                event.integer(9u32),
                event.double(2u32),
                event.unicode().to_vec(),
            )
        });
        assert_eq!(read, Some((10, 42, 5, 0.5, vec![0x61, 0x62])));
        assert_eq!(second.type_id(), events.type_id());
        assert!(
            events
                .with_data(&cf::string("not an event"), |_| ())
                .is_none()
        );
    }

    #[test]
    fn queued_events_wake_the_port_and_arrive_in_order() {
        let events = Events::default();
        let kind = |object: cf::Object| events.with_data(&object, |data| u32::from(data.kind));
        let receive = |port: u32| mach::receive_id(PortName(port));

        // Input can arrive before HIToolbox asks for the port.
        assert!(events.enqueue(event(1, HostTime::default())));
        assert!(events.enqueue(event(2, HostTime::default())));
        let port = events.port(ConnectionId(0x10001)).expect("event port");
        assert_eq!(events.port(ConnectionId(0x10001)), Some(port));
        assert_eq!(receive(port), Some(WAKE_ID));
        assert_eq!(receive(port), None);

        assert_eq!(events.dequeue().and_then(kind), Some(1));
        assert_eq!(events.dequeue().and_then(kind), Some(2));
        assert!(events.dequeue().is_none());

        assert!(events.enqueue(event(5, HostTime::default())));
        assert_eq!(receive(port), Some(WAKE_ID));
        assert_eq!(events.dequeue().and_then(kind), Some(5));
    }
}
