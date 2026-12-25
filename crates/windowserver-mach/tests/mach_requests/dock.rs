//! What Dock asks for on its several connections, from its start to the app switcher.

use euclid::{Rect, point2, size2};
use rustc_hash::FxHashMap;
use sugarplum_mig::connection::GetPortStreamOutofline;
use sugarplum_mig::connection::event_stream::{NotificationRecord, StreamRecord};
use sugarplum_mig::formats::plist::{Dictionary, Plist, Value};
use sugarplum_mig::message::Message;
use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
use sugarplum_mig::session::{
    CreateApplication, GetDockRectWithReason, GetDockRectWithReasonReply, NotifyKind,
    PostBroadcastNotification, SetConnectionNotifyInterests, SetDockRectWithReason,
    SetProcessNotifyInterests, SetUniversalOwner, Word,
};
use sugarplum_mig::spaces::{SpaceCreate, SpaceCreateOptions, SpaceDestroy};
use sugarplum_mig::transaction::{Operation, OperationList, TransactionCommitAsync};
use sugarplum_mig::window::{GetWindowLevel, OrderWindow, SetWindowLevel};
use sugarplum_models::{
    ConnectionId, DesktopPoint, DockOrientation, DockReason, EvdevCode, HostTime, OrderMode,
    OrderPlace, Pid, ProcessSerialNumber, SpaceId, SpaceMask, WindowId, WindowLevel,
};
use sugarplum_protocol::ServerMessage;
use sugarplum_windowserver_base::{Effects, Input, SurfaceContent};
use sugarplum_windowserver_mach::MachWindowServer;
use sugarplum_windowserver_mach::limits::MAX_SPACES_PER_CONNECTION;

use crate::support::{
    NoPixels, ask, client_with_window, connect, flush, presenter, recorded, reply, retcode, send,
    server, shaped_client, word,
};

type Server = MachWindowServer<NoPixels>;

/// Dock's process in the recording, which its `CreateApplication` names.
const DOCK: u32 = 1225;
const FINDER: u32 = 1226;

/// The connections that a request's effects wake.
fn woken(fx: &Effects) -> Vec<ConnectionId> {
    let wakes = |message: &ServerMessage| matches!(message, ServerMessage::MachWake { .. });
    let wakes = fx.deliveries.iter().filter(|sent| wakes(&sent.message));
    wakes.map(|sent| sent.to).collect()
}

/// The records that a connection finds in its event stream.
fn fetch(server: &mut Server, client: ConnectionId, pid: u32) -> Vec<StreamRecord> {
    let answer = ask(server, client, pid, 5, &GetPortStreamOutofline.encode());
    let message = Message::parse(&answer).unwrap();
    StreamRecord::decode_stream(message.region(0).unwrap_or(&[])).unwrap()
}

/// The notifications that a connection finds in its event stream.
fn notifications(server: &mut Server, client: ConnectionId, pid: u32) -> Vec<NotificationRecord> {
    let records = fetch(server, client, pid).into_iter();
    let notifications = records.filter_map(|record| match record {
        StreamRecord::Notification(notification) => Some(notification),
        StreamRecord::Event(_) => None,
    });
    notifications.collect()
}

fn application(server: &mut Server, client: ConnectionId, pid: u32, low: u32) {
    let create = CreateApplication {
        psn: ProcessSerialNumber { high: 0, low },
        pid: Pid(pid),
        name: "App".into(),
        constants: [Word(0); 3],
        trailer: [Word(0); 3],
    };
    assert_eq!(retcode(&ask(server, client, pid, 5, &create.encode())), 0);
}

fn status(
    server: &mut Server,
    client: ConnectionId,
    pid: u32,
    request: &impl RequestMessage,
) -> i32 {
    retcode(&ask(server, client, pid, 5, &request.encode()))
}

