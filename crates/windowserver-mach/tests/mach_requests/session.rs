//! The session-level routines.

use sugarplum_mig::message::Message;
use sugarplum_mig::routine::RequestMessage;
use sugarplum_models::{Pid, PortKind};
use sugarplum_windowserver_mach::MachWindowServer;

use crate::support::{NoPixels, ask, client_with_window, reply, retcode, send, server};

#[test]
fn the_display_state_is_sent_to_a_client_that_has_none_and_withheld_from_one_that_has_it() {
    use sugarplum_mig::session::GetDisplaySystemState;
    use sugarplum_mig::session::display_state::{DisplayStateSeed, DisplaySystemState};
    use sugarplum_models::DisplayChangedSeed;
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
    use sugarplum_mig::session::{CreateApplication, Word};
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
