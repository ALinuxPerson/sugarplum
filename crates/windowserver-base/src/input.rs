//! Routing keyboard and pointer input to windows.

use std::collections::{BTreeMap, HashSet};

use evdev::KeyCode;
use sugarplum_models::{
    ConnectionId, DesktopPoint, DesktopVector, EvdevCode, Modifiers, MouseButton, WindowId,
    XkbKeycode,
};
use sugarplum_protocol::{InputAction, InputEvent, ServerMessage};

use crate::{Backings, Delivery, Effects, WindowKey, WindowServer};

const KEY_BACKSPACE: EvdevCode = EvdevCode::from_key(KeyCode::KEY_BACKSPACE);
const KEY_LEFTCTRL: EvdevCode = EvdevCode::from_key(KeyCode::KEY_LEFTCTRL);
const KEY_LEFTSHIFT: EvdevCode = EvdevCode::from_key(KeyCode::KEY_LEFTSHIFT);
const KEY_RIGHTSHIFT: EvdevCode = EvdevCode::from_key(KeyCode::KEY_RIGHTSHIFT);
const KEY_LEFTALT: EvdevCode = EvdevCode::from_key(KeyCode::KEY_LEFTALT);
const KEY_CAPSLOCK: EvdevCode = EvdevCode::from_key(KeyCode::KEY_CAPSLOCK);
const KEY_RIGHTCTRL: EvdevCode = EvdevCode::from_key(KeyCode::KEY_RIGHTCTRL);
const KEY_RIGHTALT: EvdevCode = EvdevCode::from_key(KeyCode::KEY_RIGHTALT);
const KEY_LEFTMETA: EvdevCode = EvdevCode::from_key(KeyCode::KEY_LEFTMETA);
const KEY_RIGHTMETA: EvdevCode = EvdevCode::from_key(KeyCode::KEY_RIGHTMETA);
const KEY_F1: u32 = KeyCode::KEY_F1.code() as u32;
const KEY_F10: u32 = KeyCode::KEY_F10.code() as u32;
const KEY_F11: u32 = KeyCode::KEY_F11.code() as u32;
const KEY_F12: u32 = KeyCode::KEY_F12.code() as u32;

/// Something the user did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// The pointer is now here.
    Motion(DesktopPoint),
    /// The pointer moved this far, staying on the desktop.
    MotionBy(DesktopVector),
    /// A pointer button went down or up.
    Button {
        /// The button's evdev code. Other codes are ignored.
        code: EvdevCode,
        /// Down rather than up.
        down: bool,
    },
    /// A key went down or up.
    Key {
        /// The key.
        code: XkbKeycode,
        /// Down rather than up.
        down: bool,
    },
    /// Input is no longer delivered, so whatever is held counts as released.
    ReleaseAll,
}

/// A compositor shortcut that is not forwarded to applications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
    /// Switch to this virtual terminal.
    VtSwitch(i32),
    /// End the session.
    Exit,
}

const fn modifier_bit(evdev: EvdevCode) -> Option<Modifiers> {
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

/// Whether this key contributes to the session's modifier state.
pub fn is_modifier(keycode: XkbKeycode) -> bool {
    keycode.evdev().and_then(modifier_bit).is_some()
}

/// The shortcut for a key pressed while Ctrl and Alt are both held.
fn hotkey_for(code: EvdevCode, modifiers: Modifiers) -> Option<Hotkey> {
    if !modifiers.intersects(Modifiers::LEFT_CONTROL | Modifiers::RIGHT_CONTROL)
        || !modifiers.intersects(Modifiers::LEFT_OPTION | Modifiers::RIGHT_OPTION)
    {
        return None;
    }
    // F1 to F10 are consecutive evdev codes, F11 and F12 are not.
    match code {
        KEY_BACKSPACE => Some(Hotkey::Exit),
        EvdevCode(n @ KEY_F1..=KEY_F10) => Some(Hotkey::VtSwitch((n - KEY_F1 + 1) as i32)),
        EvdevCode(KEY_F11) => Some(Hotkey::VtSwitch(11)),
        EvdevCode(KEY_F12) => Some(Hotkey::VtSwitch(12)),
        _ => None,
    }
}

/// A key or button that can be held. Buttons sort first, so they are released first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Press {
    Button(MouseButton),
    Key(XkbKeycode),
}

