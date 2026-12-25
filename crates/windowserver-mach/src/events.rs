//! The events of Apple's SkyLight clients: what the server queues for a Mach connection, and how it wakes the client.
//!
//! A client of Apple's SkyLight does not get input as messages. WindowServer queues records (events and connection
//! notifications) for each connection and sends a bare wakeup message to the event port the client named in
//! `NewConnectionPort`; the client then fetches the queue with `GetPortStreamOutofline` (see
//! [`sugarplum_mig::connection::event_stream`] for the record format). This module is that queue and the translation of the
//! server's own messages ([`ServerMessage::Input`], [`ServerMessage::AppActivate`], [`ServerMessage::StatusFrame`]) into
//! records. Socket clients (the Rust SkyLight overlay) are untouched: they still get the messages. What a key types is
//! worked out here, with the session's keyboard layout ([`sugarplum_keyboard::KeyTranslation`]); a socket client does
//! that itself.
//!
//! Where a message for a Mach connection is born does not matter: every entry point that returns [`Effects`] ends with
//! [`MachWindowServer::route_mach`], which takes each delivery addressed to a Mach connection out of the effects and queues
//! it, adding one [`ServerMessage::MachWake`] when the connection has none pending.
//!
//! Every record is built from what the server knows and from constants that the recordings of Big Sur's own
//! WindowServer show (`goal27-mig-paired-3`, read with `harness/macos-probe/event-stream.py`). Each constant says
//! below which. A field that was seen only in events posted by the probe's `CGEventPost` (the poster's pid, uid and
//! gid, and its audit token) is left out or zero, as it is in the events WindowServer made itself.

use std::collections::VecDeque;

use sugarplum_keyboard::{Key, KeyCharacters};
use sugarplum_mig::connection::event_stream::{
    EventRecord, FieldValue, NotificationRecord, StreamRecord, field,
};
use sugarplum_models::{
    ConnectionId, EventFlags, HostTime, KEYBOARD_TYPE, MouseButton, Pid, ProcessSerialNumber,
    VirtualKeycode, WindowId,
};
use sugarplum_protocol::{Geometry, InputAction, InputEvent, ServerMessage};
use sugarplum_windowserver_base::{Backings, Delivery, Effects};

use crate::MachWindowServer;
use crate::limits::{MAX_QUEUED_EVENT_BYTES, MAX_QUEUED_EVENTS};

/// Event type numbers (field 55), from the recordings.
mod etype {
    pub const LEFT_DOWN: u32 = 1;
    pub const LEFT_UP: u32 = 2;
    pub const RIGHT_DOWN: u32 = 3;
    pub const RIGHT_UP: u32 = 4;
    pub const MOVED: u32 = 5;
    pub const LEFT_DRAGGED: u32 = 6;
    pub const RIGHT_DRAGGED: u32 = 7;
    pub const ENTERED: u32 = 8;
    pub const EXITED: u32 = 9;
    pub const KEY_DOWN: u32 = 10;
    pub const KEY_UP: u32 = 11;
    pub const FLAGS_CHANGED: u32 = 12;
    pub const KIT_DEFINED: u32 = 13;
    /// A process was deactivated: 12 samples, always at (0, 0), flags 64, with the process fields 64 to 75.
    pub const PROCESS_DEACTIVATED: u32 = 19;
    pub const OTHER_DOWN: u32 = 25;
    pub const OTHER_UP: u32 = 26;
    pub const OTHER_DRAGGED: u32 = 27;
}

