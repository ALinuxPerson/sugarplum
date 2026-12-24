//! Whole-server behavior, with clients and window pixels held in memory.

use std::cell::RefCell;
use std::time::Duration;

use color::Rgba8;
use rustc_hash::FxHashMap;
use sugarplum_models::{
    BackingType, ConnectionId, DesktopLength, DesktopPoint, DesktopRect, DesktopSize,
    DisplayConfig, DisplayId, DisplayScale, DisplayUuid, DockOrientation, DockReason, EvdevCode,
    EventMask, FrontOptions, GroupOrdering, HostTime, MenuBarRecord, MenuBarRect, Modifiers,
    MouseButton, MouseButtons, OrderPlace, Pid, PixelScale, PixelSize, RefreshRate,
    ScreenshotError, ScreenshotFlags, Seq, SpaceId, SpaceLevel, SpaceMask, SpaceOwner, SpaceType,
    Stride, TransformPlacement, WindowId, WindowLevel, WindowPoint, WindowTags, XkbKeycode,
    activation_tag,
};
use sugarplum_protocol::spaces::{self, Error as SpaceError};
use sugarplum_protocol::transaction::{self, Operation};
use sugarplum_protocol::{
    AppPolicy, ClientMessage, Connected, DockBounds, FadeProperty, Geometry, Header, Hit,
    InputAction, InputEvent, Metadata, PointerState, Reply, ServerMessage,
};
use sugarplum_windowserver_base::{
    Backings, Config, Effects, HitStart, Hotkey, Input, Window, WindowHit, WindowKey, WindowServer,
    WindowTransform,
};

/// A time that only matters by its order among a test's others: `nanos` nanoseconds on the host's clock.
const fn at(nanos: u64) -> HostTime {
    HostTime::from_nanos(nanos)
}

/// Window pixels held in memory. A test stages a window's next frame, and the
/// server maps it on the flush, as it would an app's shared memory.
#[derive(Default)]
struct Memory {
    staged: RefCell<FxHashMap<WindowKey, Vec<u8>>>,
    mapped: FxHashMap<WindowKey, Vec<u8>>,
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

type Server = WindowServer<Memory>;

fn server_with_scale(width: u32, height: u32, scale: u32) -> Server {
    let config = Config {
        desktop: DesktopSize::new(width, height),
        scale: DisplayScale::new(scale),
        keyboard_layout: "us".to_string(),
        hotkeys: false,
    };
    WindowServer::new(config, Memory::default())
}

fn server_with_size(width: u32, height: u32) -> Server {
    server_with_scale(width, height, 1)
}

fn server() -> Server {
    server_with_size(1280, 800)
}

/// A client socket and the process behind it.
#[derive(Clone, Copy)]
struct Client {
    id: ConnectionId,
    pid: Pid,
}

fn open(server: &mut Server, pid: u32) -> Client {
    Client {
        id: server.connect().unwrap(),
        pid: Pid(pid),
    }
}

/// Send a message that asks for no reply.
fn send(server: &mut Server, client: Client, message: ClientMessage) -> Effects {
    let header = Header {
        pid: client.pid,
        seq: Seq::default(),
    };
    server.handle(client.id, header, message, &[])
}

/// Send a request and return its reply, skipping events.
fn exchange(server: &mut Server, client: Client, message: ClientMessage) -> Reply {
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

fn connect(server: &mut Server, pid: u32) -> (Client, Connected) {
    let client = open(server, pid);
    let connected = exchange(server, client, ClientMessage::Connect)
        .body()
        .expect("connected");
    (client, connected)
}

fn geometry(server: &mut Server, client: Client, message: ClientMessage) -> Option<Geometry> {
    exchange(server, client, message).body()
}

fn exchange_space<T: spaces::ReplyValue>(
    server: &mut Server,
    client: Client,
    request: spaces::Request,
) -> Result<T, SpaceError> {
    let payload = spaces::encode(&request).unwrap();
    let header = Header {
        pid: client.pid,
        seq: Seq(43),
    };
    let message = ClientMessage::Spaces {
        len: payload.len() as u32,
    };
    let delivery = server
        .handle(client.id, header, message, &payload)
        .deliveries
        .pop()
        .expect("a reply");
    let ServerMessage::SpacesReply { seq, status, len } = delivery.message else {
        panic!("expected a Spaces reply, got {:?}", delivery.message);
    };
    assert_eq!((seq, delivery.pid), (Seq(43), client.pid));
    assert_eq!(len as usize, delivery.payload.len());
    status?;
    spaces::decode(&delivery.payload)
}

const fn rect(x: i32, y: i32, width: u32, height: u32) -> DesktopRect {
    DesktopRect::new(x, y, width, height)
}

const fn create(wid: u32, width: u32, height: u32) -> ClientMessage {
    ClientMessage::Create {
        wid: WindowId(wid),
        rect: rect(0, 0, width, height),
        backing_type: BackingType::Retained,
    }
}

const fn flush(wid: u32, width: u32, height: u32) -> ClientMessage {
    ClientMessage::Flush {
        wid: WindowId(wid),
        size: PixelSize::new(width, height),
        stride: Stride(0),
        generation: 1,
        frame: 1,
    }
}

const fn status_item(wid: u32, registered: bool) -> ClientMessage {
    ClientMessage::StatusItem {
        wid: WindowId(wid),
        registered,
    }
}

const fn move_to(wid: u32, x: i32, y: i32) -> ClientMessage {
    ClientMessage::Move {
        wid: WindowId(wid),
        origin: DesktopPoint::new(x, y),
    }
}

const fn key(pid: u32, wid: u32) -> WindowKey {
    (Pid(pid), WindowId(wid))
}

/// Open a presented window on top, as an app does, and the app's first one asks to be the front
/// app, as its LaunchServices check-in does (`SLPSSetFrontProcess` with its own PSN). Nothing
/// else activates an app.
fn add_window(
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

const fn request_front(target: Pid, options: FrontOptions) -> ClientMessage {
    ClientMessage::ActivatePid { target, options }
}

/// Open a presented window on top without asking for anything else.
fn add_window_quietly(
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

fn x_of(server: &Server, pid: u32, wid: u32) -> i32 {
    server.window(key(pid, wid)).unwrap().rect().origin.x
}

#[test]
fn clients_share_spaces_and_see_updates_from_other_clients() {
    use spaces::{ManagedDisplay as Layout, Request::*};

    let mut server = server();
    let (a, a_connected) = connect(&mut server, 10);
    let (b, b_connected) = connect(&mut server, 20);
    assert_ne!(a_connected.connection, b_connected.connection);

    let space: SpaceId = exchange_space(&mut server, a, Create(SpaceType::System)).unwrap();
    let ids: Vec<SpaceId> = exchange_space(&mut server, b, List(SpaceMask(7))).unwrap();
    assert_eq!(ids, [SpaceId::USER, space]);

    let name = "Shared Space 🪟".repeat(100);
    let set_name = SetName {
        space,
        name: Some(name.clone()),
    };
    assert_eq!(exchange_space(&mut server, b, set_name), Ok(()));
    assert_eq!(exchange_space(&mut server, a, Name(space)), Ok(Some(name)));
    let level = SpaceLevel(-3);
    assert_eq!(
        exchange_space(&mut server, a, SetLevel { space, level }),
        Ok(())
    );
    assert_eq!(exchange_space(&mut server, b, Level(space)), Ok(level));
    let owner = SpaceOwner(42);
    assert_eq!(
        exchange_space(&mut server, a, AddOwner { space, owner }),
        Ok(())
    );
    assert_eq!(
        exchange_space(&mut server, b, Owners(space)),
        Ok(vec![owner])
    );

    let fullscreen: SpaceId =
        exchange_space(&mut server, b, Create(SpaceType::Fullscreen)).unwrap();
    let layout: Layout = exchange_space(&mut server, a, ManagedDisplay).unwrap();
    assert_eq!(
        layout
            .spaces
            .iter()
            .map(|record| record.id)
            .collect::<Vec<_>>(),
        [SpaceId::USER, fullscreen]
    );
    let set_current = SetCurrent {
        display: layout.identifier,
        space: fullscreen,
    };
    assert_eq!(exchange_space(&mut server, b, set_current), Ok(()));
    let updated: Layout = exchange_space(&mut server, a, ManagedDisplay).unwrap();
    assert_eq!(updated.current, layout.spaces[1]);

    let _ = server.disconnect(a.id);
    assert_eq!(
        exchange_space(&mut server, b, List(SpaceMask(7))),
        Ok(vec![SpaceId::USER, space, fullscreen])
    );
    assert_eq!(exchange_space(&mut server, b, Destroy(space)), Ok(()));
    assert_eq!(
        exchange_space::<()>(&mut server, b, Destroy(space)),
        Err(SpaceError::UnknownSpace)
    );
    assert_eq!(exchange_space(&mut server, b, Destroy(fullscreen)), Ok(()));
    assert_eq!(exchange_space(&mut server, b, Current), Ok(SpaceId::USER));
}

#[test]
fn clients_share_pointer_position_and_buttons_without_a_window() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let pointer = |server: &mut Server, client| -> PointerState {
        exchange(server, client, ClientMessage::PointerState)
            .body()
            .expect("pointer state")
    };
    let button = |button: MouseButton, down| Input::Button {
        code: button.evdev(),
        down,
    };
    server.place_pointer(DesktopPoint::new(640, 400));
    assert!(
        server
            .input(Input::Motion(DesktopPoint::new(150, 200)), at(1_000))
            .moved
    );
    let first = pointer(&mut server, a);
    assert_eq!(first.position, DesktopPoint::new(150, 200));
    assert_eq!(first.input.timestamp, at(1_000));
    let _ = server.input(button(MouseButton::Right, true), at(1_001));
    let _ = server.input(button(MouseButton::Center, true), at(1_002));
    let _ = server.input(button(MouseButton::Right, false), at(1_003));
    for client in [a, b] {
        let reply = pointer(&mut server, client);
        assert_eq!(reply.position, DesktopPoint::new(150, 200));
        assert_eq!(reply.input.timestamp, at(1_003));
        assert!(reply.input.is_pressed(MouseButton::Center));
        assert!(!reply.input.is_pressed(MouseButton::Right));
    }
    let _ = server.input(Input::ReleaseAll, at(1_004));
    assert_eq!(pointer(&mut server, b).input.buttons, MouseButtons::empty());
}

#[test]
fn clients_query_each_others_windows_and_owners() {
    let mut server = server();
    let (a, a_connected) = connect(&mut server, 10);
    let (b, b_connected) = connect(&mut server, 20);
    let (a_id, b_id) = (a_connected.connection, b_connected.connection);
    let a_win = geometry(&mut server, a, create(0, 50, 40)).unwrap().wid;
    let b_win = geometry(&mut server, b, create(0, 50, 40)).unwrap().wid;
    assert_ne!(a_win, b_win);

    let bounds = |wid| ClientMessage::WindowBounds { wid };
    for (client, wid, x) in [(a, a_win, 100), (b, b_win, 200)] {
        let moved = geometry(&mut server, client, move_to(wid.0, x, 0)).unwrap();
        assert_eq!((moved.rect.origin.x, moved.rect.size.width), (x, 50));
        // A frame carrying the window's old origin.
        let _ = send(&mut server, client, flush(wid.0, 50, 40));
        let found = geometry(&mut server, client, bounds(wid)).unwrap().rect;
        assert_eq!(found, rect(x, 0, 50, 40));
        server.mark_presented((client.pid, wid));
    }

    for (client, wid, owner, x) in [(a, b_win, b_id, 200), (b, a_win, a_id, 100)] {
        let found = geometry(&mut server, client, bounds(wid)).unwrap();
        assert_eq!(
            (found.wid, found.rect.origin.x, found.rect.size.width),
            (wid, x, 50)
        );
        let at = ClientMessage::WindowAt {
            point: DesktopPoint::new(x + 10, 10),
        };
        let hit: Hit = exchange(&mut server, client, at).body().unwrap();
        assert_eq!((hit.wid, hit.owner, hit.origin.x), (wid, owner, x));
    }

    let _ = send(&mut server, a, ClientMessage::Release { wid: a_win });
    assert_eq!(geometry(&mut server, a, bounds(a_win)), None);
    let _ = server.disconnect(b.id);
    assert_eq!(geometry(&mut server, a, bounds(b_win)), None);
    let at = ClientMessage::WindowAt {
        point: DesktopPoint::new(210, 0),
    };
    let empty: Hit = exchange(&mut server, a, at).body().unwrap();
    assert_eq!(empty, Hit::default());
}

#[test]
fn server_owns_window_metadata_and_placement() {
    let mut server = server();
    let (owner, owner_connected) = connect(&mut server, 10);
    let (observer, _) = connect(&mut server, 20);
    let request = ClientMessage::Create {
        wid: WindowId::NONE,
        rect: rect(-1, 800, 50, 40),
        backing_type: BackingType::Other(3),
    };
    let created = geometry(&mut server, owner, request).unwrap();
    let wid = created.wid;
    assert_eq!(created.rect.origin, DesktopPoint::new(120, 120));
    let request = ClientMessage::Shape {
        wid,
        rect: rect(700, 600, 60, 30),
        keep_origin: true,
    };
    let shape = geometry(&mut server, owner, request).unwrap();
    assert_eq!(shape.rect, rect(120, 120, 60, 30));

    let mut set = [0; 16];
    set[0] = 0b110;
    set[15] = 0xff;
    let mut clear = [0; 16];
    clear[0] = 0b010;
    let tags = |mask, clear| ClientMessage::WindowTags {
        wid,
        mask: WindowTags(mask),
        clear,
    };
    for request in [
        ClientMessage::Level {
            wid,
            level: WindowLevel::Other(10),
        },
        ClientMessage::Order {
            wid,
            place: OrderPlace::Above,
            relative_to: WindowId::NONE,
        },
        ClientMessage::WindowOpacity { wid, opaque: false },
        ClientMessage::WindowResolution {
            wid,
            resolution: PixelScale::new(1.5),
        },
        tags(set, false),
        tags(clear, true),
    ] {
        let _ = send(&mut server, owner, request);
    }

    // The other connection can inspect the window, but cannot mutate it.
    let opaque = ClientMessage::WindowOpacity { wid, opaque: true };
    let _ = send(&mut server, observer, opaque);
    let movement = move_to(wid.0, 0, 0);
    assert_eq!(geometry(&mut server, observer, movement.clone()), None);
    let query = ClientMessage::WindowMetadata { wid };
    let meta: Metadata = exchange(&mut server, observer, query.clone())
        .body()
        .unwrap();
    let mut expected_tags = [0; 16];
    expected_tags[0] = 4;
    expected_tags[15] = 255;
    assert_eq!(
        meta,
        Metadata {
            wid,
            level: WindowLevel::Other(10),
            backing_type: BackingType::Other(3),
            ordered: true,
            opaque: false,
            owner: owner_connected.connection,
            tags: WindowTags(expected_tags),
            resolution: PixelScale::new(1.5),
        }
    );

    let _ = send(&mut server, owner, status_item(wid.0, true));
    let moved = geometry(&mut server, owner, movement).unwrap();
    assert_eq!(moved.rect.origin, DesktopPoint::new(1220, 0));
    let status: Metadata = exchange(&mut server, observer, query).body().unwrap();
    assert_eq!((status.level, status.ordered), (WindowLevel::Status, true));
}

#[test]
fn a_client_cannot_hold_more_than_its_window_limit() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    for _ in 0..64 {
        assert!(geometry(&mut server, app, create(0, 1, 1)).is_some());
    }
    assert_eq!(geometry(&mut server, app, create(0, 1, 1)), None);
}

#[test]
fn a_socket_stays_bound_to_its_first_process() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let other = Client {
        pid: Pid(11),
        ..app
    };
    let header = Header {
        pid: other.pid,
        seq: Seq(42),
    };
    let fx = server.handle(app.id, header, create(0, 5, 5), &[]);
    assert!(fx.deliveries.is_empty());
    assert!(server.window(key(11, 100)).is_none());
    assert!(!server.identify(app.id, Pid::default()));
    // The refused request did not use up a window number.
    let created = geometry(&mut server, app, create(0, 5, 5)).unwrap();
    assert_eq!(created.wid, WindowId(100));
}

#[test]
fn status_slots_span_clients_and_resist_stale_flushes() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let [a_item, b_item] = [a, b].map(|client| {
        let item = geometry(&mut server, client, create(0, 38, 24))
            .unwrap()
            .wid;
        let _ = send(&mut server, client, status_item(item.0, true));
        item
    });
    let _ = send(&mut server, a, status_item(a_item.0, true));
    assert_eq!(x_of(&server, 10, a_item.0), 1242);
    assert_eq!(x_of(&server, 20, b_item.0), 1204);
    let shape = ClientMessage::Shape {
        wid: a_item,
        rect: rect(0, 0, 48, 24),
        keep_origin: false,
    };
    assert!(geometry(&mut server, a, shape).is_some());
    assert!(!send(&mut server, a, flush(a_item.0, 38, 24)).redraw);
    assert_eq!(x_of(&server, 10, a_item.0), 1232);
    assert_eq!(x_of(&server, 20, b_item.0), 1194);
    let _ = send(&mut server, a, ClientMessage::Release { wid: a_item });
    assert_eq!(x_of(&server, 20, b_item.0), 1242);
    let _ = send(&mut server, b, status_item(b_item.0, false));
    // Out of the menu bar, the window can be moved again.
    let moved = geometry(&mut server, b, move_to(b_item.0, 5, 6)).unwrap();
    assert_eq!(moved.rect.origin, DesktopPoint::new(5, 6));
}

#[test]
fn visible_windows_use_four_tiers() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let (popup, menu, normal) = (
        WindowLevel::PopUpMenu,
        WindowLevel::MainMenu,
        WindowLevel::Normal,
    );
    let square = rect(0, 0, 100, 100);
    let popup = add_window(&mut server, a, "Popup", popup, square);
    let image = add_window(&mut server, a, "Bar image", menu, rect(0, 0, 1280, 24));
    let _ = send(&mut server, a, menu_bars(image, None));
    let screen = rect(0, 0, 1280, 800);
    let dock = add_window(&mut server, b, "Dock", WindowLevel::Dock, screen);
    let inner = rect(100, 100, 200, 200);
    let normal = add_window(&mut server, a, "Normal", normal, inner);
    assert_eq!(server.active_pid(), Some(a.pid));

    let ordered: Vec<WindowKey> = server.visible_windows().map(Window::key).collect();
    // The bar's image window is not a window on screen: the server draws the bar between the Dock
    // and the pop-up.
    assert_eq!(ordered, vec![normal, dock, popup]);
    // A pop-up menu is on top but never where the keyboard goes.
    assert_eq!(server.front_window(), Some(normal));
}

