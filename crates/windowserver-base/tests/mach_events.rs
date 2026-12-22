//! Events for Apple's SkyLight clients over the Mach path: input to a Mach connection is queued as stream records, the
//! connection is woken once per batch, and `GetPortStreamOutofline` hands the records over.
//!
//! The reference for what a record holds is a mouse-down that Big Sur's WindowServer sent Calculator in the recording
//! `goal27-mig-paired-3` (the bytes are in [`RECORDED_MOUSE_DOWN`]).

use std::time::Duration;

use sugarplum_mig::connection::GetPortStreamOutofline;
use sugarplum_mig::event_stream::{EventRecord, FieldValue, StreamRecord, field};
use sugarplum_mig::handshake::{ClientFlags, NewConnectionPort};
use sugarplum_mig::message::Message;
use sugarplum_mig::region::Region;
use sugarplum_mig::routine::RequestMessage;
use sugarplum_mig::session::{CreateApplication, SetFrontProcess, Word};
use sugarplum_mig::window::{CreateWindow, MoveWindowOnMatchingDisplayChangedSeed, ShapeWindow};
use sugarplum_models::{
    BackingType, ConnectionId, DesktopPoint, DesktopSize, DisplayChangedSeed, EvdevCode, HostTime,
    OrderPlace, Pid, PortHandle, PortKind, ProcessSerialNumber, Seq, WindowBox, WindowId,
    WindowLocal, WindowTags,
};
use sugarplum_protocol::{ClientMessage, Header, ServerMessage};
use sugarplum_windowserver_base::{Backings, Config, Effects, Input, WindowKey, WindowServer};

/// The event port handle of every test client, and its connections' pids.
const EVENT_PORT: PortHandle = PortHandle(3);
const LEFT: EvdevCode = EvdevCode(0x110);
const MS: Duration = Duration::from_millis(1);

/// `goal27-mig-paired-3`: Calculator's first mouse-down, at (956, 68) over its window, which was at (840, 60), 232 by 321.
const RECORDED_MOUSE_DOWN: &str = "00000000980100000000000335400100030000003640010000000000374001000100000038c00200446f00004288000039c0020042e80000410000003a000100cf2bcab70e0000003b400100000000003340010040000000344001003333000029400100f80200002b400100f50100002c40010014000000654001003c0000002a00010000000000000000002d40010000000000664001003f00000067400100000000006840010000000000570001000000000000000000ac400800f5010000f501000014000000f501000014000000f8020000a68601000507000028400100d4030000274002003330030000000000554001003333000069400100000000006a400100410100006b4001002003000007400100000000000040010000000000014001000100000002400100ff000000034001000000000004400100000000000540010000000000064001000000000059400100000000005a400100000000005b400100400000005c400100400000006c400100010000003c400100000000003d00010000000000000000003e00010000000000000000003f40010000000000";

#[derive(Clone, Default)]
struct NoPixels;

impl Backings for NoPixels {
    fn map(&mut self, _: WindowKey) {}
    fn unmap(&mut self, _: WindowKey) {}
    fn store(&mut self, _: WindowKey, _: sugarplum_models::PixelSize, _: u32, _: &[u8]) {}
    fn pixels(&self, _: WindowKey) -> Option<&[u8]> {
        None
    }
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap())
        .collect()
}

struct Rig {
    server: WindowServer<NoPixels>,
    token: u32,
}

/// A Mach client: its connection, pid and the window it owns, if it made one.
struct App {
    client: ConnectionId,
    pid: u32,
    window: Option<WindowId>,
}

impl Rig {
    fn new() -> Self {
        let config = Config {
            desktop: DesktopSize::new(1280, 800),
            scale: sugarplum_models::DisplayScale::new(1),
            keyboard_layout: "us".to_string(),
            hotkeys: false,
            session_user: sugarplum_mig::connection::SessionUser::default(),
        };
        Self {
            server: WindowServer::new(config, NoPixels),
            token: 1,
        }
    }

    fn send(&mut self, client: ConnectionId, pid: u32, port: PortKind, payload: &[u8]) -> Effects {
        self.token += 1;
        let id = Message::parse(payload).unwrap().header.id;
        let message = ClientMessage::MachRequest {
            port,
            msgh_id: id,
            len: payload.len() as u32,
        };
        self.server.handle(
            client,
            Header {
                pid: Pid(pid),
                seq: Seq(self.token),
            },
            message,
            payload,
        )
    }