/// Field 53, 3 in all 289 events of `goal27-mig-paired-3`.
const CONSTANT_3: u32 = 3;
/// Field 63 of entered and exited events, 5 in all 34 samples (0 on mouse events).
const TRACKING_63: u32 = 5;
/// Pressure of a held button, field 2: 255 on every press and drag in 56 samples, 0 on releases and moves.
const PRESSURE_HELD: u32 = 255;
/// Flags (field 59) of the activation shapes: 64 in all 13 samples of kit subtype 1 and types 19 and 20.
const ACTIVATION_FLAGS: EventFlags = EventFlags::from_bits_retain(64);
/// AppKit-defined subtype 1, `NSApplicationActivatedEventType`: one sample, TextEdit's first activation.
const KIT_ACTIVATED: u32 = 1;
/// `data1` of that sample (the activation reason: 8 when the app activated itself; a click activation was 9 in the
/// type 20 form).
const KIT_ACTIVATED_DATA1: u32 = 8;
/// AppKit-defined subtype 4, `NSWindowMovedEventType`: WindowServer moved the window. Sent for status items in
/// `goal27-mig-status-items`.
const KIT_WINDOW_MOVED: u32 = 4;
/// Fields 64 to 75 of a process event: field 65 is 64 in all 18 samples of types 19 and 20.
const PROCESS_65: u32 = 64;

/// What lets a record that is a pointer motion be replaced by a newer one for the same window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Motion {
    kind: u32,
    window: WindowId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Queued {
    bytes: Vec<u8>,
    motion: Option<Motion>,
}

/// The records waiting for one Mach connection, and whether it has been woken for them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EventQueue {
    records: VecDeque<Queued>,
    bytes: usize,
    /// A wakeup was sent and the client has not fetched since.
    pub(crate) wake_pending: bool,
    /// How many records were dropped to make room, in all.
    dropped: u64,
}

impl EventQueue {
    /// An empty queue, with no wakeup pending.
    pub(crate) const fn new() -> Self {
        Self {
            records: VecDeque::new(),
            bytes: 0,
            wake_pending: false,
            dropped: 0,
        }
    }

    /// Whether nothing is queued.
    pub(crate) fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// How many records are queued.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.records.len()
    }

    /// Queue an encoded record. A full queue first loses the older of two consecutive moves for the same window, then its
    /// oldest record. Returns whether this drop is one worth a warning (the first, then every thousandth).
    pub(crate) fn push(&mut self, bytes: Vec<u8>, motion: Option<Motion>) -> bool {
        let mut warn = false;
        while !self.records.is_empty()
            && (self.records.len() >= MAX_QUEUED_EVENTS
                || self.bytes + bytes.len() > MAX_QUEUED_EVENT_BYTES)
        {
            if !self.coalesce() {
                if let Some(old) = self.records.pop_front() {
                    self.bytes -= old.bytes.len();
                }
                self.dropped += 1;
                warn |= self.dropped == 1 || self.dropped.is_multiple_of(1000);
            }
        }
        self.bytes += bytes.len();
        self.records.push_back(Queued { bytes, motion });
        warn
    }

    /// Queue every record of `later` after these. Returns what [`Self::push`] does, for all of them.
    pub(crate) fn append(&mut self, later: Self) -> bool {
        let mut warn = false;
        for Queued { bytes, motion } in later.records {
            warn |= self.push(bytes, motion);
        }
        warn
    }

    /// Remove the oldest queued move that a newer move for the same window follows at once. Returns whether there was one.
    fn coalesce(&mut self) -> bool {
        let at = (1..self.records.len()).find(|&next| {
            self.records[next - 1].motion.is_some()
                && self.records[next - 1].motion == self.records[next].motion
        });
        let Some(next) = at else { return false };
        if let Some(old) = self.records.remove(next - 1) {
            self.bytes -= old.bytes.len();
        }
        true
    }

    /// Take records, oldest first, until the next would take the stream over `max` bytes (one is always taken). Returns
    /// the stream and how many records it holds.
    pub(crate) fn take(&mut self, max: usize) -> (Vec<u8>, usize) {
        let mut stream = Vec::new();
        let mut taken = 0;
        while let Some(front) = self.records.front() {
            if !stream.is_empty() && stream.len() + front.bytes.len() > max {
                break;
            }
            if let Some(record) = self.records.pop_front() {
                self.bytes -= record.bytes.len();
                stream.extend(record.bytes);
                taken += 1;
            }
        }
        (stream, taken)
    }
}