#[test]
fn a_hit_test_finds_the_window_or_the_menu_bar_from_where_it_starts() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let app = add_window(
        &mut server,
        a,
        "App",
        WindowLevel::Normal,
        rect(100, 0, 200, 200),
    );
    let menu = add_window(
        &mut server,
        b,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(150, 10, 100, 100),
    );
    let on_all = DesktopPoint::new(160, 15);
    let found = |server: &Server, point, start| server.hit_test(point, start).map(|hit| hit.wid);
    let hit = |wid, owner, x, y| WindowHit {
        wid,
        owner,
        point: WindowPoint::new(x, y),
    };
    // The menu is above the bar, and the bar above the app's window, whose owner has the bar.
    assert_eq!(
        server.hit_test(on_all, HitStart::Front),
        Some(hit(menu.1, Some(b.id), 10, 5))
    );
    let bar = Some(hit(WindowId::MENU_BAR, Some(a.id), 160, 15));
    for start in [HitStart::Below(menu.1), HitStart::At(WindowId::MENU_BAR)] {
        assert_eq!(server.hit_test(on_all, start), bar, "{start:?}");
    }
    assert_eq!(
        server.hit_test(on_all, HitStart::Below(WindowId::MENU_BAR)),
        Some(hit(app.1, Some(a.id), 60, 15))
    );
    // The start window itself is looked at, and what is in front of it is not.
    assert_eq!(found(&server, on_all, HitStart::At(menu.1)), Some(menu.1));
    assert_eq!(found(&server, on_all, HitStart::At(app.1)), Some(app.1));
    assert_eq!(found(&server, on_all, HitStart::Below(app.1)), None);
    // Nothing is at the point.
    let nowhere = DesktopPoint::new(900, 700);
    assert_eq!(found(&server, nowhere, HitStart::Front), None);
    // An unknown window, and one that is not ordered in, start at the front.
    let _ = send(
        &mut server,
        a,
        ClientMessage::Order {
            wid: app.1,
            place: OrderPlace::Out,
            relative_to: WindowId::NONE,
        },
    );
    for start in [HitStart::At(WindowId(9999)), HitStart::Below(app.1)] {
        assert_eq!(found(&server, on_all, start), Some(menu.1), "{start:?}");
    }
    // One that is ordered in and has not been drawn is not on screen, so nothing is found.
    let undrawn = geometry(&mut server, a, create(0, 10, 10)).unwrap().wid;
    let _ = send(
        &mut server,
        a,
        ClientMessage::Order {
            wid: undrawn,
            place: OrderPlace::Above,
            relative_to: WindowId::NONE,
        },
    );
    assert!(server.find_window(undrawn).unwrap().is_ordered_in());
    assert_eq!(found(&server, on_all, HitStart::At(undrawn)), None);
}

#[test]
fn the_managed_display_has_a_current_space_and_spaces_have_types() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let display = DisplayUuid::of(DisplayId::MAIN);
    let fullscreen: SpaceId = exchange_space(
        &mut server,
        a,
        spaces::Request::Create(SpaceType::Fullscreen),
    )
    .unwrap();
    assert_eq!(server.space_type(SpaceId::USER), Some(SpaceType::User));
    assert_eq!(server.space_type(fullscreen), Some(SpaceType::Fullscreen));
    assert_eq!(server.space_type(SpaceId(99)), None);
    for (named, space) in [
        (DisplayUuid::MAIN, Some(SpaceId::USER)),
        (display, Some(SpaceId::USER)),
        (DisplayUuid::of(DisplayId(7)), None),
    ] {
        assert_eq!(server.current_space(named), space, "{named}");
    }
    let switch = spaces::Request::SetCurrent {
        display,
        space: fullscreen,
    };
    exchange_space::<()>(&mut server, a, switch).unwrap();
    assert_eq!(server.current_space(DisplayUuid::MAIN), Some(fullscreen));
}

#[test]
fn status_item_overlays_menu_without_taking_keyboard_focus() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let (menu, normal) = (WindowLevel::MainMenu, WindowLevel::Normal);
    let inner = rect(100, 100, 200, 200);
    let normal = add_window(&mut server, a, "Normal", normal, inner);
    let image = add_window(&mut server, a, "Bar image", menu, rect(0, 0, 1280, 24));
    let _ = send(&mut server, a, menu_bars(image, None));
    let item = rect(1242, 0, 38, 24);
    add_window(&mut server, b, "Item", WindowLevel::Status, item);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(server.visible_windows().last().unwrap().pid(), Pid(20));
    assert_eq!(server.front_window(), Some(normal));
}

#[test]
fn dock_transparent_pixels_pass_through_to_window_below() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let square = rect(0, 0, 100, 100);
    let below = add_window(&mut server, a, "App", WindowLevel::Normal, square);
    let dock = add_window(&mut server, b, "Dock", WindowLevel::Dock, square);

    // Row 90, column 50 is opaque in the Dock's shelf.
    let mut pixels = vec![0; 100 * 100 * 4];
    pixels[(90 * 100 + 50) * 4 + 3] = 255;
    server.backings().staged.borrow_mut().insert(dock, pixels);
    let _ = send(&mut server, b, flush(dock.1.0, 100, 100));

    assert_eq!(server.window_at(DesktopPoint::new(50, 10)), Some(below));
    assert_eq!(server.window_at(DesktopPoint::new(50, 90)), Some(dock));
}

#[test]
fn a_dock_whose_buffer_is_shorter_than_its_frame_has_no_pixels() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let (dock, _) = connect(&mut server, 20);
    let square = rect(0, 0, 100, 100);
    let below = add_window(&mut server, app, "App", WindowLevel::Normal, square);
    let window = add_window(&mut server, dock, "Dock", WindowLevel::Dock, square);
    let mut present = |len: usize| {
        let pixels = vec![255; len];
        server.backings().staged.borrow_mut().insert(window, pixels);
        let _ = send(&mut server, dock, flush(window.1.0, 100, 100));
        let bounds: DockBounds = exchange(&mut server, app, ClientMessage::DockBounds)
            .body()
            .expect("dock bounds");
        (server.window_at(DesktopPoint::new(50, 10)), bounds.rect)
    };
    let frame = 100 * 100 * 4;
    assert_eq!(present(frame), (Some(window), square));
    // The rows that are there do not count: the renderer does not draw such a frame either.
    let no_dock = DesktopRect::new(0, 800, 1280, 0);
    assert_eq!(present(frame - 1), (Some(below), no_dock));
}

#[test]
fn clients_share_display_mode_and_visible_dock_bounds() {
    let mut server = server_with_size(1440, 900);
    let (app, app_connected) = connect(&mut server, 10);
    let (dock, dock_connected) = connect(&mut server, 20);
    assert_ne!(app_connected.connection, dock_connected.connection);
    let display = DisplayConfig {
        size: DesktopSize::new(1440, 900),
        refresh: RefreshRate(60),
        scale: DisplayScale::new(1),
    };
    assert_eq!(app_connected.display, display);
    assert_eq!(dock_connected.display, display);

    let query = |server: &mut Server, client| {
        let bounds: DockBounds = exchange(server, client, ClientMessage::DockBounds)
            .body()
            .expect("dock bounds");
        assert_eq!(
            (bounds.orientation, bounds.reason),
            (DockOrientation::Bottom, DockReason::NONE)
        );
        bounds.rect
    };
    assert_eq!(query(&mut server, app), rect(0, 900, 1440, 0));
    let bounds = rect(30, 896, 10, 6);
    let window = add_window(&mut server, dock, "Dock", WindowLevel::Dock, bounds);
    let mut pixels = vec![0; 48 * 6];
    pixels[3] = 255;
    pixels[7] = 40;
    pixels[3 * 48 + 5 * 4 + 3] = 255;
    pixels[3 * 48 + 11 * 4 + 3] = 255; // Row padding.
    pixels[4 * 48 + 9 * 4 + 3] = 255; // Below the desktop.
    server.backings().staged.borrow_mut().insert(window, pixels);
    let padded = ClientMessage::Flush {
        wid: window.1,
        size: PixelSize::new(bounds.size.width, bounds.size.height),
        stride: Stride(48),
        generation: 1,
        frame: 2,
    };
    let _ = send(&mut server, dock, padded);
    assert_eq!(query(&mut server, app), rect(30, 896, 6, 4));
    assert_eq!(query(&mut server, dock), rect(30, 896, 6, 4));

    let order_out = ClientMessage::Order {
        wid: window.1,
        place: OrderPlace::Out,
        relative_to: WindowId::NONE,
    };
    let _ = send(&mut server, dock, order_out);
    assert_eq!(query(&mut server, app), rect(0, 900, 1440, 0));
}

#[test]
fn activate_pid_raises_target_windows_and_updates_active_pid() {
    let mut server = server();
    let (calculator, _) = connect(&mut server, 10);
    let (finder, _) = connect(&mut server, 20);
    let (dock, _) = connect(&mut server, 30);
    let normal = WindowLevel::Normal;
    let small = rect(100, 100, 200, 200);
    let calculator_window = add_window(&mut server, calculator, "Calculator", normal, small);
    let large = rect(100, 100, 400, 400);
    let finder_window = add_window(&mut server, finder, "Finder", normal, large);
    let screen = rect(0, 0, 1280, 800);
    add_window(&mut server, dock, "Dock", WindowLevel::Dock, screen);
    assert_eq!(server.active_pid(), Some(finder.pid));

    let activate = request_front(Pid(10), FrontOptions::ALL_WINDOWS);
    assert!(send(&mut server, dock, activate).redraw);
    assert_eq!(server.active_pid(), Some(Pid(10)));
    assert_eq!(server.front_window(), Some(calculator_window));
    assert_eq!(server.front_window_for(Pid(20)), Some(finder_window));
}

/// The input events in `fx` with their recipients.
fn inputs(fx: &Effects) -> Vec<(ConnectionId, InputEvent)> {
    fx.deliveries
        .iter()
        .filter_map(|delivery| match delivery.message {
            ServerMessage::Input(event) => Some((delivery.to, event)),
            _ => None,
        })
        .collect()
}

#[test]
fn input_goes_to_the_clicked_window_and_is_released_there() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 100, 100, 100));
    add_window(&mut server, b, "B", normal, rect(200, 100, 100, 100));
    let left = |down| Input::Button {
        code: MouseButton::Left.evdev(),
        down,
    };
    let _ = server.input(Input::Motion(DesktopPoint::new(10, 110)), at(1));
    let press = server.input(left(true), at(2));
    // The click activates at the release, not the press.
    assert!(!press.redraw);
    assert_eq!(server.active_pid(), Some(b.pid));
    // Dragging onto the other window still reports to the first.
    let drag = server.input(Input::Motion(DesktopPoint::new(210, 110)), at(3));
    assert_eq!(inputs(&drag)[0].0, a.id);
    let release = server.input(left(false), at(4));
    assert!(release.redraw);
    assert_eq!(server.active_pid(), Some(a.pid));

    // Keys go to the active app, the one clicked last, wherever the pointer is. They carry no window.
    let shift = Input::Key {
        code: XkbKeycode::from(EvdevCode(42)),
        down: true,
    };
    let typed = server.input(shift, at(5));
    let [(to, event)] = inputs(&typed)[..] else {
        panic!("expected one event");
    };
    assert_eq!((to, event.wid), (a.id, WindowId::NONE));

    let released = server.input(Input::ReleaseAll, at(6));
    let [(to, event)] = inputs(&released)[..] else {
        panic!("expected one release");
    };
    assert_eq!(to, a.id);
    assert!(matches!(event.action, InputAction::Key { down: false, .. }));
    assert!(event.modifiers.is_empty());
    assert!(inputs(&server.input(Input::ReleaseAll, at(7))).is_empty());
}

#[test]
fn hotkeys_are_reported_and_never_forwarded() {
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: DisplayScale::new(1),
        keyboard_layout: "us".to_string(),
        hotkeys: true,
    };
    let mut server = Server::new(config, Memory::default());
    let (a, _) = connect(&mut server, 10);
    let bounds = rect(0, 0, 9, 9);
    add_window(&mut server, a, "A", WindowLevel::Normal, bounds);
    let press = |server: &mut Server, evdev, down| {
        let code = XkbKeycode::from(EvdevCode(evdev));
        server.input(Input::Key { code, down }, at(1))
    };
    assert_eq!(inputs(&press(&mut server, 29, true)).len(), 1); // Ctrl
    assert_eq!(inputs(&press(&mut server, 56, true)).len(), 1); // Alt
    let hotkey = press(&mut server, 59, true); // F1
    assert_eq!(hotkey.hotkey, Some(Hotkey::VtSwitch(1)));
    assert!(inputs(&hotkey).is_empty());
    assert!(inputs(&press(&mut server, 59, false)).is_empty());
    // Only the forwarded Ctrl and Alt need releasing.
    assert_eq!(inputs(&server.input(Input::ReleaseAll, at(2))).len(), 2);
}

#[test]
fn a_bad_screenshot_name_is_answered_at_once() {
    let mut server = server();
    let (tool, _) = connect(&mut server, 10);
    let request = |name: &str| ClientMessage::Screenshot {
        name: name.to_string(),
        flags: ScreenshotFlags::empty(),
    };
    let refused = send(&mut server, tool, request("../x.png"));
    assert!(refused.screenshots.is_empty());
    assert!(refused.deliveries.iter().any(|delivery| matches!(
        delivery.message,
        ServerMessage::Screenshot {
            result: Err(ScreenshotError::Name),
            ..
        }
    )));
    let accepted = send(&mut server, tool, request("x.png"));
    assert_eq!(accepted.screenshots[0].name, "x.png");
    let done = server.complete_screenshot(tool.pid, Seq::default(), Ok(()), (2, 3));
    assert!(matches!(
        done.deliveries[0].message,
        ServerMessage::Screenshot {
            result: Ok(()),
            width: 2,
            height: 3,
            ..
        }
    ));
}

#[test]
fn the_window_list_is_built_in_stacking_order_and_a_bad_name_is_answered_at_once() {
    let mut server = server();
    let (tool, _) = connect(&mut server, 10);
    let request = |name: &str| ClientMessage::WindowList {
        name: name.to_string(),
    };
    let refused = send(&mut server, tool, request("../x.json"));
    assert!(refused.window_lists.is_empty());
    assert!(refused.deliveries.iter().any(|delivery| matches!(
        delivery.message,
        ServerMessage::WindowList {
            result: Err(ScreenshotError::Name),
            ..
        }
    )));
    let accepted = send(&mut server, tool, request("x.json"));
    let list = &accepted.window_lists[0];
    assert_eq!(list.name, "x.json");
    let parsed: serde_json::Value = serde_json::from_str(&list.json).unwrap();
    assert_eq!(parsed["count"], list.count);
    assert_eq!(
        parsed["windows"].as_array().unwrap().len(),
        list.count as usize
    );
    let done = server.complete_window_list(list, Ok(()));
    assert!(matches!(
        done.deliveries[0].message,
        ServerMessage::WindowList { result: Ok(()), .. }
    ));
}

#[test]
fn retina_session_announces_scale_and_tracks_backing_pixels() {
    let mut server = server_with_scale(1280, 800, 2);
    let (app, connected) = connect(&mut server, 10);
    assert_eq!(
        connected.display,
        DisplayConfig {
            size: DesktopSize::new(1280, 800),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(2),
        }
    );

    let wid = geometry(&mut server, app, create(0, 100, 50)).unwrap().wid;
    let _ = send(
        &mut server,
        app,
        ClientMessage::WindowResolution {
            wid,
            resolution: PixelScale::new(2.0),
        },
    );
    // Pre-resolution 1x flush is rejected because both window resolution and display scale are 2.
    assert!(!send(&mut server, app, flush(wid.0, 100, 50)).redraw);
    assert!(
        server
            .window((app.pid, wid))
            .unwrap()
            .backing_size()
            .is_empty()
    );

    // Valid 2x flush maps pixels and sets backing_size.
    server
        .backings()
        .staged
        .borrow_mut()
        .insert((app.pid, wid), vec![0xaa; 200 * 100 * 4]);
    assert!(send(&mut server, app, flush(wid.0, 200, 100)).redraw);
    let win = server.window((app.pid, wid)).unwrap();
    assert_eq!(win.rect().size, DesktopSize::new(100, 50));
    assert_eq!(win.backing_size(), PixelSize::new(200, 100));
    assert_eq!(win.stride(), Stride(800));
    assert!(server.backings().pixels((app.pid, wid)).is_some());

    // The display still requires 2x, so the same backing remains valid.
    let _ = send(
        &mut server,
        app,
        ClientMessage::WindowResolution {
            wid,
            resolution: PixelScale::new(1.0),
        },
    );
    assert!(server.backings().pixels((app.pid, wid)).is_some());
    // Same-sized replacement must unmap even when the next file is missing.
    let _ = send(
        &mut server,
        app,
        ClientMessage::Flush {
            wid,
            size: PixelSize::new(200, 100),
            stride: Stride(800),
            generation: 2,
            frame: 2,
        },
    );
    assert!(server.backings().pixels((app.pid, wid)).is_none());
    // A different destination size invalidates the backing.
    let _ = send(
        &mut server,
        app,
        ClientMessage::WindowResolution {
            wid,
            resolution: PixelScale::new(3.0),
        },
    );
    assert!(server.backings().pixels((app.pid, wid)).is_none());
    assert!(
        server
            .window((app.pid, wid))
            .unwrap()
            .backing_size()
            .is_empty()
    );
}

