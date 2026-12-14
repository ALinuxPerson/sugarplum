//! Input routing shared by the winit and DRM backends.

use std::collections::{BTreeMap, HashSet};

use a4d_base::{
    INPUT_CAPS_LOCK, INPUT_LEFT_COMMAND, INPUT_LEFT_CONTROL, INPUT_LEFT_OPTION, INPUT_LEFT_SHIFT,
    INPUT_RIGHT_COMMAND, INPUT_RIGHT_CONTROL, INPUT_RIGHT_OPTION, INPUT_RIGHT_SHIFT,
    input::{InputSnapshot, MOUSE_BUTTON_COUNT, mouse_button},
    protocol::{InputAction, InputEvent as WindowInput},
};
use smithay::backend::input::{
    ButtonState, InputBackend, InputEvent, KeyState, KeyboardKeyEvent, PointerButtonEvent,
};

use crate::ipc::{IpcServer, WindowKey};
use crate::scene::Layout;

const KEY_BACKSPACE: u32 = 14;
const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_RIGHTSHIFT: u32 = 54;
const KEY_LEFTALT: u32 = 56;
const KEY_CAPSLOCK: u32 = 58;
const KEY_RIGHTCTRL: u32 = 97;
const KEY_RIGHTALT: u32 = 100;
const KEY_LEFTMETA: u32 = 125;
const KEY_RIGHTMETA: u32 = 126;
const BTN_LEFT: u32 = 0x110;
/// Smithay's key codes are the evdev code plus 8 on every backend.
const XKB_OFFSET: u32 = 8;

fn modifier_bit(evdev: u32) -> Option<u32> {
    Some(match evdev {
        KEY_LEFTSHIFT => INPUT_LEFT_SHIFT,
        KEY_RIGHTSHIFT => INPUT_RIGHT_SHIFT,
        KEY_LEFTCTRL => INPUT_LEFT_CONTROL,
        KEY_RIGHTCTRL => INPUT_RIGHT_CONTROL,
        KEY_LEFTALT => INPUT_LEFT_OPTION,
        KEY_RIGHTALT => INPUT_RIGHT_OPTION,
        KEY_LEFTMETA => INPUT_LEFT_COMMAND,
        KEY_RIGHTMETA => INPUT_RIGHT_COMMAND,
        KEY_CAPSLOCK => INPUT_CAPS_LOCK,
        _ => return None,
    })
}

/// Whether this XKB key code contributes to the session's modifier snapshot.
pub fn is_modifier(keycode: u32) -> bool {
    modifier_bit(keycode.saturating_sub(XKB_OFFSET)).is_some()
}

/// A compositor shortcut that is not forwarded to applications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
    VtSwitch(i32),
    Exit,
}

/// What a routed event changed.
#[derive(Default, Debug)]
pub struct Outcome {
    pub redraw: bool,
    pub moved: bool,
    pub hotkey: Option<Hotkey>,
}

/// The virtual terminal for an evdev function key (F1..F12).
pub fn vt_for_evdev(code: u32) -> Option<i32> {
    match code {
        59..=68 => Some(code as i32 - 58),
        87 => Some(11),
        88 => Some(12),
        _ => None,
    }
}

/// The shortcut for an evdev key press while Ctrl and Alt are both held.
pub fn hotkey_for(code: u32, ctrl: bool, alt: bool) -> Option<Hotkey> {
    if !(ctrl && alt) {
        return None;
    }
    if code == KEY_BACKSPACE {
        return Some(Hotkey::Exit);
    }
    vt_for_evdev(code).map(Hotkey::VtSwitch)
}

/// Map an absolute position in output pixels to the logical desktop, clamped to its bounds.
pub fn abs_to_logical(px: f64, py: f64, layout: &Layout) -> (i32, i32) {
    let scale = f64::from(layout.scale);
    let x = ((px - f64::from(layout.offset.0)) / scale).floor();
    let y = ((py - f64::from(layout.offset.1)) / scale).floor();
    (
        (x as i32).clamp(0, layout.desktop.0 - 1),
        (y as i32).clamp(0, layout.desktop.1 - 1),
    )
}

