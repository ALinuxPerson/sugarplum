//! Taking the keys and giving them back: the answers, where keys go meanwhile, and the events of those it concerns.

use evdev::KeyCode;
use sugarplum_models::{
    ConnectionId, EvdevCode, EventType, HostTime, KeyFocusId, KeyFocusOptions, Pid,
    ProcessSerialNumber, ReturnCode,
};
use sugarplum_skylight_protocol::connection::event_stream::{
    EventRecord, FieldId, FieldValue, ProcessNotification, StreamRecord,
};
use sugarplum_skylight_protocol::connection::{
    GetKeyFocusProcess, ReleaseKeyFocusWithID, StealKeyFocusReturningID,
};
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::{
    CreateApplication, ProcessNotificationMask, SetFrontProcess, SetNotifications, Word,
};
use sugarplum_windowserver_base::Input;
use sugarplum_windowserver_base::mach::{MachWindowServer, limits};

use crate::support::{NoPixels, ask, connect, fetch, retcode, server, status, word};

/// The event the front app, pid 1337, got in `goal27-mig-status-items` when Control Center, pid 1432, took the keys with the
/// options `0x80`.
const RECORDED_TAKEN: &str = "0000000335400100030000003640010000000000374001001500000038c00200000000000000000039c0020000000000000000003a00010063250d3c580000003b40010000000000334001000000000034400100c3c40100a900010063250d3c5800000029400100000000002b400100000000002c4001000000000065400100000000002a00010000000000000000002d40010000000000664001000000000067400100000000006840010000000000570001000000000000000000284001003905000027400200500005000000000055400100c3c4010069400100000000006a400100000000006b4001002003000040400100004000004140010000000000424001000000000043400100555005004440010000000000454001000100000046400100000000004740010000000000484001000000000049400100980500004a400100000000004b40010003000000";

const TAKEN: ProcessNotification = ProcessNotification::KEY_FOCUS_TAKEN;
const RETURNED: ProcessNotification = ProcessNotification::KEY_FOCUS_RETURNED;
const DISPLACED: ProcessNotification = ProcessNotification::KEY_FOCUS_DISPLACED;
const TYPING: ProcessNotification = ProcessNotification::TYPING_FOCUS_CHANGED;

const RESUMES: KeyFocusOptions = KeyFocusOptions::RESUMES;

struct App {
    client: ConnectionId,
    pid: u32,
    psn: ProcessSerialNumber,
}

/// A Mach client with an application, which asked for these notifications.
fn app(
    server: &mut MachWindowServer<NoPixels>,
    pid: u32,
    low: u32,
    wants: &[ProcessNotification],
) -> App {
    let client = connect(server, pid, "com.apple.controlcenter");
    let psn = ProcessSerialNumber { high: 0, low };
    let application = CreateApplication {
        psn,
        pid: Pid(pid),
        name: "ControlCenter".into(),
        constants: [Word(0x186a6), Word(0x2030), Word(3)],
        trailer: [Word(0), Word(0), Word(0x10)],
    };
    assert_eq!(status(server, client, pid, &application), 0);
    let notifications = SetNotifications {
        psn,
        set: wants
            .iter()
            .fold(ProcessNotificationMask::empty(), |mask, kind| {
                mask | kind.interest()
            }),
        clear: ProcessNotificationMask::empty(),
    };
    assert_eq!(status(server, client, pid, &notifications), 0);
    App { client, pid, psn }
}

/// The front app and Control Center of the recording, with the serial numbers and pids they had there.
fn front_and_extra(
    front_wants: &[ProcessNotification],
    extra_wants: &[ProcessNotification],
) -> (MachWindowServer<NoPixels>, App, App) {
    let mut server = server();
    let front = app(&mut server, 1337, 0x5_0050, front_wants);
    let extra = app(&mut server, 1432, 0x5_5055, extra_wants);
    activate(&mut server, &front);
    let _ = fetch(&mut server, front.client, front.pid);
    (server, front, extra)
}

fn activate(server: &mut MachWindowServer<NoPixels>, app: &App) {
    let request = SetFrontProcess {
        psn: app.psn,
        options: Word(0),
        window: Word(0),
    };
    let _ = status(server, app.client, app.pid, &request);
}

fn steal(
    server: &mut MachWindowServer<NoPixels>,
    app: &App,
    options: KeyFocusOptions,
) -> Result<KeyFocusId, ReturnCode> {
    let request = StealKeyFocusReturningID { options };
    let answer = ask(server, app.client, app.pid, 5, &request.encode());
    match retcode(&answer) {
        0 => Ok(KeyFocusId(word(&answer, 12))),
        code => Err(ReturnCode(code)),
    }
}