#[test]
fn retina_dock_uses_backing_pixels_for_hit_testing_and_bounds() {
    let mut server = server_with_scale(1440, 900, 2);
    let (app, _) = connect(&mut server, 10);
    let (dock, _) = connect(&mut server, 20);
    let below = add_window(
        &mut server,
        app,
        "App",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );

    // At 2x, point (50, 90) maps to backing pixels (100..102, 180..182); mark subpixel (101, 181).
    let full_dock = add_window(
        &mut server,
        dock,
        "DockFull",
        WindowLevel::Dock,
        rect(0, 0, 100, 100),
    );
    let mut full_pixels = vec![0; 200 * 200 * 4];
    full_pixels[(181 * 200 + 101) * 4 + 3] = 255;
    server
        .backings()
        .staged
        .borrow_mut()
        .insert(full_dock, full_pixels);
    let _ = send(&mut server, dock, flush(full_dock.1.0, 200, 200));
    let _ = send(
        &mut server,
        dock,
        ClientMessage::WindowResolution {
            wid: full_dock.1,
            resolution: PixelScale::new(2.0),
        },
    );
    assert_eq!(server.window_at(DesktopPoint::new(50, 10)), Some(below));
    assert_eq!(server.window_at(DesktopPoint::new(50, 90)), Some(full_dock));

    // Replace with a 2x Dock window at the bottom edge with stride=96 (16 bytes row padding):
    // - Backing (1, 0) corresponds to desktop point (30, 896).
    // - Backing (10, 7) corresponds to desktop point (35, 899).
    // - Row padding (px 21) and below-desktop row (py 8 -> point 900) must be ignored.
    let _ = send(
        &mut server,
        dock,
        ClientMessage::Release { wid: full_dock.1 },
    );
    let bounds = rect(30, 896, 10, 6);
    let bounded = add_window(&mut server, dock, "DockBounded", WindowLevel::Dock, bounds);
    let _ = send(
        &mut server,
        dock,
        ClientMessage::WindowResolution {
            wid: bounded.1,
            resolution: PixelScale::new(2.0),
        },
    );
    let stride = 96;
    let mut padded = vec![0; stride * 12];
    padded[7] = 255;
    padded[7 * stride + 10 * 4 + 3] = 255;
    padded[7 * stride + 21 * 4 + 3] = 255;
    padded[8 * stride + 18 * 4 + 3] = 255;
    server
        .backings()
        .staged
        .borrow_mut()
        .insert(bounded, padded);
    let _ = send(
        &mut server,
        dock,
        ClientMessage::Flush {
            wid: bounded.1,
            size: PixelSize::new(20, 12),
            stride: Stride(stride as u32),
            generation: 1,
            frame: 2,
        },
    );
    let dock_bounds: DockBounds = exchange(&mut server, app, ClientMessage::DockBounds)
        .body()
        .expect("dock bounds");
    assert_eq!(dock_bounds.rect, rect(30, 896, 6, 4));
}

/// The mask of an app that asks only for the pointer entering and leaving its shape.
const CROSSINGS: EventMask = EventMask::MOUSE_ENTERED.union(EventMask::MOUSE_EXITED);

/// Set an app's background events, as SkyLight does.
fn set_background(
    server: &mut Server,
    client: Client,
    mask: EventMask,
    rects: &[DesktopRect],
) -> Effects {
    let payload = sugarplum_protocol::background::encode(rects);
    let message = ClientMessage::BackgroundEvents {
        cid: 7,
        mask,
        keep_shape: false,
        len: payload.len() as u32,
    };
    let header = Header {
        pid: client.pid,
        seq: Seq::default(),
    };
    server.handle(client.id, header, message, &payload)
}

/// Set an app's background mask without a shape, as HIToolbox does when menu tracking starts.
fn set_background_mask(server: &mut Server, client: Client, mask: EventMask) -> Effects {
    let message = ClientMessage::BackgroundEvents {
        cid: 7,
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

fn move_pointer(server: &mut Server, x: i32, y: i32, time: HostTime) -> Effects {
    server.input(Input::Motion(DesktopPoint::new(x, y)), time)
}

fn actions(fx: &Effects, to: ConnectionId) -> Vec<(InputAction, WindowId)> {
    inputs(fx)
        .into_iter()
        .filter(|&(recipient, _)| recipient == to)
        .map(|(_, event)| (event.action, event.wid))
        .collect()
}

#[test]
fn background_shapes_send_entered_and_exited_as_the_pointer_crosses() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let hot = rect(200, 0, 50, 50);
    let _ = set_background(&mut server, app, CROSSINGS, &[hot]);

    let entered = move_pointer(&mut server, 210, 10, at(1));
    assert_eq!(
        actions(&entered, app.id),
        [(InputAction::Entered, WindowId::NONE)]
    );
    // Moving inside is not asked for by this mask.
    assert!(inputs(&move_pointer(&mut server, 220, 10, at(2))).is_empty());
    let exited = move_pointer(&mut server, 500, 500, at(3));
    assert_eq!(
        actions(&exited, app.id),
        [(InputAction::Exited, WindowId::NONE)]
    );
    assert!(inputs(&move_pointer(&mut server, 501, 500, at(4))).is_empty());
}

#[test]
fn background_masks_choose_the_events_delivered() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let hot = rect(200, 0, 50, 50);
    // Only moves and left button presses.
    let _ = set_background(
        &mut server,
        app,
        EventMask::MOUSE_MOVED | EventMask::LEFT_MOUSE_DOWN,
        &[hot],
    );
    assert!(!inputs(&move_pointer(&mut server, 210, 10, at(1))).is_empty());
    let moved = move_pointer(&mut server, 211, 10, at(2));
    assert_eq!(
        actions(&moved, app.id),
        [(InputAction::Motion, WindowId::NONE)]
    );
    let press = |button, down| Input::Button { code: button, down };
    let down = server.input(press(MouseButton::Left.evdev(), true), at(3));
    assert!(matches!(
        actions(&down, app.id)[..],
        [(
            InputAction::Button {
                button: MouseButton::Left,
                down: true
            },
            _
        )]
    ));
    // The release and a right press are not in the mask.
    assert!(inputs(&server.input(press(MouseButton::Left.evdev(), false), at(4))).is_empty());
    assert!(inputs(&server.input(press(MouseButton::Right.evdev(), true), at(5))).is_empty());
    let _ = server.input(press(MouseButton::Right.evdev(), false), at(6));
    // Outside the shape nothing is sent.
    assert!(inputs(&move_pointer(&mut server, 500, 500, at(7))).is_empty());
}

#[test]
fn a_background_release_reaches_the_app_that_got_the_press_after_the_pointer_left() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let hot = rect(200, 0, 50, 50);
    // Left presses and releases.
    let _ = set_background(
        &mut server,
        app,
        EventMask::LEFT_MOUSE_DOWN | EventMask::LEFT_MOUSE_UP,
        &[hot],
    );
    let _ = move_pointer(&mut server, 210, 10, at(1));
    let press = |down| Input::Button {
        code: MouseButton::Left.evdev(),
        down,
    };
    let down = server.input(press(true), at(2));
    assert_eq!(actions(&down, app.id).len(), 1);
    let _ = move_pointer(&mut server, 500, 500, at(3));
    let up = server.input(press(false), at(4));
    assert!(matches!(
        actions(&up, app.id)[..],
        [(
            InputAction::Button {
                button: MouseButton::Left,
                down: false
            },
            _
        )]
    ));
    // A later release with no press sent is not delivered.
    assert!(inputs(&server.input(press(false), at(5))).is_empty());
}

#[test]
fn a_window_owner_gets_each_event_once() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let key = add_window(
        &mut server,
        app,
        "Dock",
        WindowLevel::Normal,
        rect(200, 100, 100, 100),
    );
    server.place_pointer(DesktopPoint::new(500, 500));
    let _ = set_background(
        &mut server,
        app,
        CROSSINGS | EventMask::MOUSE_MOVED,
        &[rect(200, 100, 100, 100)],
    );
    let entered = move_pointer(&mut server, 210, 110, at(1));
    assert_eq!(
        actions(&entered, app.id),
        [(InputAction::Entered, key.1), (InputAction::Motion, key.1)]
    );
    let moved = move_pointer(&mut server, 220, 110, at(2));
    assert_eq!(actions(&moved, app.id), [(InputAction::Motion, key.1)]);
}

#[test]
fn a_mask_alone_keeps_the_shape_and_is_read_back() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let mask = |server: &mut Server| {
        exchange(server, app, ClientMessage::BackgroundMask { cid: 7 })
            .body::<sugarplum_protocol::BackgroundMask>()
            .expect("mask")
            .mask
    };
    assert_eq!(mask(&mut server).bits(), 0);
    let _ = set_background(&mut server, app, CROSSINGS, &[rect(200, 0, 50, 50)]);
    assert_eq!(mask(&mut server).bits(), 0x300);
    let header = Header {
        pid: app.pid,
        seq: Seq::default(),
    };
    let keep = ClientMessage::BackgroundEvents {
        cid: 7,
        mask: CROSSINGS | EventMask::MOUSE_MOVED,
        keep_shape: true,
        len: 0,
    };
    let _ = server.handle(app.id, header, keep, &[]);
    assert_eq!(mask(&mut server).bits(), 0x320);
    let entered = move_pointer(&mut server, 210, 10, at(1));
    assert_eq!(
        actions(&entered, app.id),
        [
            (InputAction::Entered, WindowId::NONE),
            (InputAction::Motion, WindowId::NONE)
        ]
    );
}

#[test]
fn a_shape_set_under_the_pointer_enters_at_once_and_zero_clears() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(210, 10));
    let hot = rect(200, 0, 50, 50);
    let set = set_background(&mut server, app, CROSSINGS, &[hot]);
    assert_eq!(
        actions(&set, app.id),
        [(InputAction::Entered, WindowId::NONE)]
    );
    // Setting the same shape again is not a new crossing.
    assert!(inputs(&set_background(&mut server, app, CROSSINGS, &[hot])).is_empty());
    assert!(inputs(&set_background(&mut server, app, EventMask::empty(), &[])).is_empty());
    assert!(inputs(&move_pointer(&mut server, 500, 500, at(1))).is_empty());
    assert!(inputs(&move_pointer(&mut server, 210, 10, at(2))).is_empty());
}

#[test]
fn background_shapes_go_when_the_client_disconnects() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let _ = set_background(&mut server, app, CROSSINGS, &[rect(200, 0, 50, 50)]);
    let _ = server.disconnect(app.id);
    assert!(inputs(&move_pointer(&mut server, 210, 10, at(1))).is_empty());
}

/// The mask HIToolbox sets while it tracks a menu: mouse downs and ups, drags and moves.
const TRACKING_MASK: EventMask = EventMask::from_bits_retain(0x0240_00fe);

fn events_to(fx: &Effects, to: ConnectionId) -> Vec<InputEvent> {
    inputs(fx)
        .into_iter()
        .filter(|&(recipient, _)| recipient == to)
        .map(|(_, event)| event)
        .collect()
}

const fn left(down: bool) -> Input {
    Input::Button {
        code: MouseButton::Left.evdev(),
        down,
    }
}

#[test]
fn a_mask_without_a_shape_sends_presses_over_other_apps_windows_with_that_window() {
    let mut server = server();
    let (tracker, _) = connect(&mut server, 10);
    let (other, _) = connect(&mut server, 20);
    let window = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(200, 100, 300, 300),
    );
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);

    let _ = move_pointer(&mut server, 250, 150, at(2));
    let press = server.input(left(true), at(3));
    let [event] = events_to(&press, tracker.id)[..] else {
        panic!("one event for the tracking app");
    };
    assert!(matches!(
        event.action,
        InputAction::Button { down: true, .. }
    ));
    assert_eq!((event.wid, event.owner), (window.1, other.id));
    assert_eq!(event.position, DesktopPoint::new(250, 150));
    assert_eq!(event.window_position, DesktopPoint::new(50, 50));
    // The window's owner still gets its own press, for the same window.
    let [own] = events_to(&press, other.id)[..] else {
        panic!("one event for the owner");
    };
    assert_eq!((own.wid, own.owner), (window.1, other.id));
    assert_eq!(own.window_position, DesktopPoint::new(50, 50));

    // The release follows, tagged with the same window, after the pointer moved elsewhere.
    let _ = move_pointer(&mut server, 900, 700, at(4));
    let release = server.input(left(false), at(5));
    let [event] = events_to(&release, tracker.id)[..] else {
        panic!("one release for the tracking app");
    };
    assert!(matches!(
        event.action,
        InputAction::Button { down: false, .. }
    ));
    assert_eq!((event.wid, event.owner), (window.1, other.id));
    assert_eq!(events_to(&release, other.id).len(), 1);
}

#[test]
fn a_mask_without_a_shape_sends_presses_over_a_desktop_window_with_that_window() {
    let mut server = server();
    let (tracker, _) = connect(&mut server, 10);
    let (finder, _) = connect(&mut server, 20);
    let desktop = add_window(
        &mut server,
        finder,
        "Desktop",
        WindowLevel::Desktop,
        rect(0, 0, 1280, 800),
    );
    let _ = move_pointer(&mut server, 600, 500, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);
    let press = server.input(left(true), at(2));
    let [event] = events_to(&press, tracker.id)[..] else {
        panic!("one event for the tracking app");
    };
    assert_eq!((event.wid, event.owner), (desktop.1, finder.id));
    assert_eq!(event.window_position, DesktopPoint::new(600, 500));
    assert_eq!(events_to(&press, finder.id).len(), 1);
}

#[test]
fn a_press_no_window_receives_is_for_no_window() {
    let mut server = server();
    let (tracker, _) = connect(&mut server, 10);
    let _ = move_pointer(&mut server, 600, 500, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);
    let press = server.input(left(true), at(2));
    let [event] = events_to(&press, tracker.id)[..] else {
        panic!("one event for the tracking app");
    };
    assert_eq!(
        (event.wid, event.owner),
        (WindowId::NONE, ConnectionId::default())
    );
    assert_eq!(event.window_position, event.position);
}

#[test]
fn a_mask_without_a_shape_sends_moves_for_the_open_menu_window() {
    let mut server = server();
    let (tracker, _) = connect(&mut server, 10);
    let (other, _) = connect(&mut server, 20);
    let _ = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(200, 100, 300, 300),
    );
    let menu = add_window(
        &mut server,
        tracker,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(600, 300, 100, 100),
    );
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);

    // Over another app's window and over the empty desktop, moves are for the menu window.
    for (time, (x, y)) in [(at(2), (250, 150)), (at(3), (900, 700))] {
        let moved = move_pointer(&mut server, x, y, time);
        let [event] = events_to(&moved, tracker.id)[..] else {
            panic!("one move for the tracking app at {x},{y}");
        };
        assert_eq!(event.action, InputAction::Motion);
        assert_eq!((event.wid, event.owner), (menu.1, tracker.id));
        assert_eq!(event.window_position, DesktopPoint::new(x - 600, y - 300));
    }
    // Over its own window it gets only the move that window receives.
    let own = move_pointer(&mut server, 650, 350, at(4));
    assert_eq!(events_to(&own, tracker.id).len(), 1);

    // A drag from another window's press is still sent for the menu window.
    let _ = move_pointer(&mut server, 250, 150, at(5));
    let _ = server.input(left(true), at(6));
    let drag = move_pointer(&mut server, 900, 700, at(7));
    let [event] = events_to(&drag, tracker.id)[..] else {
        panic!("one drag for the tracking app");
    };
    assert_eq!(event.wid, menu.1);
    let _ = server.input(left(false), at(8));

    // Clearing the mask stops all of it.
    let _ = set_background_mask(&mut server, tracker, EventMask::empty());
    assert!(events_to(&move_pointer(&mut server, 250, 150, at(9)), tracker.id).is_empty());
    assert!(events_to(&server.input(left(true), at(10)), tracker.id).is_empty());
    let _ = server.input(left(false), at(11));
    assert!(events_to(&move_pointer(&mut server, 900, 700, at(12)), tracker.id).is_empty());
}

#[test]
fn a_shape_set_after_a_shapeless_mask_replaces_the_whole_screen() {
    let mut server = server();
    let (tracker, _) = connect(&mut server, 10);
    let (other, _) = connect(&mut server, 20);
    let _ = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(200, 100, 300, 300),
    );
    let menu = add_window(
        &mut server,
        tracker,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(600, 300, 100, 100),
    );
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);
    let _ = set_background(&mut server, tracker, TRACKING_MASK, &[rect(0, 100, 50, 50)]);

    // Outside the rectangle nothing is sent, and a mask alone keeps it.
    assert!(events_to(&move_pointer(&mut server, 250, 150, at(2)), tracker.id).is_empty());
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);
    assert!(events_to(&server.input(left(true), at(3)), tracker.id).is_empty());
    let _ = server.input(left(false), at(4));
    // Inside it moves are for the window under the pointer, not the menu window.
    let _ = move_pointer(&mut server, 900, 700, at(5));
    let inside = move_pointer(&mut server, 10, 110, at(6));
    let [event] = events_to(&inside, tracker.id)[..] else {
        panic!("one move for the tracking app");
    };
    assert_eq!(
        (event.wid, event.owner),
        (WindowId::NONE, ConnectionId::default())
    );
    assert_ne!(event.wid, menu.1);
}

#[test]
fn a_rectangle_shape_tags_moves_with_the_window_under_the_pointer() {
    let mut server = server();
    let (dock, _) = connect(&mut server, 10);
    let (other, _) = connect(&mut server, 20);
    let window = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(200, 100, 300, 300),
    );
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = set_background(
        &mut server,
        dock,
        EventMask::MOUSE_MOVED,
        &[rect(200, 100, 100, 100)],
    );
    let moved = move_pointer(&mut server, 250, 150, at(2));
    let [event] = events_to(&moved, dock.id)[..] else {
        panic!("one move for the Dock");
    };
    assert_eq!((event.wid, event.owner), (window.1, other.id));
    assert_eq!(event.window_position, DesktopPoint::new(50, 50));
}

#[test]
fn every_client_reads_the_same_buttons_and_modifiers() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    add_window(
        &mut server,
        a,
        "A",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );
    let pointer = |server: &mut Server, client| -> PointerState {
        exchange(server, client, ClientMessage::PointerState)
            .body()
            .expect("pointer state")
    };
    let key = |evdev: u32, down| Input::Key {
        code: XkbKeycode::from(EvdevCode(evdev)),
        down,
    };
    let (shift, caps) = (42, 58);
    let _ = server.input(Input::Motion(DesktopPoint::new(10, 10)), at(1));
    assert_eq!(pointer(&mut server, b).modifiers, Modifiers::empty());
    let _ = server.input(key(shift, true), at(2));
    let _ = server.input(key(caps, true), at(3));
    let _ = server.input(key(caps, false), at(4));
    let _ = server.input(left(true), at(5));
    for client in [a, b] {
        let reply = pointer(&mut server, client);
        assert_eq!(
            reply.modifiers,
            Modifiers::LEFT_SHIFT | Modifiers::CAPS_LOCK
        );
        assert!(reply.input.is_pressed(MouseButton::Left));
    }
    // Releasing clears the held shift and button; Caps Lock stays on until toggled again.
    let _ = server.input(left(false), at(6));
    let _ = server.input(key(shift, false), at(7));
    for client in [a, b] {
        let reply = pointer(&mut server, client);
        assert_eq!(reply.modifiers, Modifiers::CAPS_LOCK);
        assert_eq!(reply.input.buttons, MouseButtons::empty());
    }
    let _ = server.input(key(caps, true), at(8));
    let _ = server.input(key(caps, false), at(9));
    assert_eq!(pointer(&mut server, a).modifiers, Modifiers::empty());
}