    /// A client that has connected over Mach and registered an application.
    fn app(&mut self, pid: u32, low: u32) -> App {
        let client = self.server.connect().unwrap();
        let new = NewConnectionPort {
            event_port: EVENT_PORT,
            bundle: "com.apple.calculator".into(),
            flags: ClientFlags([0, 0, 1]),
        };
        let _ = self.send(
            client,
            pid,
            PortKind::Session,
            &RequestMessage::encode(&new),
        );
        let app = CreateApplication {
            psn: ProcessSerialNumber { high: 0, low },
            pid: Pid(pid),
            name: "Calculator".into(),
            constants: [Word(0x186a6), Word(0x2030), Word(3)],
            trailer: [Word(0), Word(0), Word(0x10)],
        };
        let _ = self.send(
            client,
            pid,
            PortKind::Connection,
            &RequestMessage::encode(&app),
        );
        App {
            client,
            pid,
            window: None,
        }
    }

    /// Give the app a window of `size` at `origin`, ordered in.
    fn window(&mut self, app: &mut App, origin: DesktopPoint, size: (i32, i32)) -> WindowId {
        let region = |width, height| -> Region<WindowLocal> {
            Region::from_box(WindowBox::new(
                euclid::point2(0, 0),
                euclid::point2(width, height),
            ))
        };
        let create = CreateWindow {
            backing: BackingType::Buffered,
            shape: region(0, 0).cast_unit(),
            flags: 0,
            tags: WindowTags::default(),
            extra: 0,
        };
        let fx = self.send(
            app.client,
            app.pid,
            PortKind::Connection,
            &RequestMessage::encode(&create),
        );
        let created = reply(&fx);
        let wid = WindowId(word(&created, 8));
        let shape = ShapeWindow {
            wid,
            shape: region(size.0, size.1),
            mode: 1,
            flag: false,
        };
        let _ = self.send(
            app.client,
            app.pid,
            PortKind::Connection,
            &RequestMessage::encode(&shape),
        );
        let moved = MoveWindowOnMatchingDisplayChangedSeed {
            wid,
            point: origin,
            seed: DisplayChangedSeed(4),
        };
        let _ = self.send(
            app.client,
            app.pid,
            PortKind::Connection,
            &RequestMessage::encode(&moved),
        );
        let _ = self.server.handle(
            app.client,
            Header {
                pid: Pid(app.pid),
                seq: Seq::default(),
            },
            ClientMessage::Order {
                wid,
                place: OrderPlace::Above,
                relative_to: WindowId::NONE,
            },
            &[],
        );
        // A window is on screen once its first frame was presented.
        self.server.mark_presented((Pid(app.pid), wid));
        app.window = Some(wid);
        wid
    }

    /// `GetPortStreamOutofline`: the records the reply carries, and what else the call did.
    fn fetch(&mut self, app: &App) -> (Vec<StreamRecord>, Effects) {
        let fx = self.send(
            app.client,
            app.pid,
            PortKind::Connection,
            &RequestMessage::encode(&GetPortStreamOutofline),
        );
        let answered = reply(&fx);
        let message = Message::parse(&answered).unwrap();
        let stream = message.region(0).unwrap_or(&[]).to_vec();
        (StreamRecord::decode_stream(&stream).unwrap(), fx)
    }

    /// The app registered under `psn` becomes the front app, and its records are fetched and dropped.
    fn activate(&mut self, app: &App, psn: u32) {
        let front = SetFrontProcess {
            psn: ProcessSerialNumber { high: 0, low: psn },
            options: Word(0),
            window: Word(0),
        };
        let _ = self.send(
            app.client,
            app.pid,
            PortKind::Connection,
            &RequestMessage::encode(&front),
        );
        let _ = self.fetch(app);
    }

    fn input(&mut self, input: Input, since_start: Duration) -> Effects {
        self.server.input(input, HostTime::new(since_start))
    }
}

fn reply(fx: &Effects) -> Vec<u8> {
    let replies: Vec<_> = fx
        .deliveries
        .iter()
        .filter(|delivery| matches!(delivery.message, ServerMessage::MachReply { .. }))
        .collect();
    let [delivery] = replies[..] else {
        panic!("expected one reply in {:?}", fx.deliveries)
    };
    delivery.payload.clone()
}

