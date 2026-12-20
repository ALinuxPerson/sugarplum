//! IPC delivery and the requests that don't belong to a window.

use crate::client::{self, Delivery, Host};
use crate::{SkyLight, appkit, keyboard, lock, space};
use sugarplum_models::{
    ConnectionId, DesktopRect, DisplayConfig, ModifierKey, MouseButton, Pid, WindowId,
};
use sugarplum_protocol::background;
use sugarplum_protocol::{
    AppPolicy, BackgroundMask, ClientMessage, InputAction, InputEvent, PointerState, ReplyBody,
    ServerMessage,
};
use sugarplum_sys::coregraphics::EventKind;
use sugarplum_sys::darwin::{self, Point, Rect, RunLoopModes};

impl Host for &'static SkyLight {
    fn receive(self, message: ServerMessage) {
        self.handle_message(message);
    }

    fn open_application(self) {
        appkit::open_application();
    }

    /// UI-element and background-only apps are never activated by launching.
    fn app_policy(self) -> AppPolicy {
        let ui_element = sugarplum_sys::cf::main_bundle_flag("LSUIElement")
            || sugarplum_sys::cf::main_bundle_flag("LSBackgroundOnly");
        if ui_element {
            AppPolicy::UiElement
        } else {
            AppPolicy::Regular
        }
    }
}

impl SkyLight {
    /// The virtual display's mode, or the default before WindowServer reports it.
    pub fn display_config(&'static self) -> DisplayConfig {
        let mut client = lock(&self.client);
        client.register(self);
        client.display().unwrap_or_default()
    }

    /// Send a message that has no reply.
    pub fn send(&'static self, message: ClientMessage) {
        lock(&self.client).send(self, message);
    }

    /// The process's connection ID, or 0 without a WindowServer.
    pub fn main_connection_id(&'static self) -> ConnectionId {
        lock(&self.client).register(self).unwrap_or_default()
    }

    /// Send a request and wait for its reply. `None` if it failed or was lost.
    pub(crate) fn request<R: ReplyBody>(&'static self, message: ClientMessage) -> Option<R> {
        match self.exchange(message, &[])? {
            (ServerMessage::Reply(reply) | ServerMessage::FrameReply(reply), _) => reply.body(),
            _ => None,
        }
    }

    /// Send a Spaces request. Returns the reply's status and payload.
    pub(crate) fn request_spaces(
        &'static self,
        payload: &[u8],
    ) -> Option<(Result<(), space::Error>, Vec<u8>)> {
        let message = ClientMessage::Spaces {
            len: payload.len() as u32,
        };
        match self.exchange(message, payload)? {
            (ServerMessage::SpacesReply { status, .. }, bytes) => Some((status, bytes)),
            _ => None,
        }
    }

    fn exchange(&'static self, message: ClientMessage, payload: &[u8]) -> Option<Delivery> {
        client::exchange(&self.client, |client| {
            client.register(self)?;
            client.start(self, message, payload)
        })
    }

