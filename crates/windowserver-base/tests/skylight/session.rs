//! The session-level routines.

use sugarplum_models::{ConnectionId, DesktopSize, Pid, PortKind, ProcessSerialNumber, WindowId};
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::SessionUser;
use sugarplum_windowserver_base::{Config, WindowServer};

use crate::support::{
    NoPixels, ask, client_with_window, connect, reply, retcode, send, server, word,
};

#[test]
fn the_session_dictionary_is_built_from_the_servers_user_and_the_requests_ids() {
    use sugarplum_skylight_protocol::formats::plist::{Plist, Value};
    use sugarplum_skylight_protocol::session::CopySessionClientDictionary;
    let server = |long_name: &str| {
        let config = Config {
            desktop: DesktopSize::new(1280, 800),
            scale: sugarplum_models::DisplayScale::new(1),
            hotkeys: false,
        };
        let user = SessionUser {
            gid: 20,
            short_name: "tester".into(),
            long_name: long_name.into(),
        };
        WindowServer::new(config, user, NoPixels::default())
    };
    let ask = |server: &mut WindowServer<NoPixels>| {
        let socket = server.connect(None).unwrap();
        let request = CopySessionClientDictionary {
            audit_session: 100_006,
            uid: 501,
            zero: 0,
        };
        let answer = reply(&send(
            server,
            socket,
            1300,
            1,
            PortKind::Session,
            &RequestMessage::encode(&request),
        ));
        let message = Message::parse(&answer).unwrap();
        let plist = message.region(0).unwrap();
        assert_eq!(
            u32::from_le_bytes(message.body[8..12].try_into().unwrap()) as usize,
            plist.len()
        );
        let plist = Plist::from(plist.to_vec());
        plist.read().unwrap().into_dictionary().unwrap()
    };
    let entries = ask(&mut server("Test User"));
    let int = |number: i64| Value::from(number);
    let text = |text: &str| Value::String(text.into());
    let expected = [
        ("kCGSSessionOnConsoleKey", Value::Boolean(true)),
        ("kCGSSessionIDKey", int(257)),
        ("kSCSecuritySessionID", int(100_006)),
        ("kCGSSessionAuditIDKey", int(100_006)),
        ("kCGSSessionUserIDKey", int(501)),
        ("kCGSSessionGroupIDKey", int(20)),
        ("kCGSSessionUserNameKey", text("tester")),
        ("kCGSessionLongUserNameKey", text("Test User")),
        ("kCGSessionLoginDoneKey", Value::Boolean(true)),
        ("kCGSSessionSystemSafeBoot", Value::Boolean(false)),
        ("kCGSSessionLoginwindowSafeLogin", Value::Boolean(false)),
    ];
    assert_eq!(entries.len(), expected.len());
    for ((key, value), (expected_key, expected_value)) in entries.iter().zip(expected) {
        assert_eq!((key.as_str(), value), (expected_key, &expected_value));
    }
    // With no full name the long name is the short one.
    let entries = ask(&mut server(""));
    assert_eq!(
        entries.iter().nth(7),
        Some((&"kCGSessionLongUserNameKey".to_owned(), &text("tester")))
    );
}

#[test]
fn an_application_psn_must_be_neither_reserved_nor_registered_already() {
    use sugarplum_skylight_protocol::session::{CreateApplication, Word};
    let mut server = server();
    let (first, _) = client_with_window(&mut server, 2200);
    let (second, _) = client_with_window(&mut server, 2201);
    let create = |pid, low| CreateApplication {
        psn: sugarplum_models::ProcessSerialNumber { high: 0, low },
        pid: Pid(pid),
        name: "App".into(),
        constants: [Word(0); 3],
        trailer: [Word(0); 3],
    };
    // The reserved numbers (kNoProcess, kSystemProcess, kCurrentProcess) are no application's.
    for (low, code) in [(0, -108), (1, -304), (2, -304)] {
        let answer = ask(
            &mut server,
            first,
            2200,
            70,
            &RequestMessage::encode(&create(2200, low)),
        );
        assert_eq!(retcode(&answer), code, "psn 0:{low}");
    }
    assert_eq!(
        retcode(&ask(
            &mut server,
            first,
            2200,
            71,
            &RequestMessage::encode(&create(2200, 0x2e02e))
        )),
        0
    );
    // First come, first served: neither another connection nor the same one can register it again.
    for (client, pid) in [(second, 2201), (first, 2200)] {
        let request = create(pid, 0x2e02e).encode();
        let answer = ask(&mut server, client, pid, 72, &request);
        assert_eq!(retcode(&answer), -50, "pid {pid}");
    }
    assert_eq!(
        retcode(&ask(
            &mut server,
            second,
            2201,
            73,
            &RequestMessage::encode(&create(2201, 0x2f02f))
        )),
        0
    );
}