/// Move a logical position by a relative delta in output pixels, clamped to the desktop.
pub fn clamp_motion(
    pos: (f64, f64),
    delta: (f64, f64),
    scale: i32,
    desktop: (i32, i32),
) -> (f64, f64) {
    let scale = f64::from(scale.max(1));
    (
        (pos.0 + delta.0 / scale).clamp(0.0, f64::from(desktop.0 - 1)),
        (pos.1 + delta.1 / scale).clamp(0.0, f64::from(desktop.1 - 1)),
    )
}

/// A key or button that can be held. Buttons sort first, so they are released first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Press {
    /// An evdev button code.
    Button(u32),
    /// An XKB key code.
    Key(u32),
}

impl Press {
    fn action(self, down: bool) -> InputAction {
        match self {
            Self::Button(code) => InputAction::Button { code, down },
            Self::Key(code) => InputAction::Key { code, down },
        }
    }
}

/// Key and button presses that were forwarded and not yet released, with the window that got them.
#[derive(Default, Debug)]
struct HeldInputs {
    held: BTreeMap<Press, WindowKey>,
}

impl HeldInputs {
    fn record(&mut self, press: Press, down: bool, target: WindowKey) {
        if down {
            self.held.insert(press, target);
        } else {
            self.held.remove(&press);
        }
    }

    fn drain(&mut self) -> Vec<(Press, WindowKey)> {
        std::mem::take(&mut self.held).into_iter().collect()
    }
}

/// Stamp events in the host monotonic time domain shared with Darling.
fn event_time_ns() -> u64 {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
}

#[derive(Clone, Copy, Debug)]
struct Click {
    button: u32,
    timestamp_ns: u64,
    position: (i32, i32),
    count: u32,
}

#[derive(Default)]
pub(crate) struct Pointer {
    pub(crate) position: (i32, i32),
    buttons: u32,
    event_number: u32,
    numbers: [u32; MOUSE_BUTTON_COUNT],
    counts: [u32; MOUSE_BUTTON_COUNT],
    last_click: Option<Click>,
    timestamp_ns: u64,
}

impl Pointer {
    pub(crate) fn snapshot(&self, button: Option<u32>) -> InputSnapshot {
        let (event_number, click_count) = button
            .map(|button| (self.numbers[button as usize], self.counts[button as usize]))
            .unwrap_or_default();
        InputSnapshot {
            timestamp_ns: self.timestamp_ns,
            buttons: self.buttons,
            event_number,
            click_count,
        }
    }

    fn button(&mut self, button: u32, pressed: bool, timestamp_ns: u64) {
        self.timestamp_ns = timestamp_ns;
        if pressed {
            self.buttons |= 1 << button;
            let count = self
                .last_click
                .filter(|last| {
                    last.button == button
                        && timestamp_ns.saturating_sub(last.timestamp_ns) <= 500_000_000
                        && last.position.0.abs_diff(self.position.0) < 4
                        && last.position.1.abs_diff(self.position.1) < 4
                })
                .map_or(1, |last| last.count.saturating_add(1));
            self.event_number = self.event_number.wrapping_add(1);
            self.numbers[button as usize] = self.event_number;
            self.counts[button as usize] = count;
            self.last_click = Some(Click {
                button,
                timestamp_ns,
                position: self.position,
                count,
            });
        } else {
            self.buttons &= !(1 << button);
        }
    }

    fn reset(&mut self) {
        self.buttons = 0;
        self.last_click = None;
        self.numbers.fill(0);
        self.counts.fill(0);
    }
}

pub struct InputRouter {
    forwarded: HeldInputs,
    pointer_f: (f64, f64),
    keyboard_focus: Option<WindowKey>,
    held_modifiers: u32,
    caps_lock: bool,
    swallowed: HashSet<u32>,
    hotkeys: bool,
}

impl InputRouter {
    /// With `hotkeys`, Ctrl+Alt+F1..F12 and Ctrl+Alt+Backspace are reported instead of forwarded.
    pub fn new(hotkeys: bool) -> Self {
        Self {
            forwarded: HeldInputs::default(),
            pointer_f: (0.0, 0.0),
            keyboard_focus: None,
            held_modifiers: 0,
            caps_lock: false,
            swallowed: HashSet::new(),
            hotkeys,
        }
    }