impl Press {
    const fn action(self, down: bool) -> InputAction {
        match self {
            Self::Button(button) => InputAction::Button { button, down },
            Self::Key(code) => InputAction::Key { code, down },
        }
    }
}

/// Keyboard state, and the presses forwarded to apps.
pub(crate) struct Keyboard {
    /// Forwarded and not yet released, with the window that got each button. A key has no window: it
    /// is held by the app that got it, as `(pid, WindowId::NONE)`.
    held: BTreeMap<Press, WindowKey>,
    modifiers: Modifiers,
    caps_lock: bool,
    /// Keys kept from apps as hotkeys, whose release is kept too.
    swallowed: HashSet<XkbKeycode>,
    hotkeys: bool,
}

impl Keyboard {
    pub fn new(hotkeys: bool) -> Self {
        Self {
            held: BTreeMap::new(),
            modifiers: Modifiers::empty(),
            caps_lock: false,
            swallowed: HashSet::new(),
            hotkeys,
        }
    }

    fn record(&mut self, press: Press, down: bool, target: WindowKey) {
        if down {
            self.held.insert(press, target);
        } else {
            self.held.remove(&press);
        }
    }

    fn update_modifier(&mut self, evdev: EvdevCode, pressed: bool) {
        let Some(bit) = modifier_bit(evdev) else {
            return;
        };
        if pressed {
            if bit == Modifiers::CAPS_LOCK && !self.modifiers.contains(bit) {
                self.caps_lock = !self.caps_lock;
            }
            self.modifiers.insert(bit);
        } else {
            self.modifiers.remove(bit);
        }
    }

    /// The modifiers apps see: the held keys, with Caps Lock as a toggle.
    pub(crate) fn reported_modifiers(&self) -> Modifiers {
        let mut modifiers = self.modifiers;
        modifiers.set(Modifiers::CAPS_LOCK, self.caps_lock);
        modifiers
    }

    /// Forget held keys. Caps Lock stays.
    fn reset(&mut self) {
        self.modifiers = Modifiers::empty();
        self.swallowed.clear();
    }
}

impl<B: Backings> WindowServer<B> {
    /// Put the pointer somewhere without sending anything, to start with.
    pub fn place_pointer(&mut self, position: DesktopPoint) {
        self.pointer.place(position);
    }

    /// Route input that happened at `timestamp_ns`, in the host's monotonic time.
    pub fn input(&mut self, input: Input, timestamp_ns: u64) -> Effects {
        let mut fx = Effects::default();
        let before = self.input_state();
        match input {
            Input::Motion(position) => {
                self.pointer.place(position);
                self.motion_to(position, timestamp_ns, &mut fx);
            }
            Input::MotionBy(delta) => {
                let position = self.pointer.moved_by(delta, self.config.desktop);
                self.motion_to(position, timestamp_ns, &mut fx);
            }
            Input::Button { code, down } => self.button(code, down, timestamp_ns, &mut fx),
            Input::Key { code, down } => self.key(code, down, timestamp_ns, &mut fx),
            Input::ReleaseAll => self.release_all(timestamp_ns, &mut fx),
        }
        // Clients read the buttons and modifiers while they handle the event that changed them, so
        // they hear of the change first: the broadcast goes ahead of everything this input sent.
        let (buttons, modifiers) = self.input_state();
        if (buttons, modifiers) != before {
            let state = self
                .sessions
                .registered()
                .map(|(to, pid)| Delivery {
                    to,
                    pid,
                    message: ServerMessage::InputState { buttons, modifiers },
                    payload: Vec::new(),
                })
                .collect::<Vec<_>>();
            tracing::debug!(
                buttons,
                modifiers = modifiers.bits(),
                recipients = state.len(),
                "input state"
            );
            fx.deliveries.splice(0..0, state);
        }
        fx
    }