/// Who was told it gained or lost activation in `fx`: `(connection, active)`.
fn activations(fx: &Effects) -> Vec<(ConnectionId, bool)> {
    fx.deliveries
        .iter()
        .filter_map(|delivery| match delivery.message {
            ServerMessage::AppActivate { active } => Some((delivery.to, active)),
            _ => None,
        })
        .collect()
}

const fn order(client: Client, window: WindowKey, place: OrderPlace) -> (Client, ClientMessage) {
    let message = ClientMessage::Order {
        wid: window.1,
        place,
        relative_to: WindowId::NONE,
    };
    (client, message)
}

const fn release(client: Client, window: WindowKey) -> (Client, ClientMessage) {
    (client, ClientMessage::Release { wid: window.1 })
}

fn run(server: &mut Server, (client, message): (Client, ClientMessage)) -> Effects {
    send(server, client, message)
}

#[test]
fn closing_the_front_window_activates_the_next_app_once_whether_ordered_out_or_released() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 300, 300));
    assert_eq!(server.active_pid(), Some(b.pid));

    // AppKit orders the window out and then releases it.
    let out = run(&mut server, order(b, b_window, OrderPlace::Out));
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(activations(&out), [(b.id, false), (a.id, true)]);
    let released = run(&mut server, release(b, b_window));
    assert!(activations(&released).is_empty());
    assert_eq!(server.active_pid(), Some(a.pid));
}

#[test]
fn releasing_the_front_window_without_ordering_it_out_still_activates_the_next_app() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 300, 300));
    let released = run(&mut server, release(b, b_window));
    assert_eq!(activations(&released), [(b.id, false), (a.id, true)]);
}

#[test]
fn a_menu_ordered_out_never_moves_activation_or_the_key_window() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 300, 300));
    let menu = add_window(
        &mut server,
        b,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(120, 120, 80, 80),
    );
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
    let out = run(&mut server, order(b, menu, OrderPlace::Out));
    assert!(activations(&out).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
    assert!(activations(&run(&mut server, release(b, menu))).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
}

#[test]
fn a_menu_of_an_app_with_only_a_desktop_window_does_not_activate_another_app() {
    let mut server = server();
    let (finder, _) = connect(&mut server, 10);
    let (calculator, _) = connect(&mut server, 20);
    // The desktop window is the lowest, so a click on it activates Finder with Calculator's window above.
    let desktop = rect(0, 0, 1280, 800);
    add_window(
        &mut server,
        finder,
        "Desktop",
        WindowLevel::DesktopIcon,
        desktop,
    );
    let calculator_rect = rect(0, 0, 300, 300);
    add_window(
        &mut server,
        calculator,
        "Calculator",
        WindowLevel::Normal,
        calculator_rect,
    );
    let popup = WindowLevel::PopUpMenu;
    let menu = add_window(&mut server, finder, "Menu", popup, rect(500, 400, 80, 80));
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = server.input(left(true), at(2));
    let _ = server.input(left(false), at(3));
    assert_eq!(server.active_pid(), Some(finder.pid));
    let out = run(&mut server, order(finder, menu, OrderPlace::Out));
    assert!(activations(&out).is_empty());
    assert_eq!(server.active_pid(), Some(finder.pid));
}

#[test]
fn ordering_a_window_out_and_in_again_keeps_the_app_active_when_it_has_another() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    add_window(&mut server, b, "B1", normal, rect(100, 100, 300, 300));
    let second = add_window(&mut server, b, "B2", normal, rect(150, 150, 300, 300));
    assert_eq!(server.active_pid(), Some(b.pid));
    let out = run(&mut server, order(b, second, OrderPlace::Out));
    assert!(activations(&out).is_empty());
    let back = run(&mut server, order(b, second, OrderPlace::Above));
    assert!(activations(&back).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(second));
}

fn key_event(code: u32, down: bool) -> Input {
    Input::Key {
        code: XkbKeycode::from(EvdevCode(code)),
        down,
    }
}

#[test]
fn the_active_app_gets_keys_with_only_a_menu_bar_desktop_or_pop_up_window() {
    let mut server = server();
    let (finder, _) = connect(&mut server, 10);
    let (other, _) = connect(&mut server, 20);
    add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(0, 0, 300, 300),
    );
    add_window(
        &mut server,
        finder,
        "Desktop",
        WindowLevel::DesktopIcon,
        rect(0, 0, 1280, 800),
    );
    let image = add_window(
        &mut server,
        finder,
        "Bar image",
        WindowLevel::MainMenu,
        rect(0, 0, 1280, 24),
    );
    let _ = send(&mut server, finder, menu_bars(image, None));
    let menu = add_window(
        &mut server,
        finder,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(500, 400, 80, 80),
    );
    let _ = send(
        &mut server,
        finder,
        request_front(finder.pid, FrontOptions::empty()),
    );
    assert_eq!(server.active_pid(), Some(finder.pid));
    let pressed = server.input(key_event(1, true), at(1));
    let [(to, event)] = inputs(&pressed)[..] else {
        panic!("one key event");
    };
    assert_eq!((to, event.wid), (finder.id, WindowId::NONE));
    // Nothing moves activation, and the release reaches the same app.
    assert_eq!(server.active_pid(), Some(finder.pid));
    let released = server.input(key_event(1, false), at(2));
    assert_eq!(
        inputs(&released)
            .iter()
            .map(|&(to, _)| to)
            .collect::<Vec<_>>(),
        [finder.id]
    );
    // Even with the menu gone.
    let _ = run(&mut server, order(finder, menu, OrderPlace::Out));
    assert_eq!(
        inputs(&server.input(key_event(1, true), at(3)))[0].0,
        finder.id
    );
}

#[test]
fn keys_never_go_to_an_inactive_app_and_a_release_follows_the_press() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    add_window(&mut server, a, "A", normal, rect(0, 100, 100, 100));
    add_window(&mut server, b, "B", normal, rect(200, 100, 100, 100));
    assert_eq!(server.active_pid(), Some(b.pid));
    let down = server.input(key_event(30, true), at(1));
    assert_eq!(
        inputs(&down).iter().map(|&(to, _)| to).collect::<Vec<_>>(),
        [b.id]
    );
    // The user clicks A before letting go: the release still reaches B.
    let _ = server.input(Input::Motion(DesktopPoint::new(10, 110)), at(2));
    let _ = server.input(left(true), at(3));
    let _ = server.input(left(false), at(4));
    assert_eq!(server.active_pid(), Some(a.pid));
    let up = server.input(key_event(30, false), at(5));
    assert_eq!(
        inputs(&up).iter().map(|&(to, _)| to).collect::<Vec<_>>(),
        [b.id]
    );
    assert_eq!(server.active_pid(), Some(a.pid));
    let next = server.input(key_event(30, true), at(6));
    assert_eq!(
        inputs(&next).iter().map(|&(to, _)| to).collect::<Vec<_>>(),
        [a.id]
    );
}

#[test]
fn a_level_message_moves_a_window_to_the_top_tier_and_makes_it_the_open_menu() {
    let mut server = server();
    let (tracker, _) = connect(&mut server, 10);
    let (other, _) = connect(&mut server, 20);
    let _ = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(200, 100, 300, 300),
    );
    let banner = add_window(
        &mut server,
        tracker,
        "Banner",
        WindowLevel::MainMenu,
        rect(0, 0, 1280, 24),
    );
    let menu = add_window(
        &mut server,
        tracker,
        "Menu",
        WindowLevel::Normal,
        rect(600, 300, 100, 100),
    );
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);
    let order =
        |server: &Server| -> Vec<WindowKey> { server.visible_windows().map(Window::key).collect() };
    // At level 0 the menu is an ordinary window under the menu bar, and moves are not for it.
    assert_eq!(order(&server).last(), Some(&banner));
    let moved = move_pointer(&mut server, 250, 150, at(2));
    assert!(
        events_to(&moved, tracker.id)
            .iter()
            .all(|event| event.wid != menu.1)
    );

    let level = ClientMessage::Level {
        wid: menu.1,
        level: WindowLevel::PopUpMenu,
    };
    let _ = send(&mut server, tracker, level);
    assert_eq!(order(&server).last(), Some(&menu));
    let moved = move_pointer(&mut server, 260, 160, at(3));
    let [event] = events_to(&moved, tracker.id)[..] else {
        panic!("one move for the tracking app");
    };
    assert_eq!((event.wid, event.owner), (menu.1, tracker.id));
}

#[test]
fn moves_of_a_tracking_app_are_for_its_open_menu_wherever_the_pointer_is() {
    let mut server = server();
    let (finder, _) = connect(&mut server, 10);
    let (other, _) = connect(&mut server, 20);
    let browser = add_window(
        &mut server,
        finder,
        "Browser",
        WindowLevel::Normal,
        rect(300, 200, 400, 300),
    );
    let image = add_window(
        &mut server,
        finder,
        "Bar image",
        WindowLevel::MainMenu,
        rect(0, 0, 1280, 24),
    );
    let _ = send(&mut server, finder, menu_bars(image, None));
    let menu = add_window(
        &mut server,
        finder,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(600, 30, 100, 100),
    );
    let _other_window = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(900, 400, 200, 200),
    );
    let _ = move_pointer(&mut server, 1200, 700, at(1));
    let _ = set_background_mask(&mut server, finder, TRACKING_MASK);
    let for_finder = |fx: &Effects| events_to(fx, finder.id);

    // Over its own browser window and over its menu bar: once each, for the menu window.
    for (time, (x, y)) in [(at(2), (350, 250)), (at(3), (200, 12))] {
        let moved = move_pointer(&mut server, x, y, time);
        let [event] = for_finder(&moved)[..] else {
            panic!("one move at {x},{y}");
        };
        assert_eq!((event.wid, event.owner), (menu.1, finder.id), "at {x},{y}");
        assert_eq!(event.window_position, DesktopPoint::new(x - 600, y - 30));
    }
    // Over the menu itself nothing changes.
    let moved = move_pointer(&mut server, 650, 60, at(4));
    let [event] = for_finder(&moved)[..] else {
        panic!("one move over the menu");
    };
    assert_eq!(event.wid, menu.1);
    // A move over another app's window is still the background move, for the menu.
    let moved = move_pointer(&mut server, 950, 450, at(5));
    assert_eq!(
        for_finder(&moved)
            .iter()
            .map(|event| event.wid)
            .collect::<Vec<_>>(),
        [menu.1]
    );
    // The other app is not affected: its own moves are for its own window.
    assert_eq!(
        events_to(&moved, other.id)
            .iter()
            .map(|event| event.wid)
            .collect::<Vec<_>>()
            .len(),
        1
    );

    // A drag stays with the window that got the press.
    let _ = move_pointer(&mut server, 350, 250, at(6));
    let _ = server.input(left(true), at(7));
    let dragged = move_pointer(&mut server, 400, 300, at(8));
    assert_eq!(
        for_finder(&dragged)
            .iter()
            .map(|event| event.wid)
            .collect::<Vec<_>>(),
        [browser.1]
    );
    let _ = server.input(left(false), at(9));

    // With the menu ordered out, or the mask cleared, moves go to the window under the pointer.
    let _ = run(&mut server, order(finder, menu, OrderPlace::Out));
    let moved = move_pointer(&mut server, 350, 260, at(10));
    assert_eq!(
        for_finder(&moved)
            .iter()
            .map(|event| event.wid)
            .collect::<Vec<_>>(),
        [browser.1]
    );
    let _ = run(&mut server, order(finder, menu, OrderPlace::Above));
    let _ = set_background_mask(&mut server, finder, EventMask::empty());
    let moved = move_pointer(&mut server, 350, 270, at(11));
    assert_eq!(
        for_finder(&moved)
            .iter()
            .map(|event| event.wid)
            .collect::<Vec<_>>(),
        [browser.1]
    );
}

