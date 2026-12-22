//! Compositor input transformed into native SkyLight events.

use crate::keymap::{KEYBOARD_TYPE, KEYS, modifier_flags};
use std::sync::atomic::{AtomicU32, Ordering};
use sugarplum_models::{HostTime, ModifierKey, Modifiers, MouseButton, MouseButtons, XkbKeycode};
use sugarplum_protocol::{InputAction, InputEvent};
use sugarplum_sys::coregraphics::{CGEventFlags, EventField, EventKind};
use sugarplum_sys::darwin::Point;
use sugarplum_sys::hitoolbox::Layout;

/// The pointer's pressed buttons and the session's modifiers as WindowServer last pushed them, which
/// `SLSInputButtonState`, `SLSInputModifierKeyState` and `SLEventSourceButtonState` answer from.
/// HIToolbox polls them in its menu tracking loop, so a round trip per call is far too slow.
/// WindowServer owns the state; this is only the latest copy, with no lock on the read path.
/// Before the first message nothing is pressed.
#[derive(Default)]
pub struct InputStateCache {
    buttons: AtomicU32,
    modifiers: AtomicU32,
}

impl InputStateCache {
    /// Replace the copy with what WindowServer sent.
    pub fn set(&self, buttons: MouseButtons, modifiers: Modifiers) {
        self.buttons.store(buttons.bits(), Ordering::Release);
        self.modifiers.store(modifiers.bits(), Ordering::Release);
    }

    /// Whether `button` is held.
    pub fn button_pressed(&self, button: MouseButton) -> bool {
        MouseButtons::from_bits_retain(self.buttons.load(Ordering::Acquire)).contains(button.mask())
    }

    /// Whether `key` is down (Caps Lock: on).
    pub fn modifier_active(&self, key: ModifierKey) -> bool {
        key.is_active(Modifiers::from_bits_retain(
            self.modifiers.load(Ordering::Acquire),
        ))
    }
}

/// The `kind` argument of `SLSInputButtonState` that asks for the hardware buttons. Others return 0.
const BUTTON_STATE_KIND: u32 = 1;
/// The `kind` arguments of `SLSInputModifierKeyState` HIToolbox uses, which ask the same thing.
const MODIFIER_STATE_KINDS: [u32; 2] = [0, 0x8000_0000];

/// The button `SLSInputButtonState(kind, button)` asks about, or `None` when the answer is 0
/// without asking WindowServer: another `kind`, or a button WindowServer does not track.
pub fn button_query(kind: u32, button: u32) -> Option<MouseButton> {
    (kind == BUTTON_STATE_KIND)
        .then(|| MouseButton::try_from(button).ok())
        .flatten()
}

/// The key `SLSInputModifierKeyState(kind, key)` asks about, or `None` when the answer is 0
/// without asking WindowServer.
pub fn modifier_query(kind: u32, key: i32) -> Option<ModifierKey> {
    MODIFIER_STATE_KINDS
        .contains(&kind)
        .then(|| ModifierKey::try_from(key).ok())
        .flatten()
}

/// The most UTF-16 units one key event carries.
pub const UNICODE_MAX: usize = 32;

/// `kCGMouseEventPressure`, whose double (0 to 1) Big Sur reads as an integer from 0 to 255.
const PRESSURE_FIELD: u32 = 2;
const PRESSURE_INTEGER_MAX: f64 = 255.0;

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
    pub flags: CGEventFlags,
    /// When it happened.
    pub timestamp: HostTime,
    fields: [Field; 256],
    unicode: [u16; UNICODE_MAX],
    unicode_len: usize,
}

impl EventData {
    /// An event with no location, flags, fields or text.
    pub fn new(kind: EventKind, timestamp: HostTime) -> Self {
        Self {
            kind,
            timestamp,
            location: Point::default(),
            window_location: Point::default(),
            flags: CGEventFlags::empty(),
            fields: [Field::Unset; 256],
            unicode: [0; UNICODE_MAX],
            unicode_len: 0,
        }
    }

