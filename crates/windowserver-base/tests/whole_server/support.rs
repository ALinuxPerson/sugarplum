//! The server, its clients and what they do, for the tests of every module.

use std::cell::RefCell;

use color::Rgba8;
use rustc_hash::FxHashMap;
use sugarplum_models::{
    BufferGeneration, ConnectionId, DesktopLength, DesktopPoint, DesktopRect, DesktopSize,
    DisplayScale, EvdevCode, EventMask, FrameNumber, FrontOptions, HostTime, MenuBarRecord,
    MenuBarRect, MouseButton, OrderPlace, Pid, PixelSize, StatusItemRegistration, Stride, WindowId,
    WindowLevel, XkbKeycode,
};
use sugarplum_windowserver_base::{
    BackgroundRegion, Backings, Config, Effects, Event, Input, InputEvent, WindowKey, WindowServer,
};

/// A time that only matters by its order among a test's others: `nanos` nanoseconds on the host's clock.
pub(crate) const fn at(nanos: u64) -> HostTime {
    HostTime::from_nanos(nanos)
}

/// Window pixels held in memory. A test stages a window's next frame, and the
/// server maps it on the flush, as it would an app's shared memory.
#[derive(Default)]
pub(crate) struct Memory {
    pub(crate) staged: RefCell<FxHashMap<WindowKey, Vec<u8>>>,
    pub(crate) mapped: FxHashMap<WindowKey, Vec<u8>>,
}

impl Backings for Memory {
    fn map(&mut self, key: WindowKey) {
        if let Some(pixels) = self.staged.get_mut().remove(&key) {
            self.mapped.insert(key, pixels);
        }
    }

    fn unmap(&mut self, key: WindowKey) {
        self.mapped.remove(&key);
    }

    fn store(&mut self, _: WindowKey, _: sugarplum_models::PixelSize, _: u32, _: &[u8]) {}

    fn pixels(&self, key: WindowKey) -> Option<&[u8]> {
        self.mapped.get(&key).map(Vec::as_slice)
    }
}

pub(crate) type Server = WindowServer<Memory>;

pub(crate) fn server_with_scale(width: u32, height: u32, scale: u32) -> Server {
    let config = Config {
        desktop: DesktopSize::new(width, height),
        scale: DisplayScale::new(scale),
        hotkeys: false,
    };
    WindowServer::new(config, Memory::default())
}

pub(crate) fn server_with_size(width: u32, height: u32) -> Server {
    server_with_scale(width, height, 1)
}

pub(crate) fn server() -> Server {
    server_with_size(1280, 800)
}

/// A connection and its process.
#[derive(Clone, Copy)]
pub(crate) struct Client {
    pub(crate) id: ConnectionId,
    pub(crate) pid: Pid,
}

pub(crate) fn open(server: &mut Server, pid: u32) -> Client {
    Client {
        id: server.connect().unwrap(),
        pid: Pid(pid),
    }
}

/// Call the server and return what that led to.
pub(crate) fn act(server: &mut Server, call: impl FnOnce(&mut Server, &mut Effects)) -> Effects {
    let mut fx = Effects::default();
    call(server, &mut fx);
    fx
}

pub(crate) fn connect(server: &mut Server, pid: u32) -> Client {
    let client = open(server, pid);
    assert!(server.register(client.id, client.pid));
    client
}

pub(crate) const fn rect(x: i32, y: i32, width: u32, height: u32) -> DesktopRect {
    DesktopRect::new(x, y, width, height)
}

pub(crate) fn create(server: &mut Server, client: Client, width: u32, height: u32) -> WindowKey {
    create_at(server, client, rect(0, 0, width, height))
}

pub(crate) fn create_at(server: &mut Server, client: Client, bounds: DesktopRect) -> WindowKey {
    let mut fx = Effects::default();
    let wid = server.create_window(client.id, client.pid, bounds, &mut fx);
    (client.pid, wid.expect("created"))
}

/// Tell the server of a new frame. Returns whether the screen changed.
pub(crate) fn flush(server: &mut Server, window: WindowKey, width: u32, height: u32) -> bool {
    server.flush_window(
        window,
        PixelSize::new(width, height),
        Stride(0),
        BufferGeneration(1),
        FrameNumber(1),
    )
}

/// Register a status item that asks for nothing special.
pub(crate) fn status_item(server: &mut Server, client: Client, item: WindowKey) -> Effects {
    act(server, |server, fx| {
        server.register_status_item(client.id, item, StatusItemRegistration::default(), fx);
    })
}

pub(crate) fn move_to(server: &mut Server, window: WindowKey, x: i32, y: i32) -> Effects {
    act(server, |server, fx| {
        server.move_window(window, DesktopPoint::new(x, y), fx);
    })
}

pub(crate) fn set_level(server: &mut Server, window: WindowKey, level: WindowLevel) -> Effects {
    act(server, |server, fx| {
        server.set_window_level(window, level, fx);
    })
}

pub(crate) fn release(server: &mut Server, window: WindowKey) -> Effects {
    act(server, |server, fx| server.release_window(window, fx))
}

pub(crate) const fn key(pid: u32, wid: u32) -> WindowKey {
    (Pid(pid), WindowId(wid))
}

