//! IPC delivery and the process-wide SkyLight runtime.

use crate::{Client, appkit, event, input::Input, keyboard, window};
use a4d_base::{
    AquaIpcMsg, DisplayConfig,
    protocol::{
        AppPolicy, ClientMessage, InputAction, InputEvent, PointerState, ReplyBody, ServerMessage,
    },
};
use a4d_sys::darwin::{self, Point};
use std::sync::{Mutex, OnceLock};

static CLIENT: Mutex<Client> = Mutex::new(Client::new());
static INPUT: Mutex<Input> = Mutex::new(Input::new());
static DIRECT: OnceLock<bool> = OnceLock::new();

pub fn display_config() -> DisplayConfig {
    let mut client = CLIENT.lock().unwrap_or_else(|poison| poison.into_inner());
    client.register(receive, appkit::open_application, app_policy);
    client.display.unwrap_or_default()
}

pub fn send(message: ClientMessage) {
    CLIENT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .send(message, receive, appkit::open_application, app_policy);
}

pub fn main_connection_id() -> u32 {
    CLIENT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .register(receive, appkit::open_application, app_policy)
        .unwrap_or(0)
}

pub(crate) fn request<R: ReplyBody>(message: ClientMessage) -> Option<R> {
    let mut client = CLIENT.lock().unwrap_or_else(|poison| poison.into_inner());
    client.register(receive, appkit::open_application, app_policy)?;
    client.request(message, receive, appkit::open_application, app_policy)
}

/// Send a Spaces request. Returns the reply's status and payload.
pub(crate) fn request_spaces(payload: &[u8]) -> Option<(i32, Vec<u8>)> {
    let mut client = CLIENT.lock().unwrap_or_else(|poison| poison.into_inner());
    client.register(receive, appkit::open_application, app_policy)?;
    let message = ClientMessage::Spaces {
        len: payload.len() as u32,
    };
    match client.request_payload(
        message,
        payload,
        receive,
        appkit::open_application,
        app_policy,
    )? {
        (ServerMessage::SpacesReply { status, .. }, bytes) => Some((status, bytes)),
        _ => None,
    }
}

/// UI-element and background-only apps are never activated by launching.
fn app_policy() -> AppPolicy {
    let ui_element = a4d_sys::cf::main_bundle_flag("LSUIElement")
        || a4d_sys::cf::main_bundle_flag("LSBackgroundOnly");
    if ui_element {
        AppPolicy::UiElement
    } else {
        AppPolicy::Regular
    }
}

fn receive(message: ServerMessage) {
    let event = match message {
        ServerMessage::StatusFrame(geometry) => return window::status_frame(geometry),
        ServerMessage::FrameReply(reply) => {
            if let Some(geometry) = reply.body() {
                window::apply_geometry(geometry);
            }
            return;
        }
        ServerMessage::AppActivate { active } => return request_activation(active),
        ServerMessage::KeyboardLayout { name } => return request_layout(name),
        ServerMessage::Input(event) => event,
        ServerMessage::Reply(_)
        | ServerMessage::SpacesReply { .. }
        | ServerMessage::Screenshot { .. } => return,
    };
    let point = Point {
        x: event.x.into(),
        y: event.y.into(),
    };
    let Some(bounds) = window::input_bounds(event.wid) else {
        return;
    };
    let relative = Point {
        x: point.x - bounds.origin.x,
        y: point.y - bounds.origin.y,
    };
    let direct = *DIRECT.get_or_init(|| {
        let direct =
            std::env::var_os("A4D_SKYLIGHT_EVENT_PATH").is_some_and(|value| value == "direct");
        tracing::info!(
            path = if direct { "direct" } else { "native" },
            "selected event path"
        );
        direct
    });
    if direct {
        deliver_direct(event, relative.x, bounds.size.height - relative.y);
    } else {
        let (data, dragging) = input(event, relative, true);
        if data.as_ref().is_some_and(|event| event.kind == 1) && window::is_menubar(event.wid) {
            on_main(move || appkit::track_menu(point), false);
            return;
        }
        if let Some(data) = data
            && event::enqueue(data)
            && (event.action != InputAction::Motion || dragging)
        {
            appkit::schedule_repaint();
        }
    }
}

fn input(event: InputEvent, point: Point, native: bool) -> (Option<crate::input::EventData>, bool) {
    let data = INPUT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .build(event, point, native);
    (data, event.snapshot.buttons != 0)
}

pub fn pointer_position() -> Option<Point> {
    let state: PointerState = request(ClientMessage::PointerState)?;
    Some(Point {
        x: state.x.into(),
        y: state.y.into(),
    })
}

pub fn button_pressed(button: u32) -> bool {
    button < a4d_base::input::MOUSE_BUTTON_COUNT as u32
        && request::<PointerState>(ClientMessage::PointerState)
            .is_some_and(|state| state.input.is_pressed(button))
}

pub fn on_main(operation: impl Fn() + Send + 'static, common_modes: bool) {
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    darwin::run_loop_schedule(
        move || {
            tracing::dispatcher::with_default(&dispatch, || darwin::autorelease_pool(&operation));
        },
        common_modes,
    );
}

/// Deliver a raw input frame, as the `aqua_appkit_post_input` export receives it.
pub fn direct_input(frame: AquaIpcMsg, x: f64, y: f64) {
    if let Some(ServerMessage::Input(event)) = ServerMessage::decode(&frame) {
        deliver_direct(event, x, y);
    }
}

fn deliver_direct(event: InputEvent, x: f64, y: f64) {
    let relative = Point { x, y };
    on_main(
        move || {
            let (data, dragging) = input(event, relative, false);
            if let Some(data) = data
                && appkit::deliver(&data, event.wid)
                && (event.action != InputAction::Motion || dragging)
            {
                appkit::schedule_repaint();
            }
        },
        true,
    );
}

pub fn request_activation(active: bool) {
    on_main(move || appkit::activate(active), true);
}

pub fn request_layout(name: String) {
    on_main(
        move || {
            let layout = keyboard::select_layout(&name);
            INPUT
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .set_layout(layout);
        },
        true,
    );
}

pub fn open_application() {
    appkit::open_application();
}

pub fn activate_pid(target: u32) {
    send(ClientMessage::ActivatePid { target });
}

pub fn session_dictionary() -> a4d_sys::cf::Object {
    use a4d_sys::{cf, darwin};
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
