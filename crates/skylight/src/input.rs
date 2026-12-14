//! Compositor input transformed into native SkyLight or direct AppKit events.

use crate::keymap::{CAPS, KEYS, SHIFT, modifier_flags};
use a4d_sys::darwin::Point;
use sugarplum_models::{MouseButton, XkbKeycode};
use sugarplum_protocol::{InputAction, InputEvent};

pub const UNICODE_MAX: usize = 32;

#[derive(Clone, Copy)]
enum Field {
    Unset,
    Integer(i64),
    Double(f64),
}

#[derive(Clone)]
pub struct EventData {
    pub kind: u32,
    pub location: Point,
    pub window_location: Point,
    pub flags: u64,
    pub timestamp: u64,
    fields: [Field; 256],
    unicode: [u16; UNICODE_MAX],
    unicode_len: usize,
}

impl EventData {
    pub fn new(kind: u32, timestamp: u64) -> Self {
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

    pub fn integer(&self, field: u32) -> i64 {
        match self.fields.get(field as usize) {
            Some(Field::Integer(value)) => *value,
            Some(Field::Double(value)) => *value as i64,
            _ => 0,
        }
    }

    pub fn double(&self, field: u32) -> f64 {
        match self.fields.get(field as usize) {
            Some(Field::Integer(value)) => *value as f64,
            Some(Field::Double(value)) => *value,
            _ => 0.0,
        }
    }

    pub fn set_integer(&mut self, field: u32, value: i64) {
        if let Some(slot) = self.fields.get_mut(field as usize) {
            *slot = Field::Integer(value);
        }
    }

    pub fn set_double(&mut self, field: u32, value: f64) {
        if let Some(slot) = self.fields.get_mut(field as usize) {
            *slot = Field::Double(value);
        }
    }

    pub fn unicode(&self) -> &[u16] {
        &self.unicode[..self.unicode_len]
    }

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
        for field in [51, 91, 92] {
            self.set_integer(field, input.wid.0.into());
        }
        self.set_integer(40, std::process::id().into());
    }
}

pub struct Input {
    keyboard: crate::keyboard::Keyboard,
}

impl Input {
    pub const fn new() -> Self {
        Self {
            keyboard: crate::keyboard::Keyboard::new(),
        }
    }

    pub fn set_layout(&mut self, layout: Option<Vec<u32>>) {
        self.keyboard.set_layout(layout);
    }

    pub fn build(&mut self, input: InputEvent, relative: Point, native: bool) -> Option<EventData> {
        let mut event = match input.action {
            InputAction::Key { code, down } => self.key(input, code, down, native)?,
            InputAction::Button { button, down } => {
                Self::mouse(input, Some((button, down)), native)?
            }
            InputAction::Motion => Self::mouse(input, None, native)?,
        };
        event.locate(input, relative);
        Some(event)
    }