/// Open a presented window on top, as an app does, and the app's first one asks to be the front
/// app, as its LaunchServices check-in does (`SLPSSetFrontProcess` with its own PSN). Nothing
/// else activates an app.
pub(crate) fn add_window(
    server: &mut Server,
    client: Client,
    title: &str,
    level: WindowLevel,
    bounds: DesktopRect,
) -> WindowKey {
    let first = server.front_window_for(client.pid).is_none();
    let key = add_window_quietly(server, client, title, level, bounds);
    if first && i32::from(level) < i32::from(WindowLevel::Dock) {
        let _ = request_front(server, client, client.pid, FrontOptions::empty());
    }
    key
}

pub(crate) fn request_front(
    server: &mut Server,
    client: Client,
    target: Pid,
    options: FrontOptions,
) -> Effects {
    act(server, |server, fx| {
        server.request_activation(client.pid, target, options, fx);
    })
}

/// Open a presented window on top without asking for anything else.
pub(crate) fn add_window_quietly(
    server: &mut Server,
    client: Client,
    title: &str,
    level: WindowLevel,
    bounds: DesktopRect,
) -> WindowKey {
    let DesktopSize { width, height, .. } = bounds.size;
    let window = create(server, client, width, height);
    let _ = move_to(server, window, bounds.origin.x, bounds.origin.y);
    let _ = act(server, |server, fx| {
        server.set_window_title(window, title.to_string(), fx);
    });
    let _ = set_level(server, window, level);
    let scale = server.display().scale_factor();
    flush(server, window, width * scale, height * scale);
    server.mark_presented(window);
    let _ = order(server, window, OrderPlace::Above);
    window
}

/// The input events in `fx` with their recipients.
pub(crate) fn inputs(fx: &Effects) -> Vec<(ConnectionId, InputEvent)> {
    fx.events
        .iter()
        .filter_map(|event| match *event {
            Event::Input { to, event, .. } => Some((to, event)),
            _ => None,
        })
        .collect()
}

/// Set an app's background mask without a shape, as HIToolbox does when menu tracking starts.
pub(crate) fn set_background_mask(server: &mut Server, client: Client, mask: EventMask) -> Effects {
    set_background(server, client, mask, None)
}

/// Set an app's background events. Without `rects` it keeps the shape it has, if any.
pub(crate) fn set_background(
    server: &mut Server,
    client: Client,
    mask: EventMask,
    rects: Option<&[DesktopRect]>,
) -> Effects {
    act(server, |server, fx| {
        let region = rects.map(|rects| BackgroundRegion::Rects(rects.to_vec()));
        server.set_background(client.id, mask, region, fx);
    })
}

pub(crate) fn move_pointer(server: &mut Server, x: i32, y: i32, time: HostTime) -> Effects {
    server.input(Input::Motion(DesktopPoint::new(x, y)), time)
}

/// The mask HIToolbox sets while it tracks a menu: mouse downs and ups, drags and moves.
pub(crate) const TRACKING_MASK: EventMask = EventMask::from_bits_retain(0x0240_00fe);

pub(crate) fn events_to(fx: &Effects, to: ConnectionId) -> Vec<InputEvent> {
    inputs(fx)
        .into_iter()
        .filter(|&(recipient, _)| recipient == to)
        .map(|(_, event)| event)
        .collect()
}

pub(crate) const fn left(down: bool) -> Input {
    Input::Button {
        code: MouseButton::Left.evdev(),
        down,
    }
}

/// Who was told it gained or lost activation in `fx`: `(connection, active)`.
pub(crate) fn activations(fx: &Effects) -> Vec<(ConnectionId, bool)> {
    fx.events
        .iter()
        .filter_map(|event| match *event {
            Event::AppActivation { to, active, .. } => Some((to, active)),
            _ => None,
        })
        .collect()
}

pub(crate) fn order(server: &mut Server, window: WindowKey, place: OrderPlace) -> Effects {
    order_against(server, window, place, WindowId::NONE)
}

pub(crate) fn order_against(
    server: &mut Server,
    window: WindowKey,
    place: OrderPlace,
    relative: WindowId,
) -> Effects {
    act(server, |server, fx| {
        server.order_window(window, place, relative, fx);
    })
}

pub(crate) fn key_event(code: u32, down: bool) -> Input {
    Input::Key {
        code: XkbKeycode::from(EvdevCode(code)),
        down,
    }
}

/// What an app says of its menu bar with its image window, and a highlight at `highlight` if it has a menu open.
pub(crate) fn menu_bars(image: WindowKey, highlight: Option<f32>) -> MenuBarRecord {
    MenuBarRecord {
        image_window: image.1,
        available_space: Some(DesktopLength::new(758)),
        highlight: highlight.map(|x| MenuBarRect {
            x,
            y: 0.0,
            width: 50.0,
            height: 24.0,
        }),
        tint: Some(Rgba8::from_u8_array([0, 112, 245, 255])),
        ..MenuBarRecord::default()
    }
}

pub(crate) fn set_menu_bar(server: &mut Server, client: Client, record: MenuBarRecord) -> Effects {
    act(server, |server, fx| {
        server.set_menu_bar(client.id, client.pid, record, fx);
    })
}

pub(crate) fn highlight_x(server: &Server) -> Option<f32> {
    server.menu_bar().highlight.map(|rect| rect.x)
}

/// Two apps with overlapping windows, B on top and active: A at (0, 100), B at (100, 100).
pub(crate) fn two_apps() -> (Server, Client, Client, WindowKey, WindowKey) {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    let a_window = add_window(&mut server, a, "A", normal, rect(0, 100, 200, 200));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 200, 200));
    assert_eq!(server.active_pid(), Some(b.pid));
    (server, a, b, a_window, b_window)
}
