//! The window requests of the recordings, decoded by [`decode`] and encoded again, and their replies.

use sugarplum_models::{
    ColorSpaceId, ConnectionId, HostTime, MessageId, PortHandle, PortKind, SpaceMask,
    TransformPlacement, WindowId, WindowLevel,
};
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::request::{Call, decode};
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::window::*;

/// Calculator's window requests from the Big Sur recording `goal27-mig-paired-3`, in the relay's forwarded form
/// (`harness/macos-probe/mig-fixture.py`); the same file the server's replay test uses.
const FIXTURE: &str =
    include_str!("../../../windowserver-base/tests/fixtures/calculator-windows.txt");

fn hex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap())
        .collect()
}

#[test]
fn every_recorded_window_request_decodes_and_encodes_back_to_the_recorded_bytes() {
    let mut seen = std::collections::BTreeSet::new();
    for line in FIXTURE.lines().filter(|line| !line.starts_with('#')) {
        let mut fields = line.split(' ');
        let id = MessageId(fields.next().unwrap().parse().unwrap());
        let request = hex(fields.next().unwrap());
        let decoded =
            decode(PortKind::Connection, id, &request).unwrap_or_else(|e| panic!("{id}: {e}"));
        seen.insert(id.0);
        let again = decoded
            .encode()
            .unwrap_or_else(|| panic!("{id} decoded as {decoded:?}, which is not typed"));
        // The request, byte for byte: what was decoded is what is encoded (the recordings test does this for all of them).
        assert_eq!(again, request, "encode of the decoded {id}");
    }
    // The fixture has every routine the `window` crate types but `SetKeyTranslationTable`, whose recorded table the
    // dump cut short.
    assert_eq!(seen.len(), 57, "{seen:?}");
}

#[test]
fn every_recorded_request_of_a_menu_decodes_and_encodes_back_to_the_recorded_bytes() {
    /// What Calculator sends while its View menu opens and closes, from the Big Sur recording `goal27-mig-menu3`.
    const MENU: &str =
        include_str!("../../../windowserver-base/tests/fixtures/calculator-menu.txt");
    let mut seen = std::collections::BTreeSet::new();
    for line in MENU.lines().filter(|line| !line.starts_with('#')) {
        let mut fields = line.split(' ');
        let id = MessageId(fields.next().unwrap().parse().unwrap());
        let request = hex(fields.next().unwrap());
        let decoded =
            decode(PortKind::Connection, id, &request).unwrap_or_else(|e| panic!("{id}: {e}"));
        seen.insert(id.0);
        assert_eq!(
            decoded.encode(),
            Some(request),
            "encode of the decoded {id}"
        );
    }
    assert_eq!(seen.len(), 14, "{seen:?}");
}

#[test]
fn every_recorded_request_of_a_starting_dock_decodes_and_encodes_back_to_the_recorded_bytes() {
    /// What Dock sends on its first two connections as it starts and as its app switcher opens and closes, from the Big Sur
    /// recording `goal27-mig-dock`.
    const DOCK: &str = include_str!("../../../windowserver-base/tests/fixtures/dock-startup.txt");
    let mut seen = std::collections::BTreeSet::new();
    for line in DOCK.lines().filter(|line| !line.starts_with('#')) {
        let mut fields = line.split(' ');
        let id = MessageId(fields.next().unwrap().parse().unwrap());
        let request = hex(fields.next().unwrap());
        let decoded =
            decode(PortKind::Connection, id, &request).unwrap_or_else(|e| panic!("{id}: {e}"));
        seen.insert(id.0);
        assert_eq!(
            decoded.encode(),
            Some(request),
            "encode of the decoded {id}"
        );
    }
    assert_eq!(seen.len(), 46, "{seen:?}");
}

