//! Compositor input transformed into native SkyLight or direct AppKit events.

use crate::keymap::{CAPS, KEYS, SHIFT, modifier_flags};
use a4d_base::{AquaIpcMsg, OP_KEYBOARD_KEY, OP_POINTER_BUTTON, OP_POINTER_MOTION};
use a4d_sys::darwin::Point;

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

    fn locate(&mut self, message: AquaIpcMsg, relative: Point) {
        self.location = Point {
            x: message.x.into(),
            y: message.y.into(),
        };
        self.window_location = relative;
        for field in [51, 91, 92] {
            self.set_integer(field, message.wid.into());
        }
        self.set_integer(40, std::process::id().into());
    }
}

#[derive(Clone, Copy)]
struct Click {
    button: usize,
    timestamp: u64,
    point: Point,
    count: i64,
}

pub struct Input {
    down: [bool; 2],
    numbers: [i64; 2],
    clicks: [i64; 2],
    event_number: i64,
    last_click: Option<Click>,
    keyboard: crate::keyboard::Keyboard,
}

impl Input {
    pub const fn new() -> Self {
        Self {
            down: [false; 2],
            numbers: [0; 2],
            clicks: [0; 2],
            event_number: 0,
            last_click: None,
            keyboard: crate::keyboard::Keyboard::new(),
        }
    }

    pub fn set_layout(&mut self, layout: Option<Vec<u32>>) {
        self.keyboard.set_layout(layout);
    }

    pub fn pressed(&self, button: u32) -> bool {
        self.down.get(button as usize).copied().unwrap_or(false)
    }

    pub fn dragging(&self) -> bool {
        self.down[0] || self.down[1]
    }

    pub fn build(
        &mut self,
        message: AquaIpcMsg,
        relative: Point,
        now: u64,
        native: bool,
    ) -> Option<EventData> {
        let mut event = match message.op {
            OP_KEYBOARD_KEY => self.key(message, now, native)?,
            OP_POINTER_BUTTON | OP_POINTER_MOTION => self.mouse(message, now, native)?,
            _ => return None,
        };
        event.locate(message, relative);
        Some(event)
    }