/// The `InputState` messages in `fx`, with their recipients.
fn input_states(fx: &Effects) -> Vec<(ConnectionId, MouseButtons, Modifiers)> {
    fx.deliveries
        .iter()
        .filter_map(|delivery| match delivery.message {
            ServerMessage::InputState { buttons, modifiers } => {
                Some((delivery.to, buttons, modifiers))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn every_client_is_told_when_the_buttons_or_modifiers_change_before_the_event() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    add_window(
        &mut server,
        a,
        "A",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );
    let _ = move_pointer(&mut server, 10, 10, at(1));
    let left_mask = MouseButton::Left.mask();

    // A press: both clients hear first, and a's own press event follows its state.
    let press = server.input(left(true), at(2));
    assert_eq!(
        input_states(&press),
        [
            (a.id, left_mask, Modifiers::empty()),
            (b.id, left_mask, Modifiers::empty())
        ]
    );
    let first_event = press
        .deliveries
        .iter()
        .position(|delivery| matches!(delivery.message, ServerMessage::Input(_)))
        .expect("the press event");
    assert!(
        press.deliveries[..first_event]
            .iter()
            .all(|delivery| matches!(delivery.message, ServerMessage::InputState { .. })),
        "the state comes ahead of every event"
    );
    assert_eq!(first_event, 2);

    // Motion changes nothing, and a release clears the button.
    assert!(input_states(&move_pointer(&mut server, 20, 20, at(3))).is_empty());
    let release = server.input(left(false), at(4));
    assert_eq!(input_states(&release)[0].1, MouseButtons::empty());
    assert_eq!(input_states(&release).len(), 2);

    // Shift down and up, and Caps Lock on and off (which keeps its state after the key goes up).
    let shift = server.input(key_event(42, true), at(5));
    assert_eq!(input_states(&shift)[0].2, Modifiers::LEFT_SHIFT);
    let shift_up = server.input(key_event(42, false), at(6));
    assert_eq!(input_states(&shift_up)[0].2, Modifiers::empty());
    let caps = server.input(key_event(58, true), at(7));
    assert_eq!(input_states(&caps)[0].2, Modifiers::CAPS_LOCK);
    assert!(input_states(&server.input(key_event(58, false), at(8))).is_empty());
    let caps_off = server.input(key_event(58, true), at(9));
    assert_eq!(input_states(&caps_off)[0].2, Modifiers::empty());
    let _ = server.input(key_event(58, false), at(10));
}

#[test]
fn a_client_that_connects_gets_the_current_state_and_release_all_clears_it_for_everyone() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let _ = server.input(key_event(42, true), at(1));
    let _ = server.input(left(true), at(2));

    let late = open(&mut server, 20);
    let header = Header {
        pid: late.pid,
        seq: Seq(42),
    };
    let fx = server.handle(late.id, header, ClientMessage::Connect, &[]);
    let messages: Vec<_> = fx
        .deliveries
        .iter()
        .map(|delivery| &delivery.message)
        .collect();
    assert!(matches!(messages[0], ServerMessage::Reply(_)));
    assert!(matches!(
        messages[1],
        ServerMessage::InputState { buttons, modifiers }
            if *buttons == MouseButton::Left.mask() && *modifiers == Modifiers::LEFT_SHIFT
    ));

    let cleared = server.input(Input::ReleaseAll, at(3));
    let states = input_states(&cleared);
    assert_eq!(
        states.iter().map(|&(to, ..)| to).collect::<Vec<_>>(),
        [a.id, late.id]
    );
    assert!(
        states
            .iter()
            .all(|&(_, buttons, modifiers)| buttons.is_empty() && modifiers.is_empty())
    );
}

const fn fade_property(wid: WindowId, property: FadeProperty) -> ClientMessage {
    ClientMessage::WindowFade { wid, property }
}

/// An app with a normal window and a menu that has been told to fade out over 236 ms.
fn fading_menu(on_order_out: bool) -> (Server, Client, WindowKey, WindowKey) {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let window = add_window(
        &mut server,
        app,
        "Window",
        WindowLevel::Normal,
        rect(0, 0, 400, 400),
    );
    let menu = add_window(
        &mut server,
        app,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(100, 100, 100, 100),
    );
    for property in [
        FadeProperty::Duration(Duration::from_millis(236)),
        FadeProperty::OnOrderOut(on_order_out),
    ] {
        let _ = send(&mut server, app, fade_property(menu.1, property));
    }
    (server, app, window, menu)
}

const MS: Duration = Duration::from_millis(1);

#[test]
fn a_menu_ordered_out_with_the_fade_property_stays_drawn_but_gone_for_everything_else() {
    let (mut server, app, window, menu) = fading_menu(true);
    assert_eq!(server.window_at(DesktopPoint::new(150, 150)), Some(menu));
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    let fading = server.window(menu).unwrap();
    assert!(fading.is_fading());
    // Drawn, with full opacity until the first tick times the fade.
    assert!(server.drawn_windows().any(|win| win.key() == menu));
    assert!((fading.alpha() - 1.0).abs() < f32::EPSILON);
    // Logically ordered out: no hit, no focus, not an open menu, not on screen.
    assert!(!server.visible_windows().any(|win| win.key() == menu));
    assert_eq!(server.window_at(DesktopPoint::new(150, 150)), Some(window));
    assert_eq!(server.front_window(), Some(window));
    assert!(server.fading());

    // The curve (1 + cos(pi t)) / 2: full, half, then gone at the duration.
    assert!(server.tick(HostTime::new(1_000 * MS)));
    assert!((server.window(menu).unwrap().alpha() - 1.0).abs() < 1e-6);
    assert!(server.tick(HostTime::new(1_000 * MS + 118 * MS)));
    assert!((server.window(menu).unwrap().alpha() - 0.5).abs() < 1e-3);
    let _ = server.tick(HostTime::new(1_000 * MS + 236 * MS));
    assert!(!server.fading());
    assert!(!server.drawn_windows().any(|win| win.key() == menu));
    assert!(
        !server.tick(HostTime::new(2_000 * MS)),
        "nothing is fading, so nothing changes"
    );
}

#[test]
fn a_second_order_out_an_order_in_or_a_false_property_end_the_fade_at_once() {
    let (mut server, app, _, menu) = fading_menu(true);
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    let _ = server.tick(HostTime::new(1_000 * MS));
    let _ = server.tick(HostTime::new(1_000 * MS + 100 * MS));
    assert!(server.window(menu).unwrap().alpha() < 1.0);
    // The second order-out HIToolbox makes when its own timer ends.
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    assert!(!server.fading() && !server.drawn_windows().any(|win| win.key() == menu));

    // An order-in cancels the fade, shows the window at full opacity and hits it again.
    let (mut server, app, _, menu) = fading_menu(true);
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    let _ = server.tick(HostTime::new(1_000 * MS));
    let _ = server.tick(HostTime::new(1_000 * MS + 100 * MS));
    let _ = run(&mut server, order(app, menu, OrderPlace::Above));
    let shown = server.window(menu).unwrap();
    assert!(!shown.is_fading() && (shown.alpha() - 1.0).abs() < f32::EPSILON);
    assert!(server.visible_windows().any(|win| win.key() == menu));
    assert_eq!(server.window_at(DesktopPoint::new(150, 150)), Some(menu));

    // Without the property, or with it set back to false, there is no fade.
    let (mut server, app, _, menu) = fading_menu(false);
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    assert!(!server.fading() && !server.drawn_windows().any(|win| win.key() == menu));
    let (mut server, app, _, menu) = fading_menu(true);
    let _ = send(
        &mut server,
        app,
        fade_property(menu.1, FadeProperty::OnOrderOut(false)),
    );
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    assert!(!server.fading());
}

#[test]
fn a_fade_goes_with_its_client() {
    let (mut server, app, _, menu) = fading_menu(true);
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    assert!(server.fading());
    let _ = server.disconnect(app.id);
    assert!(!server.fading());
    assert!(server.window(menu).is_none());
}

#[test]
fn a_window_fades_to_its_alpha_and_back_from_it_when_ordered_out() {
    let (mut server, app, window, menu) = fading_menu(true);
    let fade = Duration::from_millis(200);
    let alpha = |server: &Server| server.window(menu).unwrap().alpha();
    assert!(server.set_window_alpha(menu, 0.0, Duration::ZERO));
    assert!(!server.fading());
    assert!(!server.set_window_alpha(menu, f32::NAN, Duration::ZERO));
    assert!(!server.set_window_alpha(key(10, 999), 0.5, Duration::ZERO));
    let _ = server.set_window_alpha(menu, 0.8, fade);
    assert!(server.fading() && server.tick(HostTime::new(1_000 * MS)));
    assert!(server.tick(HostTime::new(1_100 * MS)));
    assert!((alpha(&server) - 0.4).abs() < 1e-3);
    // Raising it does not end the fade, and it takes clicks all the while.
    let _ = run(&mut server, order(app, menu, OrderPlace::Above));
    assert!(server.fading());
    assert_eq!(server.window_at(DesktopPoint::new(150, 150)), Some(menu));
    assert!(server.tick(HostTime::new(1_200 * MS)));
    assert!(!server.fading() && (alpha(&server) - 0.8).abs() < 1e-6);
    // Ordered out it fades from there, and is as opaque as before when it is back.
    let _ = run(&mut server, order(app, menu, OrderPlace::Out));
    assert!(server.tick(HostTime::new(2_000 * MS)));
    assert!((alpha(&server) - 0.8).abs() < 1e-6);
    assert!(server.tick(HostTime::new(2_118 * MS)));
    assert!((alpha(&server) - 0.4).abs() < 1e-3);
    assert!(server.tick(HostTime::new(2_236 * MS)));
    assert!(!server.drawn_windows().any(|win| win.key() == menu));
    let _ = run(&mut server, order(app, menu, OrderPlace::Above));
    assert!((alpha(&server) - 0.8).abs() < 1e-6);
    // A window without the order-out fade goes at once, whatever its alpha was on the way to.
    let _ = server.set_window_alpha(window, 0.5, fade);
    let _ = run(&mut server, order(app, window, OrderPlace::Out));
    assert!(!server.fading() && !server.drawn_windows().any(|win| win.key() == window));
}

#[test]
fn a_transform_changes_where_a_window_is_drawn_and_nothing_else() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let bounds = rect(100, 100, 200, 100);
    let window = add_window(&mut server, app, "Window", WindowLevel::Normal, bounds);
    let halved = WindowTransform {
        options: 0,
        // Half the size about the centre: the inverse is twice the scale, less half of the size.
        transform: euclid::Transform2D::new(2.0, 0.0, 0.0, 2.0, -100.0, -50.0),
    };
    let placement = TransformPlacement(0x800_0000);
    assert_eq!(
        server.set_window_transform(window, placement, halved),
        Ok(true)
    );
    let win = server.window(window).unwrap();
    assert_eq!(win.picture(), rect(150, 125, 100, 50).to_f64());
    assert_eq!(win.rect(), bounds);
    // A click beside the picture is still in the window.
    assert_eq!(
        server.window_at(DesktopPoint::new(105, 105)),
        Some(window),
        "the frame takes the clicks"
    );
    // The picture goes with the window.
    geometry(&mut server, app, move_to(window.1.0, 110, 100)).expect("moved");
    let win = server.window(window).unwrap();
    assert_eq!(win.picture(), rect(160, 125, 100, 50).to_f64());
    let identity = WindowTransform {
        options: 0,
        transform: euclid::Transform2D::identity(),
    };
    assert_eq!(
        server.set_window_transform(window, placement, identity),
        Ok(true)
    );
    let win = server.window(window).unwrap();
    assert_eq!(win.picture(), win.rect().to_f64());
    let unknown = server.set_window_transform(key(10, 999), placement, halved);
    assert_eq!(unknown, Ok(false));
}

#[test]
fn only_the_front_app_hides_the_cursor_and_only_until_the_pointer_moves() {
    let mut server = server();
    let (front, _) = connect(&mut server, 10);
    let (behind, _) = connect(&mut server, 20);
    let bounds = rect(0, 0, 400, 400);
    add_window(&mut server, behind, "Behind", WindowLevel::Normal, bounds);
    add_window(&mut server, front, "Front", WindowLevel::Normal, bounds);
    let _ = move_pointer(&mut server, 50, 60, at(1));
    let here = Some(DesktopPoint::new(50, 60));
    assert!(!server.obscure_cursor(behind.pid));
    assert_eq!(server.cursor_position(), here);
    assert!(server.obscure_cursor(front.pid));
    assert!(!server.obscure_cursor(front.pid), "hidden already");
    assert_eq!(server.cursor_position(), None);
    assert_eq!(server.pointer_position(), DesktopPoint::new(50, 60));
    // Typing goes on without it, and so does a move that goes nowhere.
    let _ = server.input(key_event(30, true), at(2));
    let _ = move_pointer(&mut server, 50, 60, at(3));
    assert_eq!(server.cursor_position(), None);
    let _ = move_pointer(&mut server, 51, 60, at(4));
    assert_eq!(server.cursor_position(), Some(DesktopPoint::new(51, 60)));
}

#[test]
fn a_window_snaps_to_the_windows_that_can_be_seen_up_to_its_level_and_to_the_dock() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let mut add = |title: &str, level, bounds| {
        let window = add_window(&mut server, app, title, level, bounds);
        (window, bounds)
    };
    let normal = WindowLevel::Normal;
    // Back to front.
    let _covered = add("Covered", normal, rect(610, 110, 50, 50));
    let (faint, faint_at) = add("Faint", normal, rect(0, 400, 300, 200));
    let (_, partly_at) = add("Partly covered", normal, rect(500, 100, 200, 300));
    let (_, cover_at) = add("Cover", normal, rect(600, 100, 200, 300));
    let (asking, _) = add("Asking", normal, rect(100, 50, 600, 500));
    let (_, floating_at) = add("Floating", WindowLevel::Floating, rect(900, 50, 100, 100));
    let snapping = |server: &Server| server.snapping_rects(asking.1).unwrap();
    // Front to back, without the one behind another, the one above its level, or itself.
    assert_eq!(snapping(&server), [cover_at, partly_at, faint_at]);
    let from_above = server.snapping_rects(WindowId(asking.1.0 + 1)).unwrap();
    assert!(from_above.len() == 3 && !from_above.contains(&floating_at));
    for (alpha, shown) in [(0.19, false), (0.2, true)] {
        server.set_window_alpha(faint, alpha, Duration::ZERO);
        assert_eq!(snapping(&server).contains(&faint_at), shown, "{alpha}");
    }
    assert_eq!(server.snapping_rects(WindowId(9999)), None);
    // The Dock is last: where its pixels are.
    let (dock, _) = connect(&mut server, 20);
    let dock_at = rect(0, 700, 1280, 100);
    let key = add_window_quietly(&mut server, dock, "Dock", WindowLevel::Dock, dock_at);
    let frame = vec![255; 1280 * 100 * 4];
    server.backings().staged.borrow_mut().insert(key, frame);
    let _ = send(&mut server, dock, flush(key.1.0, 1280, 100));
    assert_eq!(server.dock_bounds().rect, dock_at);
    assert_eq!(snapping(&server).last(), Some(&dock_at));
    assert_eq!(snapping(&server).len(), 4);
}