#[test]
fn a_window_transform_is_asked_for_and_answered_as_recorded() {
    // The request of `goal27-mig-paired-3` for window 0x3f, whose bounds there start at 118 54, in the relay's form.
    let recorded = hex(concat!(
        "0000000028000000000000000000000000000000327200000000000001000000",
        "3f00000000ffff7f",
    ));
    let decoded = decode(PortKind::Connection, GetWindowTransform::ID, &recorded).unwrap();
    let request = GetWindowTransform {
        wid: WindowId(0x3f),
        placement: TransformPlacement::MAIN,
    };
    assert_eq!(decoded, Call::Window(WindowCall::GetTransform(request)));
    assert_eq!(decoded.encode(), Some(recorded));
    // Its reply, and the one of `goal27-mig-paired-nohost` while the window was scaled, from the status on.
    // Those are main transforms; a stored one has its options in front.
    let main = |numbers| WindowTransformReply::Main(euclid::Transform2D::from_array(numbers));
    let stored = WindowTransformReply::Stored {
        options: 4,
        transform: euclid::Transform2D::scale(0.5, 1.0),
    };
    for (reply, words) in [
        (
            main([1.0, 0.0, 0.0, 1.0, -118.0, -54.0]),
            "00000000000000000000803f00000000000000000000803f0000ecc2000058c2",
        ),
        (
            main([11.815_763, 0.0, 0.0, 11.815_763, -4_563.279, -3_212.203]),
            "00000000000000005e0d3d4100000000000000005e0d3d413b9a8ec53fc348c5",
        ),
        (
            stored,
            "00000000040000000000003f00000000000000000000803f0000000000000000",
        ),
    ] {
        let reply = ReplyMessage::encode(&reply);
        assert_eq!(reply.len(), 64);
        assert_eq!(Message::parse(&reply).unwrap().body[8..], hex(words));
    }
}

#[test]
fn a_window_right_is_asked_for_and_answered_as_recorded() {
    // `goal27-mig-paired-3`: connection 0xfbab asks who has right 1 to window 0x49, and it is 0x3793.
    let recorded = hex(concat!(
        "0000000028000000000000000000000000000000207200000000000001000000",
        "4900000001000000",
    ));
    let decoded = decode(PortKind::Connection, GetWindowRightHolder::ID, &recorded).unwrap();
    let request = GetWindowRightHolder {
        wid: WindowId(0x49),
        right: WindowRight(1),
    };
    assert_eq!(decoded, Call::Window(WindowCall::RightHolder(request)));
    assert_eq!(decoded.encode(), Some(recorded));
    let reply = ReplyMessage::encode(&GetWindowRightHolderReply {
        holder: ConnectionId(0x3793),
    });
    assert_eq!(reply.len(), 40);
    assert_eq!(
        Message::parse(&reply).unwrap().body[8..],
        hex("0000000093370000")
    );
    let known = (0..=5).filter(|&right| WindowRight(right).is_known());
    assert_eq!(known.collect::<Vec<_>>(), [1, 2, 4]);
}

#[test]
fn recorded_requests_have_the_fields_the_stubs_read() {
    let find = |wanted: u32| -> Vec<(Vec<u8>, Vec<u8>)> {
        FIXTURE
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let mut fields = line.split(' ');
                (fields.next().unwrap().parse::<u32>().unwrap() == wanted).then(|| {
                    (
                        hex(fields.next().unwrap()),
                        hex(fields.next().unwrap_or("")),
                    )
                })
            })
            .collect()
    };
    // Calculator's CreateWindow: buffered backing 2 or 5, an empty region or 1x1, and the reply's recorded words.
    let (request, reply) = &find(29463)[0];
    let Call::Window(WindowCall::Create(create)) =
        decode(PortKind::Connection, CreateWindow::ID, request).unwrap()
    else {
        panic!()
    };
    assert!(
        create
            .shape
            .bounds()
            .is_none_or(|bounds| bounds.width() == 1 && bounds.height() == 1)
    );
    assert_eq!((create.tags.low_u64(), create.extra), (0, 0));
    let message = Message::parse(reply).unwrap();
    assert_eq!(message.header.size, 68);
    assert_eq!(&message.body[16..20], &0x3_0007_u32.to_le_bytes());
    // A reply built here has the recorded size.
    let ours = ReplyMessage::encode(&CreateWindowReply {
        state: PortHandle::memory(0).unwrap(),
        wid: WindowId(0x56),
        connection: ConnectionId(0x1f423),
        unknown: 0x3_0007,
        one: 1,
        color_space: ColorSpaceId(0xdf7d_28d9),
    });
    assert_eq!(Message::parse(&ours).unwrap().header.size, 68);
    assert_eq!(Message::parse(&ours).unwrap().body[..8], message.body[..8]);
    // GetWindowLevel's reply is a status and one word, 40 bytes.
    let reply = ReplyMessage::encode(&GetWindowLevelReply {
        level: WindowLevel::Normal,
    });
    assert_eq!(reply.len(), 40);
    // The kCGSWindowTitle property: key and a one-object plist.
    let title = find(29248)[0].0.clone();
    let Call::Window(WindowCall::SetProperty(property)) =
        decode(PortKind::Connection, SetWindowProperty::ID, &title).unwrap()
    else {
        panic!()
    };
    assert_eq!(property.key, "kCGSWindowTitle");
    assert!(matches!(property.value, PropertyValue::String(_)));
}