fn word(reply: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(
        Message::parse(reply).unwrap().body[at..at + 4]
            .try_into()
            .unwrap(),
    )
}

fn wakes(fx: &Effects, to: ConnectionId) -> usize {
    fx.deliveries
        .iter()
        .filter(|d| {
            d.to == to
                && matches!(d.message, ServerMessage::MachWake { port } if port == EVENT_PORT)
        })
        .count()
}

fn events(records: &[StreamRecord]) -> Vec<&EventRecord> {
    records.iter().filter_map(StreamRecord::as_event).collect()
}

fn types(records: &[StreamRecord]) -> Vec<u32> {
    events(records)
        .iter()
        .map(|event| event.event_type().unwrap())
        .collect()
}

/// A pointer at `point`, put there with no event sent: before any input the pointer is at the origin.
fn click(rig: &mut Rig, point: DesktopPoint, down: Duration) {
    let _ = rig.input(Input::Motion(point), down - 20 * MS);
    let _ = rig.input(
        Input::Button {
            code: LEFT,
            down: true,
        },
        down,
    );
    let _ = rig.input(
        Input::Button {
            code: LEFT,
            down: false,
        },
        down + 50 * MS,
    );
}

/// A rig with one Mach app and a 232 by 321 window at (840, 60), like Calculator's in the recording.
fn calculator() -> (Rig, App, WindowId) {
    let mut rig = Rig::new();
    let mut app = rig.app(980, 0x33033);
    let wid = rig.window(&mut app, DesktopPoint::new(840, 60), (232, 321));
    (rig, app, wid)
}

#[test]
fn a_click_is_queued_in_order_with_one_wake_and_fetched_on_request() {
    let (mut rig, app, wid) = calculator();
    // The app is already front, so the click activates nothing.
    rig.activate(&app, 0x33033);
    let point = DesktopPoint::new(956, 68);
    let first = rig.input(Input::Motion(point), 1000 * MS);
    assert_eq!(
        wakes(&first, app.client),
        1,
        "the first record wakes the client"
    );
    assert!(
        first.deliveries.iter().all(|d| !matches!(
            d.message,
            ServerMessage::Input(_) | ServerMessage::InputState { .. }
        )),
        "a Mach client is sent no input messages: {:?}",
        first.deliveries
    );
    let down = rig.input(
        Input::Button {
            code: LEFT,
            down: true,
        },
        1030 * MS,
    );
    let up = rig.input(
        Input::Button {
            code: LEFT,
            down: false,
        },
        1080 * MS,
    );
    assert_eq!(
        (wakes(&down, app.client), wakes(&up, app.client)),
        (0, 0),
        "a wakeup is pending until the client fetches"
    );
    let (records, fx) = rig.fetch(&app);
    assert_eq!(types(&records), [5, 1, 2], "move, press, release");
    assert_eq!(wakes(&fx, app.client), 0, "nothing is left, so no new wake");
    // Everything the press carries.
    let down = events(&records)[1];
    assert_eq!(
        down.get(field::LOCATION),
        Some(&FieldValue::Float(vec![956.0, 68.0]))
    );
    assert_eq!(
        down.get(field::WINDOW_LOCATION),
        Some(&FieldValue::Float(vec![116.0, 8.0])),
        "relative to the window's top left"
    );
    assert_eq!(down.get_wide(field::TIMESTAMP), Some(1_030_000_000));
    assert_eq!(down.get_int(field::WINDOW), Some(wid.0));
    assert_eq!(down.get_int(field::OWNER_CONNECTION), Some(app.client.0));
    assert_eq!(down.get_int(field::RECEIVER_CONNECTION), Some(app.client.0));
    assert_eq!(down.get_int(field::BACKGROUND), Some(0));
    assert_eq!(down.get_int(field::WINDOW_HEIGHT), Some(321));
    assert_eq!(down.get_int(field::DISPLAY_HEIGHT), Some(800));
    assert_eq!(down.get_int(field::TARGET_PID), Some(980));
    assert_eq!(
        down.get(field::TARGET_PSN),
        Some(&FieldValue::Int(vec![0x33033, 0]))
    );
    assert_eq!(
        (
            down.get_int(field::MOUSE_CLICK),
            down.get_int(field::MOUSE_PRESSURE),
            down.get_int(field::MOUSE_BUTTON_DOWN)
        ),
        (Some(1), Some(255), Some(1))
    );
    assert_eq!(down.get_int(field::MOUSE_WINDOW), Some(wid.0));
    // The release: pressure and button state back to 0.
    let release = events(&records)[2];
    assert_eq!(
        (
            release.get_int(field::MOUSE_PRESSURE),
            release.get_int(field::MOUSE_BUTTON_DOWN)
        ),
        (Some(0), Some(0))
    );
    // A later input wakes again, because the fetch cleared the pending wakeup.
    let again = rig.input(Input::Motion(DesktopPoint::new(957, 68)), 1200 * MS);
    assert_eq!(wakes(&again, app.client), 1);
    // A fetch with nothing queued answers an empty stream.
    let _ = rig.fetch(&app);
    let (records, fx) = rig.fetch(&app);
    assert!(records.is_empty());
    assert_eq!(wakes(&fx, app.client), 0);
}