/// Who gets a record and what is known about it: everything that is not in the event itself.
struct Recipient {
    connection: ConnectionId,
    pid: Pid,
    psn: ProcessSerialNumber,
    display_height: u32,
    timestamp: HostTime,
}

impl Recipient {
    /// The fields every event starts with, in the order Big Sur sends them (the layout of its entered and exited events,
    /// which WindowServer makes itself). `owner` is field 52, `flags` field 59 and `window_height` field 106.
    #[allow(
        clippy::too_many_arguments,
        reason = "each argument is a field of the event that the callers set differently"
    )]
    fn base(
        &self,
        kind: u32,
        location: [f32; 2],
        window_location: [f32; 2],
        flags: EventFlags,
        window: WindowId,
        owner: ConnectionId,
        window_height: u32,
    ) -> EventRecord {
        let mut event = EventRecord::new();
        event
            .int(field::CONSTANT_3, CONSTANT_3)
            .int(field::ZERO_54, 0)
            .int(field::TYPE, kind)
            .floats(field::LOCATION, &location)
            .floats(field::WINDOW_LOCATION, &window_location)
            .wide(field::TIMESTAMP, self.timestamp.as_nanos())
            .int(field::FLAGS, flags.bits())
            .int(field::WINDOW, window.0)
            .int(field::OWNER_CONNECTION, owner.0)
            .wide(field::TIMESTAMP_COPY, self.timestamp.as_nanos())
            // The poster's pid, uid and gid, which an event WindowServer makes itself leaves 0.
            .int(field::SOURCE_PID, 0)
            .int(field::SOURCE_UID, 0)
            .int(field::SOURCE_GID, 0)
            .int(101, 0)
            .wide(field::ZERO_42, 0)
            .int(field::FIELD_45, 0)
            .int(102, 0)
            .int(103, 0)
            .int(104, 0)
            .wide(field::ZERO_87, 0)
            .int(field::TARGET_PID, self.pid.0)
            .ints(field::TARGET_PSN, &[self.psn.low, self.psn.high])
            .int(field::RECEIVER_CONNECTION, self.connection.0)
            .int(
                field::BACKGROUND,
                u32::from(owner != self.connection && owner.0 != 0),
            )
            .int(field::WINDOW_HEIGHT, window_height)
            .int(field::DISPLAY_HEIGHT, self.display_height);
        event
    }

    /// The event for a pointer action, and what lets a newer move replace it.
    fn mouse(&self, input: &InputEvent, window_height: u32) -> (EventRecord, Option<Motion>) {
        let snapshot = input.snapshot;
        let button_kind = |button: MouseButton, left, right, other| match button {
            MouseButton::Left => left,
            MouseButton::Right => right,
            _ => other,
        };
        // As the Rust overlay names them: a move with a button held is a drag of the lowest held button.
        let (kind, down, click, button_number) = match input.action {
            InputAction::Button { button, down } => (
                button_kind(
                    button,
                    if down {
                        etype::LEFT_DOWN
                    } else {
                        etype::LEFT_UP
                    },
                    if down {
                        etype::RIGHT_DOWN
                    } else {
                        etype::RIGHT_UP
                    },
                    if down {
                        etype::OTHER_DOWN
                    } else {
                        etype::OTHER_UP
                    },
                ),
                down,
                snapshot.click_count,
                u32::from(button),
            ),
            InputAction::Entered => (etype::ENTERED, false, 0, 0),
            InputAction::Exited => (etype::EXITED, false, 0, 0),
            InputAction::Motion | InputAction::Key { .. } => match snapshot.first_pressed() {
                Some(button) => (
                    button_kind(
                        button,
                        etype::LEFT_DRAGGED,
                        etype::RIGHT_DRAGGED,
                        etype::OTHER_DRAGGED,
                    ),
                    true,
                    snapshot.click_count,
                    u32::from(button),
                ),
                None => (etype::MOVED, false, 0, 0),
            },
        };
        let window_location = if input.wid == WindowId::NONE {
            [0.0, 0.0]
        } else {
            point(input.window_position)
        };
        let mut event = self.base(
            kind,
            point(input.position),
            window_location,
            input.modifiers.event_flags(),
            input.wid,
            input.owner,
            window_height,
        );
        let tracking = matches!(input.action, InputAction::Entered | InputAction::Exited);
        if tracking {
            event
                .int(field::TRACKING_60, 0)
                .wide(field::TRACKING_REGION, 0)
                .wide(field::TRACKING_62, 0)
                .int(field::TRACKING_63, TRACKING_63);
            return (event, None);
        }
        event
            .int(7, 0)
            .int(field::MOUSE_NUMBER, snapshot.event_number)
            .int(field::MOUSE_CLICK, click)
            .int(field::MOUSE_PRESSURE, if down { PRESSURE_HELD } else { 0 })
            .int(field::MOUSE_BUTTON_NUMBER, button_number)
            .int(4, 0)
            .int(5, 0)
            .int(6, 0)
            .int(field::MOUSE_89, 0)
            .int(field::MOUSE_90, 0)
            .int(field::MOUSE_WINDOW, input.wid.0)
            .int(field::MOUSE_WINDOW_2, input.wid.0)
            .int(field::MOUSE_BUTTON_DOWN, u32::from(down))
            .int(field::TRACKING_60, 0)
            .wide(field::TRACKING_REGION, 0)
            .wide(field::TRACKING_62, 0)
            .int(field::TRACKING_63, 0);
        let motion = matches!(
            kind,
            etype::MOVED | etype::LEFT_DRAGGED | etype::RIGHT_DRAGGED | etype::OTHER_DRAGGED
        )
        .then_some(Motion {
            kind,
            window: input.wid,
        });
        (event, motion)
    }

    /// A key-down, key-up or flags-changed event, which share their layout.
    fn key(
        &self,
        kind: u32,
        code: VirtualKeycode,
        characters: &KeyCharacters,
        input: &InputEvent,
    ) -> EventRecord {
        let mut event = self.base(
            kind,
            point(input.position),
            [0.0, 0.0],
            characters.flags,
            WindowId::NONE,
            input.owner,
            0,
        );
        event
            .int(field::KEY_CODE, code.0.into())
            // Nothing makes repeats yet.
            .int(field::KEY_AUTOREPEAT, 0)
            .int(field::KEY_KEYBOARD_TYPE, KEYBOARD_TYPE.0)
            .int(field::KEY_CHARACTER_SET, characters.character_set.into())
            .int(field::KEY_CHARACTER, characters.character.into())
            .int(
                field::KEY_PLAIN_CHARACTER,
                i32::from(characters.plain_character.cast_signed()).cast_unsigned(),
            )
            .int(field::KEY_79, 0)
            .int(field::KEY_CONTENTS, characters.contents.bits())
            .int(field::KEY_DEAD_STATE, characters.dead_state.0)
            .int(field::KEY_127, 0)
            .int(field::KEY_128, 0)
            .push(
                field::KEY_TEXT,
                FieldValue::Int(characters.text.iter().copied().map(u32::from).collect()),
            );
        event
    }

    /// The app became active: the AppKit-defined event of subtype 1 that the first activation of TextEdit received in
    /// `goal27-mig-paired-3` (flags 64, no window, the receiver's own connection as owner), which is also what the Rust
    /// overlay sends as `NSApplicationActivated`. Big Sur's other recorded shape for the same moment is the type 20
    /// process event, which is [`Self::process_event`] with type 20 and field 69 = 8.
    fn activated(&self) -> EventRecord {
        let mut event = self.base(
            etype::KIT_DEFINED,
            [0.0, 0.0],
            [0.0, 0.0],
            ACTIVATION_FLAGS,
            WindowId::NONE,
            self.connection,
            0,
        );
        let mut data = [0; 15];
        data[0] = KIT_ACTIVATED_DATA1;
        event
            .int(field::SUBTYPE, KIT_ACTIVATED)
            .ints(field::KIT_DATA, &data);
        event
    }

    /// The server put a status item in another place: the AppKit-defined event of subtype 4, with the window's new origin as
    /// location and its size, as `f32`s, as the first two data words. The layout is that of the samples of windows 66 and 69 in
    /// `goal27-mig-status-items`.
    fn window_moved(&self, frame: &Geometry, owner: ConnectionId) -> EventRecord {
        let size = frame.rect.size;
        let mut event = self.base(
            etype::KIT_DEFINED,
            point(frame.rect.origin),
            [0.0, 0.0],
            EventFlags::empty(),
            frame.wid,
            owner,
            size.height,
        );
        let mut data = [0; 15];
        data[0] = (size.width as f32).to_bits();
        data[1] = (size.height as f32).to_bits();
        event
            .int(field::SUBTYPE, KIT_WINDOW_MOVED)
            .ints(field::KIT_DATA, &data);
        event
    }

    /// A process event (types 19 and 20, which share their layout): flags 64, the receiver's own connection as owner,
    /// and fields 64 to 75 of which only the process serial number (67) and the reason (69) are not constant.
    fn process_event(&self, kind: u32, reason: u32) -> EventRecord {
        let mut event = self.base(
            kind,
            [0.0, 0.0],
            [0.0, 0.0],
            ACTIVATION_FLAGS,
            WindowId::NONE,
            self.connection,
            0,
        );
        for (id, value) in [
            (64, 0),
            (65, PROCESS_65),
            (66, 0),
            (field::PROCESS_PSN, self.psn.low),
            (68, self.psn.high),
            (69, reason),
            (70, 0),
            (71, 0),
            (72, 0),
            (73, 0),
            (74, 0),
            (75, 0),
        ] {
            event.int(id, value);
        }
        event
    }
}