/// The recorded start of Dock and its app switcher, on two connections: every request is answered as Big Sur did, and the
/// state is what Dock asked for.
#[test]
fn docks_recorded_start_builds_its_windows_surfaces_and_spaces() {
    /// What Big Sur's numbers in the recording are here.
    #[derive(Default)]
    struct Ours {
        windows: FxHashMap<u32, u32>,
        surfaces: FxHashMap<u32, u32>,
        spaces: FxHashMap<u32, u32>,
        connections: FxHashMap<u32, u32>,
    }

    impl Ours {
        /// The request with our numbers in place of the recorded ones, which every request must know.
        fn translate(&self, id: i32, request: &[u8]) -> Vec<u8> {
            let message = Message::parse(request).unwrap();
            // Where the first word after the NDR record is.
            let body = message.body.as_ptr() as usize - request.as_ptr() as usize + 8;
            let blob = message.header.size as usize;
            let (windows, surfaces) = (&self.windows, &self.surfaces);
            let (spaces, connections) = (&self.spaces, &self.connections);
            let numbers: &[(usize, &FxHashMap<u32, u32>)] = match id {
                29210 | 29212 | 29225 | 29248 | 29290 | 29679 => &[(body, windows)],
                29293 | 29295 | 29300 | 29304 => &[(body, windows), (body + 4, surfaces)],
                29519 => &[(blob, windows), (blob + 4, spaces)],
                29522 => &[(blob, spaces)],
                29529 => &[(body, spaces)],
                29381 | 29440 => &[(body, connections)],
                29351 => &[(body + 8, connections)],
                _ => &[],
            };
            let mut bytes = request.to_vec();
            for &(at, numbers) in numbers {
                let theirs = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
                let ours = numbers.get(&theirs);
                let ours = ours.unwrap_or_else(|| panic!("routine {id}: no {theirs:#x}"));
                bytes[at..at + 4].copy_from_slice(&ours.to_le_bytes());
            }
            bytes
        }
    }

    const CREATE_WINDOW: i32 = 29463;
    const ADD_SURFACE: i32 = 29290;
    const SPACE_CREATE: i32 = 29528;
    const TRANSACTION: i32 = 29629;
    /// The routines whose reply holds the same values here as in the recording, not only the same size.
    const SAME_REPLY: [i32; 8] = [29201, 29344, 29407, 29410, 29440, 29446, 29456, 29529];

    let mut server = server();
    let main = connect(&mut server, DOCK, "com.apple.dock");
    let pictures = connect(&mut server, DOCK, "com.apple.dock");
    // The switcher's window and its connection are not in the fixture.
    let (switcher, switcher_window) = client_with_window(&mut server, DOCK);
    // The processes that the recorded requests name.
    let finder = connect(&mut server, FINDER, "com.apple.finder");
    application(&mut server, finder, FINDER, 0x13013);
    for (pid, psn) in [(52, 0x34034), (53, 0x3e03e)] {
        let client = connect(&mut server, pid, "com.apple.app");
        application(&mut server, client, pid, psn);
    }
    let mut ours = Ours::default();
    ours.windows.insert(0x58, switcher_window.0);
    ours.spaces.insert(1, 1);
    for (theirs, client) in [(0x1f11b, main), (0x1eb1b, pictures), (0x2932f, switcher)] {
        ours.connections.insert(theirs, client.0);
    }

    for (step, line) in recorded(include_str!("../fixtures/dock-startup.txt"))
        .iter()
        .enumerate()
    {
        let id = line.id.0;
        let client = [main, pictures][line.connection];
        let request = if id == TRANSACTION {
            // The window's number is packed, so the operations are written again.
            TransactionCommitAsync {
                list: OperationList::write(&[
                    Operation::SetSystemLevel {
                        wid: switcher_window,
                        level: WindowLevel::from(498),
                    },
                    Operation::OrderGroup {
                        wid: switcher_window,
                        mode: OrderMode::Place(OrderPlace::Above),
                        relative: WindowId::NONE,
                    },
                ]),
            }
            .encode()
        } else {
            ours.translate(id, &line.request)
        };
        let answer = ask(&mut server, client, DOCK, 100 + step as u32, &request);
        assert_eq!(retcode(&answer), 0, "request {step}, routine {id}");
        // The recording has no reply of `SetProcessNotifyInterests`.
        if line.reply.is_empty() {
            continue;
        }
        let (mine, theirs) = (
            Message::parse(&answer).unwrap(),
            Message::parse(&line.reply).unwrap(),
        );
        assert_eq!(
            mine.header.size, theirs.header.size,
            "request {step}, routine {id}: reply size"
        );
        if SAME_REPLY.contains(&id) {
            assert_eq!(
                mine.body[8..],
                theirs.body[8..],
                "request {step}, routine {id}: reply"
            );
        }
        let (map, at) = match id {
            CREATE_WINDOW => (&mut ours.windows, 8),
            ADD_SURFACE => (&mut ours.surfaces, 12),
            SPACE_CREATE => (&mut ours.spaces, 12),
            _ => continue,
        };
        map.insert(word(&line.reply, at), word(&answer, at));
    }

    let state = server.server();
    let wid = |theirs| WindowId(ours.windows[&theirs]);
    let space = |theirs| SpaceId(ours.spaces[&theirs].into());
    // One surface on each of the three windows, over the whole display, bound to a context.
    for theirs in [0x47, 0x48, 0x49] {
        let [surface] = state.find_window(wid(theirs)).unwrap().surfaces() else {
            panic!("window {theirs:#x} has one surface")
        };
        assert_eq!(
            surface.bounds,
            Rect::new(point2(0, 0), size2(1280, 800)),
            "window {theirs:#x}"
        );
        assert!(surface.is_ordered_in() && !surface.state.opaque);
        assert!(matches!(
            surface.state.content,
            SurfaceContent::LayerContext(_)
        ));
    }
    let owner = |theirs| state.find_window(wid(theirs)).unwrap().owner();
    assert_eq!((owner(0x47), owner(0x49)), (pictures, main));
    let ordered_in = |theirs| state.find_window(wid(theirs)).unwrap().is_ordered_in();
    // Springboard's window is made and not shown.
    assert!(ordered_in(0x47) && !ordered_in(0x48) && ordered_in(0x49));
    // The desktop picture stays in the user Space, and the others are in Dock's own. The app switcher's is destroyed.
    let spaces_of = |theirs| state.spaces_for_windows(SpaceMask::ALL, &[wid(theirs)]);
    assert_eq!(spaces_of(0x47), [SpaceId::USER]);
    assert_eq!(
        (spaces_of(0x48), spaces_of(0x49)),
        (vec![space(0x10)], vec![space(0x10)])
    );
    assert_eq!(state.space_name(space(0x10)), Some("dock"));
    // An app that asks for the Spaces it can be in does not hear of them, and neither for a window in one (masks of the
    // recording).
    assert_eq!(
        state.spaces(SpaceMask::from_bits_retain(0x0008_0007)),
        [SpaceId::USER]
    );
    assert_eq!(
        state.spaces(SpaceMask::from_bits_retain(0xb)),
        [space(0x10), space(0x11)]
    );
    let mask = SpaceMask::from_bits_retain(0x0001_0007);
    assert_eq!(state.spaces_for_windows(mask, &[wid(0x49)]), []);
    assert_eq!(state.space_type(space(0x12)), None);
    // The main connection ordered the switcher's window in, at the top, although another connection owns it.
    let window = state.find_window(switcher_window).unwrap();
    assert!(window.is_ordered_in());
    assert_eq!(i32::from(window.level()), 498);
    assert_eq!(window.own_level(), WindowLevel::Normal);
    // The Dock's rectangle is what it said, to the last bit.
    let dock = Rect::new(point2(43.0, 730.0), size2(1193.0, 70.0));
    assert_eq!(state.dock_place().rect, dock);

    // Finder finds the three broadcasts: Dock started, its rectangle and the switcher's, counted across the session.
    let told = notifications(&mut server, finder, FINDER);
    let posted: Vec<_> = told
        .iter()
        .map(|told| (told.kind.0, told.sequence))
        .collect();
    assert_eq!(posted, [(1200, 1), (1201, 2), (1202, 3)]);
    assert_eq!(told[0].payload, b"newo");

    // When Dock goes, so do its Spaces and its rectangle.
    let _ = server.disconnect(main);
    let state = server.server();
    assert_eq!(state.spaces(SpaceMask::ALL), [SpaceId::USER]);
    assert_ne!(state.dock_place().rect, dock);
    assert!(
        state.find_window(wid(0x47)).is_some(),
        "the other connection is there"
    );
}

