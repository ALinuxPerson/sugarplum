//! IPC delivery and the requests that don't belong to a window.

use crate::client::{self, Delivery, Host};
use crate::{SkyLight, appkit, input, keyboard, lock, space};
use sugarplum_models::env::{self, skylight::EventPath};
use sugarplum_models::{ConnectionId, DisplayConfig, MouseButton, Pid};
use sugarplum_protocol::{
    AppPolicy, ClientMessage, Decode, Frame, InputAction, InputEvent, PointerState, ReplyBody,
    ServerMessage,
};
use sugarplum_sys::coregraphics::EventKind;
use sugarplum_sys::darwin::{self, Point, RunLoopModes};

impl Host for &'static SkyLight {
    fn receive(self, message: ServerMessage) {
        self.handle_message(message);
    }

    fn open_application(self) {
        open_application();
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
        let point = Point {
            x: event.position.x.into(),
            y: event.position.y.into(),
        };
        let Some(bounds) = self.input_bounds(event.wid) else {
            return;
        };
        let relative = Point {
            x: point.x - bounds.origin.x,
            y: point.y - bounds.origin.y,
        };
        let path = *self.event_path.get_or_init(|| {
            let path = env::skylight::event_path();
            tracing::info!(
                path = match path {
                    EventPath::Direct => "direct",
                    EventPath::Native => "native",
                },
                "selected event path"
            );
            path
        });
        if path == EventPath::Direct {
            self.deliver_direct(event, relative.x, bounds.size.height - relative.y);
        } else {
            let (data, dragging) = self.build_event(event, relative, EventPath::Native);
            let pressed = data
                .as_ref()
                .is_some_and(|event| event.kind == EventKind::LeftMouseDown);
            if pressed && self.window_is_menubar(event.wid) {
                on_main(move || self.track_menu(point), RunLoopModes::Default);
                return;
            }
            if let Some(data) = data
                && self.events.enqueue(data)
                && (event.action != InputAction::Motion || dragging)
            {
                self.schedule_repaint();
            }
        }
    }

    fn build_event(
        &self,
        event: InputEvent,
        point: Point,
        path: EventPath,
    ) -> (Option<input::EventData>, bool) {
        let data = lock(&self.input).build(event, point, path);
        (data, event.snapshot.buttons != 0)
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

    /// Deliver a raw input frame, as the `aqua_appkit_post_input` export receives it.
    pub fn direct_input(&'static self, frame: Frame, x: f64, y: f64) {
        if let Ok(ServerMessage::Input(event)) = ServerMessage::decode(&frame) {
            self.deliver_direct(event, x, y);
        }
    }

    fn deliver_direct(&'static self, event: InputEvent, x: f64, y: f64) {
        let relative = Point { x, y };
        on_main(
            move || {
                let (data, dragging) = self.build_event(event, relative, EventPath::Direct);
                if let Some(data) = data
                    && appkit::deliver(&data, event.wid)
                    && (event.action != InputAction::Motion || dragging)
                {
                    self.schedule_repaint();
                }
            },
            RunLoopModes::Common,
        );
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

/// Send the app its open-application event.
pub fn open_application() {
    appkit::open_application();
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