/// Register an application for a client, with the process serial number `0:low`.
fn application(server: &mut WindowServer<NoPixels>, client: ConnectionId, pid: u32, low: u32) {
    use sugarplum_skylight_protocol::session::{CreateApplication, Word};
    let create = CreateApplication {
        psn: psn(low),
        pid: Pid(pid),
        name: "App".into(),
        constants: [Word(0); 3],
        trailer: [Word(0); 3],
    };
    let answer = ask(server, client, pid, 70, &create.encode());
    assert_eq!(retcode(&answer), 0);
}

const fn psn(low: u32) -> ProcessSerialNumber {
    ProcessSerialNumber { high: 0, low }
}

#[test]
fn the_next_app_is_the_one_that_was_in_front_last_and_is_still_there() {
    use sugarplum_skylight_protocol::session::{GetNextToFrontProcess, SetFrontProcess, Word};
    let mut server = server();
    let clients = [60, 61, 62, 63].map(|pid| connect(&mut server, pid, "com.apple.app"));
    let [dock, finder, calculator, unregistered] = clients;
    for (client, pid) in [(dock, 60), (finder, 61), (calculator, 62)] {
        application(&mut server, client, pid, pid * 0x1001);
    }
    let front = |server: &mut _, client, pid| {
        let request = SetFrontProcess {
            psn: ProcessSerialNumber::CURRENT_PROCESS,
            options: Word(0),
            window: Word(0),
        };
        let _ = ask(server, client, pid, 72, &request.encode());
    };
    // The number, whose high word is 0 in all, of a reply with a status of 0.
    let next = |server: &mut _| {
        let answer = ask(server, dock, 60, 71, &GetNextToFrontProcess.encode());
        assert_eq!(
            (answer.len(), retcode(&answer), word(&answer, 12)),
            (44, 0, 0)
        );
        word(&answer, 16)
    };
    assert_eq!(next(&mut server), 0, "nothing has been in front");
    front(&mut server, finder, 61);
    assert_eq!(next(&mut server), 0, "the front app itself is not the next");
    front(&mut server, calculator, 62);
    assert_eq!(next(&mut server), 61 * 0x1001);
    front(&mut server, finder, 61);
    assert_eq!(next(&mut server), 62 * 0x1001);
    // One that registered no application has no number, so the next after it is meant.
    front(&mut server, unregistered, 63);
    front(&mut server, finder, 61);
    assert_eq!(next(&mut server), 62 * 0x1001);
    let _ = server.disconnect(calculator);
    assert_eq!(next(&mut server), 0, "Dock was never in front");
    // Without a front app the last one counts, if it is still there.
    let _ = server.disconnect(finder);
    assert_eq!(server.active_pid(), None);
    assert_eq!(next(&mut server), 0);
}

#[test]
fn there_is_one_universal_owner_until_it_leaves() {
    use sugarplum_skylight_protocol::session::SetUniversalOwner;
    let mut server = server();
    let dock = connect(&mut server, 50, "com.apple.dock");
    let other = connect(&mut server, 51, "com.apple.finder");
    let request = SetUniversalOwner.encode();
    for (client, pid, status) in [(dock, 50, 0), (dock, 50, 0), (other, 51, 1000)] {
        let answer = ask(&mut server, client, pid, 5, &request);
        assert_eq!(retcode(&answer), status, "pid {pid}");
    }
    let _ = server.disconnect(dock);
    let answer = ask(&mut server, other, 51, 6, &request);
    assert_eq!(retcode(&answer), 0);
}

#[test]
fn an_auxiliary_connection_belongs_to_the_application_that_names_it() {
    use sugarplum_skylight_protocol::connection::SetAuxConn;
    let mut server = server();
    let dock = connect(&mut server, 50, "com.apple.dock");
    let second = connect(&mut server, 50, "com.apple.dock");
    let finder = connect(&mut server, 51, "com.apple.finder");
    application(&mut server, dock, 50, 0x1000);
    application(&mut server, finder, 51, 0x2000);
    let nobody = ConnectionId(u32::MAX);
    for (client, pid, low, cid, status) in [
        (dock, 50, 0x3000, second, -600),
        // The sender is not of that application, or there is no such connection.
        (dock, 50, 0x2000, second, 1002),
        (second, 50, 0x1000, second, 1002),
        (dock, 50, 0x1000, nobody, 1002),
        // The connection is already of another application.
        (dock, 50, 0x1000, finder, 1010),
        (dock, 50, 0x1000, second, 0),
        (dock, 50, 0x1000, second, 0),
        // Now that it belongs to the application, it may speak for it.
        (second, 50, 0x1000, dock, 0),
    ] {
        let request = SetAuxConn { psn: psn(low), cid }.encode();
        let answer = ask(&mut server, client, pid, 5, &request);
        assert_eq!(retcode(&answer), status, "psn {low:#x}, connection {cid:?}");
    }
    let belongs = server.app_connection(second).unwrap();
    assert_eq!(belongs.psn(), Some(psn(0x1000)));
    assert!(belongs.application.is_none());
}

