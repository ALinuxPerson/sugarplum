//! The socket protocol: which message leads to what, and what only its clients are told.

use sugarplum_models::{
    BackingType, ConnectionId, DesktopPoint, DesktopRect, DesktopSize, DisplayConfig, DisplayId,
    DisplayScale, DisplayUuid, DockOrientation, DockReason, EventMask, FrontOptions, GroupOrdering,
    Modifiers, MouseButton, MouseButtons, OrderPlace, Pid, PixelScale, PixelSize, RefreshRate,
    ScreenshotError, ScreenshotFlags, Seq, SpaceId, SpaceLevel, SpaceMask, SpaceOwner, SpaceType,
    Stride, WindowId, WindowLevel, WindowTags,
};
use sugarplum_protocol::spaces::{self, Error as SpaceError};
use sugarplum_protocol::transaction::{self, Operation};
use sugarplum_protocol::{
    AppPolicy, ClientMessage, Connected, DockBounds, Geometry, Header, Hit, Metadata, PointerState,
    Reply, ServerMessage,
};
use sugarplum_windowserver_base::{
    Effects, Event, Input, InputAction, ScreenshotRequest, Window, WindowKey, WindowListRequest,
};

use crate::background::{CROSSINGS, actions};
use crate::menu_bar::app_with_bar;
use crate::stacking::sheet_setup;
use crate::support::{
    self, Client, Server, activations, add_window, add_window_quietly, at, highlight_x, key,
    key_event, left, move_pointer, open, rect, server, two_apps,
};

/// Send a message that asks for no reply.
fn send(server: &mut Server, client: Client, message: ClientMessage) -> Effects {
    let header = Header {
        pid: client.pid,
        seq: Seq::default(),
    };
    server.handle(client.id, header, message, &[])
}

/// A message in some effects, with whom it is for and the bytes that follow it.
struct Sent<'a> {
    to: Client,
    message: &'a ServerMessage,
    payload: &'a [u8],
}

fn messages(fx: &Effects) -> Vec<Sent<'_>> {
    fx.events
        .iter()
        .filter_map(|event| match event {
            Event::Message {
                to,
                pid,
                message,
                payload,
            } => Some(Sent {
                to: Client { id: *to, pid: *pid },
                message,
                payload,
            }),
            _ => None,
        })
        .collect()
}

