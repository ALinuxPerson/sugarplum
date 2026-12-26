//! What every request goes through: the errors it is refused with, and the warnings a client can cause.

use sugarplum_ipc::ClientMessage;
use sugarplum_models::{
    BackingType, ConnectionId, ContextId, MessageId, Pid, PortKind, ProcessSerialNumber,
    StructuralRegionId, StructuralRegionType, WindowId, WindowTags,
};
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_windowserver_base::WindowServer;
use tracing::Level;

use crate::support::{
    NoPixels, client_with_window, connect, region, region_of_bands, register_application, reply,
    reserve, retcode, send, server, window_region, word,
};

#[test]
fn the_stubs_errors_reach_the_client_as_the_replies_the_stub_sends() {
    use sugarplum_skylight_protocol::window::CreateWindow;
    let mut server = server();
    let client = connect(&mut server, 830, "com.apple.calculator");
    let mut token = 1;
    let mut ask = |server: &mut WindowServer<NoPixels>, request: Vec<u8>| {
        token += 1;
        reply(&send(
            server,
            client,
            830,
            token,
            PortKind::Connection,
            &request,
        ))
    };
    let make = |backing: i32, shape| CreateWindow {
        backing: BackingType::from(backing),
        shape,
        flags: 0,
        tags: WindowTags::default(),
        extra: 0,
    };
    let valid = RequestMessage::encode(&make(5, window_region(1, 1).cast_unit()));
    // A zero-size region: a 36-byte status reply of 1000. A backing the stub does not take: 1001.
    let answer = ask(
        &mut server,
        RequestMessage::encode(&make(
            5,
            sugarplum_skylight_protocol::formats::region::Region::default(),
        )),
    );
    assert_eq!((answer.len(), retcode(&answer)), (36, 1000));
    let mut backing = valid.clone();
    let at = Message::parse(&valid).unwrap().body.as_ptr() as usize - valid.as_ptr() as usize + 8;
    backing[at..at + 4].copy_from_slice(&4u32.to_le_bytes());
    let answer = ask(&mut server, backing);
    assert_eq!((answer.len(), retcode(&answer)), (36, 1001));
    // A region whose size is not the body's count is MIG_TYPE_ERROR.
    let mut resized = valid.clone();
    resized[40..44].copy_from_slice(&8u32.to_le_bytes());
    let answer = ask(&mut server, resized);
    assert_eq!((answer.len(), retcode(&answer)), (36, -300));
    assert_eq!(
        server.window_list().1,
        0,
        "no refused request made a window"
    );
}

/// What a test subscriber saw: the level and text of each event, which is its message and then its fields.
#[derive(Clone, Default)]
struct Seen(std::sync::Arc<std::sync::Mutex<Vec<(Level, String)>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Seen {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        #[derive(Default)]
        struct Text {
            message: String,
            fields: String,
        }
        impl tracing::field::Visit for Text {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    self.message = format!("{value:?}");
                } else {
                    self.fields += &format!(" {}={value:?}", field.name());
                }
            }
        }
        let mut text = Text::default();
        event.record(&mut text);
        self.0
            .lock()
            .unwrap()
            .push((*event.metadata().level(), text.message + &text.fields));
    }
}

/// The id of the first connection to a server.
const FIRST: ConnectionId = ConnectionId(0x1_0001);

/// The lines about refusals that a scenario logs.
fn refusals(scenario: impl Fn()) -> Vec<(Level, String)> {
    logged("Mach request refused", scenario)
}

/// The lines with this message that a scenario logs. It is run twice, and only the second run counts.
fn logged(message: &str, scenario: impl Fn()) -> Vec<(Level, String)> {
    use tracing_subscriber::layer::SubscriberExt;
    let seen = Seen::default();
    let subscriber = tracing_subscriber::registry().with(seen.clone());
    tracing::subscriber::with_default(subscriber, || {
        // `tracing` keeps a log line disabled if a test on another thread, which has no subscriber, is the first to reach it.
        // After one run every line is known, and the rebuild asks this thread's subscriber about each.
        scenario();
        tracing::callsite::rebuild_interest_cache();
        seen.0.lock().unwrap().clear();
        scenario();
    });
    let mut lines = std::mem::take(&mut *seen.0.lock().unwrap());
    lines.retain(|(_, line)| line.starts_with(message));
    lines
}

