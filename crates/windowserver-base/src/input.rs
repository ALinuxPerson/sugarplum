//! Routing keyboard and pointer input to windows.

use std::collections::BTreeMap;

use evdev::KeyCode;
use rustc_hash::FxHashSet;
use sugarplum_keyboard::{Key, KeyTranslation};
use sugarplum_models::{
    ConnectionId, DesktopOffset, DesktopPoint, DesktopVector, EvdevCode, HostTime, InputSnapshot,
    Modifiers, MouseButton, Pid, WindowId, WindowLevel, WindowPoint, WindowTags, XkbKeycode,
};

use crate::{Backings, Event, Outgoing, Window, WindowKey, WindowServer};

use crate::menu_bar::bar_rect;

const KEY_BACKSPACE: EvdevCode = EvdevCode::from_key(KeyCode::KEY_BACKSPACE);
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

/// A keyboard or pointer event for a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InputEvent {
    /// The window the event is for. [`WindowId::NONE`] for an event no window is under.
    pub wid: WindowId,
    /// The connection that owns `wid`; the default for [`WindowId::NONE`].
    pub owner: ConnectionId,
    /// Pointer position on the desktop.
    pub position: DesktopPoint,
    /// Pointer position relative to the origin of `wid`; the same numbers as `position` for
    /// [`WindowId::NONE`] and [`WindowId::MENU_BAR`], whose corner is the desktop's.
    pub window_position: WindowPoint,
    /// The session's modifiers after this event.
    pub modifiers: Modifiers,
    /// What happened.
    pub action: InputAction,
    /// The pointer's buttons after this event.
    pub snapshot: InputSnapshot,
}

/// What an [`InputEvent`] reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputAction {
    /// A key went down or up.
    Key {
        /// The key.
        code: XkbKeycode,
        /// Down rather than up.
        down: bool,
    },
    /// A pointer button went down or up.
    Button {
        /// The button.
        button: MouseButton,
        /// Down rather than up.
        down: bool,
    },
    /// The pointer moved.
    Motion,
    /// The pointer entered the shape of the app's background events.
    Entered,
    /// The pointer left the shape of the app's background events.
    Exited,
}

/// A compositor shortcut that is not forwarded to applications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
    /// Switch to this virtual terminal.
    VtSwitch(i32),
    /// End the session.
    Exit,
}

/// The modifier a key holds or, for Caps Lock, toggles.
fn modifier_bit(evdev: EvdevCode) -> Option<Modifiers> {
    Key::from_evdev(evdev)?.modifier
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

/// Where a pointer event goes: a window of an app, or the menu bar the server owns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// An app's window. A key has no window: it is held by the app that got it, as
    /// `(pid, WindowId::NONE)`.
    Window(WindowKey),
    /// The menu bar, [`WindowId::MENU_BAR`], whose events go to the connection that owned the bar
    /// when the press or move happened (none if nothing did, and then they are dropped). A drag and
    /// the release stay with that connection even if the bar changes owner meanwhile.
    Bar(Option<ConnectionId>),
    /// The connection that took the keys ([`WindowServer::take_key_focus`]), for keys only.
    KeyTaker(ConnectionId),
}

/// Where [`WindowServer::hit_test`] starts. A window that is not ordered in means the front, and one that is but has not been
/// drawn yet finds nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HitStart {
    /// At the front.
    Front,
    /// At this window.
    At(WindowId),
    /// At the window under this one.
    Below(WindowId),
}

/// A window at a point, which may be the menu bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowHit {
    /// The window, or [`WindowId::MENU_BAR`].
    pub wid: WindowId,
    /// The connection that gets its events: a window's owner, or the owner of the menu bar if there is one.
    pub owner: Option<ConnectionId>,
    /// The point in the window's coordinates.
    pub point: WindowPoint,
}

/// Something on screen that takes the pointer.
enum Layer<'a> {
    Window(&'a Window),
    Bar,
}

