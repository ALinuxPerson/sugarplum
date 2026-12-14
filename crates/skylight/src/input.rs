//! Compositor input transformed into native SkyLight or direct AppKit events.

use crate::keymap::{CAPS, KEYBOARD_TYPE, KEYS, SHIFT, modifier_flags};
use sugarplum_models::env::skylight::EventPath;
use sugarplum_models::{MouseButton, XkbKeycode};
use sugarplum_protocol::{InputAction, InputEvent};
use sugarplum_sys::coregraphics::{EventField, EventKind};
use sugarplum_sys::darwin::Point;
use sugarplum_sys::hitoolbox::Layout;

/// The most UTF-16 units one key event carries.
pub const UNICODE_MAX: usize = 32;

#[derive(Clone, Copy)]
enum Field {
    Unset,
    Integer(i64),
    Double(f64),
}

/// The contents of one Quartz event.
#[derive(Clone)]
pub struct EventData {
    /// The event type.
    pub kind: EventKind,
    /// The position on screen, from the top left.
    pub location: Point,
    /// The position within the event's window.
    pub window_location: Point,
    /// `CGEventFlags`.
    pub flags: u64,
    /// When it happened, in nanoseconds.
    pub timestamp: u64,
    fields: [Field; 256],
    unicode: [u16; UNICODE_MAX],
    unicode_len: usize,
}

impl EventData {
    /// An event with no location, flags, fields or text.
    pub fn new(kind: EventKind, timestamp: u64) -> Self {
        Self {
            kind,
            timestamp,
            location: Point::default(),
            window_location: Point::default(),
            flags: 0,
            fields: [Field::Unset; 256],
            unicode: [0; UNICODE_MAX],
            unicode_len: 0,
        }
    }

    /// An integer field, converting a floating point one. Unset fields are 0.
    pub fn integer(&self, field: impl Into<u32>) -> i64 {
        match self.fields.get(field.into() as usize) {
            Some(Field::Integer(value)) => *value,
            Some(Field::Double(value)) => *value as i64,
            _ => 0,
        }
    }

    /// A floating point field, converting an integer one. Unset fields are 0.
    pub fn double(&self, field: impl Into<u32>) -> f64 {
        match self.fields.get(field.into() as usize) {
            Some(Field::Integer(value)) => *value as f64,
            Some(Field::Double(value)) => *value,
            _ => 0.0,
        }
    }

    /// Set an integer field. Field numbers past the table are ignored.
    pub fn set_integer(&mut self, field: impl Into<u32>, value: i64) {
        if let Some(slot) = self.fields.get_mut(field.into() as usize) {
            *slot = Field::Integer(value);
        }
    }

    /// Set a floating point field. Field numbers past the table are ignored.
    pub fn set_double(&mut self, field: impl Into<u32>, value: f64) {
        if let Some(slot) = self.fields.get_mut(field.into() as usize) {
            *slot = Field::Double(value);
        }
    }

    /// The text a key event types.
    pub fn unicode(&self) -> &[u16] {
        &self.unicode[..self.unicode_len]
    }

    /// Set the typed text, truncated to [`UNICODE_MAX`] units.
    pub fn set_unicode(&mut self, text: &[u16]) {
        let length = text.len().min(self.unicode.len());
        self.unicode[..length].copy_from_slice(&text[..length]);
        self.unicode_len = length;
    }

    fn locate(&mut self, input: InputEvent, relative: Point) {
        self.location = Point {
            x: input.position.x.into(),
            y: input.position.y.into(),
        };
        self.window_location = relative;
        for field in [
            EventField::Window,
            EventField::WindowUnderPointer,
            EventField::HandlingWindowUnderPointer,
        ] {
            self.set_integer(field, input.wid.0.into());
        }
        self.set_integer(EventField::TargetPid, std::process::id().into());
    }
}

/// Turns WindowServer's input into Quartz events, keeping the keyboard's state.
pub struct Input {
    keyboard: crate::keyboard::Keyboard,
}

impl Input {
    /// No keyboard layout, so keys type their US characters.
    pub const fn new() -> Self {
        Self {
            keyboard: crate::keyboard::Keyboard::new(),
        }
    }

    /// Translate later keys with `layout`, forgetting any pending dead key.
    pub fn set_layout(&mut self, layout: Option<Layout>) {
        self.keyboard.set_layout(layout);
    }

    /// The event for one input, at `relative` within its window. `None` for keys
    /// and buttons the chosen path cannot carry.
    pub fn build(
        &mut self,
        input: InputEvent,
        relative: Point,
        path: EventPath,
    ) -> Option<EventData> {
        let mut event = match input.action {
            InputAction::Key { code, down } => self.key(input, code, down, path)?,
            InputAction::Button { button, down } => Self::mouse(input, Some((button, down)), path)?,
            InputAction::Motion => Self::mouse(input, None, path)?,
        };
        event.locate(input, relative);
        Some(event)
    }

