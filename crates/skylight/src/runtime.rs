//! IPC delivery and the requests that don't belong to a window.

use crate::client::{self, Delivery, Host};
use crate::{SkyLight, appkit, keyboard, lock, space};
use sugarplum_models::{
    ConnectionId, DesktopRect, DisplayConfig, EventMask, FrontOptions, GroupOrdering, ModifierKey,
    MouseButton, Pid, WindowId,
};
use sugarplum_protocol::background;
use sugarplum_protocol::{
    AppPolicy, BackgroundMask, ClientMessage, InputAction, InputEvent, PointerState, ReplyBody,
    ServerMessage,
};
use sugarplum_sys::darwin::{self, Point, Rect, RunLoopModes};

impl Host for &'static SkyLight {
    fn receive(self, message: ServerMessage) {
        self.handle_message(message);
    }

    fn open_application(self) {
        appkit::open_application();
    }

    /// UI-element and background-only apps never own the menu bar, though they can be the front
    /// app.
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
        // After the write: a query that read the cache epoch before this point may have sent its
        // request ahead of the message, and its reply must not be kept.
        lock(&self.client).send(self, message.clone());
        lock(&self.windows).invalidate(&message);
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
        let sent = message.clone();
        let delivery = client::exchange(&self.client, |client| {
            client.register(self)?;
            client.start(self, message, payload)
        });
        // After the reply, for the reason given in `send`.
        lock(&self.windows).invalidate(&sent);
        delivery
    }

    /// Runs on the IPC reader thread, so it takes only leaf locks. See the lock
    /// order on [`SkyLight`].
    fn handle_message(&'static self, message: ServerMessage) {
        let event = match message {
            ServerMessage::InputState { buttons, modifiers } => {
                tracing::debug!(
                    target: "sugarplum_skylight::input_trace",
                    buttons = buttons.bits(),
                    modifiers = modifiers.bits(),
                    "input state"
                );
                return self.input_state.set(buttons, modifiers);
            }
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
            | ServerMessage::OrderingGroup { .. }
            | ServerMessage::Screenshot { .. }
            | ServerMessage::MachReply { .. }
            | ServerMessage::MachMemoryCreate { .. }
            | ServerMessage::MachMemoryWrite { .. }
            | ServerMessage::MachMemoryRead { .. }
            | ServerMessage::MachMemoryDestroy { .. }
            | ServerMessage::FrameAccepted { .. }
            | ServerMessage::WindowGone { .. }
            | ServerMessage::MachWake { .. }
            | ServerMessage::WindowList { .. } => return,
        };
        let point = Point {
            x: event.position.x.into(),
            y: event.position.y.into(),
        };
        // A window of this process is located by its own bounds. Any other window, which a
        // background event can be for, is located by where WindowServer put the pointer in it.
        let local = self
            .input_bounds(event.wid)
            .filter(|_| event.wid != WindowId::NONE);
        let relative = local.map_or(
            Point {
                x: event.window_position.x.into(),
                y: event.window_position.y.into(),
            },
            |bounds| Point {
                x: point.x - f64::from(bounds.origin.x),
                y: point.y - f64::from(bounds.origin.y),
            },
        );
        let data = lock(&self.input).build(event, relative);
        // The app may change its layers in response, so look again soon.
        self.reset_observer_backoff();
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
                || !event.snapshot.buttons.is_empty()
                || self.menu_tracking())
        {
            self.schedule_repaint();
        }
    }

    /// Ask WindowServer for the events in `mask` while the pointer is over
    /// `shape`, or over the shape already set if `shape` is `None`. An empty
    /// mask clears them.
    pub fn set_background_events(
        &'static self,
        cid: u32,
        mask: EventMask,
        shape: Option<Vec<Rect>>,
    ) {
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

    /// The mask WindowServer has for `cid`, empty if it has none.
    pub fn background_event_mask(&'static self, cid: u32) -> EventMask {
        self.request::<BackgroundMask>(ClientMessage::BackgroundMask { cid })
            .map_or(EventMask::empty(), |reply| reply.mask)
    }

    /// Where WindowServer's pointer is.
    pub fn pointer_position(&'static self) -> Option<Point> {
        let state: PointerState = self.request(ClientMessage::PointerState)?;
        Some(Point {
            x: state.position.x.into(),
            y: state.position.y.into(),
        })
    }

    /// Whether WindowServer's pointer is holding `button`, as of the last state it pushed.
    pub fn button_pressed(&self, button: MouseButton) -> bool {
        self.input_state.button_pressed(button)
    }

    /// Whether WindowServer's session has `key` down (Caps Lock: on), as of the last state it pushed.
    pub fn modifier_active(&self, key: ModifierKey) -> bool {
        self.input_state.modifier_active(key)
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

    /// Ask WindowServer to make an app the front app (`_SLPSSetFrontProcessWithOptions`), this one
    /// or another. WindowServer answers with an activation for the app, which is what changes it.
    pub fn activate_pid(&'static self, target: Pid, options: FrontOptions) {
        self.send(ClientMessage::ActivatePid { target, options });
    }

    /// Attach `child` to `parent`'s ordering group (`SLSAddWindowToWindowOrderingGroup`). WindowServer
    /// keeps the groups.
    pub fn add_to_ordering_group(
        &'static self,
        parent: WindowId,
        child: WindowId,
        ordering: GroupOrdering,
    ) {
        self.send(ClientMessage::AddToOrderingGroup {
            parent,
            child,
            ordering,
        });
    }

    /// Take a window out of the ordering group it is attached to (`SLSRemoveFromOrderingGroup`).
    pub fn remove_from_ordering_group(&'static self, id: WindowId) {
        self.send(ClientMessage::RemoveFromOrderingGroup { wid: id });
    }

    /// The windows attached under `id`, in group order (`SLSCopyWindowGroup`). Empty without a reply.
    pub fn ordering_group(&'static self, id: WindowId) -> Vec<WindowId> {
        match self.exchange(ClientMessage::CopyOrderingGroup { wid: id }, &[]) {
            Some((ServerMessage::OrderingGroup { .. }, bytes)) => bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&word| WindowId(u32::from_le_bytes(word)))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Complete the click activation WindowServer deferred for a window of this app
    /// (`SLSDoDeferredOrdering`).
    pub fn do_deferred_ordering(&'static self, id: WindowId) {
        self.send(ClientMessage::DeferredOrdering { wid: id });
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
        buttons = event.snapshot.buttons.bits(),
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