/// Log that a full queue lost records.
pub(crate) fn warn_dropped(to: ConnectionId, pid: Pid) {
    tracing::warn!(
        cid = to.0,
        pid = pid.0,
        "a Mach client does not fetch its events: the oldest are dropped"
    );
}

const fn point(point: sugarplum_models::DesktopPoint) -> [f32; 2] {
    [point.x as f32, point.y as f32]
}

impl<B: Backings> MachWindowServer<B> {
    /// Take every delivery addressed to a Mach connection out of `fx` and queue it as stream records, waking the
    /// connection when it has no wakeup pending. What a Mach connection is sent besides these is a reply (kept) and
    /// the socket protocol's state messages (dropped: it has the flags in its events).
    pub(crate) fn route_mach(&mut self, fx: &mut Effects) {
        if !fx
            .deliveries
            .iter()
            .any(|delivery| self.clients.is_mach(delivery.to))
        {
            return;
        }
        let mut out = Vec::with_capacity(fx.deliveries.len());
        for delivery in std::mem::take(&mut fx.deliveries) {
            if !self.clients.is_mach(delivery.to) {
                out.push(delivery);
                continue;
            }
            match delivery.message {
                ServerMessage::Input(event) => {
                    self.queue_input(delivery.to, delivery.pid, &event, &mut out);
                }
                ServerMessage::AppActivate { active } => {
                    self.queue_activation(delivery.to, delivery.pid, active, &mut out);
                }
                ServerMessage::StatusFrame(frame) => {
                    // The server addresses it to the connection that owns the item.
                    let (to, pid) = (delivery.to, delivery.pid);
                    let record = self.recipient(to, pid).window_moved(&frame, to);
                    self.queue_record(to, pid, &StreamRecord::Event(record), None, &mut out);
                }
                _ => out.push(delivery),
            }
        }
        fx.deliveries = out;
    }