    fn key(
        &mut self,
        input: InputEvent,
        code: XkbKeycode,
        down: bool,
        native: bool,
    ) -> Option<EventData> {
        let code = code.evdev()?.0 as usize;
        let key = KEYS.get(code).copied().flatten()?;
        if !native && (key.native_only || (key.plain == 0 && !key.modifier)) {
            return None;
        }
        let kind = if key.modifier {
            12
        } else if down {
            10
        } else {
            11
        };
        let flags = modifier_flags(input.modifiers, native);
        let mut event = EventData::new(kind, input.snapshot.timestamp_ns);
        event.flags = flags;
        event.set_integer(8, 0);
        event.set_integer(9, key.code.into());
        event.set_integer(10, 40);
        if kind != 12 {
            if native {
                event.flags |= key.extra;
            }
            let mut translated = [0; UNICODE_MAX];
            if let Some(length) = native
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
                event.set_integer(77, if first < 0x80 { first.into() } else { 0 });
            }
        }
        Some(event)
    }

    /// `change` is the button and whether it went down, or `None` for motion.
    fn mouse(
        input: InputEvent,
        change: Option<(MouseButton, bool)>,
        native: bool,
    ) -> Option<EventData> {
        let snapshot = input.snapshot;
        let motion = change.is_none();
        let button = match change {
            Some((button, _)) => button,
            None => snapshot.first_pressed().unwrap_or(MouseButton::Left),
        };
        let down = change.is_some_and(|(_, down)| down);
        // The direct NSEvent constructor only carries the legacy left and right buttons.
        if !native && button > MouseButton::Right {
            return None;
        }
        use MouseButton::{Left, Right};
        let kind = match (motion, snapshot.buttons != 0, button, down) {
            (true, false, _, _) => 5,
            (true, true, Left, _) => 6,
            (true, true, Right, _) => 7,
            (true, true, _, _) => 27,
            (false, _, Left, down) => 1 + u32::from(!down),
            (false, _, Right, down) => 3 + u32::from(!down),
            (false, _, _, down) => 25 + u32::from(!down),
        };
        let mut event = EventData::new(kind, snapshot.timestamp_ns);
        event.flags = modifier_flags(input.modifiers, native);
        event.set_integer(0, snapshot.event_number.into());
        event.set_integer(
            1,
            if motion {
                0
            } else {
                snapshot.click_count.into()
            },
        );
        event.set_double(2, f64::from(snapshot.buttons != 0));
        event.set_integer(3, u32::from(button).into());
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
        native: bool,
    ) -> Option<EventData> {
        let snapshot = InputSnapshot {
            timestamp_ns: now,
            ..InputSnapshot::default()
        };
        input.build(event(action, modifiers, snapshot), Point::default(), native)
    }

    fn key(
        input: &mut Input,
        code: XkbKeycode,
        down: bool,
        modifiers: Modifiers,
        native: bool,
    ) -> Option<EventData> {
        send(input, InputAction::Key { code, down }, modifiers, 0, native)
    }

    #[test]
    fn held_shift_follows_focus_and_clears_in_the_app_that_missed_release() {
        let mut first_app = Input::new();
        let mut second_app = Input::new();
        let left = Modifiers::LEFT_SHIFT;
        let right = Modifiers::RIGHT_SHIFT;
        let shift = key(&mut first_app, KEY_LEFT_SHIFT, true, left, true).expect("shift");
        assert_eq!((shift.kind, shift.flags), (12, 0x20102));
        let press = InputAction::Button {
            button: LEFT_BUTTON,
            down: true,
        };
        let click = send(&mut second_app, press, left | right, 0, true).expect("click");
        assert_eq!(click.flags, 0x20106);
        let shifted = key(&mut second_app, KEY_A, true, right, true).expect("shifted a");
        assert_eq!((shifted.kind, shifted.flags), (10, 0x20104));
        assert_eq!(shifted.unicode(), [u16::from(b'A')]);
        assert_eq!(shifted.integer(51), 100);
        let none = Modifiers::empty();
        let plain = key(&mut first_app, KEY_A, false, none, true).expect("a release");
        assert_eq!((plain.kind, plain.flags), (11, 0x100));
        assert_eq!(plain.unicode(), [u16::from(b'a')]);
    }

    #[test]
    fn caps_lock_snapshot_applies_to_an_app_that_missed_the_toggle() {
        let mut first_app = Input::new();
        let mut second_app = Input::new();
        let build = |input: &mut Input, action, caps_lock: bool| {
            let mut modifiers = Modifiers::empty();
            modifiers.set(Modifiers::CAPS_LOCK, caps_lock);
            send(input, action, modifiers, 0, true).expect("input")
        };
        let press = |code| InputAction::Key { code, down: true };
        let caps = build(&mut first_app, press(KEY_CAPS_LOCK), true);
        assert_eq!((caps.kind, caps.flags), (12, 0x10100));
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
        for native in [true, false] {
            let change = Some((LEFT_BUTTON, true));
            let click = Input::mouse(pressed(press), change, native).expect("click");
            assert_eq!((click.kind, click.integer(0), click.integer(1)), (1, 9, 2));
            assert_eq!(click.timestamp, 45);
            let drag = Input::mouse(pressed(press), None, native).expect("drag");
            assert_eq!((drag.kind, drag.integer(0), drag.double(2)), (6, 9, 1.0));
            let movement =
                Input::mouse(pressed(InputSnapshot::default()), None, native).expect("move");
            assert_eq!((movement.kind, movement.double(2)), (5, 0.0));
        }
    }

    #[test]
    fn the_direct_path_drops_native_only_keys_and_device_flags() {
        let mut input = Input::new();
        let caps = Modifiers::CAPS_LOCK;
        assert!(key(&mut input, KEY_CAPS_LOCK, true, caps, false).is_none());
        let held = Modifiers::LEFT_SHIFT;
        let shift = key(&mut input, KEY_LEFT_SHIFT, true, held, false).expect("shift");
        assert_eq!(shift.flags, 0x20000);
    }
}