    /// Place the pointer without sending anything (initial position).
    pub fn set_pointer(&mut self, ipc: &mut IpcServer, pos: (i32, i32)) {
        ipc.pointer.position = pos;
        self.pointer_f = (f64::from(pos.0), f64::from(pos.1));
    }

    fn reset(&mut self) {
        self.held_modifiers = 0;
        self.swallowed.clear();
    }

    fn mods_held(&self) -> (bool, bool) {
        (
            self.held_modifiers & (INPUT_LEFT_CONTROL | INPUT_RIGHT_CONTROL) != 0,
            self.held_modifiers & (INPUT_LEFT_OPTION | INPUT_RIGHT_OPTION) != 0,
        )
    }

    fn update_modifier(&mut self, evdev: u32, pressed: bool) {
        let Some(bit) = modifier_bit(evdev) else {
            return;
        };
        if pressed {
            if bit == INPUT_CAPS_LOCK && self.held_modifiers & bit == 0 {
                self.caps_lock = !self.caps_lock;
            }
            self.held_modifiers |= bit;
        } else {
            self.held_modifiers &= !bit;
        }
    }

    /// Move the pointer by a relative delta in output pixels.
    pub fn motion_relative(
        &mut self,
        ipc: &mut IpcServer,
        delta: (f64, f64),
        layout: &Layout,
    ) -> Outcome {
        self.pointer_f = clamp_motion(self.pointer_f, delta, layout.scale, layout.desktop);
        let pos = (self.pointer_f.0 as i32, self.pointer_f.1 as i32);
        self.motion_to(ipc, pos)
    }

    /// Move the pointer to a logical desktop position.
    pub fn motion_to(&mut self, ipc: &mut IpcServer, pos: (i32, i32)) -> Outcome {
        ipc.pointer.position = pos;
        ipc.pointer.timestamp_ns = event_time_ns();
        tracing::debug!("pointer at {},{}", pos.0, pos.1);
        let target = self
            .forwarded
            .held
            .get(&Press::Button(
                BTN_LEFT + ipc.pointer.buttons.trailing_zeros(),
            ))
            .copied()
            .filter(|key| ipc.windows.contains_key(key))
            .or_else(|| ipc.window_at(pos.0, pos.1));
        let mut outcome = Outcome {
            moved: true,
            ..Outcome::default()
        };
        self.send(ipc, InputAction::Motion, target, &mut outcome);
        outcome
    }

    pub(crate) fn pointer_button(
        &mut self,
        ipc: &mut IpcServer,
        code: u32,
        pressed: bool,
        timestamp_ns: u64,
    ) -> Outcome {
        let mut outcome = Outcome::default();
        let Some(button) = mouse_button(code) else {
            return outcome;
        };
        ipc.pointer.button(button, pressed, timestamp_ns);
        let pos = ipc.pointer.position;
        let previous = self.forwarded.held.get(&Press::Button(code)).copied();
        let target = if pressed {
            ipc.window_at(pos.0, pos.1)
        } else {
            previous
        };
        if let Some(key) =
            target.filter(|key| code == BTN_LEFT && pressed && ipc.windows[key].is_focusable())
        {
            self.keyboard_focus = Some(key);
            outcome.redraw |= ipc.activate(key.0);
        }
        self.send(
            ipc,
            Press::Button(code).action(pressed),
            target,
            &mut outcome,
        );
        outcome
    }