#[test]
fn a_special_key_is_for_one_process_until_it_gives_it_up_or_leaves() {
    use sugarplum_skylight_protocol::connection::{RegisterForKey, SpecialKey};
    let mut server = server();
    let dock = connect(&mut server, 50, "com.apple.dock");
    let finder = connect(&mut server, 51, "com.apple.finder");
    application(&mut server, dock, 50, 0x1000);
    application(&mut server, finder, 51, 0x2000);
    let mut register = |client, pid, low, key, register| {
        let request = RegisterForKey {
            psn: psn(low),
            key: SpecialKey(key),
            register,
        };
        retcode(&ask(&mut server, client, pid, 5, &request.encode()))
    };
    assert_eq!(register(dock, 50, 0x1000, 7, true), -50);
    assert_eq!(register(dock, 50, 0x3000, 1, true), -600);
    assert_eq!(register(dock, 50, 0x2000, 1, true), 1010, "not its own");
    assert_eq!(register(dock, 50, 0x1000, 1, false), 1010, "not held");
    assert_eq!(register(dock, 50, 0x1000, 1, true), 0);
    assert_eq!(register(dock, 50, 0x1000, 1, true), 0);
    assert_eq!(register(finder, 51, 0x2000, 1, true), 1011);
    assert_eq!(register(dock, 50, 0x1000, 1, false), 0);
    assert_eq!(register(finder, 51, 0x2000, 1, true), 0);
    let _ = server.disconnect(finder);
    let request = RegisterForKey {
        psn: psn(0x1000),
        key: SpecialKey(1),
        register: true,
    };
    let answer = ask(&mut server, dock, 50, 6, &request.encode());
    assert_eq!(retcode(&answer), 0, "the key is free again");
}

#[test]
fn a_registered_application_is_responsive_and_an_unknown_one_an_error() {
    use sugarplum_skylight_protocol::session::EventAppUnresponsiveStatus;
    let mut server = server();
    let dock = connect(&mut server, 50, "com.apple.dock");
    application(&mut server, dock, 50, 0x1000);
    let mut status = |low| {
        let request = EventAppUnresponsiveStatus { psn: psn(low) }.encode();
        ask(&mut server, dock, 50, 5, &request)
    };
    let responsive = status(0x1000);
    assert_eq!((responsive.len(), retcode(&responsive)), (44, 0));
    assert_eq!(responsive[36..], [0; 8]);
    assert_eq!(retcode(&status(0x2000)), 1001);
}

#[test]
fn an_exclusive_event_capture_keeps_others_from_capturing() {
    use sugarplum_models::EventMask;
    use sugarplum_skylight_protocol::connection::{EventCaptureOptions, SetEventCapture};
    let mut server = server();
    let (dock, wid) = client_with_window(&mut server, 50);
    let (finder, _) = client_with_window(&mut server, 51);
    let mut capture = |client, pid, wid, mask, options| {
        let request = SetEventCapture {
            wid,
            mask: EventMask::from_bits_retain(mask),
            options,
        };
        retcode(&ask(&mut server, client, pid, 5, &request.encode()))
    };
    let (shared, exclusive) = (
        EventCaptureOptions::default(),
        EventCaptureOptions::EXCLUSIVE,
    );
    assert_eq!(capture(dock, 50, WindowId(999), 6, shared), 1001);
    assert_eq!(capture(dock, 50, wid, 6, exclusive), 0);
    assert_eq!(capture(finder, 51, WindowId::NONE, 6, shared), 1014);
    assert_eq!(capture(finder, 51, WindowId::NONE, 0, shared), 0);
    assert_eq!(capture(dock, 50, wid, 0, shared), 0);
    assert_eq!(capture(finder, 51, WindowId::NONE, 6, shared), 0);
}

#[test]
fn the_displays_may_be_enabled_again_and_again() {
    use sugarplum_skylight_protocol::session::InitialEnableOfDisplayUpdates;
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 50);
    let request = InitialEnableOfDisplayUpdates.encode();
    for token in [5, 6] {
        let message = send(&mut server, client, 50, token, PortKind::Session, &request);
        assert_eq!(retcode(&reply(&message)), 0);
    }
}
