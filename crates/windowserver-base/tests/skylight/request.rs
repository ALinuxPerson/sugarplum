//! What every request goes through: the errors it is refused with, and the warnings a client can cause.

use sugarplum_models::{
    BackingType, ConnectionId, MessageId, PortKind, ProcessSerialNumber, WindowId, WindowTags,
};
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_windowserver_base::WindowServer;
use tracing::Level;

use crate::support::{NoPixels, connect, reply, retcode, send, server, window_region};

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

/// The lines about refusals that a scenario logs. It is run twice, and only the second run counts.
fn refusals(scenario: impl Fn()) -> Vec<(Level, String)> {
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
    lines.retain(|(_, line)| line.starts_with("Mach request refused"));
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