    /// An integer field, converting a floating point one. Unset fields are 0. Pressure (field 2)
    /// is a double from 0 to 1 that reads as an integer from 0 to 255, as on Big Sur.
    pub fn integer(&self, field: impl Into<u32>) -> i64 {
        let field = field.into();
        match self.fields.get(field as usize) {
            Some(Field::Integer(value)) => *value,
            Some(Field::Double(value)) if field == PRESSURE_FIELD => {
                (*value * PRESSURE_INTEGER_MAX).round() as i64
            }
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

    /// Set an integer field. Field numbers past the table are ignored. An integer pressure is
    /// stored as the double it scales to.
    pub fn set_integer(&mut self, field: impl Into<u32>, value: i64) {
        let field = field.into();
        if let Some(slot) = self.fields.get_mut(field as usize) {
            *slot = if field == PRESSURE_FIELD {
                Field::Double(value as f64 / PRESSURE_INTEGER_MAX)
            } else {
                Field::Integer(value)
            };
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
        // Big Sur: moves, presses, releases and drags carry the window in all three fields, entered
        // and exited events in field 51 only, and key and flags-changed events in none (AppKit
        // sets 51 itself).
        let pointer = !matches!(
            self.kind,
            EventKind::KeyDown | EventKind::KeyUp | EventKind::FlagsChanged
        );
        let moving_or_button =
            pointer && !matches!(self.kind, EventKind::MouseEntered | EventKind::MouseExited);
        if pointer {
            self.set_integer(EventField::Window, input.wid.0.into());
        }
        if moving_or_button {
            for field in [
                EventField::WindowUnderPointer,
                EventField::HandlingWindowUnderPointer,
            ] {
                self.set_integer(field, input.wid.0.into());
            }
        }
        self.set_integer(EventField::WindowOwner, input.owner.0.into());
        self.set_integer(EventField::TargetPid, std::process::id().into());
    }
}

/// The key's character fields from the US table, for a session without a layout:
/// `(with only Shift applied, with all modifiers applied)`. Caps Lock capitalizes letters as it
/// does in the typed text, and Control turns a letter into its control code (Control-A is 1).
fn us_characters(key: crate::keymap::Key, flags: CGEventFlags) -> (u16, u16) {
    let shift = flags.contains(CGEventFlags::MaskShift);
    let shift_only = if shift { key.shifted } else { key.plain };
    let capital = flags.contains(CGEventFlags::MaskAlphaShift)
        && (u16::from(b'a')..=u16::from(b'z')).contains(&key.plain);
    let all = if shift ^ capital {
        key.shifted
    } else {
        key.plain
    };
    let all = if flags.contains(CGEventFlags::MaskControl) {
        control_code(all)
    } else {
        all
    };
    (shift_only, all)
}

/// A letter's control code, as Control gives it: `a` and `A` are 1. Other characters are unchanged.
fn control_code(character: u16) -> u16 {
    match u8::try_from(character) {
        Ok(byte) if byte.is_ascii_alphabetic() => (byte & 0x1f) as u16,
        _ => character,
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

    /// The event for one input, at `relative` within its window. `None` for unmapped keys.
    pub fn build(&mut self, input: InputEvent, relative: Point) -> Option<EventData> {
        let mut event = match input.action {
            InputAction::Key { code, down } => self.key(input, code, down)?,
            InputAction::Button { button, down } => Self::mouse(input, Some((button, down))),
            InputAction::Motion => Self::mouse(input, None),
            InputAction::Entered | InputAction::Exited => {
                let mut event = Self::mouse(input, None);
                event.kind = if input.action == InputAction::Entered {
                    EventKind::MouseEntered
                } else {
                    EventKind::MouseExited
                };
                event
            }
        };
        event.locate(input, relative);
        Some(event)
    }

    fn key(&mut self, input: InputEvent, code: XkbKeycode, down: bool) -> Option<EventData> {
        let code = code.evdev()?.0 as usize;
        let key = KEYS.get(code).copied().flatten()?;
        let kind = if key.modifier {
            EventKind::FlagsChanged
        } else if down {
            EventKind::KeyDown
        } else {
            EventKind::KeyUp
        };
        let flags = modifier_flags(input.modifiers);
        let mut event = EventData::new(kind, input.snapshot.timestamp);
        event.flags = flags;
        event.set_integer(EventField::Autorepeat, 0);
        event.set_integer(EventField::Keycode, key.code.into());
        event.set_integer(EventField::KeyboardType, KEYBOARD_TYPE.into());
        if kind != EventKind::FlagsChanged {
            event.flags |= key.extra;
            let mut translated = [0; UNICODE_MAX];
            if let Some(length) =
                self.keyboard
                    .translate(key.code, event.flags, down, &mut translated)
            {
                event.set_unicode(&translated[..length]);
            } else {
                let capital = flags.contains(CGEventFlags::MaskAlphaShift)
                    && (u16::from(b'a')..=u16::from(b'z')).contains(&key.plain);
                let character = if flags.contains(CGEventFlags::MaskShift) ^ capital {
                    key.shifted
                } else {
                    key.plain
                };
                if character != 0 {
                    event.set_unicode(&[character]);
                }
            }
            let (shift_only, all) = self
                .keyboard
                .characters(key.code, event.flags)
                .unwrap_or_else(|| us_characters(key, flags));
            event.set_integer(EventField::KeyCharacterShiftOnly, shift_only.into());
            event.set_integer(EventField::KeyCharacter, all.into());
            event.set_integer(EventField::KeyConstant252, 252);
            if down {
                event.set_integer(EventField::KeyDownConstant10, 10);
            }
        }
        Some(event)
    }

    /// `change` is the button and whether it went down, or `None` for motion.
    fn mouse(input: InputEvent, change: Option<(MouseButton, bool)>) -> EventData {
        let snapshot = input.snapshot;
        let motion = change.is_none();
        let button = match change {
            Some((button, _)) => button,
            None => snapshot.first_pressed().unwrap_or(MouseButton::Left),
        };
        let down = change.is_some_and(|(_, down)| down);
        use EventKind::*;
        use MouseButton::{Left, Right};
        let kind = match (motion, !snapshot.buttons.is_empty(), button, down) {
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
        let mut event = EventData::new(kind, snapshot.timestamp);
        event.flags = modifier_flags(input.modifiers);
        event.set_integer(EventField::MouseNumber, snapshot.event_number.into());
        event.set_integer(
            EventField::ClickCount,
            if motion {
                0
            } else {
                snapshot.click_count.into()
            },
        );
        event.set_double(
            EventField::Pressure,
            f64::from(!snapshot.buttons.is_empty()),
        );
        event.set_integer(EventField::ButtonNumber, u32::from(button).into());
        event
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
    use evdev::KeyCode;
    use sugarplum_models::{
        ConnectionId, DesktopPoint, EvdevCode, InputSnapshot, Modifiers, WindowId,
    };

    // XKB keycodes, which are evdev codes plus 8.
    const KEY_1: XkbKeycode = EvdevCode::from_key(KeyCode::KEY_1).xkb();
    const KEY_A: XkbKeycode = EvdevCode::from_key(KeyCode::KEY_A).xkb();
    const KEY_LEFT_SHIFT: XkbKeycode = EvdevCode::from_key(KeyCode::KEY_LEFTSHIFT).xkb();
    const KEY_CAPS_LOCK: XkbKeycode = EvdevCode::from_key(KeyCode::KEY_CAPSLOCK).xkb();
    const LEFT_BUTTON: MouseButton = MouseButton::Left;

    fn event(action: InputAction, modifiers: Modifiers, snapshot: InputSnapshot) -> InputEvent {
        InputEvent {
            wid: WindowId(100),
            owner: ConnectionId(7),
            position: DesktopPoint::new(0, 20),
            window_position: DesktopPoint::new(0, 20),
            modifiers,
            action,
            snapshot,
        }
    }

    fn send(
        input: &mut Input,
        action: InputAction,
        modifiers: Modifiers,
        now: HostTime,
    ) -> Option<EventData> {
        let snapshot = InputSnapshot {
            timestamp: now,
            ..InputSnapshot::default()
        };
        input.build(event(action, modifiers, snapshot), Point::default())
    }

    fn key(
        input: &mut Input,
        code: XkbKeycode,
        down: bool,
        modifiers: Modifiers,
    ) -> Option<EventData> {
        send(
            input,
            InputAction::Key { code, down },
            modifiers,
            HostTime::default(),
        )
    }

    #[test]
    fn held_shift_follows_focus_and_clears_in_the_app_that_missed_release() {
        let mut first_app = Input::new();
        let mut second_app = Input::new();
        let left = Modifiers::LEFT_SHIFT;
        let right = Modifiers::RIGHT_SHIFT;
        let shift = key(&mut first_app, KEY_LEFT_SHIFT, true, left).expect("shift");
        assert_eq!(
            (shift.kind, shift.flags.bits()),
            (EventKind::FlagsChanged, 0x20102)
        );
        let press = InputAction::Button {
            button: LEFT_BUTTON,
            down: true,
        };
        let click = send(&mut second_app, press, left | right, HostTime::default()).expect("click");
        assert_eq!(click.flags.bits(), 0x20106);
        let shifted = key(&mut second_app, KEY_A, true, right).expect("shifted a");
        assert_eq!(
            (shifted.kind, shifted.flags.bits()),
            (EventKind::KeyDown, 0x20104)
        );
        assert_eq!(shifted.unicode(), [u16::from(b'A')]);
        // A key event has no window field: AppKit sets it.
        assert_eq!(shifted.integer(EventField::Window), 0);
        let none = Modifiers::empty();
        let plain = key(&mut first_app, KEY_A, false, none).expect("a release");
        assert_eq!((plain.kind, plain.flags.bits()), (EventKind::KeyUp, 0x100));
        assert_eq!(plain.unicode(), [u16::from(b'a')]);
    }

    #[test]
    fn the_cache_answers_with_the_last_state_pushed() {
        let cache = InputStateCache::default();
        assert!(!cache.button_pressed(MouseButton::Left));
        assert!(!cache.modifier_active(ModifierKey::Command));
        cache.set(
            MouseButton::Left.mask() | MouseButton::Task.mask(),
            Modifiers::RIGHT_COMMAND | Modifiers::CAPS_LOCK,
        );
        assert!(cache.button_pressed(MouseButton::Left));
        assert!(cache.button_pressed(MouseButton::Task));
        assert!(!cache.button_pressed(MouseButton::Right));
        assert!(cache.modifier_active(ModifierKey::Command));
        assert!(cache.modifier_active(ModifierKey::AlphaLock));
        assert!(!cache.modifier_active(ModifierKey::Shift));
        cache.set(MouseButtons::empty(), Modifiers::empty());
        assert!(!cache.button_pressed(MouseButton::Left));
        assert!(!cache.modifier_active(ModifierKey::Command));
    }

    #[test]
    fn state_queries_ask_only_for_known_buttons_and_modifier_keys() {
        assert_eq!(button_query(1, 0), Some(MouseButton::Left));
        assert_eq!(button_query(1, 7), Some(MouseButton::Task));
        assert_eq!(button_query(1, 8), None);
        assert_eq!(button_query(1, 31), None);
        assert_eq!(button_query(0, 0), None);
        assert_eq!(button_query(2, 0), None);
        for kind in [0, 0x8000_0000] {
            assert_eq!(modifier_query(kind, 4), Some(ModifierKey::Command));
            assert_eq!(modifier_query(kind, 0), Some(ModifierKey::AlphaLock));
            assert_eq!(modifier_query(kind, 5), None);
            assert_eq!(modifier_query(kind, 8), None);
            assert_eq!(modifier_query(kind, -1), None);
        }
        assert_eq!(modifier_query(1, 4), None);
        assert_eq!(modifier_query(0x8000_0001, 4), None);
    }

    #[test]
    fn events_carry_the_window_its_owner_and_the_location_in_it() {
        let mut input = Input::new();
        let relative = Point { x: 12.0, y: 34.0 };
        let mut moved = event(
            InputAction::Motion,
            Modifiers::empty(),
            InputSnapshot::default(),
        );
        moved.wid = WindowId(321);
        moved.owner = ConnectionId(9);
        let data = input.build(moved, relative).expect("motion");
        assert_eq!(data.integer(EventField::Window), 321);
        assert_eq!(data.integer(EventField::WindowOwner), 9);
        assert_eq!(
            data.integer(EventField::TargetPid),
            i64::from(std::process::id())
        );
        assert_eq!(
            (data.window_location.x, data.window_location.y),
            (12.0, 34.0)
        );
        assert_eq!((data.location.x, data.location.y), (0.0, 20.0));
    }

    #[test]
    fn a_press_on_the_menu_bar_is_for_window_3_with_the_screen_point_as_both_locations() {
        let mut input = Input::new();
        let mut press = event(
            InputAction::Button {
                button: LEFT_BUTTON,
                down: true,
            },
            Modifiers::empty(),
            InputSnapshot::default(),
        );
        press.wid = WindowId::MENU_BAR;
        press.owner = ConnectionId(7);
        press.position = DesktopPoint::new(500, 10);
        press.window_position = press.position;
        // The process owns no window 3, so the runtime locates the event by `window_position`.
        let relative = Point { x: 500.0, y: 10.0 };
        let data = input.build(press, relative).expect("press");
        assert_eq!(data.integer(EventField::Window), 3);
        assert_eq!(data.integer(EventField::WindowOwner), 7);
        assert_eq!((data.location.x, data.location.y), (500.0, 10.0));
        assert_eq!(
            (data.window_location.x, data.window_location.y),
            (500.0, 10.0)
        );
    }

    #[test]
    fn arrow_keeps_its_event_flags_and_device_modifier_bits() {
        let mut input = Input::new();
        let up = EvdevCode::from_key(KeyCode::KEY_UP).xkb();
        let arrow = key(&mut input, up, true, Modifiers::RIGHT_CONTROL).expect("up arrow");
        assert_eq!(arrow.flags.bits(), 0x00a4_2100);
    }

    #[test]
    fn caps_lock_snapshot_applies_to_an_app_that_missed_the_toggle() {
        let mut first_app = Input::new();
        let mut second_app = Input::new();
        let build = |input: &mut Input, action, caps_lock: bool| {
            let mut modifiers = Modifiers::empty();
            modifiers.set(Modifiers::CAPS_LOCK, caps_lock);
            send(input, action, modifiers, HostTime::default()).expect("input")
        };
        let press = |code| InputAction::Key { code, down: true };
        let caps = build(&mut first_app, press(KEY_CAPS_LOCK), true);
        assert_eq!(
            (caps.kind, caps.flags.bits()),
            (EventKind::FlagsChanged, 0x10100)
        );
        let click = build(
            &mut second_app,
            InputAction::Button {
                button: LEFT_BUTTON,
                down: true,
            },
            true,
        );
        assert_eq!(click.flags.bits(), 0x10100);
        let letter = build(&mut second_app, press(KEY_A), true);
        assert_eq!(letter.unicode(), [u16::from(b'A')]);
        let digit = build(&mut second_app, press(KEY_1), true);
        assert_eq!(digit.unicode(), [u16::from(b'1')]);
        let plain = build(&mut first_app, press(KEY_A), false);
        assert_eq!(plain.unicode(), [u16::from(b'a')]);
    }

    fn characters(event: &EventData) -> (i64, i64, i64, i64) {
        (
            event.integer(EventField::KeyCharacterShiftOnly),
            event.integer(EventField::KeyCharacter),
            event.integer(EventField::KeyConstant252),
            event.integer(EventField::KeyDownConstant10),
        )
    }

    #[test]
    fn key_events_carry_the_big_sur_character_fields_from_the_us_table() {
        let mut input = Input::new();
        let down = |input: &mut Input, modifiers| key(input, KEY_A, true, modifiers).expect("a");
        // Plain a, Shift-A, Control-A and Command-A: 78 has only Shift, 77 all the modifiers.
        assert_eq!(
            characters(&down(&mut input, Modifiers::empty())),
            (97, 97, 252, 10)
        );
        assert_eq!(
            characters(&down(&mut input, Modifiers::LEFT_SHIFT)),
            (65, 65, 252, 10)
        );
        assert_eq!(
            characters(&down(&mut input, Modifiers::LEFT_CONTROL)),
            (97, 1, 252, 10)
        );
        assert_eq!(
            characters(&down(&mut input, Modifiers::LEFT_COMMAND)),
            (97, 97, 252, 10)
        );
        assert_eq!(
            characters(&down(
                &mut input,
                Modifiers::LEFT_CONTROL | Modifiers::LEFT_SHIFT
            )),
            (65, 1, 252, 10)
        );
        // Caps Lock capitalizes 77 as it does the typed text, and leaves 78 alone.
        assert_eq!(
            characters(&down(&mut input, Modifiers::CAPS_LOCK)),
            (97, 65, 252, 10)
        );
        // Key up has 76, 77 and 78 but not 80.
        let up = key(&mut input, KEY_A, false, Modifiers::LEFT_SHIFT).expect("a up");
        assert_eq!(characters(&up), (65, 65, 252, 0));
        // The text is the event's own: the unicode string is unchanged.
        assert_eq!(
            down(&mut input, Modifiers::LEFT_CONTROL).unicode(),
            [u16::from(b'a')]
        );
        // Flags-changed events carry none of them.
        let shift = key(&mut input, KEY_LEFT_SHIFT, true, Modifiers::LEFT_SHIFT).expect("shift");
        assert_eq!(characters(&shift), (0, 0, 0, 0));
    }

    #[test]
    fn control_codes_and_character_storage() {
        assert_eq!(control_code(u16::from(b'a')), 1);
        assert_eq!(control_code(u16::from(b'Z')), 26);
        assert_eq!(control_code(u16::from(b'1')), u16::from(b'1'));
        assert_eq!(control_code(0), 0);
        assert_eq!(control_code(0x00e5), 0x00e5);
        use crate::keyboard::{character_code, shift_only_modifiers};
        assert_eq!(character_code(&[229]), 229);
        assert_eq!(character_code(&[256]), 0);
        assert_eq!(character_code(&[0x61, 0x62]), 0);
        assert_eq!(character_code(&[]), 0);
        // UCKeyTranslate's state for Shift only: Caps Lock, Option and the others are dropped.
        let all = CGEventFlags::MaskShift
            | CGEventFlags::MaskAlphaShift
            | CGEventFlags::MaskAlternate
            | CGEventFlags::MaskCommand;
        assert_eq!(shift_only_modifiers(all), 2);
        assert_eq!(shift_only_modifiers(CGEventFlags::MaskAlternate), 0);
    }

    #[test]
    fn pressure_reads_255_as_an_integer_and_1_as_a_double() {
        let held = InputSnapshot {
            buttons: MouseButtons::LEFT,
            ..InputSnapshot::default()
        };
        let press = event(InputAction::Motion, Modifiers::empty(), held);
        let drag = Input::mouse(press, None);
        assert_eq!(
            (
                drag.integer(EventField::Pressure),
                drag.double(EventField::Pressure)
            ),
            (255, 1.0)
        );
        let idle = Input::mouse(
            event(
                InputAction::Motion,
                Modifiers::empty(),
                InputSnapshot::default(),
            ),
            None,
        );
        assert_eq!(
            (
                idle.integer(EventField::Pressure),
                idle.double(EventField::Pressure)
            ),
            (0, 0.0)
        );
        // Setting the integer stores the scaled double, and other fields are untouched.
        let mut data = EventData::new(EventKind::LeftMouseDown, HostTime::default());
        data.set_integer(EventField::Pressure, 255);
        assert_eq!(data.double(EventField::Pressure), 1.0);
        data.set_integer(EventField::Pressure, 0);
        assert_eq!(data.double(EventField::Pressure), 0.0);
        data.set_double(EventField::Pressure, 0.5);
        assert_eq!(data.integer(EventField::Pressure), 128);
        data.set_integer(EventField::ClickCount, 2);
        assert_eq!(
            (
                data.integer(EventField::ClickCount),
                data.double(EventField::ClickCount)
            ),
            (2, 2.0)
        );
    }

    #[test]
    fn window_fields_follow_the_event_kind() {
        let mut input = Input::new();
        let held = InputSnapshot {
            buttons: MouseButtons::LEFT,
            ..InputSnapshot::default()
        };
        let fields = |data: &EventData| {
            (
                data.integer(EventField::Window),
                data.integer(EventField::WindowUnderPointer),
                data.integer(EventField::HandlingWindowUnderPointer),
                data.integer(EventField::WindowOwner),
                data.integer(EventField::TargetPid),
            )
        };
        let pid = i64::from(std::process::id());
        let build = |input: &mut Input, action, snapshot| {
            input
                .build(
                    event(action, Modifiers::empty(), snapshot),
                    Point::default(),
                )
                .expect("event")
        };
        let press = InputAction::Button {
            button: LEFT_BUTTON,
            down: true,
        };
        let release = InputAction::Button {
            button: LEFT_BUTTON,
            down: false,
        };
        for (action, snapshot) in [
            (InputAction::Motion, InputSnapshot::default()),
            (InputAction::Motion, held),
            (press, held),
            (release, InputSnapshot::default()),
        ] {
            let data = build(&mut input, action, snapshot);
            assert_eq!(fields(&data), (100, 100, 100, 7, pid), "{:?}", data.kind);
        }
        for action in [InputAction::Entered, InputAction::Exited] {
            let data = build(&mut input, action, InputSnapshot::default());
            assert_eq!(fields(&data), (100, 0, 0, 7, pid), "{:?}", data.kind);
        }
        for code in [KEY_A, KEY_LEFT_SHIFT] {
            for down in [true, false] {
                let data = build(
                    &mut input,
                    InputAction::Key { code, down },
                    InputSnapshot::default(),
                );
                assert_eq!(fields(&data), (0, 0, 0, 7, pid), "{:?}", data.kind);
            }
        }
    }

    #[test]
    fn mouse_delivery_uses_the_server_snapshot_in_any_client() {
        let press = InputSnapshot {
            timestamp: HostTime::from_nanos(45),
            buttons: MouseButtons::LEFT,
            event_number: 9,
            click_count: 2,
        };
        let pressed = |snapshot| event(InputAction::Motion, Modifiers::empty(), snapshot);
        let change = Some((LEFT_BUTTON, true));
        let click = Input::mouse(pressed(press), change);
        assert_eq!(
            (
                u32::from(click.kind),
                click.integer(0u32),
                click.integer(1u32)
            ),
            (1, 9, 2)
        );
        assert_eq!(click.timestamp, HostTime::from_nanos(45));
        let drag = Input::mouse(pressed(press), None);
        assert_eq!(
            (u32::from(drag.kind), drag.integer(0u32), drag.double(2u32)),
            (6, 9, 1.0)
        );
        let movement = Input::mouse(pressed(InputSnapshot::default()), None);
        assert_eq!((u32::from(movement.kind), movement.double(2u32)), (5, 0.0));
    }
}