#[test]
fn a_broadcast_reaches_every_connection_and_wakes_those_that_want_it() {
    let mut server = server();
    let dock = connect(&mut server, DOCK, "com.apple.dock");
    // The first never says what it wants, the second wants another kind, and the third's process wants this one.
    let anything = connect(&mut server, 60, "com.apple.TextEdit");
    let other = connect(&mut server, 61, "com.apple.finder");
    let (first, second) = (
        connect(&mut server, 62, "com.apple.notificationcenterui"),
        connect(&mut server, 62, "com.apple.notificationcenterui"),
    );
    let interests = |kinds: &[u32]| SetConnectionNotifyInterests {
        kinds: kinds.iter().copied().map(NotifyKind).collect(),
    };
    assert_eq!(status(&mut server, other, 61, &interests(&[904])), 0);
    assert_eq!(status(&mut server, second, 62, &interests(&[904])), 0);
    let of_process = SetProcessNotifyInterests {
        option: Word(2),
        kinds: vec![NotifyKind::DOCK_RECT],
    };
    assert_eq!(status(&mut server, first, 62, &of_process), 0);

    let post = PostBroadcastNotification {
        kind: NotifyKind::DOCK_RECT,
        payload: vec![7; 24],
    };
    let send_post = |server: &mut Server, client, pid| {
        let port = sugarplum_models::PortKind::Connection;
        send(server, client, pid, 5, port, &post.encode())
    };
    // Only the universal owner may.
    let refused = send_post(&mut server, dock, DOCK);
    assert_eq!(retcode(&reply(&refused)), 1000);
    assert!(woken(&refused).is_empty());
    assert_eq!(status(&mut server, dock, DOCK, &SetUniversalOwner), 0);
    let not_for_clients = PostBroadcastNotification {
        kind: NotifyKind(904),
        payload: Vec::new(),
    };
    assert_eq!(status(&mut server, dock, DOCK, &not_for_clients), 1000);

    let posted = send_post(&mut server, dock, DOCK);
    assert_eq!(retcode(&reply(&posted)), 0);
    // `other` is not woken. The interests of its process count for the third client's second connection too.
    assert_eq!(woken(&posted), [dock, anything, first, second]);
    // A second one before the first is fetched wakes nobody again.
    assert!(woken(&send_post(&mut server, dock, DOCK)).is_empty());
    let expected = [1, 2].map(|sequence| NotificationRecord {
        kind: post.kind,
        sequence,
        payload: post.payload.clone(),
    });
    for (client, pid) in [(dock, DOCK), (anything, 60), (first, 62), (second, 62)] {
        assert_eq!(notifications(&mut server, client, pid), expected);
    }
    // Once it wants more, it is woken for what waits.
    let port = sugarplum_models::PortKind::Connection;
    let more = send(
        &mut server,
        other,
        61,
        5,
        port,
        &interests(&[904, 1201]).encode(),
    );
    assert_eq!(woken(&more), [other]);
    assert_eq!(notifications(&mut server, other, 61), expected);
}