    fn recipient(&self, connection: ConnectionId, pid: Pid) -> Recipient {
        Recipient {
            connection,
            pid,
            psn: self.clients.psn_of(pid).unwrap_or_default(),
            display_height: self.server.desktop().height,
            timestamp: self.clock,
        }
    }

    /// The height of the window an event names, which belongs to the connection `event.owner`, or the bar's.
    fn event_window_height(&self, event: &InputEvent) -> u32 {
        if event.wid == WindowId::MENU_BAR {
            return self.server.menu_bar().rect.size.height;
        }
        self.server
            .pid_of(event.owner)
            .and_then(|pid| self.server.window((pid, event.wid)))
            .map_or(0, |win| win.rect().size.height)
    }

    fn queue_input(
        &mut self,
        to: ConnectionId,
        pid: Pid,
        event: &InputEvent,
        out: &mut Vec<Delivery>,
    ) {
        let mut recipient = self.recipient(to, pid);
        recipient.timestamp = event.snapshot.timestamp;
        let (record, motion) = match event.action {
            InputAction::Key { code, down } => {
                let Some(key) = code.evdev().and_then(Key::from_evdev) else {
                    tracing::debug!(
                        cid = to.0,
                        code = code.0,
                        "a key with no Mac key code is dropped"
                    );
                    return;
                };
                let flags = event.modifiers.event_flags();
                let (kind, characters) = if key.modifier.is_some() {
                    (etype::FLAGS_CHANGED, KeyCharacters::none(flags))
                } else {
                    let kind = if down { etype::KEY_DOWN } else { etype::KEY_UP };
                    (kind, self.key_translation.translate(&key, down, flags))
                };
                (recipient.key(kind, key.code, &characters, event), None)
            }
            _ => recipient.mouse(event, self.event_window_height(event)),
        };
        self.queue_record(to, pid, &StreamRecord::Event(record), motion, out);
    }

