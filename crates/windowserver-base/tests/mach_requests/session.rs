//! The session-level routines.

use sugarplum_models::{ConnectionId, Pid, PortKind, ProcessSerialNumber, WindowId};
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_windowserver_base::mach::MachWindowServer;

use crate::support::{NoPixels, ask, client_with_window, connect, reply, retcode, send, server};

#[test]
fn the_display_state_is_sent_to_a_client_that_has_none_and_withheld_from_one_that_has_it() {
    use sugarplum_models::DisplayChangedSeed;
    use sugarplum_skylight_protocol::session::GetDisplaySystemState;
    use sugarplum_skylight_protocol::session::display_state::{
        DisplayStateSeed, DisplaySystemState,
    };
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 900);
    let ask = |server: &mut MachWindowServer<NoPixels>, seed: u64, token: u32| {
        let request = RequestMessage::encode(&GetDisplaySystemState {
            seed: DisplayStateSeed(seed),
        });
        reply(&send(
            server,
            client,
            900,
            token,
            PortKind::Session,
            &request,
        ))
    };
    let state = ask(&mut server, 0, 20);
    let message = Message::parse(&state).unwrap();
    let state = DisplaySystemState::decode(message.region(0).unwrap()).unwrap();
    assert_eq!(state.seeds.state, DisplayStateSeed(8));
    assert_eq!(state.seeds.changed, DisplayChangedSeed(4));
    let [display] = &state.displays[..] else {
        panic!("{} displays", state.displays.len());
    };
    let (config, mode) = (server.server().display(), display.mode().unwrap());
    assert_eq!(display.bounds.size, config.size.to_f64());
    assert_eq!(
        (mode.size, mode.pixel_size),
        (config.size, config.pixel_size())
    );
    let unchanged = ask(&mut server, 8, 21);
    assert_eq!(
        Message::parse(&unchanged)
            .unwrap()
            .region(0)
            .map(<[u8]>::len),
        Some(0)
    );
}

#[test]
fn an_application_psn_must_be_neither_reserved_nor_another_connections() {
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
    for low in 0..=2 {
        let answer = ask(
            &mut server,
            first,
            2200,
            70,
            &RequestMessage::encode(&create(2200, low)),
        );
        assert_eq!(retcode(&answer), -304, "psn 0:{low}");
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
    let answer = ask(
        &mut server,
        second,
        2201,
        72,
        &RequestMessage::encode(&create(2201, 0x2e02e)),
    );
    assert_eq!(retcode(&answer), -304, "first come, first served");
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
fn application(server: &mut MachWindowServer<NoPixels>, client: ConnectionId, pid: u32, low: u32) {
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
    let belongs = server.mach_connection(second).unwrap();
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