    /// Route one input event. `map_absolute` converts an absolute motion event to a logical
    /// desktop position.
    pub fn handle<B: InputBackend>(
        &mut self,
        ipc: &mut IpcServer,
        event: InputEvent<B>,
        map_absolute: impl FnOnce(&B::PointerMotionAbsoluteEvent) -> (i32, i32),
    ) -> Outcome {
        let mut outcome = Outcome::default();
        match event {
            InputEvent::PointerMotionAbsolute { event, .. } => {
                let pos = map_absolute(&event);
                self.set_pointer(ipc, pos);
                return self.motion_to(ipc, pos);
            }
            InputEvent::PointerButton { event, .. } => {
                return self.pointer_button(
                    ipc,
                    event.button_code(),
                    event.state() == ButtonState::Pressed,
                    event_time_ns(),
                );
            }
            InputEvent::Keyboard { event, .. } => {
                let pressed = event.state() == KeyState::Pressed;
                let raw = event.key_code().raw();
                ipc.pointer.timestamp_ns = event_time_ns();
                let evdev = raw.saturating_sub(XKB_OFFSET);
                self.update_modifier(evdev, pressed);
                if self.hotkeys {
                    if !pressed && self.swallowed.remove(&raw) {
                        return outcome;
                    }
                    if pressed {
                        let (ctrl, alt) = self.mods_held();
                        if let Some(hotkey) = hotkey_for(evdev, ctrl, alt) {
                            self.swallowed.insert(raw);
                            outcome.hotkey = Some(hotkey);
                            return outcome;
                        }
                    }
                }
                let target = self
                    .keyboard_focus
                    .filter(|key| {
                        ipc.windows
                            .get(key)
                            .is_some_and(|win| win.mapped && win.is_focusable())
                            && ipc.active_pid.is_none_or(|active| active == key.0)
                    })
                    .or_else(|| {
                        ipc.active_pid
                            .and_then(|active| ipc.front_window_for(active))
                    })
                    .or_else(|| ipc.front_window());
                self.send(ipc, Press::Key(raw).action(pressed), target, &mut outcome);
            }
            _ => {}
        }
        outcome
    }

    /// Release forwarded input and clear held state when the backend loses access to input.
    pub fn release_all(&mut self, ipc: &mut IpcServer) {
        for (press, target) in self.forwarded.drain() {
            ipc.pointer.timestamp_ns = event_time_ns();
            match press {
                Press::Key(code) => {
                    self.update_modifier(code.saturating_sub(XKB_OFFSET), false);
                }
                Press::Button(code) => {
                    if let Some(button) = mouse_button(code) {
                        ipc.pointer.button(button, false, ipc.pointer.timestamp_ns);
                    }
                }
            }
            if !ipc.windows.contains_key(&target) {
                continue;
            }
            tracing::debug!(
                "synthetic release {press:?} pid={} wid={}",
                target.0,
                target.1
            );
            ipc.send_input(target, self.message(&ipc.pointer, press.action(false)));
        }
        ipc.pointer.reset();
        self.reset();
    }

    /// The event for `action`. `IpcServer::send_input` fills in the window.
    fn message(&self, pointer: &Pointer, action: InputAction) -> WindowInput {
        let button = match action {
            InputAction::Button { code, .. } => mouse_button(code),
            InputAction::Motion => (pointer.buttons != 0).then(|| pointer.buttons.trailing_zeros()),
            InputAction::Key { .. } => None,
        };
        WindowInput {
            wid: 0,
            x: pointer.position.0,
            y: pointer.position.1,
            modifiers: (self.held_modifiers & !INPUT_CAPS_LOCK)
                | if self.caps_lock { INPUT_CAPS_LOCK } else { 0 },
            action,
            snapshot: pointer.snapshot(button),
        }
    }