    fn key(
        &mut self,
        input: InputEvent,
        code: XkbKeycode,
        down: bool,
        path: EventPath,
    ) -> Option<EventData> {
        let code = code.evdev()?.0 as usize;
        let key = KEYS.get(code).copied().flatten()?;
        if path == EventPath::Direct && (key.native_only || (key.plain == 0 && !key.modifier)) {
            return None;
        }
        let kind = if key.modifier {
            EventKind::FlagsChanged
        } else if down {
            EventKind::KeyDown
        } else {
            EventKind::KeyUp
        };
        let flags = modifier_flags(input.modifiers, path);
        let mut event = EventData::new(kind, input.snapshot.timestamp_ns);
        event.flags = flags;
        event.set_integer(EventField::Autorepeat, 0);
        event.set_integer(EventField::Keycode, key.code.into());
        event.set_integer(EventField::KeyboardType, KEYBOARD_TYPE.into());
        if kind != EventKind::FlagsChanged {
            if path == EventPath::Native {
                event.flags |= key.extra;
            }
            let mut translated = [0; UNICODE_MAX];
            if let Some(length) = (path == EventPath::Native)
                .then(|| {
                    self.keyboard
                        .translate(key.code, event.flags, down, &mut translated)
                })
                .flatten()
            {
                event.set_unicode(&translated[..length]);
            } else {
                let capital =
                    flags & CAPS != 0 && (u16::from(b'a')..=u16::from(b'z')).contains(&key.plain);
                let character = if (flags & SHIFT != 0) ^ capital {
                    key.shifted
                } else {
                    key.plain
                };
                if character != 0 {
                    event.set_unicode(&[character]);
                }
            }
            if let Some(&first) = event.unicode().first() {
                let ascii = if first < 0x80 { first.into() } else { 0 };
                event.set_integer(EventField::AsciiCharacter, ascii);
            }
        }
        Some(event)
    }

    /// `change` is the button and whether it went down, or `None` for motion.
    fn mouse(
        input: InputEvent,
        change: Option<(MouseButton, bool)>,
        path: EventPath,
    ) -> Option<EventData> {
        let snapshot = input.snapshot;
        let motion = change.is_none();
        let button = match change {
            Some((button, _)) => button,
            None => snapshot.first_pressed().unwrap_or(MouseButton::Left),
        };
        let down = change.is_some_and(|(_, down)| down);
        // The direct NSEvent constructor only carries the legacy left and right buttons.
        if path == EventPath::Direct && button > MouseButton::Right {
            return None;
        }
        use EventKind::*;
        use MouseButton::{Left, Right};
        let kind = match (motion, snapshot.buttons != 0, button, down) {
            (true, false, _, _) => MouseMoved,
            (true, true, Left, _) => LeftMouseDragged,
            (true, true, Right, _) => RightMouseDragged,
            (true, true, _, _) => OtherMouseDragged,
            (false, _, Left, true) => LeftMouseDown,
            (false, _, Left, false) => LeftMouseUp,
            (false, _, Right, true) => RightMouseDown,
            (false, _, Right, false) => RightMouseUp,
            (false, _, _, true) => OtherMouseDown,
            (false, _, _, false) => OtherMouseUp,
        };
        let mut event = EventData::new(kind, snapshot.timestamp_ns);
        event.flags = modifier_flags(input.modifiers, path);
        event.set_integer(EventField::MouseNumber, snapshot.event_number.into());
        event.set_integer(
            EventField::ClickCount,
            if motion {
                0
            } else {
                snapshot.click_count.into()
            },
        );
        event.set_double(EventField::Pressure, f64::from(snapshot.buttons != 0));
        event.set_integer(EventField::ButtonNumber, u32::from(button).into());
        Some(event)
    }
}

impl Default for Input {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::{DesktopPoint, InputSnapshot, Modifiers, WindowId};

    // XKB keycodes, which are evdev codes plus 8.
    const KEY_1: XkbKeycode = XkbKeycode(10);
    const KEY_A: XkbKeycode = XkbKeycode(38);
    const KEY_LEFT_SHIFT: XkbKeycode = XkbKeycode(50);
    const KEY_CAPS_LOCK: XkbKeycode = XkbKeycode(66);
    const LEFT_BUTTON: MouseButton = MouseButton::Left;

    fn event(action: InputAction, modifiers: Modifiers, snapshot: InputSnapshot) -> InputEvent {
        InputEvent {
            wid: WindowId(100),
            position: DesktopPoint::new(0, 20),
            modifiers,
            action,
            snapshot,
        }
    }

    fn send(
        input: &mut Input,
        action: InputAction,
        modifiers: Modifiers,
        now: u64,
        path: EventPath,
    ) -> Option<EventData> {
        let snapshot = InputSnapshot {
            timestamp_ns: now,
            ..InputSnapshot::default()
        };
        input.build(event(action, modifiers, snapshot), Point::default(), path)
    }