    /// The pressed buttons and the modifiers input events carry, which WindowServer sends every
    /// client whenever either changes.
    pub(crate) fn input_state(&self) -> (u32, Modifiers) {
        (
            self.pointer.snapshot(None).buttons,
            self.keyboard.reported_modifiers(),
        )
    }

    fn motion_to(&mut self, position: DesktopPoint, timestamp_ns: u64, fx: &mut Effects) {
        self.pointer.position = position;
        self.pointer.timestamp_ns = timestamp_ns;
        tracing::debug!("pointer at {},{}", position.x, position.y);
        // A drag stays with the window it started in.
        let target = self
            .pointer
            .snapshot(None)
            .first_pressed()
            .and_then(|button| self.keyboard.held.get(&Press::Button(button)))
            .copied()
            .filter(|&key| self.windows.contains(key))
            .or_else(|| self.window_at(position));
        fx.moved = true;
        // Crossings come first, so an app sees entered before the move.
        self.background_motion(position, target, fx);
        // While a button is held the move stays with the window that got the press. Otherwise an app
        // tracking a menu gets every move for its open menu window.
        let held = self.pointer.snapshot(None).first_pressed().is_some();
        let target = if held {
            target
        } else {
            self.open_menu_motion_target(target).or(target)
        };
        self.send(InputAction::Motion, target, fx);
    }

    fn button(&mut self, code: EvdevCode, pressed: bool, timestamp_ns: u64, fx: &mut Effects) {
        tracing::debug!(code = code.0, pressed, "button");
        let Some(button) = MouseButton::from_evdev(code) else {
            return;
        };
        self.pointer.button(button, pressed, timestamp_ns);
        let target = if pressed {
            self.window_at(self.pointer.position)
        } else {
            self.keyboard.held.get(&Press::Button(button)).copied()
        };
        if let Some(key) = target.filter(|&key| {
            button == MouseButton::Left
                && pressed
                && self.windows.get(key).is_some_and(|win| win.is_focusable())
        }) {
            fx.redraw |= self.activate(key.0, fx);
        }
        self.send(Press::Button(button).action(pressed), target, fx);
        self.background_button(Press::Button(button).action(pressed), target, fx);
    }

    fn key(&mut self, code: XkbKeycode, pressed: bool, timestamp_ns: u64, fx: &mut Effects) {
        self.pointer.timestamp_ns = timestamp_ns;
        let evdev = code.evdev();
        if let Some(evdev) = evdev {
            self.keyboard.update_modifier(evdev, pressed);
        }
        if self.keyboard.hotkeys {
            if !pressed && self.keyboard.swallowed.remove(&code) {
                return;
            }
            if pressed
                && let Some(hotkey) =
                    evdev.and_then(|evdev| hotkey_for(evdev, self.keyboard.modifiers))
            {
                self.keyboard.swallowed.insert(code);
                fx.hotkey = Some(hotkey);
                return;
            }
        }
        self.send_key(code, pressed, fx);
    }