#[test]
fn a_warning_a_peer_can_trigger_is_logged_once_per_connection_and_kind_at_warn_and_then_at_debug() {
    let unknown = refusals(|| {
        let mut server = server();
        let first = connect(&mut server, 2500, "com.apple.calculator");
        let second = connect(&mut server, 2501, "com.apple.calculator");
        // A routine id the server does not have.
        let unknown =
            sugarplum_skylight_protocol::message::MessageBuilder::request(MessageId(29999)).build();
        for (client, pid) in [(first, 2500), (first, 2500), (first, 2500), (second, 2501)] {
            let _ = send(&mut server, client, pid, 5, PortKind::Connection, &unknown);
        }
        // The same kind again on the first connection, on another port: a repeat.
        let _ = send(&mut server, first, 2500, 6, PortKind::Session, &unknown);
    });
    assert!(
        unknown
            .iter()
            .all(|(_, line)| line.contains("there is no routine with this id")),
        "{unknown:?}"
    );
    let levels: Vec<_> = unknown.iter().map(|(level, _)| *level).collect();
    assert_eq!(
        levels,
        [
            Level::WARN,
            Level::DEBUG,
            Level::DEBUG,
            Level::WARN,
            Level::DEBUG
        ],
        "first connection: warn, debug, debug; second connection: warn; the same kind again: debug. Seen: {unknown:?}"
    );
}

#[test]
fn a_refusal_that_is_a_warning_warns_once_whatever_the_client_sends() {
    use sugarplum_skylight_protocol::session::{SetFrontProcess, Word};
    let lines = refusals(|| {
        let mut server = server();
        let client = connect(&mut server, 2500, "com.apple.calculator");
        for low in [0x5001, 0x6001] {
            let request = SetFrontProcess {
                psn: ProcessSerialNumber { high: 0, low },
                options: Word(0),
                window: Word(0),
            };
            let payload = request.encode();
            let _ = send(&mut server, client, 2500, 5, PortKind::Connection, &payload);
        }
    });
    let line = |psn: &str| {
        format!(
            "Mach request refused routine=\"SetFrontProcess\" id={} cid={FIRST} pid=2500 code=-600 reason=there is no process {psn} to bring to the front",
            SetFrontProcess::ID
        )
    };
    let expected = [
        (Level::WARN, line("0x0:0x5001")),
        (Level::DEBUG, line("0x0:0x6001")),
    ];
    assert_eq!(lines, expected);
}

#[test]
fn any_other_refusal_is_logged_at_debug() {
    use sugarplum_skylight_protocol::window::GetWindowLevel;
    let lines = refusals(|| {
        let mut server = server();
        let client = connect(&mut server, 2500, "com.apple.calculator");
        let request = GetWindowLevel { wid: WindowId(99) };
        let payload = request.encode();
        let _ = send(&mut server, client, 2500, 5, PortKind::Connection, &payload);
    });
    let line = format!(
        "Mach request refused routine=\"GetWindowLevel\" id={} cid={FIRST} pid=2500 code=1000 reason=there is no window 99",
        GetWindowLevel::ID
    );
    assert_eq!(lines, [(Level::DEBUG, line)]);
}

#[test]
fn a_refused_presenter_is_logged_with_the_process_it_named_and_its_own() {
    let lines = logged("presenter refused", || {
        let mut server = server();
        let _ = connect(&mut server, 2500, "com.apple.calculator");
        for peer in [Some(Pid(2501)), None] {
            let socket = server.connect(peer).unwrap();
            let _ = server.handle(socket, ClientMessage::Present { pid: Pid(2500) });
        }
    });
    let line = |cid, peer| format!("presenter refused cid={cid} pid=2500 peer={peer}");
    let expected = [
        (Level::WARN, line(FIRST.0 + 1, "Some(2501)")),
        (Level::WARN, line(FIRST.0 + 2, "None")),
    ];
    assert_eq!(lines, expected);
}

