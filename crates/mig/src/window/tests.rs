use sugarplum_models::{
    ColorSpaceId, ConnectionId, EventMask, HostTime, MessageId, PortHandle, PortKind, SpaceMask,
    WindowId, WindowPoint, WindowTags,
};
use zerocopy::little_endian::U32;

use super::*;
use crate::message::Message;
use crate::region::Region;
use crate::request::{Call, decode};
use crate::routine::{ReplyMessage, RequestMessage};

/// Calculator's window requests from the Big Sur recording `goal27-mig-paired-3`, in the relay's forwarded form
/// (`harness/macos-probe/mig-fixture.py`); the same file the server's replay test uses.
const FIXTURE: &str =
    include_str!("../../../windowserver-mach/tests/fixtures/calculator-windows.txt");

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
        let again = match decoded {
            Call::Window(call) => call.encode(),
            Call::Connection(call) => call.encode(),
            other => panic!("{id} decoded as {other:?}, not a window or connection call"),
        };
        // The request, byte for byte: what was decoded is what is encoded (the recordings test does this for all of them).
        assert_eq!(again, request, "encode of the decoded {id}");
    }
    // The fixture has every routine this module types but `SetKeyTranslationTable`, whose recorded table the dump cut short.
    assert_eq!(seen.len(), 57, "{seen:?}");
}

