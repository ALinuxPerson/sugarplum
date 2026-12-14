//! Input routing shared by the winit and DRM backends.

use std::collections::{BTreeMap, HashSet};

use smithay::backend::input::{
    ButtonState, InputBackend, InputEvent, KeyState, KeyboardKeyEvent, PointerButtonEvent,
};
use sugarplum_models::{
    DesktopPoint, EvdevCode, InputSnapshot, Modifiers, MouseButton, WindowId, XkbKeycode,
};
use sugarplum_protocol::{InputAction, InputEvent as WindowInput};

use crate::ipc::{IpcServer, WindowKey};
use crate::scene::Layout;

const KEY_BACKSPACE: EvdevCode = EvdevCode(14);
const KEY_LEFTCTRL: EvdevCode = EvdevCode(29);
const KEY_LEFTSHIFT: EvdevCode = EvdevCode(42);
const KEY_RIGHTSHIFT: EvdevCode = EvdevCode(54);
const KEY_LEFTALT: EvdevCode = EvdevCode(56);
const KEY_CAPSLOCK: EvdevCode = EvdevCode(58);
const KEY_RIGHTCTRL: EvdevCode = EvdevCode(97);
const KEY_RIGHTALT: EvdevCode = EvdevCode(100);
const KEY_LEFTMETA: EvdevCode = EvdevCode(125);
const KEY_RIGHTMETA: EvdevCode = EvdevCode(126);

fn modifier_bit(evdev: EvdevCode) -> Option<Modifiers> {
    Some(match evdev {
        KEY_LEFTSHIFT => Modifiers::LEFT_SHIFT,
        KEY_RIGHTSHIFT => Modifiers::RIGHT_SHIFT,
        KEY_LEFTCTRL => Modifiers::LEFT_CONTROL,
        KEY_RIGHTCTRL => Modifiers::RIGHT_CONTROL,
        KEY_LEFTALT => Modifiers::LEFT_OPTION,
        KEY_RIGHTALT => Modifiers::RIGHT_OPTION,
        KEY_LEFTMETA => Modifiers::LEFT_COMMAND,
        KEY_RIGHTMETA => Modifiers::RIGHT_COMMAND,
        KEY_CAPSLOCK => Modifiers::CAPS_LOCK,
        _ => return None,
    })
}