    /// Deliver a key to the active app, whatever windows it has: keys carry no window (as on macOS,
    /// where the app decides which of its windows is key), so a menu being tracked, a desktop window
    /// or no window at all still gets them. With no active app the owner of the front window gets
    /// them. A release goes to the app that got the press.
    fn send_key(&mut self, code: XkbKeycode, pressed: bool, fx: &mut Effects) {
        let held = self
            .keyboard
            .held
            .get(&Press::Key(code))
            .map(|&(pid, _)| pid);
        let pid = match held.filter(|_| !pressed) {
            Some(pid) => pid,
            None => match self
                .sessions
                .active
                .or_else(|| self.front_window().map(|key| key.0))
            {
                Some(pid) => pid,
                None => return,
            },
        };
        tracing::debug!(code = code.0, pressed, pid = pid.0, "key");
        if pressed {
            fx.redraw |= self.activate(pid, fx);
        }
        self.keyboard
            .record(Press::Key(code), pressed, (pid, WindowId::NONE));
        let event = self.input_event(Press::Key(code).action(pressed));
        self.notify(pid, ServerMessage::Input(event), fx);
    }

    fn release_all(&mut self, timestamp_ns: u64, fx: &mut Effects) {
        for (press, target) in std::mem::take(&mut self.keyboard.held) {
            self.pointer.timestamp_ns = timestamp_ns;
            match press {
                Press::Key(code) => {
                    if let Some(evdev) = code.evdev() {
                        self.keyboard.update_modifier(evdev, false);
                    }
                }
                Press::Button(button) => self.pointer.button(button, false, timestamp_ns),
            }
            tracing::debug!(
                "synthetic release {press:?} pid={} wid={}",
                target.0,
                target.1
            );
            if matches!(press, Press::Key(_)) {
                let event = self.input_event(press.action(false));
                self.notify(target.0, ServerMessage::Input(event), fx);
            } else if self.windows.contains(target) {
                self.send_input(target, self.input_event(press.action(false)), fx);
            }
        }
        self.pointer.reset();
        self.keyboard.reset();
    }

    /// The event for `action`. [`Self::send_input`] fills in the window.
    pub(crate) fn input_event(&self, action: InputAction) -> InputEvent {
        let button = match action {
            InputAction::Button { button, .. } => Some(button),
            InputAction::Motion => self.pointer.snapshot(None).first_pressed(),
            InputAction::Key { .. } | InputAction::Entered | InputAction::Exited => None,
        };
        InputEvent {
            wid: WindowId::NONE,
            owner: ConnectionId::default(),
            position: self.pointer.position,
            window_position: self.pointer.position,
            modifiers: self.keyboard.reported_modifiers(),
            action,
            snapshot: self.pointer.snapshot(button),
        }
    }

    fn send(&mut self, action: InputAction, target: Option<WindowKey>, fx: &mut Effects) {
        let Some(target) = target else { return };
        match action {
            InputAction::Button { button, down } => {
                self.keyboard.record(Press::Button(button), down, target);
            }
            InputAction::Key { .. }
            | InputAction::Motion
            | InputAction::Entered
            | InputAction::Exited => {}
        }
        self.send_input(target, self.input_event(action), fx);
    }

    /// Deliver an event to the connection that created the window.
    fn send_input(&self, target: WindowKey, mut event: InputEvent, fx: &mut Effects) {
        if let Some(win) = self.windows.get(target)
            && self.sessions.contains(win.owner)
        {
            self.tag_input(&mut event, target, win.owner);
            fx.send(win.owner, target.0, ServerMessage::Input(event));
        }
    }