/// An app's `SLSSetMenuBars` with its image window, and a highlight at `highlight` if it has a menu open.
fn menu_bars(image: WindowKey, highlight: Option<f32>) -> ClientMessage {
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

/// A regular app with a window and the bar image window it names.
fn app_with_bar(server: &mut Server, pid: u32) -> (Client, WindowKey) {
    let (app, _) = connect(server, pid);
    let bounds = rect(100, 100, 200, 200);
    add_window(server, app, "Window", WindowLevel::Normal, bounds);
    let image = add_window(
        server,
        app,
        "Bar",
        WindowLevel::MainMenu,
        rect(0, 0, 1280, 24),
    );
    (app, image)
}

fn highlight_x(server: &Server) -> Option<f32> {
    server.menu_bar().highlight.map(|rect| rect.x)
}

#[test]
fn the_bar_shows_the_owners_record_and_only_its_own_messages_redraw() {
    let mut server = server();
    assert_eq!(server.menu_bar().rect, rect(0, 0, 1280, 24));
    assert_eq!(server.menu_bar().image, None);
    let (a, a_image) = app_with_bar(&mut server, 10);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert!(send(&mut server, a, menu_bars(a_image, Some(130.0))).redraw);
    let view = server.menu_bar();
    assert_eq!(
        (view.image, highlight_x(&server)),
        (Some(a_image), Some(130.0))
    );
    assert_eq!(view.tint.map(Rgba8::to_u8_array), Some([0, 112, 245, 255]));
    // The same record again changes nothing on screen.
    assert!(!send(&mut server, a, menu_bars(a_image, Some(130.0))).redraw);
    assert!(send(&mut server, a, menu_bars(a_image, None)).redraw);
    assert_eq!(highlight_x(&server), None);

    // Each connection has its own record; a background app's message changes nothing shown.
    let (b, b_image) = app_with_bar(&mut server, 20);
    assert_eq!(server.active_pid(), Some(b.pid));
    assert!(send(&mut server, b, menu_bars(b_image, Some(216.0))).redraw);
    assert_eq!(server.menu_bar().image, Some(b_image));
    let fx = send(&mut server, a, menu_bars(a_image, Some(172.0)));
    assert!(!fx.redraw);
    assert_eq!(
        (server.menu_bar().image, highlight_x(&server)),
        (Some(b_image), Some(216.0))
    );
    // Its record was kept: the bar shows it as soon as the app is active.
    let activate = request_front(a.pid, FrontOptions::empty());
    assert!(send(&mut server, b, activate).redraw);
    assert_eq!(
        (server.menu_bar().image, highlight_x(&server)),
        (Some(a_image), Some(172.0))
    );
}

#[test]
fn ui_elements_never_own_the_bar() {
    let mut server = server();
    let (a, a_image) = app_with_bar(&mut server, 10);
    let _ = send(&mut server, a, menu_bars(a_image, Some(130.0)));
    let (agent, _) = connect(&mut server, 30);
    let policy = ClientMessage::AppPolicy(AppPolicy::UiElement);
    let _ = send(&mut server, agent, policy);
    let agent_image = add_window(
        &mut server,
        agent,
        "Bar",
        WindowLevel::MainMenu,
        rect(0, 0, 1280, 24),
    );
    let agent_window = add_window(
        &mut server,
        agent,
        "Panel",
        WindowLevel::Normal,
        rect(300, 300, 100, 100),
    );
    // It becomes the active app when asked, and the bar stays with the last regular app.
    let activate = request_front(agent.pid, FrontOptions::empty());
    let _ = send(&mut server, a, activate);
    assert_eq!(server.active_pid(), Some(agent.pid));
    assert_eq!(
        server.window(agent_window).map(Window::pid),
        Some(agent.pid)
    );
    assert!(!send(&mut server, agent, menu_bars(agent_image, Some(5.0))).redraw);
    assert_eq!(
        (server.menu_bar().image, highlight_x(&server)),
        (Some(a_image), Some(130.0))
    );
}

#[test]
fn a_launching_owner_without_a_record_keeps_the_previous_bar() {
    let mut server = server();
    let (a, a_image) = app_with_bar(&mut server, 10);
    let _ = send(&mut server, a, menu_bars(a_image, Some(130.0)));
    // B takes over at launch and has said nothing yet.
    let (b, b_image) = app_with_bar(&mut server, 20);
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(
        (server.menu_bar().image, highlight_x(&server)),
        (Some(a_image), Some(130.0))
    );
    // The previous bar goes when the window it shows does.
    let (_, wid) = a_image;
    let _ = send(&mut server, a, ClientMessage::Release { wid });
    assert_eq!(server.menu_bar().image, None);
    assert_eq!(highlight_x(&server), None);
    // And the owner's first record replaces it.
    assert!(send(&mut server, b, menu_bars(b_image, None)).redraw);
    assert_eq!(server.menu_bar().image, Some(b_image));
}

#[test]
fn the_bar_goes_with_its_owner_and_the_next_activated_app_takes_over() {
    let mut server = server();
    let (a, a_image) = app_with_bar(&mut server, 10);
    let (b, b_image) = app_with_bar(&mut server, 20);
    let _ = send(&mut server, a, menu_bars(a_image, Some(130.0)));
    let _ = send(&mut server, b, menu_bars(b_image, Some(216.0)));
    assert_eq!(server.menu_bar().image, Some(b_image));
    let fx = server.disconnect(b.id);
    assert!(fx.redraw);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(
        (server.menu_bar().image, highlight_x(&server)),
        (Some(a_image), Some(130.0))
    );

    // With nothing regular left to activate, the bar has nothing to show.
    let fx = server.disconnect(a.id);
    assert!(fx.redraw);
    assert_eq!(server.menu_bar().image, None);
    assert_eq!(highlight_x(&server), None);
}

#[test]
fn bar_image_windows_are_not_drawn_as_windows() {
    let mut server = server();
    let (a, a_image) = app_with_bar(&mut server, 10);
    let inactive = add_window(
        &mut server,
        a,
        "Other",
        WindowLevel::Normal,
        rect(0, 0, 1280, 24),
    );
    let record = MenuBarRecord {
        image_window: a_image.1,
        inactive_image_window: inactive.1,
        ..MenuBarRecord::default()
    };
    let before: Vec<WindowKey> = server.drawn_windows().map(Window::key).collect();
    assert!(before.contains(&a_image) && before.contains(&inactive));
    let _ = send(&mut server, a, ClientMessage::MenuBars(record));
    // A window that only has the title the old bar had is an ordinary window.
    let titled = add_window(
        &mut server,
        a,
        "Menubar",
        WindowLevel::MainMenu,
        rect(0, 0, 1280, 24),
    );
    let popup = add_window(
        &mut server,
        a,
        "Popup",
        WindowLevel::PopUpMenu,
        rect(10, 24, 100, 100),
    );
    let dock = add_window(
        &mut server,
        a,
        "Dock",
        WindowLevel::Dock,
        rect(0, 700, 1280, 100),
    );
    let drawn: Vec<WindowKey> = server.drawn_windows().map(Window::key).collect();
    for hidden in [a_image, inactive] {
        assert!(!drawn.contains(&hidden), "{hidden:?}");
        assert!(server.window(hidden).is_some());
    }
    assert!(drawn.contains(&titled));
    // The bar is drawn between the windows up to the Dock and those above its level.
    let below: Vec<WindowKey> = server.drawn_below_menu_bar().map(Window::key).collect();
    let above: Vec<WindowKey> = server.drawn_above_menu_bar().map(Window::key).collect();
    assert_eq!(below.last(), Some(&dock));
    assert_eq!(above, vec![titled, popup]);
    assert_eq!(drawn, [below, above].concat());
    // Only what a connection names in its own record is hidden: another app's window is not.
    // (Window numbers may repeat between apps, so b's window can have a's image number.)
    let (_, b_image) = app_with_bar(&mut server, 20);
    assert!(server.drawn_windows().any(|win| win.key() == b_image));
}

/// A bar owner with its image window named in its record.
fn bar_owner(server: &mut Server, pid: u32) -> (Client, WindowKey) {
    let (app, image) = app_with_bar(server, pid);
    let _ = send(server, app, menu_bars(image, None));
    (app, image)
}

fn bar_events(fx: &Effects) -> Vec<(ConnectionId, InputEvent)> {
    inputs(fx)
        .into_iter()
        .filter(|(_, event)| event.wid == WindowId::MENU_BAR)
        .collect()
}

#[test]
fn bar_presses_drags_and_releases_go_to_the_owner_for_the_bar() {
    let mut server = server();
    let (a, _) = bar_owner(&mut server, 10);
    let (b, _) = bar_owner(&mut server, 20);
    assert_eq!(server.active_pid(), Some(b.pid));
    let _ = move_pointer(&mut server, 500, 10, at(1));
    let press = server.input(left(true), at(2));
    let [(to, event)] = inputs(&press)[..] else {
        panic!("one event for the owner, got {:?}", inputs(&press));
    };
    assert_eq!(
        (to, event.wid, event.owner),
        (b.id, WindowId::MENU_BAR, b.id)
    );
    assert_eq!(event.position, DesktopPoint::new(500, 10));
    assert_eq!(event.window_position, DesktopPoint::new(500, 10));
    assert!(matches!(
        event.action,
        InputAction::Button { down: true, .. }
    ));
    // A bar press moves no activation, and nobody else hears of it.
    assert_eq!(server.active_pid(), Some(b.pid));
    assert!(events_to(&press, a.id).is_empty());

    // The drag and the release stay with the bar, even off it and over another app's window.
    let drag = move_pointer(&mut server, 150, 150, at(3));
    let [(to, event)] = inputs(&drag)[..] else {
        panic!("one drag event");
    };
    assert_eq!(
        (to, event.wid, event.owner),
        (b.id, WindowId::MENU_BAR, b.id)
    );
    assert_eq!(event.window_position, DesktopPoint::new(150, 150));
    let release = server.input(left(false), at(4));
    let [(to, event)] = inputs(&release)[..] else {
        panic!("one release");
    };
    assert_eq!((to, event.wid), (b.id, WindowId::MENU_BAR));
    assert!(matches!(
        event.action,
        InputAction::Button { down: false, .. }
    ));
}

#[test]
fn a_move_over_the_bar_goes_to_the_owner_unless_it_tracks_a_menu() {
    let mut server = server();
    let (a, _) = bar_owner(&mut server, 10);
    let moved = move_pointer(&mut server, 300, 12, at(1));
    let [(to, event)] = inputs(&moved)[..] else {
        panic!("one move");
    };
    assert_eq!(
        (to, event.wid, event.owner),
        (a.id, WindowId::MENU_BAR, a.id)
    );
    assert_eq!(event.window_position, DesktopPoint::new(300, 12));
    assert_eq!(event.action, InputAction::Motion);
    // Off the bar the move is for the window there.
    let off = move_pointer(&mut server, 150, 150, at(2));
    assert_ne!(bar_events(&off), inputs(&off));

    // With a menu open and the whole-screen mask the app tracks, it is for the menu window.
    let menu = add_window(
        &mut server,
        a,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(600, 300, 100, 100),
    );
    let _ = set_background_mask(&mut server, a, TRACKING_MASK);
    let tracked = move_pointer(&mut server, 310, 12, at(3));
    let [event] = events_to(&tracked, a.id)[..] else {
        panic!("one move for the tracking app");
    };
    assert_eq!(event.wid, menu.1);
}

#[test]
fn a_status_item_or_menu_over_the_bar_gets_its_own_press() {
    let mut server = server();
    let (a, _) = bar_owner(&mut server, 10);
    let (c, _) = connect(&mut server, 30);
    let item = add_window(
        &mut server,
        c,
        "Item",
        WindowLevel::Status,
        rect(1242, 0, 38, 24),
    );
    let _ = send(&mut server, c, status_item(item.1.0, true));
    let menu = add_window(
        &mut server,
        a,
        "Menu",
        WindowLevel::PopUpMenu,
        rect(100, 5, 100, 100),
    );
    let _ = move_pointer(&mut server, 1250, 10, at(1));
    let press = server.input(left(true), at(2));
    let [(to, event)] = inputs(&press)[..] else {
        panic!("one press");
    };
    assert_eq!((to, event.wid), (c.id, item.1));
    let _ = server.input(left(false), at(3));
    let _ = move_pointer(&mut server, 120, 10, at(4));
    let press = server.input(left(true), at(5));
    let [(to, event)] = inputs(&press)[..] else {
        panic!("one press");
    };
    assert_eq!(
        (to, event.wid, event.window_position),
        (a.id, menu.1, DesktopPoint::new(20, 5))
    );
    let _ = server.input(left(false), at(6));
    // Windows at or below the Dock's level are under the bar.
    let (d, _) = connect(&mut server, 40);
    let dock = add_window(
        &mut server,
        d,
        "Dock",
        WindowLevel::Dock,
        rect(0, 0, 1280, 100),
    );
    assert!(server.window(dock).is_some());
    let _ = move_pointer(&mut server, 700, 10, at(7));
    let press = server.input(left(true), at(8));
    assert_eq!(bar_events(&press).len(), 1);
    assert!(events_to(&press, d.id).is_empty());
}

#[test]
fn a_bar_press_with_no_owner_is_dropped() {
    let mut server = server();
    let (agent, _) = connect(&mut server, 30);
    let policy = ClientMessage::AppPolicy(AppPolicy::UiElement);
    let _ = send(&mut server, agent, policy);
    add_window(
        &mut server,
        agent,
        "Panel",
        WindowLevel::Normal,
        rect(0, 0, 400, 400),
    );
    let _ = move_pointer(&mut server, 10, 10, at(1));
    assert!(inputs(&server.input(left(true), at(2))).is_empty());
    assert!(inputs(&move_pointer(&mut server, 20, 10, at(3))).is_empty());
    assert!(inputs(&server.input(left(false), at(4))).is_empty());
}

#[test]
fn a_drag_on_the_bar_stays_with_the_connection_that_got_the_press() {
    let mut server = server();
    let (a, _) = bar_owner(&mut server, 10);
    let (b, _) = bar_owner(&mut server, 20);
    let _ = move_pointer(&mut server, 500, 10, at(1));
    assert_eq!(bar_events(&server.input(left(true), at(2)))[0].0, b.id);
    // The bar changes owner under the pointer.
    let activate = request_front(a.pid, FrontOptions::empty());
    let _ = send(&mut server, a, activate);
    assert_eq!(server.active_pid(), Some(a.pid));
    let drag = move_pointer(&mut server, 520, 10, at(3));
    assert_eq!(
        inputs(&drag).iter().map(|e| e.0).collect::<Vec<_>>(),
        [b.id]
    );
    let release = server.input(left(false), at(4));
    assert_eq!(bar_events(&release)[0].0, b.id);
    assert!(events_to(&release, a.id).is_empty());
    // The next press is the new owner's.
    assert_eq!(bar_events(&server.input(left(true), at(5)))[0].0, a.id);
    let _ = server.input(left(false), at(6));

    // If the connection is gone, the rest of the drag is dropped.
    let _ = server.input(left(true), at(7));
    let _ = move_pointer(&mut server, 530, 10, at(8));
    let _ = server.disconnect(a.id);
    assert!(inputs(&move_pointer(&mut server, 540, 10, at(9))).is_empty());
    assert!(inputs(&server.input(left(false), at(10))).is_empty());
}

#[test]
fn image_windows_take_no_events_and_are_not_visible() {
    let mut server = server();
    let (a, image) = app_with_bar(&mut server, 10);
    // Before the app names it, it is an ordinary window and takes the press.
    assert_eq!(server.window_at(DesktopPoint::new(500, 10)), Some(image));
    let _ = send(&mut server, a, menu_bars(image, None));
    assert_eq!(server.window_at(DesktopPoint::new(500, 10)), None);
    assert!(server.visible_windows().all(|win| win.key() != image));
    assert!(server.drawn_windows().all(|win| win.key() != image));
    let _ = move_pointer(&mut server, 500, 10, at(1));
    let press = server.input(left(true), at(2));
    assert_eq!(bar_events(&press).len(), 1);
    assert_eq!(inputs(&press).len(), 1);
}

fn status_frames(fx: &Effects) -> Vec<(ConnectionId, Geometry)> {
    fx.deliveries
        .iter()
        .filter_map(|delivery| match delivery.message {
            ServerMessage::StatusFrame(frame) => Some((delivery.to, frame)),
            _ => None,
        })
        .collect()
}

fn bar_space(image: WindowKey, space: i32) -> ClientMessage {
    ClientMessage::MenuBars(MenuBarRecord {
        image_window: image.1,
        available_space: Some(DesktopLength::new(space)),
        ..MenuBarRecord::default()
    })
}

#[test]
fn status_items_that_do_not_fit_the_available_space_are_hidden_and_come_back() {
    let mut server = server();
    let (owner, image) = bar_owner(&mut server, 10);
    // Five items of 60 points, the first registered the rightmost.
    let items: Vec<(Client, WindowKey)> = (0..5)
        .map(|n| {
            let (client, _) = connect(&mut server, 100 + n);
            let item = add_window(
                &mut server,
                client,
                "Item",
                WindowLevel::Status,
                rect(0, 0, 60, 24),
            );
            let _ = send(&mut server, client, status_item(item.1.0, true));
            (client, item)
        })
        .collect();
    let shown = |server: &Server| -> Vec<bool> {
        items
            .iter()
            .map(|&(_, item)| server.visible_windows().any(|win| win.key() == item))
            .collect()
    };
    let x = |server: &Server| -> Vec<i32> {
        items
            .iter()
            .map(|&(_, item)| x_of(server, item.0.0, item.1.0))
            .collect()
    };
    assert_eq!(shown(&server), [true; 5]);
    assert_eq!(x(&server), [1220, 1160, 1100, 1040, 980]);

    // Plenty of room: all stay where they are, and nobody is told.
    let fx = send(&mut server, owner, bar_space(image, 1000));
    assert!(status_frames(&fx).is_empty());
    assert_eq!(shown(&server), [true; 5]);

    // 200 points hold three. The leftmost two are hidden: not drawn, not hit, no frame.
    let fx = send(&mut server, owner, bar_space(image, 200));
    assert!(status_frames(&fx).is_empty());
    assert_eq!(shown(&server), [true, true, true, false, false]);
    assert!(server.drawn_windows().all(|win| win.key() != items[4].1));
    assert_eq!(server.window_at(DesktopPoint::new(1000, 10)), None);
    assert_eq!(&x(&server)[..3], [1220, 1160, 1100]);

    // Not even one fits.
    let _ = send(&mut server, owner, bar_space(image, 59));
    assert_eq!(shown(&server), [false; 5]);
    assert!(
        server
            .drawn_windows()
            .all(|win| items.iter().all(|&(_, item)| win.key() != item))
    );

    // Room again: every item is back and its owner is told its frame.
    let fx = send(&mut server, owner, bar_space(image, 1000));
    assert_eq!(shown(&server), [true; 5]);
    let frames = status_frames(&fx);
    assert_eq!(frames.len(), 5);
    for ((client, item), (to, frame)) in items.iter().zip(&frames) {
        assert_eq!((*to, frame.wid), (client.id, item.1));
    }
    assert_eq!(x(&server), [1220, 1160, 1100, 1040, 980]);

    // A value above the bar width is the bar width; without a value the whole bar is free.
    let _ = send(&mut server, owner, bar_space(image, 100_000));
    assert_eq!(shown(&server), [true; 5]);
    let _ = send(&mut server, owner, bar_space(image, 100));
    assert_eq!(shown(&server), [true, false, false, false, false]);
    let _ = send(&mut server, owner, menu_bars(image, None));
    let _ = send(
        &mut server,
        owner,
        ClientMessage::MenuBars(MenuBarRecord {
            image_window: image.1,
            ..MenuBarRecord::default()
        }),
    );
    assert_eq!(shown(&server), [true; 5]);
}

#[test]
fn status_layout_follows_the_owner_and_its_disconnect() {
    let mut server = server();
    let (a, a_image) = bar_owner(&mut server, 10);
    let (c, _) = connect(&mut server, 30);
    let item = add_window(
        &mut server,
        c,
        "Item",
        WindowLevel::Status,
        rect(0, 0, 60, 24),
    );
    let _ = send(&mut server, c, status_item(item.1.0, true));
    let _ = send(&mut server, a, bar_space(a_image, 0));
    let hidden = |server: &Server| server.visible_windows().all(|win| win.key() != item);
    assert!(hidden(&server));
    // The next app has no room limit: when it becomes the owner without a record the old one is kept.
    let (b, b_image) = app_with_bar(&mut server, 20);
    assert!(hidden(&server));
    let fx = send(&mut server, b, bar_space(b_image, 500));
    assert!(!hidden(&server));
    assert_eq!(status_frames(&fx).len(), 1);
    // Back to a, which leaves none; and its record going away shows the item again.
    let _ = send(&mut server, a, request_front(a.pid, FrontOptions::empty()));
    assert!(hidden(&server));
    let fx = server.disconnect(a.id);
    assert!(fx.redraw);
    assert!(!hidden(&server));
}

const KEY_LEFTMETA: u32 = 125;

/// The index of the first delivery in `fx` that `matches`.
fn position(fx: &Effects, matches: impl Fn(&ServerMessage) -> bool) -> Option<usize> {
    fx.deliveries
        .iter()
        .position(|delivery| matches(&delivery.message))
}

const fn button_input(button: MouseButton, down: bool) -> Input {
    Input::Button {
        code: button.evdev(),
        down,
    }
}

const fn deferred_ordering(window: WindowKey) -> ClientMessage {
    ClientMessage::DeferredOrdering { wid: window.1 }
}

fn tags(window: WindowKey, bit: u8, clear: bool) -> ClientMessage {
    ClientMessage::WindowTags {
        wid: window.1,
        mask: WindowTags::bit(bit),
        clear,
    }
}

/// Two apps with overlapping windows, B on top and active: A at (0, 100), B at (100, 100).
fn two_apps() -> (Server, Client, Client, WindowKey, WindowKey) {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    let a_window = add_window(&mut server, a, "A", normal, rect(0, 100, 200, 200));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 200, 200));
    assert_eq!(server.active_pid(), Some(b.pid));
    (server, a, b, a_window, b_window)
}

/// The pointer over A's visible part, away from B.
fn point_at_a(server: &mut Server) {
    let _ = move_pointer(server, 10, 110, at(1));
}

#[test]
fn a_front_request_before_the_first_window_activates_the_target_and_raises_nothing() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    let (agent, _) = connect(&mut server, 30);
    // The agent has no window, but a record naming a highlight, which shows once it owns the bar.
    let record = menu_bars((agent.pid, WindowId::NONE), Some(130.0));
    let _ = send(&mut server, agent, record);
    assert_eq!(highlight_x(&server), None);

    let fx = send(
        &mut server,
        agent,
        request_front(agent.pid, FrontOptions::empty()),
    );
    assert_eq!(server.active_pid(), Some(agent.pid));
    assert_eq!(activations(&fx), [(b.id, false), (agent.id, true)]);
    assert!(fx.redraw);
    assert_eq!(highlight_x(&server), Some(130.0));
    // Nothing was raised.
    assert_eq!(server.front_window(), Some(b_window));
    assert_eq!(server.front_window_for(a.pid), Some(a_window));

    // The same request again changes nothing.
    let again = send(
        &mut server,
        agent,
        request_front(agent.pid, FrontOptions::empty()),
    );
    assert!(activations(&again).is_empty());
    assert!(!again.redraw);
}

#[test]
fn a_ui_element_asked_to_be_front_does_not_take_the_bar() {
    let (mut server, _, b, _, _) = two_apps();
    let (agent, _) = connect(&mut server, 30);
    let policy = ClientMessage::AppPolicy(AppPolicy::UiElement);
    let _ = send(&mut server, agent, policy);
    let _ = send(
        &mut server,
        b,
        menu_bars((b.pid, WindowId::NONE), Some(216.0)),
    );
    let _ = send(
        &mut server,
        agent,
        menu_bars((agent.pid, WindowId::NONE), Some(5.0)),
    );
    assert_eq!(highlight_x(&server), Some(216.0));
    let fx = send(
        &mut server,
        agent,
        request_front(agent.pid, FrontOptions::empty()),
    );
    assert_eq!(activations(&fx), [(b.id, false), (agent.id, true)]);
    assert_eq!(highlight_x(&server), Some(216.0));
}

#[test]
fn only_the_all_windows_option_raises_the_targets_windows() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    let a_second = add_window(
        &mut server,
        a,
        "A2",
        WindowLevel::Normal,
        rect(0, 400, 100, 100),
    );
    // A's own order-in put A2 on top; put B back on top.
    let _ = run(&mut server, order(b, b_window, OrderPlace::Front));
    assert_eq!(server.front_window(), Some(b_window));

    let fx = send(&mut server, b, request_front(a.pid, FrontOptions::empty()));
    assert_eq!(server.active_pid(), Some(a.pid));
    assert!(fx.redraw);
    assert_eq!(server.front_window(), Some(b_window));

    let _ = send(&mut server, a, request_front(b.pid, FrontOptions::empty()));
    let all = send(
        &mut server,
        b,
        request_front(a.pid, FrontOptions::ALL_WINDOWS),
    );
    assert!(all.redraw);
    assert_eq!(server.front_window(), Some(a_second));
    assert_eq!(server.front_window_for(a.pid), Some(a_second));
    // Both of A's windows are above B's, in their old order.
    let order: Vec<_> = server.visible_windows().map(Window::key).collect();
    assert_eq!(order, [b_window, a_window, a_second]);
    // Already active: raising alone still counts as a change on screen.
    let _ = run(&mut server, order_front(b, b_window));
    assert!(
        send(
            &mut server,
            b,
            request_front(a.pid, FrontOptions::ALL_WINDOWS)
        )
        .redraw
    );
}

const fn order_front(client: Client, window: WindowKey) -> (Client, ClientMessage) {
    order(client, window, OrderPlace::Front)
}

#[test]
fn a_front_request_for_a_process_with_no_connection_is_dropped() {
    let (mut server, _, b, _, _) = two_apps();
    let fx = send(
        &mut server,
        b,
        request_front(Pid(99), FrontOptions::ALL_WINDOWS),
    );
    assert!(fx.deliveries.is_empty());
    assert!(!fx.redraw);
    assert_eq!(server.active_pid(), Some(b.pid));
    let none = send(
        &mut server,
        b,
        request_front(Pid::default(), FrontOptions::empty()),
    );
    assert!(none.deliveries.is_empty());
}

#[test]
fn a_windows_first_flush_or_order_in_does_not_activate_its_app() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let first = add_window_quietly(
        &mut server,
        a,
        "A",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );
    assert_eq!(server.active_pid(), None);
    let fx = run(&mut server, order(a, first, OrderPlace::Above));
    assert!(activations(&fx).is_empty());
    assert_eq!(server.active_pid(), None);
    // Without an active app, the owner of the front window still gets keys, and a press activates it.
    let _ = server.input(key_event(30, true), at(1));
    assert_eq!(server.active_pid(), Some(a.pid));
}

#[test]
fn a_left_press_activates_at_the_release_and_raises_the_window_then() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    point_at_a(&mut server);
    let press = server.input(left(true), at(2));
    assert!(activations(&press).is_empty());
    assert!(!press.redraw);
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
    assert_eq!(events_to(&press, a.id).len(), 1);

    let release = server.input(left(false), at(3));
    assert_eq!(activations(&release), [(b.id, false), (a.id, true)]);
    assert!(release.redraw);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(server.front_window(), Some(a_window));
    // The activation comes ahead of the release the app receives.
    let activated = position(&release, |m| matches!(m, ServerMessage::AppActivate { .. }));
    let delivered = position(&release, |m| matches!(m, ServerMessage::Input(_)));
    assert!(activated < delivered);
}

#[test]
fn deferred_ordering_during_the_press_activates_at_once_and_the_release_does_nothing_more() {
    let (mut server, a, b, a_window, _) = two_apps();
    point_at_a(&mut server);
    let _ = server.input(left(true), at(2));
    // Not the owner of the pending click: nothing happens.
    let stray = send(&mut server, b, deferred_ordering(a_window));
    assert!(activations(&stray).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));

    let fx = send(&mut server, a, deferred_ordering(a_window));
    assert_eq!(activations(&fx), [(b.id, false), (a.id, true)]);
    assert!(fx.redraw);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(server.front_window(), Some(a_window));

    // Asking twice, or for a window without a pending click, does nothing.
    assert!(activations(&send(&mut server, a, deferred_ordering(a_window))).is_empty());
    let release = server.input(left(false), at(3));
    assert!(activations(&release).is_empty());
    assert!(!release.redraw);
    assert_eq!(events_to(&release, a.id).len(), 1);
}