impl Layer<'_> {
    const fn wid(&self) -> WindowId {
        match self {
            Self::Window(win) => win.wid(),
            Self::Bar => WindowId::MENU_BAR,
        }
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

/// Keyboard state, what the keys type, and the presses forwarded to apps.
pub(crate) struct Keyboard {
    /// Forwarded and not yet released, with where each went.
    held: BTreeMap<Press, Target>,
    modifiers: Modifiers,
    caps_lock: bool,
    /// Keys kept from apps as hotkeys, whose release is kept too.
    swallowed: FxHashSet<XkbKeycode>,
    hotkeys: bool,
    /// What keys type in the clients' events.
    translation: KeyTranslation,
}

impl Keyboard {
    pub fn new(hotkeys: bool) -> Self {
        Self {
            held: BTreeMap::new(),
            modifiers: Modifiers::empty(),
            caps_lock: false,
            swallowed: FxHashSet::default(),
            hotkeys,
            translation: KeyTranslation::default(),
        }
    }

    /// What keys type in the clients' events. It is mutable for another layout, and because a key can leave a dead key pending.
    pub const fn translation(&mut self) -> &mut KeyTranslation {
        &mut self.translation
    }

    fn record(&mut self, press: Press, down: bool, target: Target) {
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
    fn reported_modifiers(&self) -> Modifiers {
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

    /// Route input that happened at `timestamp`.
    pub(crate) fn route_input(&mut self, input: Input, timestamp: HostTime) -> Outgoing {
        self.advance_clock(timestamp);
        let mut fx = Outgoing::default();
        match input {
            Input::Motion(position) => {
                self.pointer.place(position);
                self.motion_to(position, timestamp, &mut fx);
            }
            Input::MotionBy(delta) => {
                let position = self.pointer.moved_by(delta, self.config.desktop);
                self.motion_to(position, timestamp, &mut fx);
            }
            Input::Button { code, down } => self.button(code, down, timestamp, &mut fx),
            Input::Key { code, down } => self.key(code, down, timestamp, &mut fx),
            Input::ReleaseAll => self.release_all(timestamp, &mut fx),
        }
        fx
    }

    fn motion_to(&mut self, position: DesktopPoint, timestamp: HostTime, fx: &mut Outgoing) {
        self.pointer.move_to(position);
        self.pointer.timestamp = timestamp;
        tracing::debug!("pointer at {},{}", position.x, position.y);
        // A drag stays with the window it started in, or the menu bar's owner.
        let target = self
            .pointer
            .snapshot(None)
            .first_pressed()
            .and_then(|button| self.keyboard.held.get(&Press::Button(button)))
            .copied()
            .filter(|&target| match target {
                Target::Window(key) => self.scene.contains(key),
                Target::Bar(_) | Target::KeyTaker(_) => true,
            })
            .or_else(|| self.target_at(position));
        fx.moved = true;
        // Crossings come first, so an app sees entered before the move.
        self.background_motion(position, target, fx);
        // While a button is held the move stays with the window that got the press. Otherwise an app
        // tracking a menu gets every move for its open menu window.
        let held = self.pointer.snapshot(None).first_pressed().is_some();
        let target = if held {
            target
        } else {
            self.open_menu_motion_target(target)
                .map(Target::Window)
                .or(target)
        };
        self.send(InputAction::Motion, target, fx);
    }

    /// Where an event at this point goes: the window that takes it, or the menu bar if the point is on
    /// it and no window above the Dock's level is there. Everything at or below the Dock's level is
    /// under the bar.
    pub(crate) fn target_at(&self, point: DesktopPoint) -> Option<Target> {
        self.layers_front_to_back()
            .find(|layer| self.layer_hit(layer, point))
            .map(|layer| match layer {
                Layer::Window(win) => Target::Window(win.key()),
                Layer::Bar => Target::Bar(self.menu_bars.owner()),
            })
    }

    /// The front window at a point, the menu bar among them ([`WindowId::MENU_BAR`]), looking from `start` to the back. An
    /// event at the point goes to the window found from the front.
    pub(crate) fn hit_test(&self, point: DesktopPoint, start: HitStart) -> Option<WindowHit> {
        let mut layers = self.layers_front_to_back();
        let hits = |layer: &Layer<'_>| self.layer_hit(layer, point);
        let hit = match start {
            // A window that is not ordered in is nowhere in the order, so the search is from the front.
            HitStart::At(wid) | HitStart::Below(wid)
                if wid == WindowId::MENU_BAR
                    || self.find_window(wid).is_some_and(Window::is_ordered_in) =>
            {
                let start_layer = layers.find(|layer| layer.wid() == wid)?;
                let included = matches!(start, HitStart::At(_)).then_some(start_layer);
                included.into_iter().chain(layers).find(hits)
            }
            _ => layers.find(hits),
        }?;
        Some(match hit {
            Layer::Window(win) => WindowHit {
                wid: win.wid(),
                owner: Some(win.owner()),
                point: WindowPoint::new(
                    point.x.saturating_sub(win.rect().origin.x),
                    point.y.saturating_sub(win.rect().origin.y),
                ),
            },
            Layer::Bar => WindowHit {
                wid: WindowId::MENU_BAR,
                owner: self.menu_bars.owner(),
                // The bar's top left corner is the desktop's.
                point: WindowPoint::new(point.x, point.y),
            },
        })
    }

    /// What is on screen, front to back: the windows, with the menu bar above the first that is at or below the Dock's
    /// level.
    fn layers_front_to_back(&self) -> impl Iterator<Item = Layer<'_>> {
        let mut windows = self.visible_windows().rev().peekable();
        let mut bar = Some(Layer::Bar);
        std::iter::from_fn(move || {
            let above_bar = windows
                .peek()
                .is_some_and(|win| win.level() > WindowLevel::Dock);
            if !above_bar && let Some(bar) = bar.take() {
                return Some(bar);
            }
            windows.next().map(Layer::Window)
        })
    }

    /// Whether an event at this point is one on `layer`.
    fn layer_hit(&self, layer: &Layer<'_>, point: DesktopPoint) -> bool {
        match layer {
            Layer::Window(win) => self.hits(win, point),
            Layer::Bar => {
                let bar = bar_rect(self.config.desktop.width, self.config.desktop.height);
                (0..i64::from(bar.size.width)).contains(&i64::from(point.x))
                    && (0..i64::from(bar.size.height)).contains(&i64::from(point.y))
            }
        }
    }

    /// Whether the window takes a click at this point.
    pub(crate) fn hits(&self, win: &Window, point: DesktopPoint) -> bool {
        let rect = win.rect();
        let dx = i64::from(point.x) - i64::from(rect.origin.x);
        let dy = i64::from(point.y) - i64::from(rect.origin.y);
        (0..i64::from(rect.size.width)).contains(&dx)
            && (0..i64::from(rect.size.height)).contains(&dy)
            && win.pixel_opaque(self.backings.pixels(win.key()), DesktopOffset::new(dx, dy))
    }

    /// The connection that gets events for a target, if it is connected.
    pub(crate) fn target_owner(&self, target: Target) -> Option<ConnectionId> {
        let owner = match target {
            Target::Window(key) => self.scene.get(key)?.owner(),
            Target::Bar(owner) => owner?,
            Target::KeyTaker(taker) => taker,
        };
        self.connections.pid_of(owner).map(|_| owner)
    }

    fn button(&mut self, code: EvdevCode, pressed: bool, timestamp: HostTime, fx: &mut Outgoing) {
        tracing::debug!(code = code.0, pressed, "button");
        let Some(button) = MouseButton::from_evdev(code) else {
            return;
        };
        self.pointer.button(button, pressed, timestamp);
        let target = if pressed {
            self.target_at(self.pointer.position())
        } else {
            self.keyboard.held.get(&Press::Button(button)).copied()
        };
        if button == MouseButton::Left {
            if pressed {
                self.key_focus_pressed(target, fx);
                // Only a left press without Command can activate, and not at once: the owner asks
                // for it while it handles the press (`DeferredOrdering`), or it happens at the
                // release. A press on the bar never activates anything.
                let command = self
                    .keyboard
                    .reported_modifiers()
                    .intersects(Modifiers::LEFT_COMMAND | Modifiers::RIGHT_COMMAND);
                let waited = match target {
                    Some(Target::Window(key))
                        if !command
                            && self.scene.get(key).is_some_and(|win| win.is_focusable()) =>
                    {
                        Some(key)
                    }
                    _ => None,
                };
                self.focus.wait_for_click(waited);
            } else if let Some(key) = self.focus.take_pending_click() {
                // Before the release is delivered, so the app sees its window key by then.
                fx.redraw |= self.complete_click(key, fx);
            }
        }
        self.send(Press::Button(button).action(pressed), target, fx);
        self.background_button(Press::Button(button).action(pressed), target, fx);
    }

    /// Carry out a click activation: raise the window, then make its app the front app, unless the
    /// window prevents activation (tag bit 16). Then the app gets the keys, as a nonactivating
    /// panel's does, while the front app keeps the front and the menu bar. Returns whether the
    /// screen may have changed.
    pub(crate) fn complete_click(&mut self, key: WindowKey, fx: &mut Outgoing) -> bool {
        let Some(win) = self.scene.get(key).filter(|win| win.is_ordered_in()) else {
            return false;
        };
        let prevents = win.tags.contains(WindowTags::PREVENTS_ACTIVATION);
        self.scene.raise(key);
        tracing::debug!(pid = key.0.0, wid = key.1.0, prevents, "click activation");
        self.focus.click(key, prevents);
        if !prevents {
            self.activate(key.0, fx);
        }
        true
    }

    /// The window whose app gets the keys although it is not the front app, while it is on screen.
    pub(crate) fn key_focus_window(&self) -> Option<WindowKey> {
        self.focus
            .key_window()
            .filter(|&key| self.scene.get(key).is_some_and(Window::is_ordered_in))
    }

    fn key(&mut self, code: XkbKeycode, pressed: bool, timestamp: HostTime, fx: &mut Outgoing) {
        self.pointer.timestamp = timestamp;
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
    /// or no window at all still gets them. A window that took the keyboard without activating its
    /// app (see [`Self::complete_click`]) takes them from the active app while it is on screen, and a
    /// connection that took them ([`Self::take_key_focus`]) from both.
    /// With no active app the owner of the front window gets them, and the press activates it. A
    /// release goes to the app that got the press.
    fn send_key(&mut self, code: XkbKeycode, pressed: bool, fx: &mut Outgoing) {
        let held = self.keyboard.held.get(&Press::Key(code)).copied();
        let app = |pid| Target::Window((pid, WindowId::NONE));
        let focus = self
            .key_focus_taker()
            .map(Target::KeyTaker)
            .or_else(|| self.key_focus_window().map(|key| app(key.0)));
        let target = if let Some(target) = held.filter(|_| !pressed).or(focus) {
            target
        } else {
            let front = self.front_window().map(|key| key.0);
            let Some(pid) = self.focus.active().or(front) else {
                return;
            };
            // Only a key for the front app, and so none for `focus`, changes which that is.
            if pressed {
                fx.redraw |= self.activate(pid, fx);
            }
            app(pid)
        };
        // The VM harness reads the code, the state and the pid.
        let pid = self.key_receiver(target).map(|(_, pid)| pid.0);
        tracing::debug!(code = code.0, pressed, pid, "key");
        self.keyboard.record(Press::Key(code), pressed, target);
        self.deliver_key(target, Press::Key(code).action(pressed), fx);
    }

    /// The connection that keys for this target go to, and its process, if it is connected.
    fn key_receiver(&self, target: Target) -> Option<(ConnectionId, Pid)> {
        match target {
            Target::Window((pid, _)) => self.connections.client_for(pid).map(|to| (to, pid)),
            Target::KeyTaker(to) => self.connections.pid_of(to).map(|pid| (to, pid)),
            Target::Bar(_) => None,
        }
    }

    /// Send a key action to who gets or got its press. Big Sur puts the receiver's own connection in every key and
    /// flags-changed event's owner field, as it does for no other event kind here.
    fn deliver_key(&self, target: Target, action: InputAction, fx: &mut Outgoing) {
        if let Some((to, pid)) = self.key_receiver(target) {
            let mut event = self.input_event(action);
            event.owner = to;
            fx.events.push(Event::Input { to, pid, event });
        }
    }

    fn release_all(&mut self, timestamp: HostTime, fx: &mut Outgoing) {
        self.focus.wait_for_click(None);
        for (press, target) in std::mem::take(&mut self.keyboard.held) {
            self.pointer.timestamp = timestamp;
            match press {
                Press::Key(code) => {
                    if let Some(evdev) = code.evdev() {
                        self.keyboard.update_modifier(evdev, false);
                    }
                }
                Press::Button(button) => self.pointer.button(button, false, timestamp),
            }
            tracing::debug!("synthetic release {press:?} {target:?}");
            let action = press.action(false);
            match press {
                Press::Key(_) => self.deliver_key(target, action, fx),
                Press::Button(_) => self.send_input(target, self.input_event(action), fx),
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
            position: self.pointer.position(),
            window_position: self.pointer.position().cast_unit(),
            modifiers: self.keyboard.reported_modifiers(),
            action,
            snapshot: self.pointer.snapshot(button),
        }
    }

    fn send(&mut self, action: InputAction, target: Option<Target>, fx: &mut Outgoing) {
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

    /// Deliver an event to the connection that created the window, or owns the menu bar.
    fn send_input(&self, target: Target, mut event: InputEvent, fx: &mut Outgoing) {
        let Some(owner) = self.target_owner(target) else {
            return;
        };
        let pid = match target {
            Target::Window(key) => key.0,
            Target::Bar(_) | Target::KeyTaker(_) => match self.connections.pid_of(owner) {
                Some(pid) => pid,
                None => return,
            },
        };
        self.tag_input(&mut event, target, owner);
        fx.events.push(Event::Input {
            to: owner,
            pid,
            event,
        });
    }

    /// Make `event` one for `target`, owned by `owner`, with the pointer relative to it. The bar's
    /// top left corner is the desktop's, so its events carry the screen position.
    pub(crate) fn tag_input(&self, event: &mut InputEvent, target: Target, owner: ConnectionId) {
        event.owner = owner;
        match target {
            Target::Window(key) => {
                event.wid = key.1;
                if let Some(win) = self.scene.get(key) {
                    event.window_position = WindowPoint::new(
                        event.position.x.saturating_sub(win.rect().origin.x),
                        event.position.y.saturating_sub(win.rect().origin.y),
                    );
                }
            }
            Target::Bar(_) => {
                event.wid = WindowId::MENU_BAR;
                event.window_position = event.position.cast_unit();
            }
            // Keys have no window.
            Target::KeyTaker(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::{DesktopRect, EventMask, MouseButtons, OrderPlace, Pid};

    use crate::skylight::request::tests::server;

    const KEY_LEFTCTRL: EvdevCode = EvdevCode::from_key(KeyCode::KEY_LEFTCTRL);
    const KEY_LEFTSHIFT: EvdevCode = EvdevCode::from_key(KeyCode::KEY_LEFTSHIFT);
    const KEY_RIGHTSHIFT: EvdevCode = EvdevCode::from_key(KeyCode::KEY_RIGHTSHIFT);
    const KEY_LEFTALT: EvdevCode = EvdevCode::from_key(KeyCode::KEY_LEFTALT);
    const KEY_CAPSLOCK: EvdevCode = EvdevCode::from_key(KeyCode::KEY_CAPSLOCK);
    const KEY_RIGHTCTRL: EvdevCode = EvdevCode::from_key(KeyCode::KEY_RIGHTCTRL);
    const KEY_RIGHTALT: EvdevCode = EvdevCode::from_key(KeyCode::KEY_RIGHTALT);
    const KEY_LEFTMETA: EvdevCode = EvdevCode::from_key(KeyCode::KEY_LEFTMETA);
    const KEY_RIGHTMETA: EvdevCode = EvdevCode::from_key(KeyCode::KEY_RIGHTMETA);

    const LEFT: MouseButton = MouseButton::Left;

    fn key(pid: u32, wid: u32) -> WindowKey {
        (Pid(pid), WindowId(wid))
    }

    #[test]
    fn the_pointer_has_one_position_and_one_set_of_buttons() {
        /// The one input event of `fx`, whose buttons are more than an app reads in it.
        fn event_in(fx: &Outgoing) -> InputEvent {
            let [Event::Input { event, .. }] = fx.events[..] else {
                panic!("one event in {fx:?}");
            };
            event
        }

        let mut server = server();
        let app = server.connect(None).unwrap();
        assert!(server.register(app, Pid(10)));
        let button = |button: MouseButton, down| Input::Button {
            code: button.evdev(),
            down,
        };
        let at = HostTime::from_nanos;
        let mut fx = Outgoing::default();
        let bounds = DesktopRect::new(0, 0, 400, 400);
        let wid = server.create_window(app, Pid(10), bounds, &mut fx).unwrap();
        server.order_window((Pid(10), wid), OrderPlace::Above, WindowId::NONE, &mut fx);
        server.mark_presented((Pid(10), wid));
        server.place_pointer(DesktopPoint::new(640, 400));
        let moved = server.route_input(Input::Motion(DesktopPoint::new(150, 200)), at(1_000));
        assert!(moved.moved);
        assert_eq!(server.pointer_position(), DesktopPoint::new(150, 200));
        assert_eq!(event_in(&moved).snapshot.timestamp, at(1_000));
        let (right, center) = (MouseButton::Right, MouseButton::Center);
        let press = server.route_input(button(right, true), at(1_001));
        assert_eq!(event_in(&press).snapshot.buttons, right.mask());
        let press = server.route_input(button(center, true), at(1_002));
        let both = right.mask() | center.mask();
        assert_eq!(event_in(&press).snapshot.buttons, both);
        let release = server.route_input(button(right, false), at(1_003));
        assert_eq!(event_in(&release).snapshot.buttons, center.mask());
        assert_eq!(event_in(&release).snapshot.timestamp, at(1_003));
        let released = server.route_input(Input::ReleaseAll, at(1_004));
        assert_eq!(event_in(&released).snapshot.buttons, MouseButtons::empty());
        assert_eq!(server.pointer_position(), DesktopPoint::new(150, 200));
    }

    #[test]
    fn a_press_for_no_window_has_its_place_on_the_desktop_as_its_place_in_the_window() {
        let mut server = server();
        let tracker = server.connect(None).unwrap();
        assert!(server.register(tracker, Pid(10)));
        server.place_pointer(DesktopPoint::new(600, 500));
        let mut fx = Outgoing::default();
        server.set_background(tracker, EventMask::LEFT_MOUSE_DOWN, None, &mut fx);
        let code = LEFT.evdev();
        let press = server.route_input(Input::Button { code, down: true }, HostTime::from_nanos(2));
        let [Event::Input { event, .. }] = press.events[..] else {
            panic!("one event in {press:?}");
        };
        assert_eq!(event.wid, WindowId::NONE);
        assert_eq!(event.window_position, event.position.cast_unit());
    }

    /// As when the session is paused.
    #[test]
    fn releasing_everything_drops_the_pending_click_and_not_the_key_window() {
        let mut server = server();
        let panel = key(20, 100);
        server.focus.click(panel, true);
        server.focus.wait_for_click(Some(panel));
        let _ = server.route_input(Input::ReleaseAll, HostTime::from_nanos(1));
        assert_eq!(server.focus.key_window(), Some(panel));
        assert_eq!(server.focus.take_pending_click(), None);
    }

    #[test]
    fn held_presses_keep_their_target_and_release_buttons_first() {
        let mut keyboard = Keyboard::new(false);
        keyboard.record(Press::Key(XkbKeycode(37)), true, Target::Window(key(7, 1)));
        keyboard.record(Press::Button(LEFT), true, Target::Window(key(8, 2)));
        assert_eq!(
            keyboard.held.clone().into_iter().collect::<Vec<_>>(),
            [
                (Press::Button(LEFT), Target::Window(key(8, 2))),
                (Press::Key(XkbKeycode(37)), Target::Window(key(7, 1)))
            ]
        );
        keyboard.record(Press::Button(LEFT), false, Target::Window(key(8, 2)));
        keyboard.record(Press::Key(XkbKeycode(37)), false, Target::Window(key(7, 1)));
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
