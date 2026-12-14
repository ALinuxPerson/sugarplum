//! IPC delivery and the process-wide SkyLight runtime.

use crate::{Client, appkit, event, input::Input, keyboard, window};
use a4d_base::{
    APP_POLICY_REGULAR, APP_POLICY_UI_ELEMENT, AquaIpcMsg, OP_ACTIVATE_PID, OP_APP_ACTIVATE,
    OP_KEYBOARD_LAYOUT, OP_POINTER_MOTION, OP_POINTER_STATE, input::InputSnapshot,
};
use a4d_sys::darwin::{self, Point};
use std::sync::{Mutex, Once, OnceLock};

static CLIENT: Mutex<Client> = Mutex::new(Client::new());
static INPUT: Mutex<Input> = Mutex::new(Input::new());
static DISPLAY_INIT: Once = Once::new();
static DIRECT: OnceLock<bool> = OnceLock::new();

pub fn initialize() {
    DISPLAY_INIT.call_once(|| {
        tracing::info!(
            width = crate::display::DISPLAY.width,
            height = crate::display::DISPLAY.height,
            "virtual display backend initialized"
        )
    });
}

pub fn send(message: AquaIpcMsg) {
    initialize();
    CLIENT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .send(message, receive, appkit::open_application, app_policy);
}

pub fn main_connection_id() -> u32 {
    initialize();
    CLIENT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .register(receive, appkit::open_application, app_policy)
        .unwrap_or(0)
}

pub(crate) fn request(message: AquaIpcMsg) -> Option<AquaIpcMsg> {
    initialize();
    let mut client = CLIENT.lock().unwrap_or_else(|poison| poison.into_inner());
    client.register(receive, appkit::open_application, app_policy)?;
    client.request(message, receive, appkit::open_application, app_policy)
}

pub(crate) fn request_spaces(payload: &[u8]) -> Option<(AquaIpcMsg, Vec<u8>)> {
    initialize();
    let mut client = CLIENT.lock().unwrap_or_else(|poison| poison.into_inner());
    client.register(receive, appkit::open_application, app_policy)?;
    let mut message = AquaIpcMsg::new(a4d_base::OP_SPACES);
    message.w = payload.len() as u32;
    let (reply, bytes) = client.request_payload(
        message,
        payload,
        receive,
        appkit::open_application,
        app_policy,
    )?;
    (reply.op == a4d_base::OP_SPACES_REPLY).then_some((reply, bytes))
}

/// `OP_APP_POLICY` argument: UI-element and background-only apps are never activated by launching.
fn app_policy() -> i32 {
    let ui_element = a4d_sys::cf::main_bundle_flag("LSUIElement")
        || a4d_sys::cf::main_bundle_flag("LSBackgroundOnly");
    if ui_element {
        APP_POLICY_UI_ELEMENT
    } else {
        APP_POLICY_REGULAR
    }
}

fn receive(message: AquaIpcMsg) {
    match message.op {
        a4d_base::OP_STATUS_FRAME => return window::status_frame(message),
        a4d_base::OP_REPLY_FRAME => return window::apply_geometry(message),
        OP_APP_ACTIVATE => {
            request_activation(message.arg0 != 0);
            return;
        }
        OP_KEYBOARD_LAYOUT => {
            request_layout(message.text_str());
            return;
        }
        _ => {}
    }
    let point = Point {
        x: message.x.into(),
        y: message.y.into(),
    };
    let Some(bounds) = window::input_bounds(message.wid) else {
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
        direct_input(message, relative.x, bounds.size.height - relative.y);
    } else {
        let (data, dragging) = input(message, relative, true);
        if data.as_ref().is_some_and(|event| event.kind == 1) && window::is_menubar(message.wid) {
            on_main(move || appkit::track_menu(point), false);
            return;
        }
        if let Some(data) = data
            && event::enqueue(data)
            && (message.op != OP_POINTER_MOTION || dragging)
        {
            appkit::schedule_repaint();
        }
    }
}

fn input(
    message: AquaIpcMsg,
    point: Point,
    native: bool,
) -> (Option<crate::input::EventData>, bool) {
    let snapshot = InputSnapshot::read(&message);
    let data = INPUT
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .build(message, point, snapshot, native);
    (data, snapshot.buttons != 0)
}

pub fn pointer_position() -> Option<Point> {
    let reply = request(AquaIpcMsg::new(OP_POINTER_STATE))?;
    Some(Point {
        x: reply.x.into(),
        y: reply.y.into(),
    })
}

pub fn button_pressed(button: u32) -> bool {
    button < a4d_base::input::MOUSE_BUTTON_COUNT as u32
        && request(AquaIpcMsg::new(OP_POINTER_STATE))
            .is_some_and(|reply| InputSnapshot::read(&reply).is_pressed(button))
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

pub fn direct_input(message: AquaIpcMsg, x: f64, y: f64) {
    let relative = Point { x, y };
    on_main(
        move || {
            let (data, dragging) = input(message, relative, false);
            if let Some(data) = data
                && appkit::deliver(&data, message.wid)
                && (message.op != OP_POINTER_MOTION || dragging)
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

pub fn activate_pid(target_pid: u32) {
    send(AquaIpcMsg {
        magic: 0,
        op: OP_ACTIVATE_PID,
        wid: 0,
        pid: 0,
        x: 0,
        y: 0,
        w: 0,
        h: 0,
        arg0: target_pid as i32,
        seq: 0,
        text: [0; 24],
    });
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