fn release(server: &mut MachWindowServer<NoPixels>, app: &App, id: KeyFocusId) -> ReturnCode {
    let request = ReleaseKeyFocusWithID { id };
    ReturnCode(status(server, app.client, app.pid, &request))
}

fn events(server: &mut MachWindowServer<NoPixels>, app: &App) -> Vec<EventRecord> {
    let records = fetch(server, app.client, app.pid).into_iter();
    let events = records.filter_map(|record| record.as_event().cloned());
    events.collect()
}

/// The process notifications an app finds: the kind, the value, and the serial number and pid of their subject.
fn told(
    server: &mut MachWindowServer<NoPixels>,
    app: &App,
) -> Vec<(ProcessNotification, u32, u32, u32)> {
    let int = |event: &EventRecord, id| event.get_int(id).unwrap();
    events(server, app)
        .iter()
        .filter(|event| event.event_type() == Some(EventType::PROCESS_NOTIFICATION))
        .map(|event| {
            (
                ProcessNotification(int(event, FieldId::PROCESS_FLAGS)),
                int(event, FieldId::PROCESS_REASON),
                int(event, FieldId::PROCESS_PSN_LOW),
                int(event, FieldId::PROCESS_PID),
            )
        })
        .collect()
}

/// The low serial number and the flag that `GetKeyFocusProcess` answers.
fn focused(server: &mut MachWindowServer<NoPixels>, app: &App) -> (u32, u32) {
    let answer = ask(server, app.client, app.pid, 5, &GetKeyFocusProcess.encode());
    (word(&answer, 16), word(&answer, 20))
}

#[test]
fn control_center_takes_the_keys_as_recorded() {
    let (mut server, front, extra) = front_and_extra(&[TAKEN, RETURNED], &[TYPING]);
    assert_eq!(focused(&mut server, &extra), (0x5_0050, 1));
    let id = steal(&mut server, &extra, RESUMES).unwrap();
    assert_eq!(id, KeyFocusId(101));
    assert_eq!(focused(&mut server, &front), (0x5_5055, 1));

    let ours = events(&mut server, &front);
    let [ours] = &ours[..] else {
        panic!("{ours:?}")
    };
    let event: Vec<u8> = (0..RECORDED_TAKEN.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&RECORDED_TAKEN[at..at + 2], 16).unwrap())
        .collect();
    let mut stream = [0, event.len() as u32].map(u32::to_le_bytes).concat();
    stream.extend(event);
    let recorded = StreamRecord::decode_stream(&stream).unwrap();
    // The same fields in the same order, but for the time and the numbers of the connections.
    let fields = |event: &EventRecord| -> Vec<(FieldId, FieldValue)> {
        let of_the_run = [
            FieldId::TIMESTAMP,
            FieldId::TIMESTAMP_COPY,
            FieldId::OWNER_CONNECTION,
            FieldId::RECEIVER_CONNECTION,
        ];
        let fields = event.fields.iter();
        let fields = fields.filter(|field| !of_the_run.contains(&field.id));
        fields
            .map(|field| (field.id, field.value.clone()))
            .collect()
    };
    assert_eq!(fields(ours), fields(recorded[0].as_event().unwrap()));
    for id in [FieldId::OWNER_CONNECTION, FieldId::RECEIVER_CONNECTION] {
        assert_eq!(ours.get_int(id), Some(front.client.0));
    }

    // The other recorded ones: Control Center has the typing focus, until it gives everything back.
    let extra_is = |value| (TYPING, value, extra.psn.low, extra.pid);
    let front_is = |kind, value| (kind, value, front.psn.low, front.pid);
    assert_eq!(told(&mut server, &extra), [extra_is(1)]);
    assert_eq!(release(&mut server, &extra, id), ReturnCode::SUCCESS);
    assert_eq!(told(&mut server, &extra), [front_is(TYPING, 0)]);
    assert_eq!(told(&mut server, &front), [front_is(RETURNED, 1)]);
}

#[test]
fn an_extra_that_leaves_the_typing_focus_is_told_nothing_as_recorded() {
    let (mut server, front, extra) = front_and_extra(&[TAKEN, RETURNED, TYPING], &[TYPING]);
    // SystemUIServer's options.
    let options = KeyFocusOptions::from_bits_retain(0xc80);
    let id = steal(&mut server, &extra, options).unwrap();
    let taken = (TAKEN, 0, extra.psn.low, extra.pid);
    assert_eq!(told(&mut server, &front), [taken]);
    assert_eq!(release(&mut server, &extra, id), ReturnCode::SUCCESS);
    let returned = (RETURNED, 1, front.psn.low, front.pid);
    assert_eq!(told(&mut server, &front), [returned]);
    assert_eq!(told(&mut server, &extra), []);
}