#[test]
fn the_docks_rectangle_is_returned_as_it_was_set_until_its_connection_closes() {
    let mut server = server();
    let dock = connect(&mut server, DOCK, "com.apple.dock");
    let (finder, wid) = client_with_window(&mut server, FINDER);
    let ask_rect =
        |server: &mut Server| ask(server, finder, FINDER, 5, &GetDockRectWithReason.encode());
    let before = ask_rect(&mut server);
    let set = SetDockRectWithReason {
        rect: Rect::new(point2(42.5, 730.0), size2(1192.25, 70.0)),
        reason: DockReason(5),
        orientation: DockOrientation::Bottom,
    };
    assert_eq!(status(&mut server, dock, DOCK, &set), 0);
    let expected = GetDockRectWithReasonReply {
        rect: set.rect,
        reason: set.reason,
        orientation: set.orientation,
    };
    assert_eq!(ask_rect(&mut server), expected.encode());
    // Windows snap to it, in whole points.
    let snaps = server.server().snapping_rects(wid).unwrap();
    let last = snaps.last().unwrap();
    assert_eq!((last.origin.y, last.size.height), (730, 70));
    // No number a client can send is a problem.
    for bad in [f32::NAN, f32::INFINITY, -1e30] {
        let odd = SetDockRectWithReason {
            rect: Rect::new(point2(bad, 0.0), size2(bad, 10.0)),
            ..set
        };
        assert_eq!(status(&mut server, dock, DOCK, &odd), 0);
        let _ = server.server().dock_bounds();
    }
    let _ = server.disconnect(dock);
    assert_eq!(ask_rect(&mut server), before);
}

#[test]
fn a_connections_spaces_are_bounded_and_its_own() {
    let mut server = server();
    let dock = connect(&mut server, DOCK, "com.apple.dock");
    let finder = connect(&mut server, FINDER, "com.apple.finder");
    let create = |options| SpaceCreate {
        options,
        attributes: Plist::write(&Value::Dictionary(Dictionary::from_iter([(
            "uuid",
            Value::from("dock"),
        )]))),
    };
    // Nobody was seen asking for a Space that outlives its connection.
    let session = create(SpaceCreateOptions::empty());
    assert_eq!(status(&mut server, dock, DOCK, &session), 1000);
    let own = create(SpaceCreateOptions::CONNECTION);
    let made = ask(&mut server, dock, DOCK, 5, &own.encode());
    let space = SpaceId(word(&made, 12).into());
    assert_eq!(server.server().space_name(space), Some("dock"));
    // The status does not tell another process that nothing happened.
    let destroy = SpaceDestroy { space };
    assert_eq!(status(&mut server, finder, FINDER, &destroy), 0);
    assert!(server.server().space_type(space).is_some());
    let user = SpaceDestroy {
        space: SpaceId::USER,
    };
    assert_eq!(status(&mut server, dock, DOCK, &user), 0);
    assert!(server.server().space_type(SpaceId::USER).is_some());
    assert_eq!(status(&mut server, dock, DOCK, &destroy), 0);
    assert_eq!(status(&mut server, dock, DOCK, &destroy), 1001);

    for _ in 0..MAX_SPACES_PER_CONNECTION {
        assert_eq!(status(&mut server, dock, DOCK, &own), 0);
    }
    assert_eq!(status(&mut server, dock, DOCK, &own), 1000);
    assert_eq!(status(&mut server, finder, FINDER, &own), 0);
    let _ = server.disconnect(dock);
    // The user Space and Finder's.
    assert_eq!(server.server().spaces(SpaceMask::ALL).len(), 2);
}