    fn key(
        input: &mut Input,
        code: XkbKeycode,
        down: bool,
        modifiers: Modifiers,
        path: EventPath,
    ) -> Option<EventData> {
        send(input, InputAction::Key { code, down }, modifiers, 0, path)
    }

    #[test]
    fn held_shift_follows_focus_and_clears_in_the_app_that_missed_release() {
        let mut first_app = Input::new();
        let mut second_app = Input::new();
        let left = Modifiers::LEFT_SHIFT;
        let right = Modifiers::RIGHT_SHIFT;
        let shift = key(
            &mut first_app,
            KEY_LEFT_SHIFT,
            true,
            left,
            EventPath::Native,
        )
        .expect("shift");
        assert_eq!(
            (shift.kind, shift.flags),
            (EventKind::FlagsChanged, 0x20102)
        );
        let press = InputAction::Button {
            button: LEFT_BUTTON,
            down: true,
        };
        let click =
            send(&mut second_app, press, left | right, 0, EventPath::Native).expect("click");
        assert_eq!(click.flags, 0x20106);
        let shifted =
            key(&mut second_app, KEY_A, true, right, EventPath::Native).expect("shifted a");
        assert_eq!((shifted.kind, shifted.flags), (EventKind::KeyDown, 0x20104));
        assert_eq!(shifted.unicode(), [u16::from(b'A')]);
        assert_eq!(shifted.integer(EventField::Window), 100);
        let none = Modifiers::empty();
        let plain = key(&mut first_app, KEY_A, false, none, EventPath::Native).expect("a release");
        assert_eq!((plain.kind, plain.flags), (EventKind::KeyUp, 0x100));
        assert_eq!(plain.unicode(), [u16::from(b'a')]);
    }

    #[test]
    fn caps_lock_snapshot_applies_to_an_app_that_missed_the_toggle() {
        let mut first_app = Input::new();
        let mut second_app = Input::new();
        let build = |input: &mut Input, action, caps_lock: bool| {
            let mut modifiers = Modifiers::empty();
            modifiers.set(Modifiers::CAPS_LOCK, caps_lock);
            send(input, action, modifiers, 0, EventPath::Native).expect("input")
        };
        let press = |code| InputAction::Key { code, down: true };
        let caps = build(&mut first_app, press(KEY_CAPS_LOCK), true);
        assert_eq!((caps.kind, caps.flags), (EventKind::FlagsChanged, 0x10100));
        let click = build(
            &mut second_app,
            InputAction::Button {
                button: LEFT_BUTTON,
                down: true,
            },
            true,
        );
        assert_eq!(click.flags, 0x10100);
        let letter = build(&mut second_app, press(KEY_A), true);
        assert_eq!(letter.unicode(), [u16::from(b'A')]);
        let digit = build(&mut second_app, press(KEY_1), true);
        assert_eq!(digit.unicode(), [u16::from(b'1')]);
        let plain = build(&mut first_app, press(KEY_A), false);
        assert_eq!(plain.unicode(), [u16::from(b'a')]);
    }

    #[test]
    fn mouse_delivery_uses_the_server_snapshot_in_any_client() {
        let press = InputSnapshot {
            timestamp_ns: 45,
            buttons: 1,
            event_number: 9,
            click_count: 2,
        };
        let pressed = |snapshot| event(InputAction::Motion, Modifiers::empty(), snapshot);
        for path in [EventPath::Native, EventPath::Direct] {
            let change = Some((LEFT_BUTTON, true));
            let click = Input::mouse(pressed(press), change, path).expect("click");
            assert_eq!(
                (
                    u32::from(click.kind),
                    click.integer(0u32),
                    click.integer(1u32)
                ),
                (1, 9, 2)
            );
            assert_eq!(click.timestamp, 45);
            let drag = Input::mouse(pressed(press), None, path).expect("drag");
            assert_eq!(
                (u32::from(drag.kind), drag.integer(0u32), drag.double(2u32)),
                (6, 9, 1.0)
            );
            let movement =
                Input::mouse(pressed(InputSnapshot::default()), None, path).expect("move");
            assert_eq!((u32::from(movement.kind), movement.double(2u32)), (5, 0.0));
        }
    }

    #[test]
    fn the_direct_path_drops_native_only_keys_and_device_flags() {
        let mut input = Input::new();
        let caps = Modifiers::CAPS_LOCK;
        assert!(key(&mut input, KEY_CAPS_LOCK, true, caps, EventPath::Direct).is_none());
        let held = Modifiers::LEFT_SHIFT;
        let shift = key(&mut input, KEY_LEFT_SHIFT, true, held, EventPath::Direct).expect("shift");
        assert_eq!(shift.flags, 0x20000);
    }
}