/// Whether this key contributes to the session's modifier snapshot.
pub fn is_modifier(keycode: XkbKeycode) -> bool {
    keycode.evdev().and_then(modifier_bit).is_some()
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
pub fn vt_for_evdev(code: EvdevCode) -> Option<i32> {
    match code.0 {
        59..=68 => Some(code.0 as i32 - 58),
        87 => Some(11),
        88 => Some(12),
        _ => None,
    }
}

/// The shortcut for an evdev key press while Ctrl and Alt are both held.
pub fn hotkey_for(code: EvdevCode, ctrl: bool, alt: bool) -> Option<Hotkey> {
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
    Button(MouseButton),
    /// An XKB key code.
    Key(XkbKeycode),
}

impl Press {
    fn action(self, down: bool) -> InputAction {
        match self {
            Self::Button(button) => InputAction::Button { button, down },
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
    button: MouseButton,
    timestamp_ns: u64,
    position: DesktopPoint,
    count: u32,
}

#[derive(Default)]
pub(crate) struct Pointer {
    pub(crate) position: DesktopPoint,
    buttons: u32,
    event_number: u32,
    numbers: [u32; MouseButton::COUNT],
    counts: [u32; MouseButton::COUNT],
    last_click: Option<Click>,
    timestamp_ns: u64,
}

impl Pointer {
    pub(crate) fn snapshot(&self, button: Option<MouseButton>) -> InputSnapshot {
        let (event_number, click_count) = button
            .map(|button| (self.numbers[button.index()], self.counts[button.index()]))
            .unwrap_or_default();
        InputSnapshot {
            timestamp_ns: self.timestamp_ns,
            buttons: self.buttons,
            event_number,
            click_count,
        }
    }

    fn button(&mut self, button: MouseButton, pressed: bool, timestamp_ns: u64) {
        self.timestamp_ns = timestamp_ns;
        if pressed {
            self.buttons |= button.mask();
            let count = self
                .last_click
                .filter(|last| {
                    last.button == button
                        && timestamp_ns.saturating_sub(last.timestamp_ns) <= 500_000_000
                        && last.position.x.abs_diff(self.position.x) < 4
                        && last.position.y.abs_diff(self.position.y) < 4
                })
                .map_or(1, |last| last.count.saturating_add(1));
            self.event_number = self.event_number.wrapping_add(1);
            self.numbers[button.index()] = self.event_number;
            self.counts[button.index()] = count;
            self.last_click = Some(Click {
                button,
                timestamp_ns,
                position: self.position,
                count,
            });
        } else {
            self.buttons &= !button.mask();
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
    held_modifiers: Modifiers,
    caps_lock: bool,
    swallowed: HashSet<XkbKeycode>,
    hotkeys: bool,
}

impl InputRouter {
    /// With `hotkeys`, Ctrl+Alt+F1..F12 and Ctrl+Alt+Backspace are reported instead of forwarded.
    pub fn new(hotkeys: bool) -> Self {
        Self {
            forwarded: HeldInputs::default(),
            pointer_f: (0.0, 0.0),
            keyboard_focus: None,
            held_modifiers: Modifiers::empty(),
            caps_lock: false,
            swallowed: HashSet::new(),
            hotkeys,
        }
    }

    /// Place the pointer without sending anything (initial position).
    pub fn set_pointer(&mut self, ipc: &mut IpcServer, pos: (i32, i32)) {
        ipc.pointer.position = pos.into();
        self.pointer_f = (f64::from(pos.0), f64::from(pos.1));
    }

    fn reset(&mut self) {
        self.held_modifiers = Modifiers::empty();
        self.swallowed.clear();
    }

    fn mods_held(&self) -> (bool, bool) {
        (
            self.held_modifiers
                .intersects(Modifiers::LEFT_CONTROL | Modifiers::RIGHT_CONTROL),
            self.held_modifiers
                .intersects(Modifiers::LEFT_OPTION | Modifiers::RIGHT_OPTION),
        )
    }

    fn update_modifier(&mut self, evdev: EvdevCode, pressed: bool) {
        let Some(bit) = modifier_bit(evdev) else {
            return;
        };
        if pressed {
            if bit == Modifiers::CAPS_LOCK && !self.held_modifiers.contains(bit) {
                self.caps_lock = !self.caps_lock;
            }
            self.held_modifiers.insert(bit);
        } else {
            self.held_modifiers.remove(bit);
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
        ipc.pointer.position = pos.into();
        ipc.pointer.timestamp_ns = event_time_ns();
        tracing::debug!("pointer at {},{}", pos.0, pos.1);
        let target = ipc
            .pointer
            .snapshot(None)
            .first_pressed()
            .and_then(|button| self.forwarded.held.get(&Press::Button(button)))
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
        code: EvdevCode,
        pressed: bool,
        timestamp_ns: u64,
    ) -> Outcome {
        let mut outcome = Outcome::default();
        let Some(button) = MouseButton::from_evdev(code) else {
            return outcome;
        };
        ipc.pointer.button(button, pressed, timestamp_ns);
        let pos = ipc.pointer.position;
        let previous = self.forwarded.held.get(&Press::Button(button)).copied();
        let target = if pressed {
            ipc.window_at(pos.x, pos.y)
        } else {
            previous
        };
        if let Some(key) = target
            .filter(|key| button == MouseButton::Left && pressed && ipc.windows[key].is_focusable())
        {
            self.keyboard_focus = Some(key);
            outcome.redraw |= ipc.activate(key.0);
        }
        self.send(
            ipc,
            Press::Button(button).action(pressed),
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
                    EvdevCode(event.button_code()),
                    event.state() == ButtonState::Pressed,
                    event_time_ns(),
                );
            }
            InputEvent::Keyboard { event, .. } => {
                let pressed = event.state() == KeyState::Pressed;
                let raw = XkbKeycode(event.key_code().raw());
                ipc.pointer.timestamp_ns = event_time_ns();
                let evdev = raw.evdev();
                if let Some(evdev) = evdev {
                    self.update_modifier(evdev, pressed);
                }
                if self.hotkeys {
                    if !pressed && self.swallowed.remove(&raw) {
                        return outcome;
                    }
                    if pressed {
                        let (ctrl, alt) = self.mods_held();
                        if let Some(hotkey) = evdev.and_then(|code| hotkey_for(code, ctrl, alt)) {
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
                    if let Some(code) = code.evdev() {
                        self.update_modifier(code, false);
                    }
                }
                Press::Button(button) => {
                    ipc.pointer.button(button, false, ipc.pointer.timestamp_ns);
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
            InputAction::Button { button, .. } => Some(button),
            InputAction::Motion => pointer.snapshot(None).first_pressed(),
            InputAction::Key { .. } => None,
        };
        let mut modifiers = self.held_modifiers;
        modifiers.set(Modifiers::CAPS_LOCK, self.caps_lock);
        WindowInput {
            wid: WindowId::NONE,
            position: pointer.position,
            modifiers,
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
            InputAction::Button { button, down } => {
                self.forwarded.record(Press::Button(button), down, target);
            }
            InputAction::Motion => {}
        }
        ipc.send_input(target, self.message(&ipc.pointer, action));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::Pid;

    const LEFT: MouseButton = MouseButton::Left;

    fn key(pid: u32, wid: u32) -> WindowKey {
        (Pid(pid), WindowId(wid))
    }

    fn layout() -> Layout {
        Layout::fit((3420, 2148), (1280, 800))
    }

    #[test]
    fn click_sequences_use_position_and_time_even_without_a_recipient() {
        let mut pointer = Pointer {
            position: DesktopPoint::new(10, 20),
            ..Pointer::default()
        };
        let ms = 1_000_000;
        pointer.button(LEFT, true, 1000 * ms);
        pointer.button(LEFT, false, 1050 * ms);
        assert_eq!(
            pointer.snapshot(Some(LEFT)),
            InputSnapshot {
                timestamp_ns: 1050 * ms,
                buttons: 0,
                event_number: 1,
                click_count: 1,
            }
        );
        pointer.position.x = 13;
        pointer.button(LEFT, true, 1400 * ms);
        let second = pointer.snapshot(Some(LEFT));
        assert_eq!((second.event_number, second.click_count), (2, 2));
        pointer.button(LEFT, false, 1450 * ms);
        pointer.position.x = 17;
        pointer.button(LEFT, true, 1500 * ms);
        assert_eq!(pointer.snapshot(Some(LEFT)).click_count, 1);
        pointer.button(LEFT, false, 1550 * ms);
        pointer.button(LEFT, true, 2100 * ms);
        assert_eq!(pointer.snapshot(Some(LEFT)).click_count, 1);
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
        held.record(Press::Key(XkbKeycode(37)), true, key(7, 1));
        held.record(Press::Button(LEFT), true, key(8, 2));
        assert_eq!(
            held.drain(),
            [
                (Press::Button(LEFT), key(8, 2)),
                (Press::Key(XkbKeycode(37)), key(7, 1))
            ]
        );
        assert!(held.drain().is_empty());
    }

    #[test]
    fn press_and_release_leave_nothing_held() {
        let mut held = HeldInputs::default();
        held.record(Press::Key(XkbKeycode(37)), true, key(7, 1));
        held.record(Press::Key(XkbKeycode(37)), false, key(7, 1));
        assert!(held.drain().is_empty());
    }

    #[test]
    fn caps_lock_snapshot_survives_release_and_session_pause() {
        let mut router = InputRouter::new(false);
        assert_eq!(
            router
                .message(&Pointer::default(), Press::Key(XkbKeycode(38)).action(true))
                .modifiers,
            Modifiers::empty()
        );
        router.update_modifier(KEY_CAPSLOCK, true);
        router.update_modifier(KEY_CAPSLOCK, true);
        router.update_modifier(KEY_CAPSLOCK, false);
        assert_eq!(
            router
                .message(&Pointer::default(), Press::Button(LEFT).action(true))
                .modifiers,
            Modifiers::CAPS_LOCK
        );
        router.reset();
        assert_eq!(
            router
                .message(&Pointer::default(), Press::Key(XkbKeycode(38)).action(true))
                .modifiers,
            Modifiers::CAPS_LOCK
        );
        router.update_modifier(KEY_CAPSLOCK, true);
        assert_eq!(
            router
                .message(&Pointer::default(), Press::Key(XkbKeycode(38)).action(true))
                .modifiers,
            Modifiers::empty()
        );
    }

    #[test]
    fn keyboard_and_pointer_snapshots_keep_both_sides_until_released() {
        let mut router = InputRouter::new(false);
        for (key, bit) in [
            (KEY_LEFTSHIFT, Modifiers::LEFT_SHIFT),
            (KEY_RIGHTSHIFT, Modifiers::RIGHT_SHIFT),
            (KEY_LEFTCTRL, Modifiers::LEFT_CONTROL),
            (KEY_RIGHTCTRL, Modifiers::RIGHT_CONTROL),
            (KEY_LEFTALT, Modifiers::LEFT_OPTION),
            (KEY_RIGHTALT, Modifiers::RIGHT_OPTION),
            (KEY_LEFTMETA, Modifiers::LEFT_COMMAND),
            (KEY_RIGHTMETA, Modifiers::RIGHT_COMMAND),
        ] {
            router.update_modifier(key, true);
            assert_eq!(
                router
                    .message(&Pointer::default(), Press::Key(key.into()).action(true))
                    .modifiers,
                bit
            );
            router.update_modifier(key, false);
            assert_eq!(
                router
                    .message(&Pointer::default(), Press::Key(key.into()).action(false))
                    .modifiers,
                Modifiers::empty()
            );
        }
        router.update_modifier(KEY_LEFTSHIFT, true);
        router.update_modifier(KEY_RIGHTSHIFT, true);
        assert_eq!(
            router
                .message(&Pointer::default(), Press::Button(LEFT).action(true))
                .modifiers,
            Modifiers::LEFT_SHIFT | Modifiers::RIGHT_SHIFT
        );
        router.update_modifier(KEY_LEFTSHIFT, false);
        assert_eq!(
            router
                .message(&Pointer::default(), InputAction::Motion)
                .modifiers,
            Modifiers::RIGHT_SHIFT
        );
        router.reset();
        assert_eq!(
            router
                .message(&Pointer::default(), InputAction::Motion)
                .modifiers,
            Modifiers::empty()
        );
    }

    #[test]
    fn swallowed_hotkeys_are_never_recorded() {
        // handle() returns before send() for a hotkey, so only forwarded keys reach record().
        // Ctrl and Alt are forwarded, F1 is not.
        let mut held = HeldInputs::default();
        held.record(Press::Key(KEY_LEFTCTRL.into()), true, key(7, 1));
        held.record(Press::Key(KEY_LEFTALT.into()), true, key(7, 1));
        assert_eq!(
            hotkey_for(EvdevCode(59), true, true),
            Some(Hotkey::VtSwitch(1))
        );
        assert_eq!(held.drain().len(), 2);
    }

    #[test]
    fn function_keys_map_to_virtual_terminals() {
        assert_eq!(vt_for_evdev(EvdevCode(59)), Some(1));
        assert_eq!(vt_for_evdev(EvdevCode(68)), Some(10));
        assert_eq!(vt_for_evdev(EvdevCode(87)), Some(11));
        assert_eq!(vt_for_evdev(EvdevCode(88)), Some(12));
        assert_eq!(vt_for_evdev(EvdevCode(30)), None);
        assert_eq!(vt_for_evdev(EvdevCode(69)), None);
    }

    #[test]
    fn hotkeys_need_ctrl_and_alt() {
        assert_eq!(
            hotkey_for(EvdevCode(59), true, true),
            Some(Hotkey::VtSwitch(1))
        );
        assert_eq!(hotkey_for(EvdevCode(59), true, false), None);
        assert_eq!(hotkey_for(EvdevCode(59), false, true), None);
        assert_eq!(hotkey_for(KEY_BACKSPACE, true, true), Some(Hotkey::Exit));
        assert_eq!(hotkey_for(KEY_BACKSPACE, false, true), None);
        assert_eq!(hotkey_for(EvdevCode(30), true, true), None);
    }
}