#[test]
fn only_an_app_that_asked_for_a_kind_is_told_of_it() {
    let (mut server, front, extra) = front_and_extra(&[], &[]);
    let id = steal(&mut server, &extra, RESUMES).unwrap();
    assert_eq!(release(&mut server, &extra, id), ReturnCode::SUCCESS);
    assert_eq!(told(&mut server, &front), []);
    assert_eq!(told(&mut server, &extra), []);

    // With the bit of the typing focus alone, an app is told of that when it changes.
    let (mut server, front, extra) = front_and_extra(&[TYPING], &[]);
    let id = steal(&mut server, &extra, RESUMES).unwrap();
    assert_eq!(release(&mut server, &extra, id), ReturnCode::SUCCESS);
    let lost = (TYPING, 0, extra.psn.low, extra.pid);
    let gained = (TYPING, 1, front.psn.low, front.pid);
    assert_eq!(told(&mut server, &front), [lost, gained]);
    let id = steal(&mut server, &extra, KeyFocusOptions::NOT_TYPING).unwrap();
    assert_eq!(release(&mut server, &extra, id), ReturnCode::SUCCESS);
    assert_eq!(told(&mut server, &front), []);
}

#[test]
fn keys_go_to_the_taker_until_another_app_comes_to_the_front() {
    let (mut server, front, extra) = front_and_extra(&[RETURNED], &[DISPLACED]);
    let types = |server: &mut MachWindowServer<NoPixels>| {
        for down in [true, false] {
            let code = EvdevCode::from_key(KeyCode::KEY_A).xkb();
            let _ = server.input(Input::Key { code, down }, HostTime::from_nanos(1_000));
        }
        [&front, &extra].map(|app| {
            let events = events(server, app);
            let owner = |event: &EventRecord| event.get_int(FieldId::OWNER_CONNECTION);
            let keys = events.iter().filter(|event| {
                matches!(
                    event.event_type(),
                    Some(EventType::KEY_DOWN | EventType::KEY_UP)
                )
            });
            keys.inspect(|key| assert_eq!(owner(key), Some(app.client.0)))
                .count()
        })
    };
    assert_eq!(types(&mut server), [2, 0]);
    let _ = steal(&mut server, &extra, RESUMES).unwrap();
    assert_eq!(types(&mut server), [0, 2]);

    let other = app(&mut server, 1500, 0x6_0060, &[RETURNED]);
    activate(&mut server, &other);
    let subject = (other.psn.low, other.pid);
    assert_eq!(
        told(&mut server, &extra),
        [(DISPLACED, 1, subject.0, subject.1)]
    );
    assert_eq!(
        told(&mut server, &other),
        [(RETURNED, 1, subject.0, subject.1)]
    );
    assert_eq!(told(&mut server, &front), []);
}

#[test]
fn a_connection_that_closes_gives_the_keys_back() {
    let (mut server, front, extra) = front_and_extra(&[RETURNED], &[]);
    let _ = steal(&mut server, &extra, RESUMES).unwrap();
    let _ = server.disconnect(extra.client);
    let returned = (RETURNED, 1, front.psn.low, front.pid);
    assert_eq!(told(&mut server, &front), [returned]);
    assert_eq!(focused(&mut server, &front), (front.psn.low, 1));
}

#[test]
fn a_request_that_cannot_be_met_has_apples_status() {
    let (mut server, front, extra) = front_and_extra(&[], &[]);
    let nobody = App {
        client: connect(&mut server, 1600, "com.apple.nobody"),
        pid: 1600,
        psn: ProcessSerialNumber::default(),
    };
    let no_application = ReturnCode::PROC_NOT_FOUND;
    assert_eq!(steal(&mut server, &nobody, RESUMES), Err(no_application));
    assert_eq!(
        release(&mut server, &nobody, KeyFocusId(101)),
        no_application
    );
    // The front app has the keys already.
    let refused = ReturnCode::CG_INVALID_OPERATION;
    assert_eq!(steal(&mut server, &front, RESUMES), Err(refused));
    let id = steal(&mut server, &extra, RESUMES).unwrap();
    // Another connection's id is as good as an unknown one, which it is not on Big Sur.
    assert_eq!(release(&mut server, &front, id), refused);
    assert_eq!(release(&mut server, &extra, KeyFocusId(id.0 + 1)), refused);
    assert_eq!(
        release(&mut server, &extra, KeyFocusId(0)),
        ReturnCode::PARAM_ERR
    );
    assert_eq!(focused(&mut server, &front), (extra.psn.low, 1));

    for _ in 1..limits::MAX_KEY_FOCUS_PER_CONNECTION {
        assert!(steal(&mut server, &extra, RESUMES).is_ok());
    }
    assert_eq!(
        steal(&mut server, &extra, RESUMES),
        Err(ReturnCode::CG_FAILURE)
    );
}