    fn key(&mut self, message: AquaIpcMsg, now: u64, native: bool) -> Option<EventData> {
        let code = message.w.checked_sub(8)? as usize;
        let key = KEYS.get(code).copied().flatten()?;
        if !native && (key.native_only || (key.plain == 0 && !key.modifier)) {
            return None;
        }
        let down = message.arg0 != 0;
        let kind = if key.modifier {
            12
        } else if down {
            10
        } else {
            11
        };
        let flags = modifier_flags(message.h, native);
        let mut event = EventData::new(kind, now);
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

    fn mouse(&mut self, message: AquaIpcMsg, now: u64, native: bool) -> Option<EventData> {
        let (kind, button, number, clicks) = if message.op == OP_POINTER_MOTION {
            if self.down[0] {
                (6, 0, self.numbers[0], 0)
            } else if self.down[1] {
                (7, 1, self.numbers[1], 0)
            } else {
                (5, 0, 0, 0)
            }
        } else {
            let button = match message.w {
                0x110 => 0,
                0x111 => 1,
                _ => return None,
            };
            let down = message.arg0 != 0;
            self.down[button] = down;
            if down {
                let point = Point {
                    x: message.x.into(),
                    y: message.y.into(),
                };
                let count = self
                    .last_click
                    .filter(|last| {
                        last.button == button
                            && now.saturating_sub(last.timestamp) <= 500_000_000
                            && (last.point.x - point.x).abs() < 4.0
                            && (last.point.y - point.y).abs() < 4.0
                    })
                    .map_or(1, |click| click.count + 1);
                self.last_click = Some(Click {
                    button,
                    timestamp: now,
                    point,
                    count,
                });
                self.event_number += 1;
                self.numbers[button] = self.event_number;
                self.clicks[button] = count;
            }
            let kind = 1 + 2 * button as u32 + u32::from(!down);
            (
                kind,
                button,
                self.numbers[button],
                if native { self.clicks[button] } else { 1 },
            )
        };
        let mut event = EventData::new(kind, now);
        event.flags = modifier_flags(message.h, native);
        event.set_integer(0, number);
        event.set_integer(1, clicks);
        event.set_double(2, if self.dragging() { 1.0 } else { 0.0 });
        event.set_integer(3, button as i64);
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
    use a4d_base::{INPUT_CAPS_LOCK, INPUT_LEFT_SHIFT, INPUT_RIGHT_SHIFT};

    // XKB keycodes, which are evdev codes plus 8.
    const KEY_1: u32 = 10;
    const KEY_A: u32 = 38;
    const KEY_LEFT_SHIFT: u32 = 50;
    const KEY_CAPS_LOCK: u32 = 66;
    const LEFT_BUTTON: u32 = 0x110;
    const MILLISECOND: u64 = 1_000_000;

    fn send(
        input: &mut Input,
        op: u32,
        code: u32,
        state: (bool, u32),
        x: i32,
        now: u64,
        native: bool,
    ) -> Option<EventData> {
        let message = AquaIpcMsg {
            magic: 0,
            op,
            wid: 100,
            pid: 0,
            x,
            y: 20,
            w: code,
            h: state.1,
            arg0: state.0.into(),
            seq: 0,
            text: [0; 24],
        };
        input.build(message, Point::default(), now, native)
    }

    fn key(
        input: &mut Input,
        code: u32,
        down: bool,
        modifiers: u32,
        native: bool,
    ) -> Option<EventData> {
        send(
            input,
            OP_KEYBOARD_KEY,
            code,
            (down, modifiers),
            0,
            0,
            native,
        )
    }

    fn click(input: &mut Input, down: bool, x: i32, milliseconds: u64) -> EventData {
        let now = milliseconds * MILLISECOND;
        send(
            input,
            OP_POINTER_BUTTON,
            LEFT_BUTTON,
            (down, 0),
            x,
            now,
            true,
        )
        .expect("button event")
    }

    #[test]
    fn held_shift_follows_focus_and_clears_in_the_app_that_missed_release() {
        let mut first_app = Input::new();
        let mut second_app = Input::new();
        let shift =
            key(&mut first_app, KEY_LEFT_SHIFT, true, INPUT_LEFT_SHIFT, true).expect("shift");
        assert_eq!((shift.kind, shift.flags), (12, 0x20102));
        let both = INPUT_LEFT_SHIFT | INPUT_RIGHT_SHIFT;
        let click = send(
            &mut second_app,
            OP_POINTER_BUTTON,
            LEFT_BUTTON,
            (true, both),
            10,
            0,
            true,
        )
        .expect("click");
        assert_eq!(click.flags, 0x20106);
        let shifted =
            key(&mut second_app, KEY_A, true, INPUT_RIGHT_SHIFT, true).expect("shifted a");
        assert_eq!((shifted.kind, shifted.flags), (10, 0x20104));
        assert_eq!(shifted.unicode(), [u16::from(b'A')]);
        assert_eq!(shifted.integer(51), 100);
        let plain = key(&mut first_app, KEY_A, false, 0, true).expect("a release");
        assert_eq!((plain.kind, plain.flags), (11, 0x100));
        assert_eq!(plain.unicode(), [u16::from(b'a')]);
    }

    #[test]
    fn caps_lock_snapshot_applies_to_an_app_that_missed_the_toggle() {
        let mut first_app = Input::new();
        let mut second_app = Input::new();
        let build = |input: &mut Input, op, code, caps_lock| {
            let mut message = AquaIpcMsg::new(op);
            message.w = code;
            message.arg0 = 1;
            message.h = if caps_lock { INPUT_CAPS_LOCK } else { 0 };
            input
                .build(message, Point::default(), 0, true)
                .expect("input")
        };
        let caps = build(&mut first_app, OP_KEYBOARD_KEY, KEY_CAPS_LOCK, true);
        assert_eq!((caps.kind, caps.flags), (12, 0x10100));
        let click = build(&mut second_app, OP_POINTER_BUTTON, LEFT_BUTTON, true);
        assert_eq!(click.flags, 0x10100);
        let letter = build(&mut second_app, OP_KEYBOARD_KEY, KEY_A, true);
        assert_eq!(letter.unicode(), [u16::from(b'A')]);
        let digit = build(&mut second_app, OP_KEYBOARD_KEY, KEY_1, true);
        assert_eq!(digit.unicode(), [u16::from(b'1')]);
        let plain = build(&mut first_app, OP_KEYBOARD_KEY, KEY_A, false);
        assert_eq!(plain.unicode(), [u16::from(b'a')]);
    }

    #[test]
    fn clicks_count_when_close_in_time_and_space() {
        let mut input = Input::new();
        let first = click(&mut input, true, 10, 1000);
        assert_eq!((first.kind, first.integer(0), first.integer(1)), (1, 1, 1));
        click(&mut input, false, 10, 1050);
        let second = click(&mut input, true, 13, 1400);
        assert_eq!((second.integer(0), second.integer(1)), (2, 2));
        let up = click(&mut input, false, 13, 1450);
        assert_eq!((up.kind, up.integer(0), up.integer(1)), (2, 2, 2));
        let moved = click(&mut input, true, 17, 1500);
        assert_eq!(moved.integer(1), 1);
        click(&mut input, false, 17, 1550);
        let late = click(&mut input, true, 17, 2100);
        assert_eq!(late.integer(1), 1);
    }

    #[test]
    fn motion_with_a_button_down_is_a_drag() {
        let mut input = Input::new();
        click(&mut input, true, 10, 0);
        assert!(input.dragging());
        let drag = send(&mut input, OP_POINTER_MOTION, 0, (false, 0), 30, 0, true).expect("drag");
        assert_eq!(
            (drag.kind, drag.integer(0), drag.integer(1), drag.double(2)),
            (6, 1, 0, 1.0)
        );
        click(&mut input, false, 30, 0);
        let motion = send(&mut input, OP_POINTER_MOTION, 0, (false, 0), 31, 0, true).expect("move");
        assert_eq!((motion.kind, motion.double(2)), (5, 0.0));
    }

    #[test]
    fn the_direct_path_drops_native_only_keys_and_device_flags() {
        let mut input = Input::new();
        assert!(key(&mut input, KEY_CAPS_LOCK, true, INPUT_CAPS_LOCK, false).is_none());
        let shift = key(&mut input, KEY_LEFT_SHIFT, true, INPUT_LEFT_SHIFT, false).expect("shift");
        assert_eq!(shift.flags, 0x20000);
    }
}