    /// Runs on the IPC reader thread, so it takes only leaf locks. See the lock
    /// order on [`SkyLight`].
    fn handle_message(&'static self, message: ServerMessage) {
        let event = match message {
            ServerMessage::StatusFrame(geometry) => return self.window_status_frame(geometry),
            ServerMessage::FrameReply(reply) => {
                if let Some(geometry) = reply.body() {
                    self.apply_geometry(geometry);
                }
                return;
            }
            ServerMessage::AppActivate { active } => return self.request_activation(active),
            ServerMessage::KeyboardLayout { name } => return self.request_layout(name),
            ServerMessage::Input(event) => event,
            ServerMessage::Reply(_)
            | ServerMessage::SpacesReply { .. }
            | ServerMessage::Screenshot { .. } => return,
        };
        // Real input and the delayed menu switch build and queue their events one at a time.
        let _serial = lock(&INPUT_SERIAL);
        let point = Point {
            x: event.position.x.into(),
            y: event.position.y.into(),
        };
        // A window of this process is located by its own bounds. Any other window, which a
        // background event can be for, is located by where WindowServer put the pointer in it.
        let local = self
            .input_bounds(event.wid)
            .filter(|_| event.wid != WindowId::NONE);
        let bounds = local.unwrap_or_default();
        let relative = local.map_or(
            Point {
                x: event.window_position.x.into(),
                y: event.window_position.y.into(),
            },
            |bounds| Point {
                x: point.x - bounds.origin.x,
                y: point.y - bounds.origin.y,
            },
        );
        let data = lock(&self.input).build(event, relative);
        // The app may change its layers in response, so look again soon.
        self.reset_observer_backoff();
        let pressed = data
            .as_ref()
            .is_some_and(|event| event.kind == EventKind::LeftMouseDown);
        let released = data
            .as_ref()
            .is_some_and(|event| event.kind == EventKind::LeftMouseUp);
        // The press opened its menu here. Passed on, its release reaches the menu bar window, where
        // AppKit would open a menu of its own for it, and a burst of clicks then keeps the app busy
        // for seconds. The menu does not need it. A release over the menu itself is passed on, so
        // pressing on a title and releasing on an item still chooses it.
        if released {
            let handled = appkit::take_menu_press();
            // The release goes to the window the press went to, the menu bar, even over the menu.
            if let Some(synthetic) = handled
                && self.window_is_menubar(event.wid)
            {
                if synthetic {
                    self.outside_click(event, point, false);
                }
                if release_dropped(bounds, point) {
                    trace_input(&event, point, relative, "menu release dropped");
                    return;
                }
            }
        }
        if pressed && self.window_is_menubar(event.wid) {
            let action = appkit::menubar_press(point.x);
            // A press while a menu is open closes it with a press that belongs to no window, like a
            // click on the desktop. A block queued for the main run loop waits until that menu
            // closes, and passing the press to the menu bar window instead makes AppKit open and
            // close that title's own menu for every press. Only the first press of a menu sends it.
            let mut dismissing = action != appkit::PressAction::Open && appkit::begin_dismiss();
            if dismissing && !self.outside_click(event, point, true) {
                appkit::cancel_dismiss();
                dismissing = false;
            }
            appkit::note_menu_press(dismissing);
            trace_input(&event, point, relative, "menu track");
            self.open_menu_at(point, action != appkit::PressAction::Close);
            return;
        }
        // Moving along the bar, with or without a button down, opens each title's menu in turn. It
        // waits a moment, so a pointer that jumps to a title and presses there at once is handled as
        // that press and not as two switches.
        if event.action == InputAction::Motion
            && self.window_is_menubar(event.wid)
            && let Some(title) = appkit::menubar_hover_switches(point.x)
        {
            trace_input(&event, point, relative, "menu switch requested");
            let dispatch = tracing::dispatcher::get_default(Clone::clone);
            std::thread::spawn(move || {
                std::thread::sleep(HOVER_SWITCH_DELAY);
                tracing::dispatcher::with_default(&dispatch, || {
                    // A real press in the wait is handled first and withdraws this switch.
                    let _serial = lock(&INPUT_SERIAL);
                    if let Some(click) = appkit::claim_switch(title) {
                        self.open_menu(point, click);
                        if appkit::begin_dismiss() {
                            if self.outside_click(event, point, true) {
                                self.outside_click(event, point, false);
                            } else {
                                appkit::cancel_dismiss();
                            }
                        }
                    }
                });
            });
        }
        let Some(data) = data else {
            trace_input(&event, point, relative, "no event built");
            return;
        };
        let queued = self.events.enqueue(data);
        trace_input(
            &event,
            point,
            relative,
            if queued { "enqueued" } else { "enqueue failed" },
        );
        if queued
            && (event.action != InputAction::Motion
                || event.snapshot.buttons != 0
                || crate::appkit::menu_tracking())
        {
            self.schedule_repaint();
        }
    }