#[test]
fn a_new_press_replaces_the_pending_click_and_a_gone_window_cancels_it() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    point_at_a(&mut server);
    let _ = server.input(left(true), at(2));
    // A second press on B's window (the first release was lost) replaces the pending click on A.
    let _ = move_pointer(&mut server, 250, 150, at(3));
    let _ = server.input(left(true), at(4));
    let stale = send(&mut server, a, deferred_ordering(a_window));
    assert!(activations(&stale).is_empty());
    let _ = server.input(left(false), at(5));
    assert_eq!(server.active_pid(), Some(b.pid));

    // The window goes away before the release.
    point_at_a(&mut server);
    let _ = server.input(left(true), at(6));
    let _ = run(&mut server, release(a, a_window));
    let fx = server.input(left(false), at(7));
    assert!(activations(&fx).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
}

#[test]
fn right_middle_and_command_left_presses_are_delivered_but_never_activate() {
    let (mut server, a, b, a_window, _) = two_apps();
    for button in [MouseButton::Right, MouseButton::Center] {
        point_at_a(&mut server);
        let press = server.input(button_input(button, true), at(2));
        assert_eq!(events_to(&press, a.id).len(), 1);
        let release = server.input(button_input(button, false), at(3));
        assert_eq!(events_to(&release, a.id).len(), 1);
        assert!(activations(&release).is_empty());
        assert_eq!(server.active_pid(), Some(b.pid));
        // Not even when the app asks.
        assert!(activations(&send(&mut server, a, deferred_ordering(a_window))).is_empty());
    }

    let _ = server.input(key_event(KEY_LEFTMETA, true), at(4));
    let press = server.input(left(true), at(5));
    assert_eq!(events_to(&press, a.id).len(), 1);
    assert!(activations(&send(&mut server, a, deferred_ordering(a_window))).is_empty());
    let release = server.input(left(false), at(6));
    assert_eq!(events_to(&release, a.id).len(), 1);
    assert!(activations(&release).is_empty());
    let _ = server.input(key_event(KEY_LEFTMETA, false), at(7));
    assert_eq!(server.active_pid(), Some(b.pid));
    // A plain click then does.
    let _ = server.input(left(true), at(8));
    let _ = server.input(left(false), at(9));
    assert_eq!(server.active_pid(), Some(a.pid));
}

/// A is an app with a window and a nonactivating panel (tag bit 16); B, with the window on top, is
/// the front app and has the bar.
fn panel_setup() -> (Server, Client, Client, WindowKey, WindowKey) {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    let panel = add_window(&mut server, a, "Panel", normal, rect(500, 100, 100, 100));
    let _ = send(
        &mut server,
        a,
        tags(panel, activation_tag::PREVENTS_ACTIVATION, false),
    );
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 200, 200));
    let _ = send(
        &mut server,
        a,
        menu_bars((a.pid, WindowId::NONE), Some(5.0)),
    );
    let _ = send(
        &mut server,
        b,
        menu_bars((b.pid, WindowId::NONE), Some(216.0)),
    );
    assert_eq!(server.active_pid(), Some(b.pid));
    (server, a, b, panel, b_window)
}

fn click(server: &mut Server, x: i32, y: i32, time: HostTime) -> (Effects, Effects) {
    let later = |nanos| at(time.as_nanos() + nanos);
    let _ = move_pointer(server, x, y, time);
    (
        server.input(left(true), later(1)),
        server.input(left(false), later(2)),
    )
}

fn key_targets(fx: &Effects) -> Vec<ConnectionId> {
    inputs(fx).iter().map(|&(to, _)| to).collect()
}

#[test]
fn a_click_in_a_nonactivating_panel_gives_it_the_keys_while_the_front_app_keeps_the_front() {
    let (mut server, a, b, panel, b_window) = panel_setup();
    let (press, release) = click(&mut server, 510, 110, at(1));
    assert!(activations(&press).is_empty() && activations(&release).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(highlight_x(&server), Some(216.0));
    // The panel was raised, and B's window is still where it was below it.
    assert_eq!(server.front_window(), Some(panel));
    assert!(server.window(b_window).is_some());

    // Keys go to the panel's app, and never activate it.
    let down = server.input(key_event(30, true), at(5));
    assert_eq!(key_targets(&down), [a.id]);
    assert!(activations(&down).is_empty());
    let up = server.input(key_event(30, false), at(6));
    assert_eq!(key_targets(&up), [a.id]);
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(highlight_x(&server), Some(216.0));

    // A click on the front app's own window returns the keys to it.
    let (_, release) = click(&mut server, 150, 150, at(10));
    assert!(activations(&release).is_empty());
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(20))),
        [b.id]
    );
}

#[test]
fn a_release_follows_the_press_when_the_keys_move_in_between() {
    let (mut server, a, b, _, _) = panel_setup();
    let _ = click(&mut server, 510, 110, at(1));
    let down = server.input(key_event(30, true), at(5));
    assert_eq!(key_targets(&down), [a.id]);
    let _ = click(&mut server, 150, 150, at(10));
    let up = server.input(key_event(30, false), at(20));
    assert_eq!(key_targets(&up), [a.id]);
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(21))),
        [b.id]
    );
}

#[test]
fn the_panels_release_or_order_out_returns_the_keys_to_the_front_app() {
    for released in [false, true] {
        let (mut server, a, b, panel, _) = panel_setup();
        let _ = click(&mut server, 510, 110, at(1));
        assert_eq!(
            key_targets(&server.input(key_event(30, true), at(5))),
            [a.id]
        );
        let _ = server.input(key_event(30, false), at(6));
        let message = if released {
            release(a, panel)
        } else {
            order(a, panel, OrderPlace::Out)
        };
        let _ = run(&mut server, message);
        assert_eq!(server.active_pid(), Some(b.pid));
        assert_eq!(
            key_targets(&server.input(key_event(30, true), at(7))),
            [b.id]
        );
        let _ = server.input(key_event(30, false), at(8));
        // Ordering the panel in again does not bring the override back.
        if !released {
            let _ = run(&mut server, order(a, panel, OrderPlace::Above));
            assert_eq!(
                key_targets(&server.input(key_event(30, true), at(9))),
                [b.id]
            );
        }
    }
}

#[test]
fn a_front_request_ends_the_key_focus() {
    let (mut server, a, b, _, _) = panel_setup();
    let _ = click(&mut server, 510, 110, at(1));
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(5))),
        [a.id]
    );
    let _ = server.input(key_event(30, false), at(6));
    let _ = send(&mut server, a, request_front(a.pid, FrontOptions::empty()));
    assert_eq!(server.active_pid(), Some(a.pid));
    let _ = send(&mut server, a, request_front(b.pid, FrontOptions::empty()));
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(7))),
        [b.id]
    );
}

#[test]
fn tag_bits_other_than_16_are_stored_but_change_nothing_about_a_click() {
    let (mut server, a, _, a_window, _) = two_apps();
    for bit in [
        activation_tag::AVOIDS_ACTIVATION,
        activation_tag::DEFER_ORDERING,
        activation_tag::DEFER_ACTIVATION,
        activation_tag::IGNORE_AS_FRONT_WINDOW,
    ] {
        let _ = send(&mut server, a, tags(a_window, bit, false));
    }
    let metadata: Metadata = exchange(
        &mut server,
        a,
        ClientMessage::WindowMetadata { wid: a_window.1 },
    )
    .body()
    .expect("metadata");
    assert_eq!(
        metadata.tags.as_u128(),
        (1 << 15) | (1 << 19) | (1 << 20) | (1 << 21)
    );
    let _ = click(&mut server, 10, 110, at(30));
    assert_eq!(server.active_pid(), Some(a.pid));
}

#[test]
fn a_click_on_a_desktop_window_activates_its_app_but_stays_below_app_windows() {
    let mut server = server();
    let (finder, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let desktop = add_window(
        &mut server,
        finder,
        "Desktop",
        WindowLevel::DesktopIcon,
        rect(0, 0, 1280, 800),
    );
    let window = add_window(
        &mut server,
        b,
        "B",
        WindowLevel::Normal,
        rect(100, 100, 200, 200),
    );
    assert_eq!(server.active_pid(), Some(b.pid));
    let _ = click(&mut server, 800, 500, at(1));
    assert_eq!(server.active_pid(), Some(finder.pid));
    let order: Vec<_> = server.visible_windows().map(Window::key).collect();
    assert_eq!(order, [desktop, window]);
}

#[test]
fn an_all_windows_request_raises_each_window_within_its_level() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let desktop = add_window(
        &mut server,
        a,
        "Desktop",
        WindowLevel::DesktopIcon,
        rect(0, 0, 1280, 800),
    );
    let a_window = add_window(
        &mut server,
        a,
        "A",
        WindowLevel::Normal,
        rect(0, 300, 100, 100),
    );
    let b_window = add_window(
        &mut server,
        b,
        "B",
        WindowLevel::Normal,
        rect(100, 100, 200, 200),
    );
    let _ = send(
        &mut server,
        b,
        request_front(a.pid, FrontOptions::ALL_WINDOWS),
    );
    let order: Vec<_> = server.visible_windows().map(Window::key).collect();
    assert_eq!(order, [desktop, b_window, a_window]);
}

#[test]
fn key_events_carry_the_receiving_connection_as_owner_and_pointer_events_the_windows() {
    let (mut server, a, b, _, _) = two_apps();
    // B is active: its presses and releases name B's connection, never the default.
    let down = server.input(key_event(30, true), at(1));
    let [(to, event)] = inputs(&down)[..] else {
        panic!("one key event");
    };
    assert_eq!((to, event.owner), (b.id, b.id));
    let up = server.input(key_event(30, false), at(2));
    assert_eq!(inputs(&up)[0].1.owner, b.id);
    // Modifier keys are key events too.
    let shift = server.input(key_event(42, true), at(3));
    assert_eq!(inputs(&shift)[0].1.owner, b.id);

    // A release synthesized by ReleaseAll goes to the app that got the press, with its connection.
    let released = server.input(Input::ReleaseAll, at(4));
    let keys: Vec<_> = inputs(&released)
        .into_iter()
        .filter(|(_, event)| matches!(event.action, InputAction::Key { .. }))
        .collect();
    assert_eq!(keys.len(), 1);
    assert_eq!((keys[0].0, keys[0].1.owner), (b.id, b.id));

    // A pointer event keeps the connection of the window's owner, not the receiver's.
    let _ = move_pointer(&mut server, 10, 110, at(5));
    let press = server.input(left(true), at(6));
    let [(to, event)] = inputs(&press)[..] else {
        panic!("one press");
    };
    assert_eq!((to, event.owner), (a.id, a.id));
}

/// Send a transaction: one `Transaction` message with its operations as the payload.
fn transaction(server: &mut Server, client: Client, operations: &[Operation]) -> Effects {
    let payload = transaction::encode(operations);
    let header = Header {
        pid: client.pid,
        seq: Seq::default(),
    };
    let message = ClientMessage::Transaction {
        len: payload.len() as u32,
    };
    server.handle(client.id, header, message, &payload)
}

const fn txn_order(window: WindowKey, place: OrderPlace) -> Operation {
    Operation::Order {
        wid: window.1,
        place,
        relative: WindowId::NONE,
    }
}

const fn txn_group(window: WindowKey, place: OrderPlace) -> Operation {
    Operation::OrderGroup {
        wid: window.1,
        place,
        relative: WindowId::NONE,
    }
}

fn attach(server: &mut Server, client: Client, parent: WindowKey, child: WindowKey) {
    let message = ClientMessage::AddToOrderingGroup {
        parent: parent.1,
        child: child.1,
        ordering: GroupOrdering::Above,
    };
    let _ = send(server, client, message);
}

fn stack(server: &Server) -> Vec<WindowKey> {
    server.visible_windows().map(Window::key).collect()
}

fn level_of(server: &mut Server, client: Client, window: WindowKey) -> (WindowLevel, bool) {
    let metadata: Metadata = exchange(
        server,
        client,
        ClientMessage::WindowMetadata { wid: window.1 },
    )
    .body()
    .expect("metadata");
    (metadata.level, metadata.ordered)
}

/// A document, its save sheet and the sheet's second window (all of A, attached as AppKit does), and a
/// window of B on top of them.
fn sheet_setup() -> (Server, Client, Client, [WindowKey; 3], WindowKey) {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    let document = add_window_quietly(&mut server, a, "Doc", normal, rect(0, 0, 300, 300));
    let sheet = add_window_quietly(&mut server, a, "Sheet", normal, rect(20, 0, 200, 100));
    let extra = add_window_quietly(&mut server, a, "Sheet 2", normal, rect(30, 0, 100, 50));
    let other = add_window_quietly(&mut server, b, "B", normal, rect(400, 0, 100, 100));
    attach(&mut server, a, document, sheet);
    attach(&mut server, a, sheet, extra);
    assert_eq!(stack(&server), [document, sheet, extra, other]);
    (server, a, b, [document, sheet, extra], other)
}

#[test]
fn a_transaction_applies_its_operations_in_one_call_and_skips_windows_it_does_not_own() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    // A second connection of the same process: its windows are not A's.
    let a2 = open(&mut server, 10);
    let _ = exchange(&mut server, a2, ClientMessage::Connect);
    let normal = WindowLevel::Normal;
    let mine = add_window_quietly(&mut server, a, "Mine", normal, rect(0, 0, 100, 100));
    let theirs = add_window_quietly(&mut server, a2, "Theirs", normal, rect(200, 0, 100, 100));
    let level = WindowLevel::PopUpMenu;
    let _ = transaction(&mut server, a, &[txn_order(mine, OrderPlace::Above)]);
    assert_eq!(level_of(&mut server, a, mine), (WindowLevel::Normal, true));
    let fx = transaction(
        &mut server,
        a,
        &[
            Operation::SetLevel { wid: mine.1, level },
            Operation::SetLevel {
                wid: theirs.1,
                level,
            },
            txn_order(theirs, OrderPlace::Out),
            txn_order(mine, OrderPlace::Out),
        ],
    );
    assert!(fx.redraw);
    // Both of mine landed together; the other connection's window is untouched.
    assert_eq!(level_of(&mut server, a, mine), (level, false));
    assert_eq!(level_of(&mut server, a2, theirs).0, WindowLevel::Normal);
    assert_eq!(stack(&server), [theirs]);
    // Nothing is applied when the operations are only added: an empty payload changes nothing.
    assert!(!transaction(&mut server, a, &[]).redraw);
}

#[test]
fn a_group_order_moves_the_document_with_its_sheets_in_order() {
    let (mut server, a, b, [document, sheet, extra], other) = sheet_setup();
    let _ = transaction(&mut server, a, &[txn_group(document, OrderPlace::Above)]);
    assert_eq!(stack(&server), [other, document, sheet, extra]);
    // A single order moves only that window.
    let _ = transaction(&mut server, b, &[txn_order(other, OrderPlace::Above)]);
    assert_eq!(stack(&server), [document, sheet, extra, other]);
    let _ = transaction(&mut server, a, &[txn_order(document, OrderPlace::Front)]);
    assert_eq!(stack(&server), [sheet, extra, other, document]);
    // The group order brings the sheet and its window back directly above the document.
    let _ = transaction(&mut server, a, &[txn_group(document, OrderPlace::Front)]);
    assert_eq!(stack(&server), [other, document, sheet, extra]);
}

#[test]
fn a_group_order_out_orders_the_attached_windows_out_and_back_in_keeps_the_others_out() {
    let (mut server, a, _, [document, sheet, extra], other) = sheet_setup();
    let fx = transaction(&mut server, a, &[txn_group(document, OrderPlace::Out)]);
    assert!(fx.redraw);
    assert_eq!(stack(&server), [other]);
    for window in [document, sheet, extra] {
        assert!(!level_of(&mut server, a, window).1);
    }
    // Ordering the document in again does not bring back windows that are out.
    let _ = transaction(&mut server, a, &[txn_group(document, OrderPlace::Front)]);
    assert_eq!(stack(&server), [other, document]);
    // Bring the sheets back one at a time, then a group order places them against the document.
    let _ = transaction(
        &mut server,
        a,
        &[
            txn_order(extra, OrderPlace::Front),
            txn_order(sheet, OrderPlace::Front),
            txn_group(document, OrderPlace::Front),
        ],
    );
    assert_eq!(stack(&server), [other, document, sheet, extra]);
}

fn copy_group(server: &mut Server, client: Client, window: WindowKey) -> Vec<WindowId> {
    let header = Header {
        pid: client.pid,
        seq: Seq(44),
    };
    let message = ClientMessage::CopyOrderingGroup { wid: window.1 };
    let fx = server.handle(client.id, header, message, &[]);
    let delivery = fx
        .deliveries
        .into_iter()
        .find(|delivery| matches!(delivery.message, ServerMessage::OrderingGroup { .. }))
        .expect("an ordering group reply");
    let ServerMessage::OrderingGroup { seq, len } = delivery.message else {
        unreachable!();
    };
    assert_eq!((seq, len as usize), (Seq(44), delivery.payload.len()));
    delivery
        .payload
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&word| WindowId(u32::from_le_bytes(word)))
        .collect()
}

#[test]
fn copying_a_group_lists_the_attached_windows_in_group_order_for_the_owner_only() {
    let (mut server, a, b, [document, sheet, extra], other) = sheet_setup();
    assert_eq!(copy_group(&mut server, a, document), [sheet.1, extra.1]);
    assert_eq!(copy_group(&mut server, a, sheet), [extra.1]);
    assert_eq!(copy_group(&mut server, a, extra), []);
    // Another connection's window, or one that is not the sender's, has no group to copy.
    assert_eq!(copy_group(&mut server, b, other), []);
    assert_eq!(copy_group(&mut server, b, document), []);
    // Attaching the document under its own descendant is refused.
    let message = ClientMessage::AddToOrderingGroup {
        parent: extra.1,
        child: document.1,
        ordering: GroupOrdering::Above,
    };
    let _ = send(&mut server, a, message);
    assert_eq!(copy_group(&mut server, a, document), [sheet.1, extra.1]);
    // Attaching to a window of another connection is refused too.
    let foreign = ClientMessage::AddToOrderingGroup {
        parent: other.1,
        child: document.1,
        ordering: GroupOrdering::Above,
    };
    let _ = send(&mut server, a, foreign);
    assert_eq!(copy_group(&mut server, a, document), [sheet.1, extra.1]);
    // Removing a window takes it out of its parent's group, and its own windows stay with it.
    let _ = send(
        &mut server,
        a,
        ClientMessage::RemoveFromOrderingGroup { wid: sheet.1 },
    );
    assert_eq!(copy_group(&mut server, a, document), []);
    assert_eq!(copy_group(&mut server, a, sheet), [extra.1]);
}