#[test]
fn every_recorded_request_of_a_menu_decodes_and_encodes_back_to_the_recorded_bytes() {
    /// What Calculator sends while its View menu opens and closes, from the Big Sur recording `goal27-mig-menu3`.
    const MENU: &str =
        include_str!("../../../windowserver-mach/tests/fixtures/calculator-menu.txt");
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
fn a_window_transform_is_asked_for_and_answered_as_recorded() {
    // The request of `goal27-mig-paired-3` for window 0x3f, whose bounds there start at 118 54, in the relay's form.
    let recorded = hex(concat!(
        "0000000028000000000000000000000000000000327200000000000001000000",
        "3f00000000ffff7f",
    ));
    let decoded = decode(PortKind::Connection, GetWindowTransform::ID, &recorded).unwrap();
    let request = GetWindowTransform {
        wid: WindowId(0x3f),
        selector: TransformSelector::MAIN,
    };
    assert_eq!(decoded, Call::Window(WindowCall::GetTransform(request)));
    assert_eq!(decoded.encode(), Some(recorded));
    // Its reply, and the one of `goal27-mig-paired-nohost` while the window was scaled, from the status on.
    for (transform, words) in [
        (
            [1.0, 0.0, 0.0, 1.0, -118.0, -54.0],
            "00000000000000000000803f00000000000000000000803f0000ecc2000058c2",
        ),
        (
            [11.815_763, 0.0, 0.0, 11.815_763, -4_563.279, -3_212.203],
            "00000000000000005e0d3d4100000000000000005e0d3d413b9a8ec53fc348c5",
        ),
    ] {
        let transform = euclid::Transform2D::from_array(transform);
        let reply = ReplyMessage::encode(&WindowTransformReply { transform });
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
    let reply = ReplyMessage::encode(&WordsReply::<GetWindowRightHolder, 1>::new([0x3793]));
    assert_eq!(reply.len(), 40);
    assert_eq!(
        Message::parse(&reply).unwrap().body[8..],
        hex("0000000093370000")
    );
    let known = (0..=5).filter(|&right| WindowRight(right).is_known());
    assert_eq!(known.collect::<Vec<_>>(), [1, 2, 4]);
}

#[test]
fn a_found_window_is_answered_as_recorded() {
    // The recorded replies: window 0x40 of connection 0x3333 at 116 8, and nothing.
    let found = FoundWindow {
        wid: WindowId(0x40),
        owner: ConnectionId(0x3333),
        point: WindowPoint::new(116, 8),
    };
    let min = i32::MIN.cast_unsigned();
    for (found, words) in [
        (Some(found), [0, 116, 8, 0x40, 0x3333]),
        (None, [0, min, min, 0, 0]),
    ] {
        let reply = ReplyMessage::encode(&FindWindowReply(found));
        assert_eq!(reply.len(), 52);
        let body = Message::parse(&reply).unwrap().body;
        assert_eq!(body[8..], words.map(u32::to_le_bytes).concat());
    }
}

#[test]
fn routing_records_hold_the_values_of_the_recorded_ones() {
    // The reply of `goal27-mig-paired-3` for the point 640 400.
    let recorded = hex(concat!(
        "62706c6973743030d20102030f5f100f526f7574696e67205265636f72647358",
        "57696e646f774944a104d3050607080d0e584c6f636174696f6e5a436f6e7465",
        "78742049445d436f6e6e656374696f6e204944d2090a0b0c5158515923408050",
        "0000000000234075a0000000000010001137",
        "93103f080d1f282a313a4553585a5c656e7073000000000000010100000000",
        "0000001000000000000000000000000000000075",
    ));
    let found = FoundWindow {
        wid: WindowId(0x3f),
        owner: ConnectionId(0x3793),
        point: WindowPoint::new(522, 346),
    };
    let ours = crate::plist::read(&routing_records(&found)).unwrap();
    assert_eq!(Some(&ours), crate::plist::read(&recorded).as_ref());
    // The coordinates are reals, as recorded, which the comparison above tells from integers.
    let records = ours.as_dictionary().unwrap()["Routing Records"].as_array();
    let location = &records.unwrap()[0].as_dictionary().unwrap()["Location"];
    assert_eq!(
        location.as_dictionary().unwrap()["X"].as_real(),
        Some(522.0)
    );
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
    let reply = ReplyMessage::encode(&WordsReply::<GetWindowLevel, 1>::new([0]));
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

/// A one-object binary plist built by hand around `object`, independent of the writer.
fn one_object(object: &[u8]) -> Vec<u8> {
    let mut plist = b"bplist00".to_vec();
    plist.extend_from_slice(object);
    let table = plist.len() as u64;
    plist.push(8);
    plist.extend_from_slice(&[0; 6]);
    plist.extend_from_slice(&[1, 1]);
    plist.extend_from_slice(&1u64.to_be_bytes());
    plist.extend_from_slice(&0u64.to_be_bytes());
    plist.extend_from_slice(&table.to_be_bytes());
    plist
}

#[test]
fn plist_values_decode_booleans_reals_and_both_string_kinds() {
    let object = |bytes: &[u8]| PropertyValue::from_plist(&one_object(bytes));
    assert_eq!(object(&[0x09]), PropertyValue::Bool(true));
    assert_eq!(object(&[0x08]), PropertyValue::Bool(false));
    assert_eq!(
        object(&[0x53, b'a', b'b', b'c']),
        PropertyValue::String("abc".into())
    );
    assert_eq!(
        object(&[0x62, 0x00, 0x41, 0x00, 0x42]),
        PropertyValue::String("AB".into())
    );
    let mut real = vec![0x23];
    real.extend_from_slice(&0.236_f64.to_be_bytes());
    assert_eq!(object(&real), PropertyValue::Real(0.236));
    assert_eq!(object(&[0x10, 0x07]), PropertyValue::Real(7.0));
    let negative = [&[0x13][..], &(-7i64).to_be_bytes()].concat();
    assert_eq!(object(&negative), PropertyValue::Real(-7.0));
    // Past `i64::MAX`, which takes a 16-byte integer.
    let unsigned = [&[0x14][..], &(1i128 << 63).to_be_bytes()].concat();
    assert_eq!(object(&unsigned), PropertyValue::Real(2f64.powi(63)));
    // Not a plist, or an object that is not decoded: kept as bytes.
    assert_eq!(
        PropertyValue::from_plist(b"nope"),
        PropertyValue::Other(b"nope".to_vec())
    );
    assert!(matches!(object(&[0xa0]), PropertyValue::Other(_)));
}

#[test]
fn the_recorded_devices_are_a_plist_and_the_display_state_has_its_seed_in_place() {
    use crate::session::{RECORDED_DEVICES, RECORDED_DISPLAY_SYSTEM_STATE, display_system_state};
    assert!(RECORDED_DEVICES.starts_with(b"bplist00") && RECORDED_DEVICES.len() == 827);
    assert_eq!(RECORDED_DISPLAY_SYSTEM_STATE.len(), 2534);
    assert_eq!(&RECORDED_DISPLAY_SYSTEM_STATE[4..12], &8u64.to_le_bytes());
    assert_eq!(display_system_state(8), RECORDED_DISPLAY_SYSTEM_STATE);
    let other = display_system_state(0x1_0000_0009);
    assert_eq!(&other[4..12], &0x1_0000_0009_u64.to_le_bytes());
    assert_eq!(other[12..], RECORDED_DISPLAY_SYSTEM_STATE[12..]);
}

#[test]
fn a_tag_list_sends_the_low_64_tags_low_word_first() {
    let mut tags = WindowTags::from_low_u64(0x2000_0000_0040);
    tags.insert(WindowTags::bit(64));
    let request = SetWindowListTags {
        windows: vec![WindowId(7)],
        tags,
        clear: true,
    };
    let bytes = request.encode();
    let message = Message::parse(&bytes).unwrap();
    // After the NDR record: the count, the window, the two tag words and the flag.
    let words: [U32; 5] = BodyReader::new(&message).unwrap().fixed().unwrap();
    assert_eq!(words, [1, 7, 0x40, 0x2000, 1]);
    assert_eq!(
        SetWindowListTags::decode(&message).unwrap().tags,
        WindowTags::from_low_u64(0x2000_0000_0040)
    );
}

#[test]
fn event_types_without_a_name_survive_a_round_trip() {
    let request = SetWindowEventMask {
        wid: WindowId(7),
        mask: EventMask::from_bits_retain(0xee5c_ffde),
    };
    let bytes = request.encode();
    let message = Message::parse(&bytes).unwrap();
    let words: [U32; 2] = BodyReader::new(&message).unwrap().fixed().unwrap();
    assert_eq!(words, [7, 0xee5c_ffde]);
    assert_eq!(SetWindowEventMask::decode(&message), Ok(request));
}

#[test]
fn the_routines_the_fixture_lacks_round_trip_too() {
    use crate::connection::{
        AppShowHideOp, CompleteServiceReq, ConnectionCall, CopyColorSpace,
        DequeueHideOrShowServiceReq,
    };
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
        ConnectionCall::CompleteService(CompleteServiceReq { id: 0xc, zero: 0 }),
        ConnectionCall::Dequeue(DequeueHideOrShowServiceReq),
        ConnectionCall::ColorSpace(CopyColorSpace {
            id: ColorSpaceId(0x7ba0_6ee3),
        }),
        ConnectionCall::Spaces(crate::connection::CopySpaces {
            mask: SpaceMask(0x0008_0007),
        }),
        ConnectionCall::SpacesForWindows(crate::connection::CopySpacesForWindows {
            mask: SpaceMask(0x0001_0007),
            windows: vec![WindowId(0x41)],
        }),
        ConnectionCall::SessionDictionary(crate::connection::CopySessionClientDictionary {
            audit_session: 100_006,
            uid: 501,
            zero: 0,
        }),
    ];
    for call in connection {
        let id = Message::parse(&call.encode()).unwrap().header.id;
        let port = if id == CopyColorSpace::ID || id.0 == 29016 {
            PortKind::Session
        } else {
            PortKind::Connection
        };
        let Call::Connection(second) = decode(port, id, &call.encode()).unwrap() else {
            panic!()
        };
        assert_eq!(call, second);
    }
    // The recorded color spaces are binary plists of the sizes the replies had.
    assert_eq!(
        crate::connection::recorded_color_space(ColorSpaceId(0x7ba0_6ee3)).map(<[u8]>::len),
        Some(3834)
    );
    assert_eq!(
        crate::connection::recorded_color_space(ColorSpaceId(0xdf7d_28d9)).map(<[u8]>::len),
        Some(61)
    );
}

#[test]
fn every_field_of_a_reply_has_its_own_place() {
    fn body(reply: &impl ReplyMessage) -> Vec<u8> {
        Message::parse(&reply.encode()).unwrap().body[8..].to_vec()
    }
    assert_eq!(
        body(&CreateWindowReply {
            state: PortHandle::memory(0).unwrap(),
            wid: WindowId(0x0403_0201),
            connection: ConnectionId(0x0807_0605),
            unknown: 0x0c0b_0a09,
            one: 0x100f_0e0d,
            color_space: ColorSpaceId(0x1413_1211),
        }),
        (1..=20).collect::<Vec<u8>>()
    );
    for (value, byte) in [(true, 1), (false, 0)] {
        assert_eq!(
            body(&BoolReply::<WindowIsOrderedIn>::new(value)),
            [0, 0, 0, 0, byte, 0, 0, 0]
        );
    }
}