    /// Open the menu under `point` on the main run loop, replacing any press still waiting to.
    /// With `open` false it only drops those.
    fn open_menu_at(&'static self, point: Point, open: bool) {
        let click = appkit::next_menu_click();
        if open {
            self.open_menu(point, click);
        }
    }

    fn open_menu(&'static self, point: Point, click: u64) {
        let received = std::time::Instant::now();
        on_main(
            move || self.track_menu(point, received, click),
            RunLoopModes::Default,
        );
    }

    /// Send the app a press or release that belongs to no window, as a click on the desktop would.
    /// It ends the tracking loop of an open menu. `false` if it could not be built or queued.
    fn outside_click(&self, event: InputEvent, point: Point, down: bool) -> bool {
        lock(&self.input)
            .build(outside_click_event(event, down), point)
            .is_some_and(|data| self.events.enqueue(data))
    }

    /// Ask WindowServer for the events in `mask` while the pointer is over
    /// `shape`, or over the shape already set if `shape` is `None`. A zero mask
    /// clears them.
    pub fn set_background_events(&'static self, cid: u32, mask: u32, shape: Option<Vec<Rect>>) {
        let keep_shape = shape.is_none();
        let rects: Vec<_> = shape.into_iter().flatten().map(background_rect).collect();
        let payload = background::encode(&rects);
        let message = ClientMessage::BackgroundEvents {
            cid,
            mask,
            keep_shape,
            len: payload.len() as u32,
        };
        lock(&self.client).send_with_payload(self, message, &payload);
    }

    /// The mask WindowServer has for `cid`, or 0.
    pub fn background_event_mask(&'static self, cid: u32) -> u32 {
        self.request::<BackgroundMask>(ClientMessage::BackgroundMask { cid })
            .map_or(0, |reply| reply.mask)
    }

    /// Where WindowServer's pointer is.
    pub fn pointer_position(&'static self) -> Option<Point> {
        let state: PointerState = self.request(ClientMessage::PointerState)?;
        Some(Point {
            x: state.position.x.into(),
            y: state.position.y.into(),
        })
    }

    /// Whether WindowServer's pointer is holding `button`.
    pub fn button_pressed(&'static self, button: MouseButton) -> bool {
        self.request::<PointerState>(ClientMessage::PointerState)
            .is_some_and(|state| state.input.is_pressed(button))
    }

    /// Whether WindowServer's session has `key` down (Caps Lock: on).
    pub fn modifier_active(&'static self, key: ModifierKey) -> bool {
        self.request::<PointerState>(ClientMessage::PointerState)
            .is_some_and(|state| key.is_active(state.modifiers))
    }

    /// Activate or deactivate the app on its main run loop.
    pub fn request_activation(&'static self, active: bool) {
        on_main(move || self.activate(active), RunLoopModes::Common);
    }

    /// Switch the app to the session's keyboard layout on its main run loop.
    pub fn request_layout(&'static self, name: String) {
        on_main(
            move || {
                let layout = keyboard::select_layout(&name);
                lock(&self.input).set_layout(layout);
            },
            RunLoopModes::Common,
        );
    }

    /// Ask WindowServer to activate another app.
    pub fn activate_pid(&'static self, target: Pid) {
        self.send(ClientMessage::ActivatePid { target });
    }
}

/// Run `operation` on the main run loop, keeping the caller's log subscriber.
pub fn on_main(operation: impl Fn() + Send + 'static, modes: RunLoopModes) {
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    darwin::run_loop_schedule(
        move || {
            tracing::dispatcher::with_default(&dispatch, || darwin::autorelease_pool(&operation));
        },
        modes,
    );
}

/// The login session as `SLSessionCopyCurrentDictionary` describes it.
pub fn session_dictionary() -> sugarplum_sys::cf::Object {
    use sugarplum_sys::{cf, darwin};
    let yes = cf::boolean(true);
    cf::dictionary(&[
        (&cf::string("kCGSSessionOnConsoleKey"), &yes),
        (&cf::string("kCGSessionLoginDoneKey"), &yes),
        (&cf::string("kCGSSessionLoginDoneKey"), &yes),
        (
            &cf::string("kCGSSessionUserIDKey"),
            &cf::number(darwin::user_id() as i32),
        ),
        (&cf::string("kCGSSessionConsoleSetKey"), &cf::number(0)),
    ])
}

