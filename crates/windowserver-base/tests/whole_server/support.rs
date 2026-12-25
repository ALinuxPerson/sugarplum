//! The server, its clients and their messages, for the tests of every module.

use std::cell::RefCell;

use color::Rgba8;
use rustc_hash::FxHashMap;
use sugarplum_models::{
    BackingType, ConnectionId, DesktopLength, DesktopPoint, DesktopRect, DesktopSize, DisplayScale,
    EvdevCode, EventMask, FrontOptions, HostTime, MenuBarRecord, MenuBarRect, MouseButton,
    OrderPlace, Pid, PixelSize, Seq, Stride, WindowId, WindowLevel, XkbKeycode,
};
use sugarplum_protocol::{
    ClientMessage, Connected, Geometry, Header, InputEvent, Reply, ServerMessage,
};
use sugarplum_windowserver_base::{Backings, Config, Effects, Input, WindowKey, WindowServer};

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
        keyboard_layout: "us".to_string(),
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

/// A client socket and the process behind it.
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

/// Send a message that asks for no reply.
pub(crate) fn send(server: &mut Server, client: Client, message: ClientMessage) -> Effects {
    let header = Header {
        pid: client.pid,
        seq: Seq::default(),
    };
    server.handle(client.id, header, message, &[])
}

/// Send a request and return its reply, skipping events.
pub(crate) fn exchange(server: &mut Server, client: Client, message: ClientMessage) -> Reply {
    let header = Header {
        pid: client.pid,
        seq: Seq(42),
    };
    server
        .handle(client.id, header, message, &[])
        .deliveries
        .into_iter()
        .find_map(|delivery| match delivery.message {
            ServerMessage::Reply(reply) | ServerMessage::FrameReply(reply) => {
                assert_eq!((delivery.to, delivery.pid), (client.id, client.pid));
                assert_eq!(reply.seq(), Seq(42));
                Some(reply)
            }
            _ => None,
        })
        .expect("a reply")
}

pub(crate) fn connect(server: &mut Server, pid: u32) -> (Client, Connected) {
    let client = open(server, pid);
    let connected = exchange(server, client, ClientMessage::Connect)
        .body()
        .expect("connected");
    (client, connected)
}

pub(crate) fn geometry(
    server: &mut Server,
    client: Client,
    message: ClientMessage,
) -> Option<Geometry> {
    exchange(server, client, message).body()
}

pub(crate) const fn rect(x: i32, y: i32, width: u32, height: u32) -> DesktopRect {
    DesktopRect::new(x, y, width, height)
}

pub(crate) const fn create(wid: u32, width: u32, height: u32) -> ClientMessage {
    ClientMessage::Create {
        wid: WindowId(wid),
        rect: rect(0, 0, width, height),
        backing_type: BackingType::Retained,
    }
}

pub(crate) const fn flush(wid: u32, width: u32, height: u32) -> ClientMessage {
    ClientMessage::Flush {
        wid: WindowId(wid),
        size: PixelSize::new(width, height),
        stride: Stride(0),
        generation: 1,
        frame: 1,
    }
}

pub(crate) const fn status_item(wid: u32, registered: bool) -> ClientMessage {
    ClientMessage::StatusItem {
        wid: WindowId(wid),
        registered,
    }
}

pub(crate) const fn move_to(wid: u32, x: i32, y: i32) -> ClientMessage {
    ClientMessage::Move {
        wid: WindowId(wid),
        origin: DesktopPoint::new(x, y),
    }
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
        let _ = send(
            server,
            client,
            request_front(client.pid, FrontOptions::empty()),
        );
    }
    key
}

pub(crate) const fn request_front(target: Pid, options: FrontOptions) -> ClientMessage {
    ClientMessage::ActivatePid { target, options }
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
    let wid = geometry(server, client, create(0, width, height))
        .expect("created")
        .wid;
    let origin = bounds.origin;
    geometry(server, client, move_to(wid.0, origin.x, origin.y)).expect("moved");
    let title = ClientMessage::Title {
        wid,
        title: title.to_string(),
    };
    for message in [
        title,
        ClientMessage::Level { wid, level },
        flush(
            wid.0,
            width * server.display().scale_factor(),
            height * server.display().scale_factor(),
        ),
    ] {
        let _ = send(server, client, message);
    }
    server.mark_presented((client.pid, wid));
    (client.pid, wid)
}

/// The input events in `fx` with their recipients.
pub(crate) fn inputs(fx: &Effects) -> Vec<(ConnectionId, InputEvent)> {
    fx.deliveries
        .iter()
        .filter_map(|delivery| match delivery.message {
            ServerMessage::Input(event) => Some((delivery.to, event)),
            _ => None,
        })
        .collect()
}

/// Set an app's background mask without a shape, as HIToolbox does when menu tracking starts.
pub(crate) fn set_background_mask(server: &mut Server, client: Client, mask: EventMask) -> Effects {
    let message = ClientMessage::BackgroundEvents {
        cid: ConnectionId(7),
        mask,
        keep_shape: true,
        len: 0,
    };
    let header = Header {
        pid: client.pid,
        seq: Seq::default(),
    };
    server.handle(client.id, header, message, &[])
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
    fx.deliveries
        .iter()
        .filter_map(|delivery| match delivery.message {
            ServerMessage::AppActivate { active } => Some((delivery.to, active)),
            _ => None,
        })
        .collect()
}

pub(crate) const fn order(
    client: Client,
    window: WindowKey,
    place: OrderPlace,
) -> (Client, ClientMessage) {
    let message = ClientMessage::Order {
        wid: window.1,
        place,
        relative_to: WindowId::NONE,
    };
    (client, message)
}

pub(crate) fn run(server: &mut Server, (client, message): (Client, ClientMessage)) -> Effects {
    send(server, client, message)
}

pub(crate) fn key_event(code: u32, down: bool) -> Input {
    Input::Key {
        code: XkbKeycode::from(EvdevCode(code)),
        down,
    }
}

/// An app's `SLSSetMenuBars` with its image window, and a highlight at `highlight` if it has a menu open.
pub(crate) fn menu_bars(image: WindowKey, highlight: Option<f32>) -> ClientMessage {
    ClientMessage::MenuBars(MenuBarRecord {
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
    })
}

pub(crate) fn highlight_x(server: &Server) -> Option<f32> {
    server.menu_bar().highlight.map(|rect| rect.x)
}

/// Two apps with overlapping windows, B on top and active: A at (0, 100), B at (100, 100).
pub(crate) fn two_apps() -> (Server, Client, Client, WindowKey, WindowKey) {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    let a_window = add_window(&mut server, a, "A", normal, rect(0, 100, 200, 200));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 200, 200));
    assert_eq!(server.active_pid(), Some(b.pid));
    (server, a, b, a_window, b_window)
}
