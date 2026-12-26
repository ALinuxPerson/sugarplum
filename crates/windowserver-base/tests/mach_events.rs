//! Events for Apple's SkyLight clients over the Mach path: input to a Mach connection is queued as stream records, the
//! connection is woken once per batch, and `GetPortStreamOutofline` hands the records over.
//!
//! The reference for what a record holds is a mouse-down that Big Sur's WindowServer sent Calculator in the recording
//! `goal27-mig-paired-3` (the bytes are in [`RECORDED_MOUSE_DOWN`]).

#[path = "../../keyboard/tests/support/synthetic_layout.rs"]
mod synthetic_layout;

use std::time::Duration;

use evdev::KeyCode;
use sugarplum_ipc::mach::FrontAppOutcome;
use sugarplum_ipc::{ClientMessage, ServerMessage};
use sugarplum_models::{
    BackingType, ConnectionId, DesktopPoint, DesktopSize, DisplayChangedSeed, EvdevCode, EventMask,
    EventType, HostTime, OrderMode, OrderPlace, Pid, PortHandle, PortKind, ProcessSerialNumber,
    ReturnCode, Seq, WindowBox, WindowId, WindowLocal, WindowTags,
};
use sugarplum_skylight_protocol::connection::event_stream::{
    EventRecord, FieldId, FieldValue, StreamRecord,
};
use sugarplum_skylight_protocol::connection::{
    GetPortStreamOutofline, SessionUser, SetBackgroundEventMaskAndShape, SetKeyTranslationTable,
};
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::handshake::{ClientFlags, GetSessionPort, NewConnectionPort};
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::{CreateApplication, SetFrontProcess, Word};
use sugarplum_skylight_protocol::shmem::GetEventShmem;
use sugarplum_skylight_protocol::window::{
    CreateWindow, MoveWindowOnMatchingDisplayChangedSeed, OrderWindow, ShapeWindow,
};
use sugarplum_windowserver_base::mach::{FRONT_REPORT_TIMEOUT, MachWindowServer, Outgoing};
use sugarplum_windowserver_base::{Backings, Config, Input, WindowKey};

/// The event port handle of every test client, and its connections' pids.
const EVENT_PORT: PortHandle = PortHandle(3);
const LEFT: EvdevCode = EvdevCode(0x110);
const MS: Duration = Duration::from_millis(1);

/// The recorded event streams of `goal27-mig-paired-3`.
const RECORDED_STREAMS: &str =
    include_str!("../../skylight-protocol/src/recorded/event-streams-paired-3.txt");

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
    server: MachWindowServer<NoPixels>,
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
            hotkeys: false,
        };
        Self {
            server: MachWindowServer::new(config, SessionUser::default(), NoPixels),
            token: 1,
        }
    }

    fn send(&mut self, client: ConnectionId, pid: u32, port: PortKind, payload: &[u8]) -> Outgoing {
        self.token += 1;
        let message = ClientMessage::MachRequest {
            pid: Pid(pid),
            token: Some(Seq(self.token)),
            port,
            msgh_id: Message::parse(payload).unwrap().header.id,
            payload: payload.to_vec(),
        };
        self.server.handle(client, message)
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
        let order = OrderWindow {
            wid,
            mode: OrderMode::Place(OrderPlace::Above),
            relative: WindowId::NONE,
        };
        let _ = self.send(
            app.client,
            app.pid,
            PortKind::Connection,
            &RequestMessage::encode(&order),
        );
        // A window is on screen once its first frame was presented.
        self.server.mark_presented((Pid(app.pid), wid));
        app.window = Some(wid);
        wid
    }

    /// `GetPortStreamOutofline`: the records the reply carries, and what else the call did.
    fn fetch(&mut self, app: &App) -> (Vec<StreamRecord>, Outgoing) {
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

    /// `SetKeyTranslationTable`, which has no reply on the wire.
    fn set_key_table(&mut self, app: &App, table: Vec<u8>) {
        let _ = self.send(
            app.client,
            app.pid,
            PortKind::Connection,
            &RequestMessage::encode(&SetKeyTranslationTable { table }),
        );
    }

    /// Press (`true`) and release keys, and fetch the events that gives the app.
    fn keys(&mut self, app: &App, keys: &[(KeyCode, bool)]) -> Vec<EventRecord> {
        for &(code, down) in keys {
            let code = EvdevCode::from_key(code).xkb();
            let _ = self.input(Input::Key { code, down }, 1000 * MS);
        }
        let (records, _) = self.fetch(app);
        events(&records).into_iter().cloned().collect()
    }

    /// Press and release one key, and return the event of the press.
    fn press(&mut self, app: &App, key: KeyCode) -> EventRecord {
        let events = self.keys(app, &[(key, true), (key, false)]);
        let [down, up] = &events[..] else {
            panic!("{events:?}")
        };
        assert_eq!(
            (down.event_type(), up.event_type()),
            (Some(EventType::KEY_DOWN), Some(EventType::KEY_UP))
        );
        down.clone()
    }

    fn input(&mut self, input: Input, since_start: Duration) -> Outgoing {
        self.server.input(input, HostTime::new(since_start))
    }
}

fn reply(fx: &Outgoing) -> Vec<u8> {
    let replies: Vec<_> = fx
        .deliveries
        .iter()
        .filter(|delivery| matches!(delivery.message, ServerMessage::MachReply { .. }))
        .collect();
    let [delivery] = replies[..] else {
        panic!("expected one reply in {:?}", fx.deliveries)
    };
    let ServerMessage::MachReply { payload, .. } = &delivery.message else {
        unreachable!("only replies were kept")
    };
    payload.clone()
}