/// Serializes handling of real input with the delayed menu switch, which queues events of its own.
static INPUT_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Whether a release after a menu bar press is dropped: only one over the bar itself is, since
/// HIToolbox would open a menu of its own for it. One over the open menu chooses an item.
fn release_dropped(menubar: Rect, point: Point) -> bool {
    (menubar.origin.x..menubar.origin.x + menubar.size.width).contains(&point.x)
        && (menubar.origin.y..menubar.origin.y + menubar.size.height).contains(&point.y)
}

/// The click a menu bar press or release stands for when it goes to no window: a single left
/// click, the button down for the press and up for the release.
const fn outside_click_event(event: InputEvent, down: bool) -> InputEvent {
    let left = MouseButton::Left.mask();
    let mut snapshot = event.snapshot;
    snapshot.click_count = 1;
    snapshot.buttons = if down {
        snapshot.buttons | left
    } else {
        snapshot.buttons & !left
    };
    InputEvent {
        wid: WindowId::NONE,
        action: InputAction::Button {
            button: MouseButton::Left,
            down,
        },
        snapshot,
        ..event
    }
}

/// How long the pointer must stay on another title before its menu replaces the open one.
const HOVER_SWITCH_DELAY: std::time::Duration = std::time::Duration::from_millis(40);

/// Debug-only record of what became of one input event, for
/// `SUGARPLUM_LOG=sugarplum_skylight::input_trace=debug`.
fn trace_input(event: &InputEvent, point: Point, relative: Point, outcome: &str) {
    tracing::debug!(
        target: "sugarplum_skylight::input_trace",
        wid = event.wid.0,
        action = ?event.action,
        x = point.x,
        y = point.y,
        relative_x = relative.x,
        relative_y = relative.y,
        buttons = event.snapshot.buttons,
        outcome,
        "input"
    );
}

/// A shape's rectangle as whole desktop points covering all of it.
fn background_rect(rect: Rect) -> DesktopRect {
    let (left, top) = (rect.origin.x.floor(), rect.origin.y.floor());
    let (right, bottom) = (
        (rect.origin.x + rect.size.width).ceil(),
        (rect.origin.y + rect.size.height).ceil(),
    );
    DesktopRect::new(
        left as i32,
        top as i32,
        (right - left).max(0.0) as u32,
        (bottom - top).max(0.0) as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::{DesktopPoint, InputSnapshot, Modifiers};

    fn bar() -> Rect {
        Rect {
            origin: Point { x: 0.0, y: 0.0 },
            size: sugarplum_sys::darwin::Size {
                width: 800.0,
                height: 24.0,
            },
        }
    }

    #[test]
    fn release_over_the_bar_is_dropped_and_over_the_menu_is_not() {
        assert!(release_dropped(bar(), Point { x: 100.0, y: 10.0 }));
        assert!(!release_dropped(bar(), Point { x: 100.0, y: 60.0 }));
    }

    #[test]
    fn synthetic_clicks_are_single_left_clicks() {
        let motion = InputEvent {
            wid: WindowId(5),
            owner: ConnectionId(1),
            position: DesktopPoint::new(1, 2),
            window_position: DesktopPoint::new(1, 2),
            modifiers: Modifiers::empty(),
            action: InputAction::Motion,
            snapshot: InputSnapshot::default(),
        };
        let down = outside_click_event(motion, true);
        assert_eq!(down.wid, WindowId::NONE);
        assert_eq!(down.snapshot.click_count, 1);
        assert_eq!(down.snapshot.buttons, MouseButton::Left.mask());
        let up = outside_click_event(down, false);
        assert_eq!((up.snapshot.click_count, up.snapshot.buttons), (1, 0));
    }
}