#[test]
fn the_routines_the_fixture_lacks_round_trip_too() {
    use sugarplum_skylight_protocol::connection::{
        AppShowHideOp, CompleteServiceReq, ConnectionCall, CopyColorSpace,
        DequeueHideOrShowServiceReq, ServiceRequestId,
    };
    use sugarplum_skylight_protocol::session::CopySessionClientDictionary;
    use sugarplum_skylight_protocol::spaces::{CopySpaces, CopySpacesForWindows, SpaceCall};
    let windows = [
        WindowCall::Owner(GetWindowOwner { wid: WindowId(7) }),
        WindowCall::IsOrderedIn(WindowIsOrderedIn { wid: WindowId(7) }),
        WindowCall::Reorder(ReorderWindows),
        WindowCall::OrderFront(OrderFrontConditionally {
            psn: sugarplum_models::ProcessSerialNumber {
                high: 0,
                low: 0x2f02f,
            },
            wid: WindowId(9),
            event_time: HostTime::from_nanos(0x12_7e19_cb79),
        }),
        WindowCall::SetRegion(SetWindowRegionInline {
            wid: WindowId(3),
            name: "kPkgDragRegion".into(),
            region: Region::from_box(sugarplum_models::WindowBox::new(
                euclid::point2(0, 0),
                euclid::point2(1280, 24),
            )),
        }),
        WindowCall::DeleteRegion(DeleteWindowRegion {
            wid: WindowId(3),
            name: "kPkgButtonRegion".into(),
        }),
    ];
    for call in windows {
        let id = Message::parse(&call.encode()).unwrap().header.id;
        let Call::Window(second) = decode(PortKind::Connection, id, &call.encode()).unwrap() else {
            panic!()
        };
        assert_eq!(call, second);
    }
    let connection = [
        ConnectionCall::ShowHide(AppShowHideOp {
            op: 7,
            psn: sugarplum_models::ProcessSerialNumber {
                high: 0,
                low: 0x33033,
            },
        }),
        ConnectionCall::CompleteService(CompleteServiceReq {
            id: ServiceRequestId(0xc),
            zero: 0,
        }),
        ConnectionCall::Dequeue(DequeueHideOrShowServiceReq),
        ConnectionCall::ColorSpace(CopyColorSpace {
            id: ColorSpaceId(0x7ba0_6ee3),
        }),
    ];
    for call in connection {
        let id = Message::parse(&call.encode()).unwrap().header.id;
        let port = if id == CopyColorSpace::ID {
            PortKind::Session
        } else {
            PortKind::Connection
        };
        let Call::Connection(second) = decode(port, id, &call.encode()).unwrap() else {
            panic!()
        };
        assert_eq!(call, second);
    }
    let others = [
        (
            PortKind::Connection,
            Call::Spaces(SpaceCall::Spaces(CopySpaces {
                mask: SpaceMask::from_bits_retain(0x0008_0007),
            })),
        ),
        (
            PortKind::Connection,
            Call::Spaces(SpaceCall::SpacesForWindows(CopySpacesForWindows {
                mask: SpaceMask::from_bits_retain(0x0001_0007),
                windows: vec![WindowId(0x41)],
            })),
        ),
        (
            PortKind::Session,
            Call::CopySessionClientDictionary(CopySessionClientDictionary {
                audit_session: 100_006,
                uid: 501,
                zero: 0,
            }),
        ),
    ];
    for (port, call) in others {
        let payload = call.encode().unwrap();
        let id = Message::parse(&payload).unwrap().header.id;
        assert_eq!(decode(port, id, &payload).unwrap(), call);
    }
    // The recorded color spaces are binary plists of the sizes the replies had.
    assert_eq!(
        sugarplum_skylight_protocol::connection::recorded_color_space(ColorSpaceId(0x7ba0_6ee3))
            .as_ref()
            .map(sugarplum_skylight_protocol::connection::SerializedColorSpace::byte_len),
        Some(3834)
    );
    assert_eq!(
        sugarplum_skylight_protocol::connection::recorded_color_space(ColorSpaceId(0xdf7d_28d9))
            .as_ref()
            .map(sugarplum_skylight_protocol::connection::SerializedColorSpace::byte_len),
        Some(61)
    );
}