    /// Make `event` one for `target`, owned by `owner`, with the pointer relative to it.
    pub(crate) fn tag_input(&self, event: &mut InputEvent, target: WindowKey, owner: ConnectionId) {
        event.wid = target.1;
        event.owner = owner;
        if let Some(win) = self.windows.get(target) {
            event.window_position = DesktopPoint::new(
                event.position.x.saturating_sub(win.rect.origin.x),
                event.position.y.saturating_sub(win.rect.origin.y),
            );
        }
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

    #[test]
    fn held_presses_keep_their_target_and_release_buttons_first() {
        let mut keyboard = Keyboard::new(false);
        keyboard.record(Press::Key(XkbKeycode(37)), true, key(7, 1));
        keyboard.record(Press::Button(LEFT), true, key(8, 2));
        assert_eq!(
            keyboard.held.clone().into_iter().collect::<Vec<_>>(),
            [
                (Press::Button(LEFT), key(8, 2)),
                (Press::Key(XkbKeycode(37)), key(7, 1))
            ]
        );
        keyboard.record(Press::Button(LEFT), false, key(8, 2));
        keyboard.record(Press::Key(XkbKeycode(37)), false, key(7, 1));
        assert!(keyboard.held.is_empty());
    }

    #[test]
    fn caps_lock_toggles_and_survives_release_and_session_pause() {
        let mut keyboard = Keyboard::new(false);
        assert_eq!(keyboard.reported_modifiers(), Modifiers::empty());
        keyboard.update_modifier(KEY_CAPSLOCK, true);
        keyboard.update_modifier(KEY_CAPSLOCK, true);
        keyboard.update_modifier(KEY_CAPSLOCK, false);
        assert_eq!(keyboard.reported_modifiers(), Modifiers::CAPS_LOCK);
        keyboard.reset();
        assert_eq!(keyboard.reported_modifiers(), Modifiers::CAPS_LOCK);
        keyboard.update_modifier(KEY_CAPSLOCK, true);
        assert_eq!(keyboard.reported_modifiers(), Modifiers::empty());
    }

    #[test]
    fn both_sides_of_a_modifier_are_reported_until_released() {
        let mut keyboard = Keyboard::new(false);
        for (code, bit) in [
            (KEY_LEFTSHIFT, Modifiers::LEFT_SHIFT),
            (KEY_RIGHTSHIFT, Modifiers::RIGHT_SHIFT),
            (KEY_LEFTCTRL, Modifiers::LEFT_CONTROL),
            (KEY_RIGHTCTRL, Modifiers::RIGHT_CONTROL),
            (KEY_LEFTALT, Modifiers::LEFT_OPTION),
            (KEY_RIGHTALT, Modifiers::RIGHT_OPTION),
            (KEY_LEFTMETA, Modifiers::LEFT_COMMAND),
            (KEY_RIGHTMETA, Modifiers::RIGHT_COMMAND),
        ] {
            keyboard.update_modifier(code, true);
            assert_eq!(keyboard.reported_modifiers(), bit);
            keyboard.update_modifier(code, false);
            assert_eq!(keyboard.reported_modifiers(), Modifiers::empty());
        }
        keyboard.update_modifier(KEY_LEFTSHIFT, true);
        keyboard.update_modifier(KEY_RIGHTSHIFT, true);
        assert_eq!(
            keyboard.reported_modifiers(),
            Modifiers::LEFT_SHIFT | Modifiers::RIGHT_SHIFT
        );
        keyboard.update_modifier(KEY_LEFTSHIFT, false);
        assert_eq!(keyboard.reported_modifiers(), Modifiers::RIGHT_SHIFT);
        keyboard.reset();
        assert_eq!(keyboard.reported_modifiers(), Modifiers::empty());
    }

    #[test]
    fn hotkeys_need_ctrl_and_alt() {
        let both = Modifiers::LEFT_CONTROL | Modifiers::RIGHT_OPTION;
        for (code, vt) in [(59, 1), (68, 10), (87, 11), (88, 12)] {
            assert_eq!(
                hotkey_for(EvdevCode(code), both),
                Some(Hotkey::VtSwitch(vt))
            );
        }
        assert_eq!(hotkey_for(KEY_BACKSPACE, both), Some(Hotkey::Exit));
        for code in [30, 69] {
            assert_eq!(hotkey_for(EvdevCode(code), both), None);
        }
        for one in [Modifiers::LEFT_CONTROL, Modifiers::LEFT_OPTION] {
            assert_eq!(hotkey_for(EvdevCode(59), one), None);
            assert_eq!(hotkey_for(KEY_BACKSPACE, one), None);
        }
    }
}