/// The fields a recorded event has that ours may not: the posting process's identity (the recording's events were posted
/// by the probe with `CGEventPost`, so they carry its pid, uid, gid and audit token; events WindowServer makes itself carry
/// zeros) and the timestamp copy that only server-made events have.
const POSTER_ONLY: [u16; 7] = [
    field::SOURCE_PID,
    field::SOURCE_UID,
    field::SOURCE_GID,
    101,
    102,
    field::SOURCE_AUDIT_TOKEN,
    field::TIMESTAMP_COPY,
];

/// What legitimately differs from one run to another: the clock, the ids this server hands out, and the event number
/// (the probe's posted events carried none, so the recording has 0).
const RUN_ONLY: [u16; 8] = [
    field::TIMESTAMP,
    field::WINDOW,
    field::OWNER_CONNECTION,
    field::RECEIVER_CONNECTION,
    field::MOUSE_WINDOW,
    field::MOUSE_WINDOW_2,
    field::MOUSE_NUMBER,
    field::TARGET_PID,
];

#[test]
fn a_mouse_down_has_the_fields_and_layout_of_the_recorded_one() {
    let (mut rig, app, _) = calculator();
    let _ = rig.input(Input::Motion(DesktopPoint::new(956, 68)), 1000 * MS);
    let _ = rig.input(
        Input::Button {
            code: LEFT,
            down: true,
        },
        1030 * MS,
    );
    let (records, _) = rig.fetch(&app);
    let ours = events(&records)[1];
    assert_eq!(ours.event_type(), Some(1));
    let recorded = match &StreamRecord::decode_stream(&hex(RECORDED_MOUSE_DOWN)).unwrap()[..] {
        [StreamRecord::Event(event)] => event.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(ours.format, recorded.format);
    // Every field of the recording is in ours with its value, except the poster's and the run's, and the PSN.
    for theirs in &recorded.fields {
        let id = theirs.id;
        if RUN_ONLY.contains(&id) || POSTER_ONLY.contains(&id) || id == field::TARGET_PSN {
            continue;
        }
        assert_eq!(
            ours.get(id),
            Some(&theirs.value),
            "field {id} of the recorded mouse-down"
        );
    }
    // Ours has nothing the recording lacks but the server-made timestamp copy.
    for mine in &ours.fields {
        assert!(
            recorded.get(mine.id).is_some() || mine.id == field::TIMESTAMP_COPY,
            "field {} is not in the recorded mouse-down",
            mine.id
        );
    }
    // The fields appear in the recorded order (the poster-only ones aside).
    let order = |event: &EventRecord| -> Vec<u16> {
        event
            .fields
            .iter()
            .map(|f| f.id)
            .filter(|id| !POSTER_ONLY.contains(id))
            .collect()
    };
    assert_eq!(order(ours), order(&recorded));
    // The posting process's fields are zero, and the event number counts presses from 1.
    assert_eq!(
        (
            ours.get_int(field::SOURCE_PID),
            ours.get_int(field::SOURCE_UID),
            ours.get_int(field::SOURCE_GID)
        ),
        (Some(0), Some(0), Some(0))
    );
    assert_eq!(ours.get_int(field::MOUSE_NUMBER), Some(1));
}

#[test]
fn modifier_keys_become_flags_changed_events_and_other_keys_wait_for_the_next_increment() {
    let (mut rig, app, _) = calculator();
    // Activate, so the keys have an app to go to.
    let front = SetFrontProcess {
        psn: ProcessSerialNumber {
            high: 0,
            low: 0x33033,
        },
        options: Word(0),
        window: Word(0),
    };
    let _ = rig.send(
        app.client,
        app.pid,
        PortKind::Connection,
        &RequestMessage::encode(&front),
    );
    let _ = rig.fetch(&app);
    let shift = EvdevCode(42).xkb();
    let a = EvdevCode(30).xkb();
    let _ = rig.input(
        Input::Key {
            code: shift,
            down: true,
        },
        100 * MS,
    );
    let _ = rig.input(
        Input::Key {
            code: a,
            down: true,
        },
        110 * MS,
    );
    let _ = rig.input(
        Input::Key {
            code: a,
            down: false,
        },
        120 * MS,
    );
    let _ = rig.input(
        Input::Key {
            code: shift,
            down: false,
        },
        130 * MS,
    );
    let (records, _) = rig.fetch(&app);
    assert_eq!(
        types(&records),
        [12, 12],
        "the letter keys are not delivered yet"
    );
    let [down, up] = events(&records)[..] else {
        unreachable!()
    };
    assert_eq!(down.get_int(field::KEY_CODE), Some(56));
    assert_eq!(
        down.get_int(field::FLAGS),
        Some(0x2_0002),
        "left Shift: the mask and the left device bit"
    );
    assert_eq!(up.get_int(field::FLAGS), Some(0));
    assert_eq!(down.get_int(field::OWNER_CONNECTION), Some(app.client.0));
    assert_eq!(down.get_int(field::WINDOW), Some(0));
    assert_eq!(down.get_int(field::KEY_KEYBOARD_TYPE), Some(40));
    // The flags a click carries are the same mapping.
    let _ = rig.input(
        Input::Key {
            code: shift,
            down: true,
        },
        200 * MS,
    );
    click(&mut rig, DesktopPoint::new(900, 100), 300 * MS);
    let (records, _) = rig.fetch(&app);
    let press = events(&records)
        .into_iter()
        .find(|e| e.event_type() == Some(1))
        .unwrap();
    assert_eq!(press.get_int(field::FLAGS), Some(0x2_0002));
}

#[test]
fn leftovers_beyond_a_reply_wake_the_client_again_until_the_queue_is_empty() {
    let (mut rig, app, _) = calculator();
    // Moves alternate with presses so that none can be merged, and the queue stays under its own cap.
    let mut woke = 0;
    for step in 0..120 {
        let point = DesktopPoint::new(900 + (step % 50), 100 + step / 50);
        woke += wakes(
            &rig.input(Input::Motion(point), (1000 + step as u32) * MS),
            app.client,
        );
        let fx = rig.input(
            Input::Button {
                code: LEFT,
                down: step % 2 == 0,
            },
            (1000 + step as u32) * MS,
        );
        woke += wakes(&fx, app.client);
    }
    assert_eq!(woke, 1, "one wake for the whole batch");
    let mut fetched = 0;
    let mut rounds = 0;
    loop {
        let (records, fx) = rig.fetch(&app);
        rounds += 1;
        fetched += records.len();
        let again = wakes(&fx, app.client);
        if again == 0 {
            break;
        }
        assert_eq!(again, 1);
        assert!(rounds < 20);
    }
    assert!(rounds > 1, "a reply carries at most 16 KiB");
    assert!(fetched >= 120, "{fetched}");
    let (records, fx) = rig.fetch(&app);
    assert!((records.len(), wakes(&fx, app.client)) == (0, 0));
}

#[test]
fn a_flood_nobody_fetches_stays_within_the_queue_caps() {
    let (mut rig, app, _) = calculator();
    rig.activate(&app, 0x33033);
    let _ = rig.input(Input::Motion(DesktopPoint::new(900, 100)), 900 * MS);
    for step in 0..2000 {
        let _ = rig.input(
            Input::Button {
                code: LEFT,
                down: step % 2 == 0,
            },
            (1000 + step as u32) * MS,
        );
    }
    let mut records = 0;
    let mut rounds = 0;
    loop {
        let (batch, fx) = rig.fetch(&app);
        records += batch.len();
        rounds += 1;
        if wakes(&fx, app.client) == 0 {
            break;
        }
    }
    assert!(records <= 256, "{records}");
    assert!(records > 100, "{records} records in {rounds} fetches");
    assert!(rounds > 1, "more than a reply's worth was queued");
}

#[test]
fn a_connection_that_closes_loses_its_queue_and_another_connection_never_sees_it() {
    let mut rig = Rig::new();
    let mut a = rig.app(980, 0x33033);
    let mut b = rig.app(981, 0x34034);
    rig.window(&mut a, DesktopPoint::new(840, 60), (232, 321));
    rig.window(&mut b, DesktopPoint::new(100, 60), (232, 321));
    rig.activate(&a, 0x33033);
    click(&mut rig, DesktopPoint::new(900, 100), 1000 * MS);
    let (b_records, _) = rig.fetch(&b);
    assert!(b_records.is_empty(), "b owns nothing under the pointer");
    let (a_records, _) = rig.fetch(&a);
    assert!(!a_records.is_empty());
    // A queue that is not fetched goes with the connection.
    click(&mut rig, DesktopPoint::new(900, 100), 2000 * MS);
    assert!(rig.server.mach_connection(a.client).is_some());
    let fx = rig.server.disconnect(a.client);
    assert!(rig.server.mach_connection(a.client).is_none());
    assert!(fx.deliveries.iter().all(|d| d.to != a.client));
    // The front app went away, so b is next in line and is told it is front: that is all it hears.
    let (records, _) = rig.fetch(&b);
    assert_eq!(types(&records), [13]);
    let fx = rig.input(Input::Motion(DesktopPoint::new(901, 100)), 3000 * MS);
    assert!(
        fx.deliveries.is_empty(),
        "nobody is left to tell: {:?}",
        fx.deliveries
    );
    // A new connection starts with an empty queue.
    let fresh = rig.app(982, 0x35035);
    let (records, fx) = rig.fetch(&fresh);
    assert!(records.is_empty() && wakes(&fx, fresh.client) == 0);
}

#[test]
fn a_socket_client_still_gets_messages_and_a_mach_client_only_records() {
    let mut rig = Rig::new();
    let mach = rig.app(980, 0x33033);
    let socket = rig.server.connect().unwrap();
    let who = Header {
        pid: Pid(500),
        seq: Seq(1),
    };
    let _ = rig.server.handle(socket, who, ClientMessage::Connect, &[]);
    // A modifier changes: the socket client is told the state, and no message but the wake is for the Mach client.
    let fx = rig.input(
        Input::Key {
            code: EvdevCode(42).xkb(),
            down: true,
        },
        1000 * MS,
    );
    assert!(
        fx.deliveries
            .iter()
            .any(|d| d.to == socket && matches!(d.message, ServerMessage::InputState { .. })),
        "{:?}",
        fx.deliveries
    );
    assert!(
        fx.deliveries
            .iter()
            .all(|d| d.to != mach.client || matches!(d.message, ServerMessage::InputState { .. })),
        "{:?}",
        fx.deliveries
    );
    // Activation reaches the Mach client as a wake, and the socket client's own messages are what they were.
    let front = SetFrontProcess {
        psn: ProcessSerialNumber {
            high: 0,
            low: 0x33033,
        },
        options: Word(0),
        window: Word(0),
    };
    let fx = rig.send(
        mach.client,
        980,
        PortKind::Connection,
        &RequestMessage::encode(&front),
    );
    assert_eq!(wakes(&fx, mach.client), 1);
    assert!(
        fx.deliveries
            .iter()
            .filter(|d| d.to == mach.client)
            .all(|d| matches!(
                d.message,
                ServerMessage::MachWake { .. } | ServerMessage::MachReply { .. }
            )),
        "{:?}",
        fx.deliveries
    );
}

#[test]
fn activation_queues_the_activation_event_and_deactivation_the_process_event() {
    let mut rig = Rig::new();
    let first = rig.app(980, 0x33033);
    let second = rig.app(981, 0x34034);
    let front = |psn| SetFrontProcess {
        psn: ProcessSerialNumber { high: 0, low: psn },
        options: Word(0),
        window: Word(0),
    };
    let fx = rig.send(
        first.client,
        980,
        PortKind::Connection,
        &RequestMessage::encode(&front(0x33033)),
    );
    assert_eq!(wakes(&fx, first.client), 1);
    let (records, _) = rig.fetch(&first);
    let [activated] = events(&records)[..] else {
        panic!("{records:?}")
    };
    assert_eq!(activated.event_type(), Some(13));
    assert_eq!(activated.get_int(field::SUBTYPE), Some(1));
    let FieldValue::Int(data) = activated.get(field::KIT_DATA).unwrap() else {
        panic!()
    };
    assert_eq!(
        (data.len(), data[0], data[1..].iter().sum::<u32>()),
        (15, 8, 0)
    );
    assert_eq!(activated.get_int(field::FLAGS), Some(64));
    assert_eq!(activated.get_int(field::WINDOW), Some(0));
    assert_eq!(
        activated.get_int(field::OWNER_CONNECTION),
        Some(first.client.0)
    );
    assert_eq!(activated.get_int(field::TARGET_PID), Some(980));
    assert_eq!(
        activated.get(field::TARGET_PSN),
        Some(&FieldValue::Int(vec![0x33033, 0]))
    );
    // The second app takes over: the first is told it lost it, the second that it has it.
    let fx = rig.send(
        second.client,
        981,
        PortKind::Connection,
        &RequestMessage::encode(&front(0x34034)),
    );
    assert_eq!(
        (wakes(&fx, first.client), wakes(&fx, second.client)),
        (1, 1)
    );
    let (lost, _) = rig.fetch(&first);
    let [deactivated] = events(&lost)[..] else {
        panic!("{lost:?}")
    };
    assert_eq!(deactivated.event_type(), Some(19));
    assert_eq!(deactivated.get_int(field::FLAGS), Some(64));
    assert_eq!(deactivated.get_int(field::PROCESS_PSN), Some(0x33033));
    assert_eq!(deactivated.get_int(65), Some(64));
    let (gained, _) = rig.fetch(&second);
    assert_eq!(types(&gained), [13]);
    // Asking again for the app that is already front changes nothing and queues nothing.
    let fx = rig.send(
        second.client,
        981,
        PortKind::Connection,
        &RequestMessage::encode(&front(0x34034)),
    );
    assert_eq!(wakes(&fx, second.client), 0);
}

#[test]
fn unfetched_wakes_are_not_repeated_and_a_record_is_never_split() {
    let (mut rig, app, _) = calculator();
    let mut total = 0;
    for step in 0..5 {
        total += wakes(
            &rig.input(Input::Motion(DesktopPoint::new(900 + step, 100)), 1000 * MS),
            app.client,
        );
    }
    assert_eq!(total, 1);
    // The stream decodes whole whatever the cap cut it at.
    let mut seen = 0;
    loop {
        let (records, fx) = rig.fetch(&app);
        seen += records.len();
        if wakes(&fx, app.client) == 0 {
            break;
        }
    }
    assert_eq!(seen, 5);
}

#[test]
fn keys_use_the_connection_of_the_active_process_and_the_oldest_of_its_connections() {
    // The wake goes to the receiving connection's own event port: two connections of one process each have their own.
    let mut rig = Rig::new();
    let first = rig.app(980, 0x33033);
    let socket = rig.server.connect().unwrap();
    let new = NewConnectionPort {
        event_port: PortHandle(9),
        bundle: "com.apple.calculator".into(),
        flags: ClientFlags([0, 0, 1]),
    };
    let _ = rig.send(
        socket,
        980,
        PortKind::Session,
        &RequestMessage::encode(&new),
    );
    let front = SetFrontProcess {
        psn: ProcessSerialNumber {
            high: 0,
            low: 0x33033,
        },
        options: Word(0),
        window: Word(0),
    };
    let _ = rig.send(
        first.client,
        980,
        PortKind::Connection,
        &RequestMessage::encode(&front),
    );
    let _ = rig.fetch(&first);
    let fx = rig.input(
        Input::Key {
            code: EvdevCode(42).xkb(),
            down: true,
        },
        100 * MS,
    );
    assert_eq!(
        wakes(&fx, first.client),
        1,
        "the oldest connection of the process gets keys, on its own port"
    );
    assert!(
        fx.deliveries
            .iter()
            .all(|d| d.to != socket || matches!(d.message, ServerMessage::InputState { .. })),
        "the newer connection gets no key"
    );
}
