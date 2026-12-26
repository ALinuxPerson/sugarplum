//! What a client is told of one display.

use sugarplum_models::{DisplayId, PortKind};
use sugarplum_skylight_protocol::connection::{
    CopyDisplayInfoDictionary, DisplayGetPresetCount, DisplayIsThermallyLimited,
    InterruptMenuBarReveal, ServiceForDisplayNumber,
};
use sugarplum_skylight_protocol::formats::plist::{Dictionary, Plist, Value};
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::display_state::DisplayUnit;

use crate::support::{ask, client_with_window, reply, retcode, send, server, status, word};

/// The display every client is told of, and one that there is not.
const MAIN: DisplayId = DisplayId(0x5b81_c5c0);
const NONE: DisplayId = DisplayId(7);

#[test]
fn the_display_has_no_presets_and_is_not_dimmed() {
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 1200);
    for request in [
        DisplayGetPresetCount { display: MAIN }.encode(),
        DisplayIsThermallyLimited { display: MAIN }.encode(),
    ] {
        let answer = ask(&mut server, client, 1200, 5, &request);
        assert_eq!((retcode(&answer), word(&answer, 12)), (0, 0));
    }
    let presets = DisplayGetPresetCount { display: NONE };
    assert_eq!(status(&mut server, client, 1200, &presets), 1001);
    let limited = DisplayIsThermallyLimited { display: NONE };
    assert_eq!(status(&mut server, client, 1200, &limited), 1001);
    // Nothing is being revealed, so nothing stops.
    assert_eq!(
        status(&mut server, client, 1200, &InterruptMenuBarReveal),
        0
    );
}

#[test]
fn the_displays_info_agrees_with_what_the_server_says_of_it_elsewhere() {
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 1200);
    let request = CopyDisplayInfoDictionary { display: MAIN };
    let answer = ask(&mut server, client, 1200, 5, &request.encode());
    let info = Message::parse(&answer).unwrap().region(0).unwrap().to_vec();
    // The values of the recorded reply.
    let expected: Dictionary = [
        ("kCGDisplayID", Value::from(MAIN.0)),
        (
            "kCGDisplayUUID",
            Value::from("FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF"),
        ),
        ("kCGDisplayPixelWidth", Value::from(1280)),
        ("kCGDisplayPixelHeight", Value::from(800)),
        ("kCGDisplayIsAirPlay", Value::from(false)),
        ("kCGDisplayIsVirtualDevice", Value::from(false)),
        ("DisplayVendorID", Value::from(0x756e_6b6e)),
        ("DisplayProductID", Value::from(0x717)),
    ]
    .into_iter()
    .collect();
    assert_eq!(Plist::from(info).read(), Some(Value::from(expected)));
    let unknown = CopyDisplayInfoDictionary { display: NONE };
    assert_eq!(status(&mut server, client, 1200, &unknown), 1001);
}

#[test]
fn no_display_has_a_service() {
    let mut server = server();
    let socket = server.connect().unwrap();
    let mut service = |display, unit| {
        let unit = DisplayUnit(unit);
        let request = ServiceForDisplayNumber { display, unit }.encode();
        // On the session port, before any connection is made.
        let fx = send(&mut server, socket, 1200, 5, PortKind::Session, &request);
        reply(&fx)
    };
    let answer = service(MAIN, 0);
    assert!(Message::parse(&answer).unwrap().header.complex());
    // One port descriptor, whose name is null.
    assert_eq!(
        (answer.len(), &answer[24..32]),
        (40, &[1, 0, 0, 0, 0, 0, 0, 0][..])
    );
    assert_eq!(retcode(&service(NONE, 0)), 1007);
    assert_eq!(retcode(&service(MAIN, 1)), 1001);
}