#[test]
fn a_system_level_takes_the_place_of_a_windows_own_until_the_window_goes() {
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, DOCK);
    let commit = |level| TransactionCommitAsync {
        list: OperationList::write(&[Operation::SetSystemLevel {
            wid,
            level: WindowLevel::from(level),
        }]),
    };
    let levels = |server: &Server| {
        let window = server.server().find_window(wid).unwrap();
        (i32::from(window.level()), i32::from(window.own_level()))
    };
    assert_eq!(status(&mut server, client, DOCK, &commit(498)), 0);
    assert_eq!(levels(&server), (498, 0));
    let own = SetWindowLevel {
        wid,
        level: WindowLevel::Dock,
    };
    assert_eq!(status(&mut server, client, DOCK, &own), 0);
    assert_eq!(levels(&server), (498, 20));
    assert_eq!(status(&mut server, client, DOCK, &commit(300)), 0);
    assert_eq!(levels(&server), (300, 20));
    // Clients are told its own.
    let level = ask(
        &mut server,
        client,
        DOCK,
        5,
        &GetWindowLevel { wid }.encode(),
    );
    assert_eq!(word(&level, 12), 20);
    // Another process cannot set one, and neither can the universal owner of another process.
    let stranger = connect(&mut server, FINDER, "com.apple.finder");
    assert_eq!(status(&mut server, stranger, FINDER, &SetUniversalOwner), 0);
    assert_eq!(status(&mut server, stranger, FINDER, &commit(1)), 0);
    assert_eq!(levels(&server), (300, 20));
}

#[test]
fn the_connections_of_one_process_have_their_own_windows_and_events() {
    let mut server = server();
    let (first, below) = shaped_client(&mut server, DOCK, 100, 100);
    let (second, above) = shaped_client(&mut server, DOCK, 100, 100);
    let presenting = presenter(&mut server, DOCK);
    let order = |wid| OrderWindow {
        wid,
        mode: OrderMode::Place(OrderPlace::Above),
        relative: WindowId::NONE,
    };
    // Each connection orders its own window, and not the other's until it is the universal owner.
    assert_eq!(status(&mut server, first, DOCK, &order(below)), 0);
    assert_ne!(status(&mut server, first, DOCK, &order(above)), 0);
    assert_eq!(status(&mut server, second, DOCK, &order(above)), 0);

    // Neither window has a frame, so a press goes through both.
    let click = |server: &mut Server| {
        let origin = server.server().find_window(above).unwrap().rect().origin;
        let inside = DesktopPoint::new(origin.x + 50, origin.y + 50);
        let _ = server.input(Input::Motion(inside), HostTime::default());
        for down in [true, false] {
            let code = EvdevCode(0x110);
            let _ = server.input(Input::Button { code, down }, HostTime::default());
        }
        // How many presses each connection was told of.
        [first, second].map(|client| {
            let records = fetch(server, client, DOCK);
            let events = records.iter().filter_map(StreamRecord::as_event);
            events.filter(|event| event.event_type() == Some(1)).count()
        })
    };
    assert_eq!(click(&mut server), [0, 0]);

    // The process's one presenter draws the windows of both connections.
    for wid in [below, above] {
        flush(&mut server, presenting, DOCK, wid, 100, 100);
        server.mark_presented((Pid(DOCK), wid));
    }
    assert_eq!(click(&mut server), [0, 1], "only the owner is told");

    // The first connection goes with its window. The second, its window and the presenter stay.
    let left = server.disconnect(first);
    let gone = |wid| {
        left.deliveries.iter().any(|sent| {
            sent.to == presenting
                && matches!(sent.message, ServerMessage::WindowGone { wid: gone } if gone == wid)
        })
    };
    assert!(gone(below) && !gone(above));
    assert!(server.server().find_window(below).is_none());
    assert!(server.is_presenter(presenting));
    assert_eq!(status(&mut server, second, DOCK, &order(above)), 0);
    let _ = server.disconnect(second);
    assert!(!server.is_presenter(presenting));
}