    fn queue_activation(
        &mut self,
        to: ConnectionId,
        pid: Pid,
        active: bool,
        out: &mut Vec<Delivery>,
    ) {
        // An activation or deactivation ends the wait of the app that was in front until now.
        self.release_held(out);
        if active {
            self.report_front_app(to, pid, out);
        }
        let recipient = self.recipient(to, pid);
        let record = if active {
            recipient.activated()
        } else {
            recipient.process_event(etype::PROCESS_DEACTIVATED, 0)
        };
        self.queue_record(to, pid, &StreamRecord::Event(record), None, out);
    }

    /// Queue one record for a Mach connection and push the wakeup if it needs one.
    fn queue_record(
        &mut self,
        to: ConnectionId,
        pid: Pid,
        record: &StreamRecord,
        motion: Option<Motion>,
        out: &mut Vec<Delivery>,
    ) {
        if self.hold_record(to, pid, record, motion) {
            self.wake_for_events(to, pid, out);
        }
    }

    /// Queue one record for a Mach connection. Returns whether the connection can be woken for it: the records of an app
    /// whose activation waits for LaunchServices are held instead ([`crate::front_report`]).
    fn hold_record(
        &mut self,
        to: ConnectionId,
        pid: Pid,
        record: &StreamRecord,
        motion: Option<Motion>,
    ) -> bool {
        let bytes = match record.encode() {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::warn!(%error, cid = to.0, "an event record could not be encoded");
                return false;
            }
        };
        let Some(mach) = self.clients.mach_mut(to) else {
            return false;
        };
        let held = self.front_reports.queue_of(to);
        let holding = held.is_some();
        if held.unwrap_or(&mut mach.events).push(bytes, motion) {
            warn_dropped(to, pid);
        }
        !holding
    }

    /// Queue a notification for every Mach connection. Only those that want its kind are woken for it. The others find it when
    /// they next fetch their events.
    pub(crate) fn queue_notification(
        &mut self,
        notification: &NotificationRecord,
        out: &mut Vec<Delivery>,
    ) {
        let clients: Vec<_> = self.clients.mach_clients().collect();
        for (to, pid) in clients {
            self.queue_notification_for(to, pid, notification.clone(), out);
        }
    }

    /// Queue a notification for one Mach connection, and wake it if it wants the kind.
    pub(crate) fn queue_notification_for(
        &mut self,
        to: ConnectionId,
        pid: Pid,
        notification: NotificationRecord,
        out: &mut Vec<Delivery>,
    ) {
        let kind = notification.kind;
        let record = StreamRecord::Notification(notification);
        if self.hold_record(to, pid, &record, None) && self.clients.wakes_for(to, pid, kind) {
            self.wake_for_events(to, pid, out);
        }
    }

    /// Wake a connection whose interests changed for what waits in its queue, which it may now want.
    pub(crate) fn wake_for_waiting(&mut self, to: ConnectionId, pid: Pid, fx: &mut Effects) {
        if self
            .clients
            .mach(to)
            .is_some_and(|mach| !mach.events.is_empty())
        {
            self.wake_for_events(to, pid, &mut fx.deliveries);
        }
    }

    /// Push a wakeup for what is queued for a Mach connection, unless it has one pending.
    pub(crate) fn wake_for_events(&mut self, to: ConnectionId, pid: Pid, out: &mut Vec<Delivery>) {
        let Some(mach) = self.clients.mach_mut(to) else {
            return;
        };
        if !mach.events.wake_pending {
            mach.events.wake_pending = true;
            // One line per wakeup, which the apple-skylight runner counts.
            tracing::debug!("mach event wake pid={} cid={}", pid.0, to.0);
            out.push(Delivery {
                to,
                pid,
                message: ServerMessage::MachWake {
                    port: mach.event_port,
                },
                payload: Vec::new(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::MouseButtons;

    use super::*;

    fn button_field(action: InputAction, buttons: MouseButtons) -> u32 {
        let recipient = Recipient {
            connection: ConnectionId(0x10001),
            pid: Pid(7),
            psn: ProcessSerialNumber::default(),
            display_height: 800,
            timestamp: HostTime::from_nanos(1),
        };
        let input = InputEvent {
            wid: WindowId(100),
            owner: ConnectionId(0x10001),
            position: sugarplum_models::DesktopPoint::new(5, 6),
            window_position: sugarplum_models::DesktopPoint::new(5, 6),
            modifiers: sugarplum_models::Modifiers::empty(),
            action,
            snapshot: sugarplum_models::InputSnapshot {
                buttons,
                click_count: 1,
                ..Default::default()
            },
        };
        recipient
            .mouse(&input, 50)
            .0
            .get_int(field::MOUSE_BUTTON_NUMBER)
            // The entered and exited layout has no such field.
            .unwrap_or(0)
    }

    #[test]
    fn the_button_number_follows_the_button_and_is_zero_for_moves_and_crossings() {
        let button = |button, down| InputAction::Button { button, down };
        // Press and release name their button: Quartz's numbering, as the Rust overlay's `ButtonNumber`.
        for (pressed, number) in [
            (MouseButton::Left, 0),
            (MouseButton::Right, 1),
            (MouseButton::Center, 2),
            (MouseButton::Side, 3),
            (MouseButton::Task, 7),
        ] {
            assert_eq!(button_field(button(pressed, true), pressed.mask()), number);
            assert_eq!(
                button_field(button(pressed, false), MouseButtons::empty()),
                number
            );
        }
        // A drag carries the lowest held button, a move and the crossings none.
        let held = MouseButton::Right.mask() | MouseButton::Center.mask();
        assert_eq!(button_field(InputAction::Motion, held), 1);
        assert_eq!(
            button_field(InputAction::Motion, MouseButton::Center.mask()),
            2
        );
        assert_eq!(button_field(InputAction::Motion, MouseButtons::empty()), 0);
        assert_eq!(button_field(InputAction::Entered, held), 0);
        assert_eq!(button_field(InputAction::Exited, MouseButtons::empty()), 0);
    }

    fn record(tag: u8) -> Vec<u8> {
        vec![tag; 100]
    }

    fn motion(window: u32) -> Option<Motion> {
        Some(Motion {
            kind: etype::MOVED,
            window: WindowId(window),
        })
    }

    #[test]
    fn records_come_out_in_order_and_in_batches_under_the_cap() {
        let mut queue = EventQueue::default();
        for tag in 1..=5 {
            assert!(!queue.push(record(tag), None));
        }
        assert_eq!(queue.len(), 5);
        // 250 bytes hold two records of 100; the third would pass the cap.
        let (first, taken) = queue.take(250);
        assert_eq!(taken, 2);
        assert_eq!(first.len(), 200);
        assert_eq!((first[0], first[100]), (1, 2));
        assert_eq!(queue.len(), 3);
        // A record bigger than the cap is still taken alone, so a stream always moves.
        let (alone, _) = queue.take(10);
        assert_eq!(alone.len(), 100);
        let (rest, count) = queue.take(10_000);
        assert_eq!((rest.len(), count, rest[0], rest[100]), (200, 2, 4, 5));
        assert!(queue.is_empty());
        assert_eq!(queue.bytes, 0);
    }

    #[test]
    fn a_full_queue_merges_consecutive_moves_for_one_window_before_dropping_anything() {
        let mut queue = EventQueue::default();
        // Records by count: fill to the cap with one button record and then moves of two windows alternating in pairs.
        queue.push(record(0), None);
        for index in 1..MAX_QUEUED_EVENTS {
            queue.push(record(index as u8), motion(if index < 100 { 1 } else { 2 }));
        }
        assert_eq!(queue.len(), MAX_QUEUED_EVENTS);
        assert_eq!(queue.dropped, 0);
        // One more: the oldest of two consecutive moves for window 1 goes, nothing else, and no warning.
        assert!(!queue.push(record(255), None));
        assert_eq!((queue.len(), queue.dropped), (MAX_QUEUED_EVENTS, 0));
        let (stream, _) = queue.take(usize::MAX);
        // The first move record (tag 1) was merged away; the button record and the newer moves are all there.
        assert_eq!(stream[0], 0);
        assert_eq!(stream[100], 2);
        assert_eq!(stream.len(), MAX_QUEUED_EVENTS * 100);
    }

    #[test]
    fn moves_of_different_windows_or_with_a_press_between_are_not_merged() {
        let mut queue = EventQueue::default();
        for index in 0..MAX_QUEUED_EVENTS {
            // A move for window 1, 2, 1, 2 ...: no two consecutive ones match.
            queue.push(record(index as u8), motion(1 + (index as u32 % 2)));
        }
        assert!(
            queue.push(record(200), None),
            "the first drop is worth a warning"
        );
        assert_eq!((queue.len(), queue.dropped), (MAX_QUEUED_EVENTS, 1));
        assert!(!queue.push(record(201), None), "later drops are quiet");
        assert_eq!(queue.dropped, 2);
        // The oldest were dropped.
        let (stream, _) = queue.take(usize::MAX);
        assert_eq!(stream[0], 2);
        assert_eq!(stream[stream.len() - 100], 201);
    }

    #[test]
    fn the_byte_cap_bounds_the_queue_too() {
        let mut queue = EventQueue::default();
        let big = vec![7u8; MAX_QUEUED_EVENT_BYTES / 4 + 1];
        for _ in 0..10 {
            queue.push(big.clone(), None);
        }
        assert!(queue.bytes <= MAX_QUEUED_EVENT_BYTES);
        assert_eq!(queue.len(), 3);
        assert_eq!(queue.dropped, 7);
    }

    #[test]
    fn a_drop_warns_the_first_time_and_then_every_thousandth() {
        let mut queue = EventQueue::default();
        for _ in 0..MAX_QUEUED_EVENTS {
            queue.push(record(0), None);
        }
        let warnings = (0..2100).filter(|_| queue.push(record(0), None)).count();
        assert_eq!(warnings, 3, "drops 1, 1000 and 2000");
    }
}