fn word(reply: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(
        Message::parse(reply).unwrap().body[at..at + 4]
            .try_into()
            .unwrap(),
    )
}

fn wakes(fx: &Outgoing, to: ConnectionId) -> usize {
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

fn types(records: &[StreamRecord]) -> Vec<EventType> {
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
    assert_eq!(
        first.deliveries.len(),
        1,
        "the wake is all it is sent: {:?}",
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
    assert_eq!(
        types(&records),
        [
            EventType::MOUSE_MOVED,
            EventType::LEFT_MOUSE_DOWN,
            EventType::LEFT_MOUSE_UP
        ],
        "move, press, release"
    );
    assert_eq!(wakes(&fx, app.client), 0, "nothing is left, so no new wake");
    // Everything the press carries.
    let down = events(&records)[1];
    assert_eq!(
        down.get(FieldId::LOCATION),
        Some(&FieldValue::Float(vec![956.0, 68.0]))
    );
    assert_eq!(
        down.get(FieldId::WINDOW_LOCATION),
        Some(&FieldValue::Float(vec![116.0, 8.0])),
        "relative to the window's top left"
    );
    assert_eq!(down.get_wide(FieldId::TIMESTAMP), Some(1_030_000_000));
    assert_eq!(down.get_int(FieldId::WINDOW), Some(wid.0));
    assert_eq!(down.get_int(FieldId::OWNER_CONNECTION), Some(app.client.0));
    assert_eq!(
        down.get_int(FieldId::RECEIVER_CONNECTION),
        Some(app.client.0)
    );
    assert_eq!(down.get_int(FieldId::BACKGROUND), Some(0));
    assert_eq!(down.get_int(FieldId::WINDOW_HEIGHT), Some(321));
    assert_eq!(down.get_int(FieldId::DISPLAY_HEIGHT), Some(800));
    assert_eq!(down.get_int(FieldId::TARGET_PID), Some(980));
    assert_eq!(
        down.get(FieldId::TARGET_PSN),
        Some(&FieldValue::Int(vec![0x33033, 0]))
    );
    assert_eq!(
        (
            down.get_int(FieldId::MOUSE_CLICK),
            down.get_int(FieldId::MOUSE_PRESSURE),
            down.get_int(FieldId::MOUSE_BUTTON_DOWN)
        ),
        (Some(1), Some(255), Some(1))
    );
    assert_eq!(down.get_int(FieldId::MOUSE_WINDOW), Some(wid.0));
    // The release: pressure and button state back to 0.
    let release = events(&records)[2];
    assert_eq!(
        (
            release.get_int(FieldId::MOUSE_PRESSURE),
            release.get_int(FieldId::MOUSE_BUTTON_DOWN)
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

#[test]
fn the_pointers_position_is_written_before_the_client_is_woken_for_the_move() {
    let (mut rig, app, _) = calculator();
    rig.activate(&app, 0x33033);
    let control = rig.server.connect().unwrap();
    let request = RequestMessage::encode(&GetEventShmem);
    let _ = rig.send(control, app.pid, PortKind::Session, &request);
    let fx = rig.input(Input::Motion(DesktopPoint::new(956, 68)), 1000 * MS);
    let [write, wake] = &fx.deliveries[..] else {
        panic!("{:?}", fx.deliveries)
    };
    assert_eq!((write.to, wake.to), (control, app.client));
    assert!(matches!(
        write.message,
        ServerMessage::MachMemoryWrite { .. }
    ));
    assert!(matches!(wake.message, ServerMessage::MachWake { .. }));
}

/// The mask HIToolbox sets while it tracks a menu: presses and releases of the buttons, moves, drags and the scroll wheel.
const TRACKING_MASK: EventMask = EventMask::from_bits_retain(0x0240_00fe);

/// `SLSSetBackgroundEventMask`, as Calculator sent it in `goal27-mig-paired-3`, but for its mask.
fn background_mask(mask: EventMask) -> SetBackgroundEventMaskAndShape {
    let requests = include_str!("fixtures/calculator-windows.txt");
    let line = requests
        .lines()
        .find_map(|line| line.strip_prefix("29253 "))
        .unwrap();
    let recorded = hex(line.split(' ').next().unwrap());
    let message = Message::parse(&recorded).unwrap();
    let request = SetBackgroundEventMaskAndShape::decode(&message).unwrap();
    assert!(!request.sets_shape && request.shape.is_null());
    SetBackgroundEventMaskAndShape { mask, ..request }
}

#[test]
fn a_background_mask_reaches_the_whole_screen_until_the_app_has_a_shape() {
    let (mut rig, app, _) = calculator();
    let mut other = rig.app(981, 0x34034);
    let under = rig.window(&mut other, DesktopPoint::new(100, 100), (200, 200));
    rig.activate(&app, 0x33033);
    let control = rig.server.connect().unwrap();
    let request = RequestMessage::encode(&GetEventShmem);
    let _ = rig.send(control, app.pid, PortKind::Session, &request);

    let alone = background_mask;
    let shaped = |mask, shape| SetBackgroundEventMaskAndShape {
        mask,
        shape,
        sets_shape: true,
    };
    let corner = Region::from_box(euclid::Box2D::new(
        euclid::point2(0, 0),
        euclid::point2(50, 50),
    ));
    let zero = EventMask::empty();
    for (step, (request, everywhere)) in [
        (alone(TRACKING_MASK), true),
        (alone(zero), false),
        (alone(TRACKING_MASK), true),
        (shaped(TRACKING_MASK, corner), false),
        (alone(TRACKING_MASK), false),
        (alone(zero), false),
        (alone(TRACKING_MASK), false),
        (shaped(zero, Region::default()), false),
        (alone(TRACKING_MASK), true),
        (shaped(TRACKING_MASK, Region::default()), true),
    ]
    .into_iter()
    .enumerate()
    {
        let payload = RequestMessage::encode(&request);
        let _ = rig.send(app.client, app.pid, PortKind::Connection, &payload);
        let _ = rig.fetch(&app);
        // Over the other app's window, a new place each time.
        let point = DesktopPoint::new(150 + step as i32, 150);
        let moved = rig.input(Input::Motion(point), 1000 * MS);
        // The pointer's position is written once and before any wakeup, whoever gets the move.
        let writes = moved
            .deliveries
            .iter()
            .filter(|d| matches!(d.message, ServerMessage::MachMemoryWrite { .. }))
            .count();
        assert_eq!((writes, moved.deliveries[0].to), (1, control), "{step}");
        let (records, _) = rig.fetch(&app);
        if !everywhere {
            assert_eq!(types(&records), [], "{step}");
            continue;
        }
        assert_eq!(types(&records), [EventType::MOUSE_MOVED], "{step}");
        let event = events(&records)[0];
        assert_eq!(event.get_int(FieldId::WINDOW), Some(under.0));
        assert_eq!(event.get_int(FieldId::BACKGROUND), Some(1));
        // The window's own app gets the move too.
        let (records, _) = rig.fetch(&other);
        assert_eq!(types(&records).last(), Some(&EventType::MOUSE_MOVED));
    }
    // A press elsewhere, which closes a menu that the app has open.
    let press = Input::Button {
        code: LEFT,
        down: true,
    };
    let _ = rig.input(press, 1100 * MS);
    let (records, _) = rig.fetch(&app);
    assert_eq!(types(&records), [EventType::LEFT_MOUSE_DOWN]);
}

/// The fields a recorded event has that ours may not: the posting process's identity (the recording's events were posted
/// by the probe with `CGEventPost`, so they carry its pid, uid, gid and audit token; events WindowServer makes itself carry
/// zeros) and the timestamp copy that only server-made events have.
const POSTER_ONLY: [FieldId; 7] = [
    FieldId::SOURCE_PID,
    FieldId::SOURCE_UID,
    FieldId::SOURCE_GID,
    FieldId::FIELD_101,
    FieldId::FIELD_102,
    FieldId::SOURCE_AUDIT_TOKEN,
    FieldId::TIMESTAMP_COPY,
];

/// What legitimately differs from one run to another: the clock, the ids this server hands out, and the event number
/// (the probe's posted events carried none, so the recording has 0).
const RUN_ONLY: [FieldId; 8] = [
    FieldId::TIMESTAMP,
    FieldId::WINDOW,
    FieldId::OWNER_CONNECTION,
    FieldId::RECEIVER_CONNECTION,
    FieldId::MOUSE_WINDOW,
    FieldId::MOUSE_WINDOW_2,
    FieldId::MOUSE_NUMBER,
    FieldId::TARGET_PID,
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
    assert_eq!(ours.event_type(), Some(EventType::LEFT_MOUSE_DOWN));
    let recorded = match &StreamRecord::decode_stream(&hex(RECORDED_MOUSE_DOWN)).unwrap()[..] {
        [StreamRecord::Event(event)] => event.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(ours.format, recorded.format);
    // Every field of the recording is in ours with its value, except the poster's and the run's, and the PSN.
    for theirs in &recorded.fields {
        let id = theirs.id;
        if RUN_ONLY.contains(&id) || POSTER_ONLY.contains(&id) || id == FieldId::TARGET_PSN {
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
            recorded.get(mine.id).is_some() || mine.id == FieldId::TIMESTAMP_COPY,
            "field {} is not in the recorded mouse-down",
            mine.id
        );
    }
    // The fields appear in the recorded order (the poster-only ones aside).
    let order = |event: &EventRecord| -> Vec<FieldId> {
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
            ours.get_int(FieldId::SOURCE_PID),
            ours.get_int(FieldId::SOURCE_UID),
            ours.get_int(FieldId::SOURCE_GID)
        ),
        (Some(0), Some(0), Some(0))
    );
    assert_eq!(ours.get_int(FieldId::MOUSE_NUMBER), Some(1));
}

/// The layout-dependent fields of a key event: 76, 77, 78, 80 and 81, and the text of 82.
fn characters(event: &EventRecord) -> ([u32; 5], Vec<u32>) {
    let fields = [
        FieldId::KEY_CHARACTER_SET,
        FieldId::KEY_CHARACTER,
        FieldId::KEY_PLAIN_CHARACTER,
        FieldId::KEY_CONTENTS,
        FieldId::KEY_DEAD_STATE,
    ];
    let Some(FieldValue::Int(text)) = event.get(FieldId::KEY_TEXT) else {
        panic!("{event:?}")
    };
    (fields.map(|id| event.get_int(id).unwrap()), text.clone())
}

/// The fields of a key that types one character, the same with every modifier.
fn typed(character: u32) -> ([u32; 5], Vec<u32>) {
    ([252, character, character, 10, 0], vec![character])
}

/// A server with a front app, whose keys the app gets.
fn typing() -> (Rig, App) {
    let mut rig = Rig::new();
    let app = rig.app(980, 0x33033);
    rig.activate(&app, 0x33033);
    (rig, app)
}

#[test]
fn modifier_keys_become_flags_changed_events() {
    let (mut rig, app, _) = calculator();
    // Activate, so the keys have an app to go to.
    rig.activate(&app, 0x33033);
    let shift = KeyCode::KEY_LEFTSHIFT;
    let changes = rig.keys(&app, &[(shift, true), (shift, false)]);
    let [down, up] = &changes[..] else {
        panic!("{changes:?}")
    };
    assert_eq!(
        (down.event_type(), up.event_type()),
        (
            Some(EventType::FLAGS_CHANGED),
            Some(EventType::FLAGS_CHANGED)
        )
    );
    assert_eq!(down.get_int(FieldId::KEY_CODE), Some(56));
    assert_eq!(
        down.get_int(FieldId::FLAGS),
        Some(0x2_0002),
        "left Shift: the mask and the left device bit"
    );
    assert_eq!(up.get_int(FieldId::FLAGS), Some(0));
    assert_eq!(down.get_int(FieldId::OWNER_CONNECTION), Some(app.client.0));
    assert_eq!(down.get_int(FieldId::WINDOW), Some(0));
    assert_eq!(down.get_int(FieldId::KEY_KEYBOARD_TYPE), Some(40));
    assert_eq!(characters(down), ([0; 5], vec![]));
    // The flags a click carries are the same mapping.
    let _ = rig.input(
        Input::Key {
            code: EvdevCode::from_key(shift).xkb(),
            down: true,
        },
        200 * MS,
    );
    click(&mut rig, DesktopPoint::new(900, 100), 300 * MS);
    let (records, _) = rig.fetch(&app);
    let press = events(&records)
        .into_iter()
        .find(|e| e.event_type() == Some(EventType::LEFT_MOUSE_DOWN))
        .unwrap();
    assert_eq!(press.get_int(FieldId::FLAGS), Some(0x2_0002));
}

#[test]
fn a_key_event_has_the_fields_and_layout_of_the_recorded_ones() {
    let (mut rig, app) = typing();
    let _ = rig.input(Input::Motion(DesktopPoint::new(956, 68)), 900 * MS);
    rig.set_key_table(&app, synthetic_layout::synthetic_layout());
    let _ = rig.fetch(&app);
    let ours = rig.keys(&app, &[(KeyCode::KEY_Q, true), (KeyCode::KEY_Q, false)]);
    let recorded = RECORDED_STREAMS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .flat_map(|line| StreamRecord::decode_stream(&hex(line)).unwrap());
    let recorded: Vec<StreamRecord> = recorded.collect();
    assert_eq!(ours.len(), 2);
    // The recording has Q (12) typed without modifiers, and the made-up layout has it in the same place.
    for (ours, kind) in ours.iter().zip([EventType::KEY_DOWN, EventType::KEY_UP]) {
        let theirs = events(&recorded)
            .into_iter()
            .find(|event| {
                event.event_type() == Some(kind)
                    && event.get_int(FieldId::KEY_CODE) == Some(12)
                    && event.get_int(FieldId::FLAGS) == Some(0)
            })
            .unwrap();
        let ids = |event: &EventRecord| -> Vec<FieldId> {
            let ids = event.fields.iter().map(|field| field.id);
            ids.filter(|id| !POSTER_ONLY.contains(id)).collect()
        };
        assert_eq!(ids(ours), ids(theirs));
        for field in &theirs.fields {
            let differs = POSTER_ONLY.contains(&field.id)
                || RUN_ONLY.contains(&field.id)
                || [
                    FieldId::TARGET_PSN,
                    FieldId::LOCATION,
                    FieldId::KEY_KEYBOARD_TYPE,
                ]
                .contains(&field.id);
            if !differs {
                assert_eq!(ours.get(field.id), Some(&field.value), "field {}", field.id);
            }
        }
        assert_eq!(
            ours.get(FieldId::LOCATION),
            Some(&FieldValue::Float(vec![956.0, 68.0])),
            "where the pointer is"
        );
        assert_eq!(ours.get_int(FieldId::OWNER_CONNECTION), Some(app.client.0));
    }
}

#[test]
fn keys_before_any_table_use_the_us_keyboard_and_carry_no_text() {
    let (mut rig, app) = typing();
    let a = rig.press(&app, KeyCode::KEY_A);
    assert_eq!(a.get_int(FieldId::KEY_CODE), Some(0));
    assert_eq!(characters(&a), ([0, 97, 97, 0x20, 0], vec![]));
    let up = rig.press(&app, KeyCode::KEY_UP);
    assert_eq!(
        characters(&up),
        ([252, 0xf700, 0xffff_f700, 0x22, 0], vec![])
    );
    let events = rig.keys(
        &app,
        &[
            (KeyCode::KEY_LEFTSHIFT, true),
            (KeyCode::KEY_1, true),
            (KeyCode::KEY_LEFTCTRL, true),
            (KeyCode::KEY_A, true),
        ],
    );
    assert_eq!(characters(&events[1]), ([0, 33, 33, 0x20, 0], vec![]));
    // Control counts in 77 only.
    assert_eq!(characters(&events[3]), ([0, 1, 65, 0x20, 0], vec![]));
}

#[test]
fn one_clients_table_serves_the_keys_of_another() {
    let mut rig = Rig::new();
    let first = rig.app(980, 0x33033);
    let second = rig.app(981, 0x34034);
    rig.activate(&second, 0x34034);
    rig.set_key_table(&first, synthetic_layout::synthetic_layout());
    // Option-A is U+00E5 in the made-up layout, and field 78 ignores Option.
    let events = rig.keys(
        &second,
        &[(KeyCode::KEY_LEFTALT, true), (KeyCode::KEY_A, true)],
    );
    assert_eq!(characters(&events[1]), ([252, 0xe5, 97, 10, 0], vec![0xe5]));
    // It outlives the client that sent it.
    let _ = rig.server.disconnect(first.client);
    let events = rig.keys(
        &second,
        &[(KeyCode::KEY_LEFTALT, false), (KeyCode::KEY_A, true)],
    );
    assert_eq!(characters(&events[1]), typed(97));
}

/// The made-up layout with another character for Q.
fn layout_with_q(character: u8) -> Vec<u8> {
    let mut layout = synthetic_layout::synthetic_layout();
    let q = u32::from_le_bytes(layout[24..28].try_into().unwrap()) as usize;
    let plain_table = u32::from_le_bytes(layout[q + 8..q + 12].try_into().unwrap()) as usize;
    let q = plain_table + usize::from(synthetic_layout::Q) * 2;
    assert_eq!(layout[q], b'q');
    layout[q] = character;
    layout
}

#[test]
fn an_empty_table_falls_back_to_the_first_one_sent() {
    let (mut rig, app) = typing();
    rig.set_key_table(&app, Vec::new());
    assert_eq!(
        characters(&rig.press(&app, KeyCode::KEY_Q)),
        ([0, 113, 113, 0x20, 0], vec![]),
        "nothing to fall back to"
    );
    rig.set_key_table(&app, layout_with_q(b'1'));
    rig.set_key_table(&app, layout_with_q(b'2'));
    assert_eq!(characters(&rig.press(&app, KeyCode::KEY_Q)), typed(50));
    rig.set_key_table(&app, Vec::new());
    assert_eq!(characters(&rig.press(&app, KeyCode::KEY_Q)), typed(49));
}

#[test]
fn a_table_that_cannot_be_read_leaves_the_session_with_the_default() {
    let (mut rig, app) = typing();
    let cut = |length| synthetic_layout::synthetic_layout()[..length].to_vec();
    // One that comes first is no default.
    for bad in [vec![0; 5032], vec![0xff; 3], cut(100)] {
        rig.set_key_table(&app, bad);
        let q = rig.press(&app, KeyCode::KEY_Q);
        assert_eq!(characters(&q), ([0, 113, 113, 0x20, 0], vec![]));
    }
    rig.set_key_table(&app, layout_with_q(b'1'));
    rig.set_key_table(&app, layout_with_q(b'2'));
    rig.set_key_table(&app, cut(100));
    assert_eq!(characters(&rig.press(&app, KeyCode::KEY_Q)), typed(49));
}

#[test]
fn a_table_that_fails_at_a_key_is_dropped_there() {
    let (mut rig, app) = typing();
    rig.set_key_table(&app, layout_with_q(b'1'));
    rig.set_key_table(&app, layout_with_q(b'2'));
    assert_eq!(characters(&rig.press(&app, KeyCode::KEY_Q)), typed(50));
    // The comma's state record is missing in both, so the session's table goes and then the default.
    let comma = rig.press(&app, KeyCode::KEY_COMMA);
    assert_eq!(characters(&comma), ([0, 44, 44, 0x20, 0], vec![]));
    assert_eq!(
        characters(&rig.press(&app, KeyCode::KEY_Q)),
        ([0, 113, 113, 0x20, 0], vec![])
    );
    // The next table is the default again.
    rig.set_key_table(&app, layout_with_q(b'3'));
    rig.set_key_table(&app, Vec::new());
    assert_eq!(characters(&rig.press(&app, KeyCode::KEY_Q)), typed(51));
}

#[test]
fn function_and_keypad_keys_have_their_flags_and_fixed_characters() {
    let (mut rig, app) = typing();
    rig.set_key_table(&app, synthetic_layout::synthetic_layout());
    // The made-up layout ends before these keys, so they type nothing.
    for (key, code, flags, character) in [
        (KeyCode::KEY_F1, 122, 0x80_0000, 0xf704),
        (KeyCode::KEY_UP, 126, 0xa0_0000, 0xf700),
        (KeyCode::KEY_NUMLOCK, 71, 0xa0_0000, 0xf739),
        (KeyCode::KEY_DELETE, 117, 0x80_0000, 0xf728),
    ] {
        let event = rig.press(&app, key);
        assert_eq!(event.get_int(FieldId::KEY_CODE), Some(code));
        assert_eq!(event.get_int(FieldId::FLAGS), Some(flags), "{key:?}");
        assert_eq!(
            characters(&event),
            ([252, character, 0xffff_0000 | character, 10, 0], vec![]),
            "{key:?}"
        );
    }
    let five = rig.press(&app, KeyCode::KEY_KP5);
    assert_eq!(five.get_int(FieldId::FLAGS), Some(0x20_0000));
    // Backspace is fixed too, and types 8 as in the recordings, without the Fn flag.
    let backspace = rig.press(&app, KeyCode::KEY_BACKSPACE);
    assert_eq!(backspace.get_int(FieldId::FLAGS), Some(0));
    assert_eq!(characters(&backspace), ([252, 127, 127, 10, 0], vec![8]));
}

#[test]
fn modifiers_change_the_characters_as_big_sur_has_it() {
    let (mut rig, app) = typing();
    rig.set_key_table(&app, synthetic_layout::synthetic_layout());
    let mut last = |keys: &[(KeyCode, bool)]| rig.keys(&app, keys).pop().unwrap();
    let (shift, control, command, caps_lock) = (
        KeyCode::KEY_LEFTSHIFT,
        KeyCode::KEY_LEFTCTRL,
        KeyCode::KEY_LEFTMETA,
        KeyCode::KEY_CAPSLOCK,
    );
    // Shift-Tab is a back tab in 77 and types a tab.
    let tab = last(&[(shift, true), (KeyCode::KEY_TAB, true)]);
    assert_eq!(characters(&tab), ([252, 25, 9, 10, 0], vec![9]));
    // Control-Shift-A.
    let a = last(&[(control, true), (KeyCode::KEY_A, true)]);
    assert_eq!(characters(&a), ([252, 1, 65, 10, 0], vec![1]));
    // Caps Lock counts in all three, and with Command in none; the event keeps its flag.
    let a = last(&[
        (control, false),
        (shift, false),
        (caps_lock, true),
        (caps_lock, false),
        (KeyCode::KEY_A, true),
    ]);
    assert_eq!(characters(&a), typed(65));
    let a = last(&[(command, true), (KeyCode::KEY_A, true)]);
    assert_eq!(characters(&a), typed(97));
    assert_eq!(a.get_int(FieldId::FLAGS), Some(0x11_0008));
    // A function key takes the changed flags.
    let up = last(&[(KeyCode::KEY_UP, true)]);
    assert_eq!(up.get_int(FieldId::FLAGS), Some(0xb0_0008));
}

#[test]
fn a_dead_key_waits_for_the_next_key_until_one_goes_up() {
    let (mut rig, app) = typing();
    rig.set_key_table(&app, synthetic_layout::synthetic_layout());
    let (dead, a) = (KeyCode::KEY_LEFTBRACE, KeyCode::KEY_A);
    // The dead key has its own character in 77 and 78 and types nothing. A pressed before it is released combines.
    let events = rig.keys(&app, &[(dead, true), (a, true), (a, false), (a, true)]);
    assert_eq!(characters(&events[0]), ([252, 0xb4, 0xb4, 10, 1], vec![]));
    assert_eq!(
        characters(&events[1]),
        ([252, 97, 97, 10, 0x1_0000], vec![0xe1])
    );
    assert_eq!(characters(&events[2]), typed(97));
    assert_eq!(characters(&events[3]), typed(97));
    // Its release is translated from the same state, as Big Sur does, which types it and ends the wait.
    let events = rig.keys(&app, &[(dead, true), (dead, false), (a, true)]);
    assert_eq!(
        characters(&events[1]),
        ([252, 0xb4, 0xb4, 10, 0], vec![0xb4])
    );
    assert_eq!(characters(&events[2]), typed(97));
    // The state is the session's: another app gets the key that combines.
    let _ = rig.keys(&app, &[(dead, true)]);
    let other = rig.app(981, 0x34034);
    rig.activate(&other, 0x34034);
    let events = rig.keys(&other, &[(a, true)]);
    assert_eq!(
        characters(events.last().unwrap()),
        ([252, 97, 97, 10, 0x1_0000], vec![0xe1])
    );
}

#[test]
fn a_key_that_types_several_characters_has_only_the_text() {
    let (mut rig, app) = typing();
    rig.set_key_table(&app, synthetic_layout::synthetic_layout());
    let two = rig.press(&app, KeyCode::KEY_RIGHTBRACE);
    assert_eq!(characters(&two), ([0, 0, 0, 8, 0], vec![99, 104]));
    // 25 characters are cut to the 20 an event holds.
    let many = rig.press(&app, KeyCode::KEY_BACKSLASH);
    assert_eq!(characters(&many), ([0, 0, 0, 8, 0], vec![120; 20]));
    let nothing = rig.press(&app, KeyCode::KEY_APOSTROPHE);
    assert_eq!(characters(&nothing), ([252, 0, 0, 10, 0], vec![]));
}

#[test]
fn a_key_that_no_mac_keyboard_has_is_dropped() {
    let (mut rig, app) = typing();
    let fx = rig.input(
        Input::Key {
            code: EvdevCode::from_key(KeyCode::KEY_MUTE).xkb(),
            down: true,
        },
        1000 * MS,
    );
    assert_eq!(wakes(&fx, app.client), 0);
    assert!(rig.fetch(&app).0.is_empty());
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
    assert_eq!(types(&records), [EventType::KIT_DEFINED]);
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
    assert_eq!(activated.event_type(), Some(EventType::KIT_DEFINED));
    assert_eq!(activated.get_int(FieldId::SUBTYPE), Some(1));
    let FieldValue::Int(data) = activated.get(FieldId::KIT_DATA).unwrap() else {
        panic!()
    };
    assert_eq!(
        (data.len(), data[0], data[1..].iter().sum::<u32>()),
        (15, 8, 0)
    );
    assert_eq!(activated.get_int(FieldId::FLAGS), Some(64));
    assert_eq!(activated.get_int(FieldId::WINDOW), Some(0));
    assert_eq!(
        activated.get_int(FieldId::OWNER_CONNECTION),
        Some(first.client.0)
    );
    assert_eq!(activated.get_int(FieldId::TARGET_PID), Some(980));
    assert_eq!(
        activated.get(FieldId::TARGET_PSN),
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
    assert_eq!(
        deactivated.event_type(),
        Some(EventType::PROCESS_DEACTIVATED)
    );
    assert_eq!(deactivated.get_int(FieldId::FLAGS), Some(64));
    assert_eq!(deactivated.get_int(FieldId::PROCESS_PSN_LOW), Some(0x33033));
    assert_eq!(deactivated.get_int(FieldId::PROCESS_65), Some(64));
    let (gained, _) = rig.fetch(&second);
    assert_eq!(types(&gained), [EventType::KIT_DEFINED]);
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
    let newer = rig.server.connect().unwrap();
    let new = NewConnectionPort {
        event_port: PortHandle(9),
        bundle: "com.apple.calculator".into(),
        flags: ClientFlags([0, 0, 1]),
    };
    let _ = rig.send(newer, 980, PortKind::Session, &RequestMessage::encode(&new));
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
        fx.deliveries.iter().all(|d| d.to != newer),
        "the newer connection gets no key"
    );
}

/// `SetFrontProcess` of the app registered under `psn`, by itself.
fn set_front(rig: &mut Rig, app: &App, psn: u32) -> Outgoing {
    let front = SetFrontProcess {
        psn: ProcessSerialNumber { high: 0, low: psn },
        options: Word(0),
        window: Word(0),
    };
    rig.send(
        app.client,
        app.pid,
        PortKind::Connection,
        &RequestMessage::encode(&front),
    )
}

/// The relay's control socket: the one that the requests with no connection of their own come on.
fn relay(rig: &mut Rig) -> ConnectionId {
    let client = rig.server.connect().unwrap();
    let ask = RequestMessage::encode(&GetSessionPort);
    let _ = rig.send(client, 980, PortKind::Session, &ask);
    client
}

/// The front app reports in `fx`: who gets each, the serial number and the token.
fn reports(fx: &Outgoing) -> Vec<(ConnectionId, u32, Seq)> {
    fx.deliveries
        .iter()
        .filter_map(|d| match d.message {
            ServerMessage::MachFrontApp { psn, token } => Some((d.to, psn.low, token)),
            _ => None,
        })
        .collect()
}

/// The relay's answer to a front app report.
fn answer(rig: &mut Rig, relay: ConnectionId, token: Seq, outcome: FrontAppOutcome) -> Outgoing {
    let message = ClientMessage::MachFrontAppReported { token, outcome };
    rig.server.handle(relay, message)
}

const TOLD: FrontAppOutcome = FrontAppOutcome::Told(ReturnCode::SUCCESS);

#[test]
fn an_app_hears_of_its_activation_after_launch_services_has() {
    let mut rig = Rig::new();
    let relay = relay(&mut rig);
    let mut a = rig.app(980, 0x33033);
    let mut b = rig.app(981, 0x34034);
    rig.window(&mut a, DesktopPoint::new(840, 60), (232, 321));
    rig.window(&mut b, DesktopPoint::new(100, 60), (232, 321));
    let fx = set_front(&mut rig, &a, 0x33033);
    let [(to, psn, first)] = reports(&fx)[..] else {
        panic!("{:?}", fx.deliveries)
    };
    assert_eq!((to, psn), (relay, 0x33033));
    assert_ne!(first, Seq::default());
    assert_eq!(wakes(&fx, a.client), 0);
    assert!(rig.server.awaits_front_report());
    assert!(rig.fetch(&a).0.is_empty());
    let fx = answer(&mut rig, relay, first, TOLD);
    assert_eq!(wakes(&fx, a.client), 1);
    assert!(!rig.server.awaits_front_report());
    assert_eq!(types(&rig.fetch(&a).0), [EventType::KIT_DEFINED]);

    // A click activates b: its press was queued before that and is not held, the release and the move after it are.
    click(&mut rig, DesktopPoint::new(200, 200), 1000 * MS);
    let _ = rig.input(Input::Motion(DesktopPoint::new(210, 200)), 1060 * MS);
    let lost = types(&rig.fetch(&a).0);
    assert_eq!(
        lost.last(),
        Some(&EventType::PROCESS_DEACTIVATED),
        "a is told at once: {lost:?}"
    );
    let before = types(&rig.fetch(&b).0);
    assert_eq!(
        before.last(),
        Some(&EventType::LEFT_MOUSE_DOWN),
        "{before:?}"
    );
    // An answer to another token, or from a client that is not the relay, is none.
    let second = Seq(first.0 + 1);
    let _ = answer(&mut rig, relay, first, TOLD);
    let _ = answer(&mut rig, a.client, second, TOLD);
    assert!(rig.server.awaits_front_report());
    assert!(rig.fetch(&b).0.is_empty());
    // A failed report activates the app all the same, and keeps the order.
    let failed = FrontAppOutcome::Told(ReturnCode(-600));
    let fx = answer(&mut rig, relay, second, failed);
    assert_eq!(wakes(&fx, b.client), 1);
    assert_eq!(
        types(&rig.fetch(&b).0),
        [
            EventType::KIT_DEFINED,
            EventType::LEFT_MOUSE_UP,
            EventType::MOUSE_MOVED
        ]
    );
    // The app that is already in front is not reported again.
    assert!(reports(&set_front(&mut rig, &b, 0x34034)).is_empty());
}

#[test]
fn an_app_with_no_serial_number_is_not_reported_and_ends_the_wait_of_the_one_before() {
    let mut rig = Rig::new();
    let relay = relay(&mut rig);
    let first = rig.app(980, 0x33033);
    let _ = set_front(&mut rig, &first, 0x33033);
    assert!(rig.server.awaits_front_report());
    let nameless = rig.server.connect().unwrap();
    let new = RequestMessage::encode(&NewConnectionPort {
        event_port: EVENT_PORT,
        bundle: "com.example.nameless".into(),
        flags: ClientFlags([0, 0, 1]),
    });
    let _ = rig.send(nameless, 982, PortKind::Session, &new);
    let front = SetFrontProcess {
        psn: ProcessSerialNumber::CURRENT_PROCESS,
        options: Word(0),
        window: Word(0),
    };
    let front = RequestMessage::encode(&front);
    let fx = rig.send(nameless, 982, PortKind::Connection, &front);
    assert!(reports(&fx).is_empty(), "{:?}", fx.deliveries);
    assert_eq!((wakes(&fx, first.client), wakes(&fx, nameless)), (1, 1));
    assert!(!rig.server.awaits_front_report());
    assert_eq!(
        types(&rig.fetch(&first).0),
        [EventType::KIT_DEFINED, EventType::PROCESS_DEACTIVATED]
    );
    assert_eq!(rig.server.server().pid_of(relay), None);
}

#[test]
fn a_front_app_report_that_is_not_answered_holds_the_activation_for_a_while_only() {
    let mut rig = Rig::new();
    let relay = relay(&mut rig);
    let app = rig.app(980, 0x33033);
    let now = |since_start| HostTime::new(since_start);
    // The wait starts at the time the server was last told.
    let _ = rig.server.advance(now(5000 * MS));
    let fx = set_front(&mut rig, &app, 0x33033);
    let [(_, _, token)] = reports(&fx)[..] else {
        panic!("{:?}", fx.deliveries)
    };
    let fx = rig
        .server
        .advance(now(5000 * MS + FRONT_REPORT_TIMEOUT - MS));
    assert!(fx.deliveries.is_empty());
    assert!(rig.server.awaits_front_report());
    let fx = rig.server.advance(now(5000 * MS + FRONT_REPORT_TIMEOUT));
    assert_eq!(wakes(&fx, app.client), 1);
    assert!(!rig.server.awaits_front_report());
    assert_eq!(types(&rig.fetch(&app).0), [EventType::KIT_DEFINED]);
    // The late answer changes nothing.
    assert!(answer(&mut rig, relay, token, TOLD).deliveries.is_empty());
    assert!(rig.fetch(&app).0.is_empty());
}

#[test]
fn a_relay_or_an_app_that_leaves_ends_the_wait_for_launch_services() {
    let mut rig = Rig::new();
    let first = relay(&mut rig);
    let a = rig.app(980, 0x33033);
    let b = rig.app(981, 0x34034);
    let _ = set_front(&mut rig, &a, 0x33033);
    let fx = rig.server.disconnect(first);
    assert_eq!(wakes(&fx, a.client), 1);
    assert!(!rig.server.awaits_front_report());
    assert_eq!(types(&rig.fetch(&a).0), [EventType::KIT_DEFINED]);
    // With no relay there is nobody to wait for.
    let fx = set_front(&mut rig, &b, 0x34034);
    assert!(reports(&fx).is_empty());
    assert_eq!(wakes(&fx, b.client), 1);
    let _ = rig.fetch(&b);
    let _ = rig.fetch(&a);
    // The relay is back on another socket. The app it reports leaves before the answer, and what was held goes with it.
    let second = relay(&mut rig);
    let fx = set_front(&mut rig, &a, 0x33033);
    let [(to, _, token)] = reports(&fx)[..] else {
        panic!("{:?}", fx.deliveries)
    };
    assert_eq!(to, second);
    let fx = rig.server.disconnect(a.client);
    assert!(fx.deliveries.iter().all(|d| d.to != a.client));
    assert!(!rig.server.awaits_front_report());
    assert!(answer(&mut rig, second, token, TOLD).deliveries.is_empty());
}

#[test]
fn two_quick_switches_leave_only_the_newest_app_waiting() {
    let mut rig = Rig::new();
    let relay = relay(&mut rig);
    let a = rig.app(980, 0x33033);
    let b = rig.app(981, 0x34034);
    let mut sent = reports(&set_front(&mut rig, &a, 0x33033));
    // b takes over before the relay has answered: a hears of both changes at once, in order.
    let fx = set_front(&mut rig, &b, 0x34034);
    assert_eq!((wakes(&fx, a.client), wakes(&fx, b.client)), (1, 0));
    assert_eq!(
        types(&rig.fetch(&a).0),
        [EventType::KIT_DEFINED, EventType::PROCESS_DEACTIVATED]
    );
    sent.extend(reports(&fx));
    // And back to a.
    let fx = set_front(&mut rig, &a, 0x33033);
    assert_eq!((wakes(&fx, a.client), wakes(&fx, b.client)), (0, 1));
    assert_eq!(
        types(&rig.fetch(&b).0),
        [EventType::KIT_DEFINED, EventType::PROCESS_DEACTIVATED]
    );
    sent.extend(reports(&fx));
    let [(_, _, one), (_, _, two), (_, psn, three)] = sent[..] else {
        panic!("{sent:?}")
    };
    assert!(one != two && two != three && one != three);
    assert_eq!(psn, 0x33033);
    // The relay passed on the newest only, and answers all three.
    for token in [one, two] {
        let fx = answer(&mut rig, relay, token, FrontAppOutcome::Superseded);
        assert!(fx.deliveries.is_empty());
        assert!(rig.fetch(&a).0.is_empty() && rig.fetch(&b).0.is_empty());
    }
    let fx = answer(&mut rig, relay, three, TOLD);
    assert_eq!((wakes(&fx, a.client), wakes(&fx, b.client)), (1, 0));
    assert_eq!(types(&rig.fetch(&a).0), [EventType::KIT_DEFINED]);
    assert!(rig.fetch(&b).0.is_empty());
}