/// Send a request and return its reply, skipping events.
fn exchange(server: &mut Server, client: Client, message: ClientMessage) -> Reply {
    let header = Header {
        pid: client.pid,
        seq: Seq(42),
    };
    let fx = server.handle(client.id, header, message, &[]);
    messages(&fx)
        .into_iter()
        .find_map(|sent| match sent.message {
            ServerMessage::Reply(reply) | ServerMessage::FrameReply(reply) => {
                assert_eq!((sent.to.id, sent.to.pid), (client.id, client.pid));
                assert_eq!(reply.seq(), Seq(42));
                Some(*reply)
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

const fn request_front(target: Pid, options: FrontOptions) -> ClientMessage {
    ClientMessage::ActivatePid { target, options }
}

fn menu_bars(image: WindowKey, highlight: Option<f32>) -> ClientMessage {
    ClientMessage::MenuBars(support::menu_bars(image, highlight))
}

fn x_of(server: &Server, pid: u32, wid: u32) -> i32 {
    server.window(key(pid, wid)).unwrap().rect().origin.x
}

fn stack(server: &Server) -> Vec<WindowKey> {
    server.visible_windows().map(Window::key).collect()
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
    assert!(fx.events.is_empty());
    assert!(server.window(key(11, 100)).is_none());
    assert!(!server.identify(app.id, Pid::default()));
    // The refused request did not use up a window number.
    let created = geometry(&mut server, app, create(0, 5, 5)).unwrap();
    assert_eq!(created.wid, WindowId(100));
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
fn registering_a_status_item_again_is_answered_with_its_place() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    let item = geometry(&mut server, app, create(0, 38, 24)).unwrap().wid;
    for _ in 0..2 {
        let fx = send(&mut server, app, status_item(item.0, true));
        let placed = fx.events.iter().filter(|event| {
            matches!(event, Event::StatusItemPlaced { key, owner, .. } if (*key, *owner) == ((app.pid, item), app.id))
        });
        assert_eq!(placed.count(), 1);
    }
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

fn copy_group(server: &mut Server, client: Client, window: WindowKey) -> Vec<WindowId> {
    let header = Header {
        pid: client.pid,
        seq: Seq(44),
    };
    let message = ClientMessage::CopyOrderingGroup { wid: window.1 };
    let fx = server.handle(client.id, header, message, &[]);
    let sent = messages(&fx)
        .into_iter()
        .find(|sent| matches!(sent.message, ServerMessage::OrderingGroup { .. }))
        .expect("an ordering group reply");
    let &ServerMessage::OrderingGroup { seq, len } = sent.message else {
        unreachable!();
    };
    assert_eq!((seq, len as usize), (Seq(44), sent.payload.len()));
    sent.payload
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&word| WindowId(u32::from_le_bytes(word)))
        .collect()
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
fn a_mask_alone_keeps_the_shape_and_is_read_back() {
    let mut server = server();
    let (app, _) = connect(&mut server, 10);
    server.place_pointer(DesktopPoint::new(500, 500));
    let mask = |server: &mut Server| {
        exchange(
            server,
            app,
            ClientMessage::BackgroundMask {
                cid: ConnectionId(7),
            },
        )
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
        cid: ConnectionId(7),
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

/// Set an app's background events, as SkyLight does.
fn set_background(
    server: &mut Server,
    client: Client,
    mask: EventMask,
    rects: &[DesktopRect],
) -> Effects {
    let payload = sugarplum_protocol::background::encode(rects);
    let message = ClientMessage::BackgroundEvents {
        cid: ConnectionId(7),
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

#[test]
fn clients_share_display_mode_and_visible_dock_bounds() {
    let mut server = support::server_with_size(1440, 900);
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

fn screenshots(fx: &Effects) -> Vec<&ScreenshotRequest> {
    fx.events
        .iter()
        .filter_map(|event| match event {
            Event::Screenshot(request) => Some(request),
            _ => None,
        })
        .collect()
}

fn window_lists(fx: &Effects) -> Vec<&WindowListRequest> {
    fx.events
        .iter()
        .filter_map(|event| match event {
            Event::WindowList(request) => Some(request),
            _ => None,
        })
        .collect()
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
    assert!(screenshots(&refused).is_empty());
    assert!(messages(&refused).iter().any(|sent| matches!(
        sent.message,
        ServerMessage::Screenshot {
            result: Err(ScreenshotError::Name),
            ..
        }
    )));
    let accepted = send(&mut server, tool, request("x.png"));
    assert_eq!(screenshots(&accepted)[0].name, "x.png");
    let done = server.complete_screenshot(tool.pid, Seq::default(), Ok(()), (2, 3));
    assert!(matches!(
        messages(&done)[0].message,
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
    assert!(window_lists(&refused).is_empty());
    assert!(messages(&refused).iter().any(|sent| matches!(
        sent.message,
        ServerMessage::WindowList {
            result: Err(ScreenshotError::Name),
            ..
        }
    )));
    let accepted = send(&mut server, tool, request("x.json"));
    let list = window_lists(&accepted)[0];
    assert_eq!(list.name, "x.json");
    let parsed: serde_json::Value = serde_json::from_str(&list.json).unwrap();
    assert_eq!(parsed["count"], list.count);
    assert_eq!(
        parsed["windows"].as_array().unwrap().len(),
        list.count as usize
    );
    let done = server.complete_window_list(list, Ok(()));
    assert!(matches!(
        messages(&done)[0].message,
        ServerMessage::WindowList { result: Ok(()), .. }
    ));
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
    let (shift, caps) = (42, 58);
    let _ = server.input(Input::Motion(DesktopPoint::new(10, 10)), at(1));
    assert_eq!(pointer(&mut server, b).modifiers, Modifiers::empty());
    let _ = server.input(key_event(shift, true), at(2));
    let _ = server.input(key_event(caps, true), at(3));
    let _ = server.input(key_event(caps, false), at(4));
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
    let _ = server.input(key_event(shift, false), at(7));
    for client in [a, b] {
        let reply = pointer(&mut server, client);
        assert_eq!(reply.modifiers, Modifiers::CAPS_LOCK);
        assert_eq!(reply.input.buttons, MouseButtons::empty());
    }
    let _ = server.input(key_event(caps, true), at(8));
    let _ = server.input(key_event(caps, false), at(9));
    assert_eq!(pointer(&mut server, a).modifiers, Modifiers::empty());
}

/// The `InputState` messages in `fx`, with their recipients.
fn input_states(fx: &Effects) -> Vec<(ConnectionId, MouseButtons, Modifiers)> {
    messages(fx)
        .iter()
        .filter_map(|sent| match *sent.message {
            ServerMessage::InputState { buttons, modifiers } => {
                Some((sent.to.id, buttons, modifiers))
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
        .events
        .iter()
        .position(|event| matches!(event, Event::Input { .. }))
        .expect("the press event");
    assert!(
        press.events[..first_event].iter().all(|event| matches!(
            event,
            Event::Message {
                message: ServerMessage::InputState { .. },
                ..
            }
        )),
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
    let told = messages(&fx);
    assert!(matches!(told[0].message, ServerMessage::Reply(_)));
    assert!(matches!(
        told[1].message,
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
    let fx = server.handle(client.id, header, message, &payload);
    let sent = messages(&fx).pop().expect("a reply");
    let &ServerMessage::SpacesReply { seq, status, len } = sent.message else {
        panic!("expected a Spaces reply, got {:?}", sent.message);
    };
    assert_eq!((seq, sent.to.pid), (Seq(43), client.pid));
    assert_eq!(len as usize, sent.payload.len());
    status?;
    spaces::decode(sent.payload)
}

#[test]
fn clients_share_spaces_and_see_updates_from_other_clients() {
    use spaces::{ManagedDisplay as Layout, Request::*};

    let mut server = server();
    let (a, a_connected) = connect(&mut server, 10);
    let (b, b_connected) = connect(&mut server, 20);
    assert_ne!(a_connected.connection, b_connected.connection);

    let space: SpaceId = exchange_space(&mut server, a, Create(SpaceType::System)).unwrap();
    let ids: Vec<SpaceId> =
        exchange_space(&mut server, b, List(SpaceMask::from_bits_retain(7))).unwrap();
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
        exchange_space(&mut server, b, List(SpaceMask::from_bits_retain(7))),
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