#[test]
fn a_refused_structural_region_warns_once_and_says_which_check_it_failed() {
    use sugarplum_skylight_protocol::connection::AddStructuralRegionOfType;
    use sugarplum_windowserver_base::limits::{
        MAX_BLOB_BYTES, MAX_STRUCTURAL_REGIONS_PER_CONNECTION,
    };
    let lines = refusals(|| {
        let mut server = server();
        let (client, wid) = client_with_window(&mut server, 2500);
        let (_, other) = client_with_window(&mut server, 2501);
        let first = u64::from(word(&reserve(&mut server, client, 2500, 5000), 12));
        assert_eq!((first, wid, other), (1, WindowId(100), WindowId(101)));
        let small = || window_region(10, 10);
        let large = region_of_bands(MAX_BLOB_BYTES as i32 / 16);
        let mut add = |request: AddStructuralRegionOfType| {
            // The client sends no reply port.
            let payload = request.encode();
            let _ = send(&mut server, client, 2500, 0, PortKind::Connection, &payload);
        };
        add(region(5001, wid, small()));
        add(region(1, WindowId(999), small()));
        add(region(2, other, small()));
        add(region(3, wid, large));
        for id in 4..=MAX_STRUCTURAL_REGIONS_PER_CONNECTION as u64 + 4 {
            add(region(id, wid, small()));
        }
        add(region(5001, wid, small()));
        add(region(4, wid, small()));
        let inside = |id, parent| AddStructuralRegionOfType {
            parent: StructuralRegionId(parent),
            ..region(id, wid, small())
        };
        let context = ContextId(9);
        add(AddStructuralRegionOfType {
            kind: StructuralRegionType::Other(2),
            ..inside(4200, 0)
        });
        add(AddStructuralRegionOfType {
            layer_context: context,
            ..inside(4201, 4)
        });
        add(inside(4202, 1));
        add(region(4203, wid, Region::default()));
    });
    let line = |code: i32, reason: &str| {
        format!(
            "Mach request refused routine=\"AddStructuralRegionOfType\" id=29593 cid={FIRST} pid=2500 code={code} reason={reason}"
        )
    };
    let unreserved = "structural region 5001 for window 100 is in no range the connection reserved";
    let unreserved = line(1001, unreserved);
    let expected = [
        (Level::WARN, unreserved.clone()),
        (
            Level::DEBUG,
            line(
                1010,
                "structural region 1 for window 999, which does not exist",
            ),
        ),
        (
            Level::DEBUG,
            line(
                1001,
                "structural region 2 for window 101, which is not the sender's",
            ),
        ),
        (
            Level::DEBUG,
            line(
                1000,
                "over the limit of shape bytes: structural region 3 has 65556",
            ),
        ),
        (
            Level::DEBUG,
            line(
                1000,
                "over the limit of structural regions: 4100 for a connection that has 4096",
            ),
        ),
        (Level::DEBUG, unreserved),
        (
            Level::DEBUG,
            line(
                1001,
                "structural region 4 for window 100, whose id was used before",
            ),
        ),
        (
            Level::DEBUG,
            line(
                1008,
                "structural region 4200 of type 2, which does not exist",
            ),
        ),
        (
            Level::DEBUG,
            line(
                1001,
                "structural region 4201 in both a region and a layer context",
            ),
        ),
        (
            Level::DEBUG,
            line(
                1001,
                "structural region 4202 in region 1, which is none of window 100",
            ),
        ),
        (
            Level::DEBUG,
            line(1000, "structural region 4203 has an empty shape"),
        ),
    ];
    assert_eq!(lines, expected);
}

#[test]
fn an_unknown_process_and_a_full_queue_are_two_warnings_of_show_or_hide_requests() {
    use sugarplum_skylight_protocol::connection::AppShowHideOp;
    use sugarplum_windowserver_base::limits::MAX_SERVICE_REQUESTS_PER_TARGET;
    let scenario = || {
        let mut server = server();
        let client = connect(&mut server, 2500, "com.apple.calculator");
        let process = |low| ProcessSerialNumber { high: 0, low };
        register_application(&mut server, client, 2500, process(0x2f02f));
        let mut ask = |low| {
            let psn = process(low);
            let payload = AppShowHideOp { op: 7, psn }.encode();
            let _ = send(&mut server, client, 2500, 5, PortKind::Connection, &payload);
        };
        for low in [0x5001, 0x6001] {
            ask(low);
        }
        for _ in 0..MAX_SERVICE_REQUESTS_PER_TARGET + 2 {
            ask(0x2f02f);
        }
    };
    let full = format!(
        "Mach request refused routine=\"AppShowHideOp\" id=29343 cid={FIRST} pid=2500 code=-600 reason=over the limit of show and hide requests that wait for process 0x0:0x2f02f: operation 7"
    );
    let expected = [(Level::WARN, full.clone()), (Level::DEBUG, full)];
    assert_eq!(refusals(scenario), expected);
    let line = |psn| format!("AppShowHideOp for an unknown process op=7 psn={psn}");
    let expected = [
        (Level::WARN, line("0x0:0x5001")),
        (Level::DEBUG, line("0x0:0x6001")),
    ];
    assert_eq!(logged("AppShowHideOp", scenario), expected);
}