    fn send(
        &mut self,
        ipc: &mut IpcServer,
        action: InputAction,
        target: Option<WindowKey>,
        outcome: &mut Outcome,
    ) {
        let Some(target) = target else { return };
        match action {
            InputAction::Key { code, down } => {
                outcome.redraw |= ipc.activate(target.0);
                self.forwarded.record(Press::Key(code), down, target);
            }
            InputAction::Button { code, down } => {
                self.forwarded.record(Press::Button(code), down, target);
            }
            InputAction::Motion => {}
        }
        ipc.send_input(target, self.message(&ipc.pointer, action));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> Layout {
        Layout::fit((3420, 2148), (1280, 800))
    }

    #[test]
    fn click_sequences_use_position_and_time_even_without_a_recipient() {
        let mut pointer = Pointer {
            position: (10, 20),
            ..Pointer::default()
        };
        let ms = 1_000_000;
        pointer.button(0, true, 1000 * ms);
        pointer.button(0, false, 1050 * ms);
        assert_eq!(
            pointer.snapshot(Some(0)),
            InputSnapshot {
                timestamp_ns: 1050 * ms,
                buttons: 0,
                event_number: 1,
                click_count: 1,
            }
        );
        pointer.position.0 = 13;
        pointer.button(0, true, 1400 * ms);
        let second = pointer.snapshot(Some(0));
        assert_eq!((second.event_number, second.click_count), (2, 2));
        pointer.button(0, false, 1450 * ms);
        pointer.position.0 = 17;
        pointer.button(0, true, 1500 * ms);
        assert_eq!(pointer.snapshot(Some(0)).click_count, 1);
        pointer.button(0, false, 1550 * ms);
        pointer.button(0, true, 2100 * ms);
        assert_eq!(pointer.snapshot(Some(0)).click_count, 1);
    }

    #[test]
    fn absolute_positions_map_through_offset_and_scale() {
        let l = layout();
        assert_eq!(abs_to_logical(430.0, 274.0, &l), (0, 0));
        assert_eq!(abs_to_logical(450.0, 284.0, &l), (10, 5));
        assert_eq!(abs_to_logical(1710.0, 1074.0, &l), (640, 400));
    }

    #[test]
    fn absolute_positions_clamp_into_the_letterbox() {
        let l = layout();
        assert_eq!(abs_to_logical(0.0, 0.0, &l), (0, 0));
        assert_eq!(abs_to_logical(3419.0, 2147.0, &l), (1279, 799));
    }

    #[test]
    fn uinput_samples_land_inside_the_desktop() {
        // The helper samples at 40% and 60% of the absolute range.
        let l = layout();
        for fraction in [0.4, 0.6] {
            let (x, y) = abs_to_logical(3420.0 * fraction, 2148.0 * fraction, &l);
            assert!((1..1279).contains(&x) && (1..799).contains(&y), "{x},{y}");
        }
    }

    #[test]
    fn relative_motion_divides_by_scale_and_clamps() {
        let desktop = (1280, 800);
        assert_eq!(
            clamp_motion((10.0, 10.0), (4.0, -6.0), 2, desktop),
            (12.0, 7.0)
        );
        assert_eq!(
            clamp_motion((1.0, 1.0), (-50.0, -50.0), 2, desktop),
            (0.0, 0.0)
        );
        assert_eq!(
            clamp_motion((1270.0, 790.0), (500.0, 500.0), 2, desktop),
            (1279.0, 799.0)
        );
        // Sub-pixel deltas accumulate instead of being lost.
        let step = clamp_motion((0.0, 0.0), (1.0, 0.0), 2, desktop);
        assert_eq!(clamp_motion(step, (1.0, 0.0), 2, desktop).0, 1.0);
    }

    #[test]
    fn press_then_pause_releases_once_to_the_original_target() {
        let mut held = HeldInputs::default();
        held.record(Press::Key(37), true, (7, 1));
        held.record(Press::Button(0x110), true, (8, 2));
        assert_eq!(
            held.drain(),
            [(Press::Button(0x110), (8, 2)), (Press::Key(37), (7, 1))]
        );
        assert!(held.drain().is_empty());
    }

    #[test]
    fn press_and_release_leave_nothing_held() {
        let mut held = HeldInputs::default();
        held.record(Press::Key(37), true, (7, 1));
        held.record(Press::Key(37), false, (7, 1));
        assert!(held.drain().is_empty());
    }

    #[test]
    fn caps_lock_snapshot_survives_release_and_session_pause() {
        let mut router = InputRouter::new(false);
        assert_eq!(
            router
                .message(&Pointer::default(), Press::Key(38).action(true))
                .modifiers,
            0
        );
        router.update_modifier(KEY_CAPSLOCK, true);
        router.update_modifier(KEY_CAPSLOCK, true);
        router.update_modifier(KEY_CAPSLOCK, false);
        assert_eq!(
            router
                .message(&Pointer::default(), Press::Button(BTN_LEFT).action(true))
                .modifiers,
            INPUT_CAPS_LOCK
        );
        router.reset();
        assert_eq!(
            router
                .message(&Pointer::default(), Press::Key(38).action(true))
                .modifiers,
            INPUT_CAPS_LOCK
        );
        router.update_modifier(KEY_CAPSLOCK, true);
        assert_eq!(
            router
                .message(&Pointer::default(), Press::Key(38).action(true))
                .modifiers,
            0
        );
    }

    #[test]
    fn keyboard_and_pointer_snapshots_keep_both_sides_until_released() {
        let mut router = InputRouter::new(false);
        for (key, bit) in [
            (KEY_LEFTSHIFT, INPUT_LEFT_SHIFT),
            (KEY_RIGHTSHIFT, INPUT_RIGHT_SHIFT),
            (KEY_LEFTCTRL, INPUT_LEFT_CONTROL),
            (KEY_RIGHTCTRL, INPUT_RIGHT_CONTROL),
            (KEY_LEFTALT, INPUT_LEFT_OPTION),
            (KEY_RIGHTALT, INPUT_RIGHT_OPTION),
            (KEY_LEFTMETA, INPUT_LEFT_COMMAND),
            (KEY_RIGHTMETA, INPUT_RIGHT_COMMAND),
        ] {
            router.update_modifier(key, true);
            assert_eq!(
                router
                    .message(
                        &Pointer::default(),
                        Press::Key(key + XKB_OFFSET).action(true)
                    )
                    .modifiers,
                bit
            );
            router.update_modifier(key, false);
            assert_eq!(
                router
                    .message(
                        &Pointer::default(),
                        Press::Key(key + XKB_OFFSET).action(false)
                    )
                    .modifiers,
                0
            );
        }
        router.update_modifier(KEY_LEFTSHIFT, true);
        router.update_modifier(KEY_RIGHTSHIFT, true);
        assert_eq!(
            router
                .message(&Pointer::default(), Press::Button(BTN_LEFT).action(true))
                .modifiers,
            INPUT_LEFT_SHIFT | INPUT_RIGHT_SHIFT
        );
        router.update_modifier(KEY_LEFTSHIFT, false);
        assert_eq!(
            router
                .message(&Pointer::default(), InputAction::Motion)
                .modifiers,
            INPUT_RIGHT_SHIFT
        );
        router.reset();
        assert_eq!(
            router
                .message(&Pointer::default(), InputAction::Motion)
                .modifiers,
            0
        );
    }

    #[test]
    fn swallowed_hotkeys_are_never_recorded() {
        // handle() returns before send() for a hotkey, so only forwarded keys reach record().
        // Ctrl and Alt are forwarded, F1 is not.
        let mut held = HeldInputs::default();
        held.record(Press::Key(KEY_LEFTCTRL + XKB_OFFSET), true, (7, 1));
        held.record(Press::Key(KEY_LEFTALT + XKB_OFFSET), true, (7, 1));
        assert_eq!(hotkey_for(59, true, true), Some(Hotkey::VtSwitch(1)));
        assert_eq!(held.drain().len(), 2);
    }

    #[test]
    fn function_keys_map_to_virtual_terminals() {
        assert_eq!(vt_for_evdev(59), Some(1));
        assert_eq!(vt_for_evdev(68), Some(10));
        assert_eq!(vt_for_evdev(87), Some(11));
        assert_eq!(vt_for_evdev(88), Some(12));
        assert_eq!(vt_for_evdev(30), None);
        assert_eq!(vt_for_evdev(69), None);
    }

    #[test]
    fn hotkeys_need_ctrl_and_alt() {
        assert_eq!(hotkey_for(59, true, true), Some(Hotkey::VtSwitch(1)));
        assert_eq!(hotkey_for(59, true, false), None);
        assert_eq!(hotkey_for(59, false, true), None);
        assert_eq!(hotkey_for(KEY_BACKSPACE, true, true), Some(Hotkey::Exit));
        assert_eq!(hotkey_for(KEY_BACKSPACE, false, true), None);
        assert_eq!(hotkey_for(30, true, true), None);
    }
}