#[test]
fn a_reset_detaches_the_window_from_its_group() {
    let (mut server, a, _, [document, sheet, extra], other) = sheet_setup();
    let _ = transaction(&mut server, a, &[Operation::Reset { wid: document.1 }]);
    assert_eq!(copy_group(&mut server, a, document), []);
    // The document goes to the top alone; the sheet and its window stay where they were.
    let _ = transaction(&mut server, a, &[txn_group(document, OrderPlace::Front)]);
    assert_eq!(stack(&server), [sheet, extra, other, document]);
}

#[test]
fn releasing_a_window_or_disconnecting_drops_its_group_links() {
    let (mut server, a, _, [document, sheet, extra], _) = sheet_setup();
    let _ = send(&mut server, a, ClientMessage::Release { wid: sheet.1 });
    assert_eq!(copy_group(&mut server, a, document), []);
    assert_eq!(copy_group(&mut server, a, extra), []);
    let _ = transaction(&mut server, a, &[txn_group(document, OrderPlace::Front)]);
    assert_eq!(stack(&server).last(), Some(&document));

    let (mut server, a, b, [document, ..], other) = sheet_setup();
    let _ = server.disconnect(a.id);
    assert_eq!(stack(&server), [other]);
    let (again, _) = connect(&mut server, a.pid.0);
    assert_eq!(copy_group(&mut server, again, document), []);
    assert_eq!(copy_group(&mut server, b, other), []);
}

#[test]
fn orders_without_a_relative_window_stay_in_their_level() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let desktop = add_window_quietly(
        &mut server,
        a,
        "Desktop",
        WindowLevel::DesktopIcon,
        rect(0, 0, 1280, 800),
    );
    let one = add_window_quietly(
        &mut server,
        a,
        "1",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );
    let two = add_window_quietly(
        &mut server,
        a,
        "2",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );
    let floating = add_window_quietly(
        &mut server,
        a,
        "F",
        WindowLevel::Floating,
        rect(0, 0, 50, 50),
    );
    assert_eq!(stack(&server), [desktop, one, two, floating]);
    let order_of = |window: WindowKey, place| Operation::Order {
        wid: window.1,
        place,
        relative: WindowId::NONE,
    };
    // Raising goes to the top of the level: above the other normal windows, not above the floating one
    // that is already higher in the order.
    let _ = transaction(&mut server, a, &[order_of(one, OrderPlace::Above)]);
    assert_eq!(stack(&server), [desktop, two, one, floating]);
    // Lowering goes to the bottom of the level, above the desktop window below it.
    let _ = transaction(&mut server, a, &[order_of(one, OrderPlace::Below)]);
    assert_eq!(stack(&server), [desktop, one, two, floating]);
    // The desktop window raised stays below the normal ones.
    let _ = transaction(&mut server, a, &[order_of(desktop, OrderPlace::Front)]);
    assert_eq!(stack(&server), [desktop, one, two, floating]);
    // Mode 2 ignores the relative window; mode 1 puts the window directly above it; -1 directly below.
    let with = |window: WindowKey, place, relative: WindowKey| Operation::Order {
        wid: window.1,
        place,
        relative: relative.1,
    };
    let _ = transaction(&mut server, a, &[with(one, OrderPlace::Front, desktop)]);
    assert_eq!(stack(&server), [desktop, two, one, floating]);
    let _ = transaction(&mut server, a, &[with(one, OrderPlace::Above, desktop)]);
    assert_eq!(stack(&server), [desktop, one, two, floating]);
    // Against a window of another level it stays in its own.
    let _ = transaction(&mut server, a, &[with(floating, OrderPlace::Below, two)]);
    assert_eq!(stack(&server), [desktop, one, two, floating]);
}

const fn level(window: WindowKey, level: WindowLevel) -> ClientMessage {
    ClientMessage::Level {
        wid: window.1,
        level,
    }
}

#[test]
fn a_desktop_window_that_gets_its_level_after_its_first_frame_goes_behind_other_apps_windows() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    let calculator = add_window(
        &mut server,
        a,
        "Calculator",
        normal,
        rect(100, 100, 232, 321),
    );
    let desktop = add_window_quietly(&mut server, b, "Desktop", normal, rect(0, 0, 1280, 800));
    let point = DesktopPoint::new(150, 150);
    assert_eq!(stack(&server), [calculator, desktop]);
    assert_eq!(server.window_at(point), Some(desktop));

    let fx = send(&mut server, b, level(desktop, WindowLevel::DesktopIcon));
    assert!(fx.redraw);
    assert_eq!(stack(&server), [desktop, calculator]);
    assert_eq!(server.window_at(point), Some(calculator));
    assert_eq!(server.active_pid(), Some(a.pid));
    assert!(activations(&fx).is_empty());
}

#[test]
fn a_level_change_puts_a_window_on_top_of_its_new_level() {
    use WindowLevel::{BackstopMenu, Floating, Normal};
    let add = |server: &mut Server, client, level| {
        add_window_quietly(server, client, "W", level, rect(0, 0, 100, 100))
    };
    // By the direct message and in a transaction alike.
    for in_transaction in [false, true] {
        let mut server = server();
        let (a, _) = connect(&mut server, 10);
        let [low, one, two, three, high] =
            [BackstopMenu, Normal, Normal, Normal, Floating].map(|at| add(&mut server, a, at));
        let set = |server: &mut Server, window: WindowKey, to: WindowLevel| {
            let _ = if in_transaction {
                let wid = window.1;
                transaction(server, a, &[Operation::SetLevel { wid, level: to }])
            } else {
                send(server, a, level(window, to))
            };
            stack(server)
        };
        assert_eq!(
            set(&mut server, one, Floating),
            [low, two, three, high, one]
        );
        assert_eq!(
            set(&mut server, three, BackstopMenu),
            [low, three, two, high, one]
        );
        // Back into a level that has a window, from above and from below.
        assert_eq!(set(&mut server, one, Normal), [low, three, two, one, high]);
        assert_eq!(
            set(&mut server, three, Normal),
            [low, two, one, three, high]
        );
        // The level it already has moves nothing.
        assert_eq!(set(&mut server, two, Normal), [low, two, one, three, high]);
    }
}

#[test]
fn an_order_against_a_window_of_another_level_stays_in_the_windows_own() {
    use WindowLevel::{BackstopMenu, Floating, Normal};
    for place in [OrderPlace::Above, OrderPlace::Below] {
        let mut server = server();
        let (a, _) = connect(&mut server, 10);
        let [low, one, two, three, high] = [BackstopMenu, Normal, Normal, Normal, Floating]
            .map(|at| add_window_quietly(&mut server, a, "W", at, rect(0, 0, 100, 100)));
        let mut order = |window: WindowKey, relative: WindowKey| {
            let order = Operation::Order {
                wid: window.1,
                place,
                relative: relative.1,
            };
            let _ = transaction(&mut server, a, &[order]);
            stack(&server)
        };
        assert_eq!(order(two, high), [low, one, three, two, high], "{place:?}");
        assert_eq!(order(three, low), [low, three, one, two, high], "{place:?}");
    }
}

/// One app's windows Q (below the normal level), A to E (normal) and X to Z (floating), all on screen, in
/// ordering groups. Big Sur was recorded with the same windows, so its stacks can be compared as they are.
struct Grouped {
    server: Server,
    client: Client,
    keys: Vec<(char, WindowKey)>,
}

impl Grouped {
    /// `links` are the parent, the child and where the child is attached, in order.
    fn new(links: &[(char, char, GroupOrdering)]) -> Self {
        let mut server = server();
        let (client, _) = connect(&mut server, 10);
        let keys = "QABCDEXYZ"
            .chars()
            .map(|name| {
                let level = match name {
                    'Q' => WindowLevel::Other(-1),
                    'X'..='Z' => WindowLevel::Floating,
                    _ => WindowLevel::Normal,
                };
                let square = rect(0, 0, 100, 100);
                (
                    name,
                    add_window_quietly(&mut server, client, "W", level, square),
                )
            })
            .collect();
        let mut grouped = Self {
            server,
            client,
            keys,
        };
        for &(parent, child, ordering) in links {
            let message = ClientMessage::AddToOrderingGroup {
                parent: grouped.key(parent).1,
                child: grouped.key(child).1,
                ordering,
            };
            let _ = send(&mut grouped.server, client, message);
        }
        assert_eq!(grouped.stack(), "ZYXEDCBAQ");
        grouped
    }

    fn key(&self, name: char) -> WindowKey {
        self.keys.iter().find(|&&(n, _)| n == name).unwrap().1
    }

    /// The windows on screen, front to back, as the recordings write them.
    fn stack(&self) -> String {
        let name = |window| self.keys.iter().find(|&&(_, key)| key == window).unwrap().0;
        stack(&self.server).into_iter().rev().map(name).collect()
    }

    fn set_level(&mut self, window: char, to: WindowLevel) -> String {
        let message = level(self.key(window), to);
        let _ = send(&mut self.server, self.client, message);
        self.stack()
    }

    fn order(&mut self, window: char, place: OrderPlace) {
        let order = txn_order(self.key(window), place);
        let _ = transaction(&mut self.server, self.client, &[order]);
    }

    fn order_group(&mut self, window: char, place: OrderPlace, relative: char) -> String {
        let order = Operation::OrderGroup {
            wid: self.key(window).1,
            place,
            relative: self.key(relative).1,
        };
        let _ = transaction(&mut self.server, self.client, &[order]);
        self.stack()
    }
}

/// The stacks are Big Sur's.
#[test]
fn a_level_change_takes_the_group_at_the_new_level_along_if_a_window_belongs_above() {
    use GroupOrdering::{Above, Below};
    use WindowLevel::{Floating, Normal};
    for (links, window, to, expected) in [
        // The topmost of the group at the new level moves alone.
        (&[('A', 'X', Above)][..], 'X', Normal, "ZYXEDCBAQ"),
        (
            &[('A', 'B', Above), ('A', 'X', Above)],
            'X',
            Normal,
            "ZYXEDCBAQ",
        ),
        (
            &[('A', 'C', Above), ('C', 'X', Above)],
            'X',
            Normal,
            "ZYXEDCBAQ",
        ),
        // Otherwise all of them move, those below the window too.
        (
            &[('A', 'X', Below), ('A', 'C', Above)],
            'X',
            Normal,
            "ZYCAXEDBQ",
        ),
        (
            &[('A', 'C', Above), ('C', 'X', Below)],
            'X',
            Normal,
            "ZYCAXEDBQ",
        ),
        (
            &[('A', 'X', Above), ('A', 'C', Above)],
            'X',
            Normal,
            "ZYCXAEDBQ",
        ),
        (
            &[('A', 'X', Above), ('X', 'B', Above)],
            'X',
            Normal,
            "ZYBXAEDCQ",
        ),
        // A parent that goes to the level of its children.
        (&[('A', 'X', Above)], 'A', Floating, "XAZYEDCBQ"),
        (
            &[('A', 'Z', Above), ('A', 'X', Above)],
            'A',
            Floating,
            "XZAYEDCBQ",
        ),
        (
            &[('A', 'X', Above), ('A', 'Y', Below)],
            'A',
            Floating,
            "XAYZEDCBQ",
        ),
        // The level it has moves nothing, although its group is not together.
        (&[('A', 'C', Above)], 'A', Normal, "ZYXEDCBAQ"),
    ] {
        let mut grouped = Grouped::new(links);
        assert_eq!(
            grouped.set_level(window, to),
            expected,
            "{links:?} {window} to {to}"
        );
    }
}

#[test]
fn a_group_that_a_level_change_split_comes_together_at_the_level_they_share_again() {
    use WindowLevel::{Floating, Normal};
    let mut grouped = Grouped::new(&[('A', 'C', GroupOrdering::Above)]);
    // The child stays at its level, and is there when the parent comes back.
    assert_eq!(grouped.set_level('A', Floating), "AZYXEDCBQ");
    assert_eq!(grouped.set_level('A', Normal), "ZYXCAEDBQ");
}

#[test]
fn windows_that_are_ordered_out_are_not_moved_with_a_group_and_move_none_of_it() {
    use WindowLevel::Floating;
    // The child is out: the parent goes to the top alone.
    let mut grouped = Grouped::new(&[('A', 'X', GroupOrdering::Above)]);
    grouped.order('X', OrderPlace::Out);
    assert_eq!(grouped.set_level('A', Floating), "AZYEDCBQ");
    // The parent is out: it stays out, and its child stays where it is.
    let mut grouped = Grouped::new(&[('A', 'X', GroupOrdering::Above)]);
    grouped.order('A', OrderPlace::Out);
    assert_eq!(grouped.set_level('A', Floating), "ZYXEDCBQ");
}

/// The stacks in the list are Big Sur's.
#[test]
fn a_group_order_against_a_window_keeps_siblings_of_other_levels_out_of_each_others_way() {
    use GroupOrdering::{Above, Below};
    use OrderPlace::{Above as Over, Below as Under};
    for (links, window, place, relative, expected) in [
        (
            &[('B', 'X', Above), ('B', 'D', Above)][..],
            'B',
            Over,
            'A',
            "ZYXECDBAQ",
        ),
        (
            &[('B', 'D', Above), ('B', 'X', Above)],
            'B',
            Over,
            'A',
            "ZYXECDBAQ",
        ),
        (
            &[('B', 'X', Above), ('B', 'E', Above), ('B', 'D', Above)],
            'B',
            Over,
            'A',
            "ZYXCDEBAQ",
        ),
        (
            &[('D', 'Q', Below), ('D', 'A', Below)],
            'D',
            Under,
            'C',
            "ZYXECDABQ",
        ),
        (&[('B', 'X', Above)], 'B', Over, 'D', "ZYXEBDCAQ"),
        (&[('D', 'Q', Above)], 'D', Under, 'B', "ZYXECBDAQ"),
    ] {
        let mut grouped = Grouped::new(links);
        assert_eq!(
            grouped.order_group(window, place, relative),
            expected,
            "{links:?}"
        );
    }
    // A child on top of its higher level comes down to the bottom of it, next to the parent.
    let mut grouped = Grouped::new(&[('B', 'Z', Above)]);
    assert_eq!(grouped.order_group('B', Over, 'D'), "YXZEBDCAQ");
}

#[test]
fn a_level_set_while_ordered_out_counts_when_the_window_comes_back() {
    use WindowLevel::{BackstopMenu, Floating, Normal};
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let [low, one, two, high] = [BackstopMenu, Normal, Normal, Floating]
        .map(|at| add_window_quietly(&mut server, a, "W", at, rect(0, 0, 100, 100)));
    for (to, expected) in [
        (Floating, [low, two, high, one]),
        (BackstopMenu, [low, one, two, high]),
    ] {
        let _ = transaction(&mut server, a, &[txn_order(one, OrderPlace::Out)]);
        let _ = send(&mut server, a, level(one, to));
        // Still out.
        assert_eq!(stack(&server), [low, two, high]);
        let _ = transaction(&mut server, a, &[txn_order(one, OrderPlace::Above)]);
        assert_eq!(stack(&server), expected);
    }
}

#[test]
fn a_new_window_goes_below_a_floating_one_that_is_already_there() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let square = rect(0, 0, 100, 100);
    let floating = add_window_quietly(&mut server, a, "F", WindowLevel::Floating, square);
    let normal = add_window_quietly(&mut server, a, "N", WindowLevel::Normal, square);
    assert_eq!(stack(&server), [normal, floating]);
}

#[test]
fn a_status_registration_and_a_menu_extra_title_restack_the_window() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let square = rect(0, 0, 30, 24);
    let menu = add_window_quietly(&mut server, a, "Menu", WindowLevel::MainMenu, square);
    let item = add_window_quietly(&mut server, a, "Item", WindowLevel::Normal, square);
    let extra = add_window_quietly(&mut server, a, "Extra", WindowLevel::Normal, square);
    let normal = add_window_quietly(&mut server, a, "Normal", WindowLevel::Normal, square);
    assert_eq!(stack(&server), [item, extra, normal, menu]);
    let _ = send(&mut server, a, status_item(item.1.0, true));
    assert_eq!(stack(&server), [extra, normal, menu, item]);
    let title = ClientMessage::Title {
        wid: extra.1,
        title: "com.apple.menuextra.clock".to_string(),
    };
    let _ = send(&mut server, a, title);
    assert_eq!(stack(&server), [normal, menu, item, extra]);
    // A status item keeps its level, so a level message does not move it.
    let _ = send(&mut server, a, level(item, WindowLevel::Normal));
    assert_eq!(stack(&server), [normal, menu, item, extra]);
    assert_eq!(level_of(&mut server, a, item).0, WindowLevel::Status);
}

#[test]
fn a_list_of_orders_applies_each_entry_in_order() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let normal = WindowLevel::Normal;
    let one = add_window_quietly(&mut server, a, "1", normal, rect(0, 0, 100, 100));
    let two = add_window_quietly(&mut server, a, "2", normal, rect(0, 0, 100, 100));
    let three = add_window_quietly(&mut server, a, "3", normal, rect(0, 0, 100, 100));
    let _ = transaction(
        &mut server,
        a,
        &[
            txn_order(one, OrderPlace::Above),
            txn_order(two, OrderPlace::Above),
            txn_order(one, OrderPlace::Above),
            txn_order(three, OrderPlace::Out),
        ],
    );
    assert_eq!(stack(&server), [two, one]);
}

#[test]
fn a_window_can_be_ordered_directly_above_or_below_another_connections_window() {
    let (mut server, a, b, [document, sheet, extra], other) = sheet_setup();
    let place = |window: WindowKey, place| Operation::Order {
        wid: window.1,
        place,
        relative: other.1,
    };
    // The stack is [document, sheet, extra, other]; A puts the document directly above B's window.
    let _ = transaction(&mut server, a, &[place(document, OrderPlace::Above)]);
    assert_eq!(stack(&server), [sheet, extra, other, document]);
    let _ = transaction(&mut server, a, &[place(extra, OrderPlace::Below)]);
    assert_eq!(stack(&server), [sheet, extra, other, document]);
    let _ = transaction(&mut server, a, &[place(sheet, OrderPlace::Above)]);
    assert_eq!(stack(&server), [extra, other, sheet, document]);
    let _ = b;
}
