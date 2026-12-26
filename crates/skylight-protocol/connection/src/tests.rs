use euclid::{point2, size2};
use sugarplum_models::{
    ColorSpaceId, ConnectionId, DisplayId, DisplayUuid, EventFlags, EventMask, KeyFocusId,
    KeyFocusOptions, PixelSize, PortHandle, ProcessSerialNumber, StructuralRegionId, UpdateSeed,
    VirtualKeycode, WindowId,
};
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, Plist, Value};
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::{Message, MigError};
use sugarplum_skylight_protocol_base::replies::{ArrayReply, WordsReply};
use sugarplum_skylight_protocol_base::routine::{Reply, ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol_session::RECORDED_DEVICES;
use sugarplum_skylight_protocol_session::display_state::{DisplayUnit, ModelNumber, VendorNumber};

use super::*;

/// Control-F4, which Calculator asks for while a menu is open.
const CONTROL_F4: KeyEquivalent = KeyEquivalent {
    character: KeyEquivalent::ANY_CHARACTER,
    key_code: VirtualKeycode(0x76),
    modifiers: EventFlags::CONTROL,
};

/// The words of a reply after the NDR record.
fn words(reply: &[u8]) -> Vec<u32> {
    let (words, rest) = Message::parse(reply).unwrap().body[8..].as_chunks();
    assert!(rest.is_empty());
    words.iter().map(|&word| u32::from_le_bytes(word)).collect()
}

#[test]
fn a_reenable_request_keeps_its_two_ports_apart() {
    let request = ReenableUpdateForConnectionSync {
        coalescing_port: PortHandle(4),
        semaphore: PortHandle(7),
        seed: UpdateSeed(0x25),
    };
    let bytes = RequestMessage::encode(&request);
    assert_eq!(bytes.len(), 64);
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    assert_eq!((word(28), word(40), word(60)), (4, 7, 0x25));
    let message = Message::parse(&bytes).unwrap();
    assert_eq!(
        ReenableUpdateForConnectionSync::decode(&message),
        Ok(request)
    );
}

#[test]
fn a_hot_keys_value_is_a_character_a_key_and_modifiers() {
    // The recorded reply for `0x32`: Control-Command-Space.
    let key = KeyEquivalent {
        character: 0x20,
        key_code: VirtualKeycode(0x31),
        modifiers: EventFlags::CONTROL | EventFlags::COMMAND,
    };
    let reply = ReplyMessage::encode(&GetSymbolicHotKeyValueReply { key });
    assert_eq!(reply.len(), 48);
    assert_eq!(words(&reply), [0, 0x20, 0x31, 0x14_0000]);
}

#[test]
fn the_whole_reply_of_a_hot_keys_value() {
    let reply = GetSymbolicHotKeyValueReply { key: CONTROL_F4 };
    let expected = [0, 48, 0, 0, 0, 29911, 0, 1, 0, 0xffff, 0x76, 0x4_0000];
    assert_eq!(reply.encode(), expected.map(u32::to_le_bytes).concat());
}

#[test]
fn any_hot_keys_words_are_read_as_a_key() {
    assert_eq!(HotKeyTrigger::Key(CONTROL_F4).as_key(), CONTROL_F4);
    // The recorded `0xa4`, whose character is the low half of the modifiers that must be up.
    let modifiers = HotKeyTrigger::Modifiers {
        up: EventFlags::from_bits_retain(0xfffb_ffff),
        down: EventFlags::CONTROL,
    };
    let read = KeyEquivalent {
        character: 0xffff,
        key_code: VirtualKeycode(0),
        modifiers: EventFlags::empty(),
    };
    assert_eq!(modifiers.as_key(), read);
}

#[test]
fn the_whole_reply_of_the_key_focus_process() {
    let psn = ProcessSerialNumber {
        high: 1,
        low: 0x34034,
    };
    let bytes = |low, flag| {
        [0, 48, 0, 0, 0, 29439, 0, 1, 0, 1, low, flag]
            .map(u32::to_le_bytes)
            .concat()
    };
    assert_eq!(
        GetKeyFocusProcessReply {
            psn,
            has_focus: true
        }
        .encode(),
        bytes(0x34034, 1)
    );
    assert_eq!(
        GetKeyFocusProcessReply {
            psn,
            has_focus: false
        }
        .encode(),
        bytes(0x34034, 0)
    );
}

#[test]
fn the_whole_reply_of_the_display_data_port() {
    let words = [0x8000_0000, 40, 0, 0, 0, 29803, 1, 7, 0, 0x13_0000_u32];
    let page = PortHandle(7);
    let reply = GetRealtimeDisplayDataShmemPortReply { page }.encode();
    assert_eq!(reply, words.map(u32::to_le_bytes).concat());
}

#[test]
fn no_accelerator_is_a_null_port_and_an_id() {
    // The recorded reply for unit 2, but for its reply port's name.
    let want = [52, 0, 0, 0, 32105, 1, 0, 0, 0x13_0000, 0, 1, 2];
    let reply = AcceleratorForDisplayNumberReply {
        id: AcceleratorId(2),
    }
    .encode();
    let words: Vec<_> = reply
        .as_chunks()
        .0
        .iter()
        .map(|&word| u32::from_le_bytes(word))
        .collect();
    // The first word has the disposition of the reply port, which the relay fills in.
    assert_eq!(words[1..], want);
    assert!(Message::parse(&reply).unwrap().header.complex());
}

#[test]
fn hot_key_values_and_states_are_four_arrays() {
    let hot_keys = [true, false]
        .map(|enabled| HotKeyState {
            key: CONTROL_F4,
            enabled,
        })
        .to_vec();
    let reply = ReplyMessage::encode(&GetSymbolicHotKeyValuesAndStatesReply { hot_keys });
    assert_eq!(reply.len(), 52 + 2 * 16);
    let (control, any) = (0x4_0000, 0xffff);
    assert_eq!(
        words(&reply),
        [0, 2, any, any, 2, 0x76, 0x76, 2, control, control, 2, 1, 0]
    );
    let none = GetSymbolicHotKeyValuesAndStatesReply {
        hot_keys: Vec::new(),
    };
    assert_eq!(words(&ReplyMessage::encode(&none)), [0; 5]);
}

#[test]
fn a_hot_key_takes_the_modifiers_of_the_stubs_mask() {
    let valid = |modifiers| {
        let modifiers = EventFlags::from_bits_retain(modifiers);
        SetHotKey {
            id: HotKeyId(4),
            key: KeyEquivalent {
                modifiers,
                ..CONTROL_F4
            },
            options: HotKeyOptions::empty(),
        }
        .has_valid_modifiers()
    };
    for modifiers in [0, 0x4_0000, 0xbe_0000, u32::MAX] {
        assert!(valid(modifiers), "{modifiers:#x}");
    }
    // Caps Lock, the Help key's bit and a side's bit.
    for modifiers in [0x1_0000, 0x40_0000, 0x4_0001] {
        assert!(!valid(modifiers), "{modifiers:#x}");
    }
}

#[test]
fn obscuring_the_cursor_and_spinning_are_one_word_each() {
    // The first is recorded in `goal27-mig-paired-3`; the second has no recording.
    let request = |id: u32, word: u32| {
        [0, 36, 0, 0, 0, id, 0, 1, word]
            .map(u32::to_le_bytes)
            .concat()
    };
    let obscure = ObscureCursor {
        cid: ConnectionId(0x3793),
    };
    let recorded = request(29818, 0x3793);
    assert_eq!(obscure.encode(), recorded);
    let decoded = ObscureCursor::decode(&Message::parse(&recorded).unwrap());
    assert_eq!(decoded, Ok(obscure));
    // A flag is its low byte.
    for (word, spinning) in [(0, false), (1, true), (0xdead_be00, false)] {
        let message = request(29582, word);
        let decoded = ConnectionSetSpinning::decode(&Message::parse(&message).unwrap());
        assert_eq!(decoded, Ok(ConnectionSetSpinning { spinning }), "{word:#x}");
    }
}

#[test]
fn a_regions_pressure_configuration_is_out_of_line() {
    // No recording has this request: the layout is from the disassembly of the client and the stub.
    let request = TrackingRegionSetForceConfig {
        id: StructuralRegionId(0x3325),
        configuration: vec![7; 5].into(),
    };
    let payload = request.encode();
    let message = Message::parse(&payload).unwrap();
    assert_eq!(message.header.size, 64);
    assert_eq!(message.region(0), Some(&[7; 5][..]));
    assert_eq!(
        message.body[8..],
        [0x3325, 0, 5_u32].map(u32::to_le_bytes).concat()
    );
    assert_eq!(TrackingRegionSetForceConfig::decode(&message), Ok(request));
}

#[test]
fn a_pressure_configuration_has_a_version_and_behaviors_with_ids() {
    let valid = |plist: Plist| PressureConfiguration::from(plist).is_valid();
    let dictionary = |entries: &[(&str, Value)]| {
        let entries = entries.iter().map(|(key, value)| (*key, value.clone()));
        Value::Dictionary(Dictionary::from_iter(entries))
    };
    let configuration = |version: Value, behaviors: Value| {
        dictionary(&[("Version", version), ("Behaviors", behaviors)])
    };
    let behavior = dictionary(&[("BehaviorID", 4.into())]);
    for taken in [
        configuration(1.into(), Value::Array(vec![behavior.clone()])),
        configuration(1.into(), Value::Array(Vec::new())),
    ] {
        assert!(valid(Plist::write(&taken)), "{taken:?}");
    }
    assert!(valid(Plist::default()), "none");
    let nameless = dictionary(&[("BehaviorID", "4".into())]);
    for refused in [
        configuration(2.into(), Value::Array(vec![behavior.clone()])),
        configuration("1".into(), Value::Array(vec![behavior.clone()])),
        configuration(1.into(), behavior.clone()),
        configuration(1.into(), Value::Array(vec![behavior.clone(), nameless])),
        dictionary(&[("Version", 1.into())]),
        dictionary(&[("Behaviors", Value::Array(vec![behavior]))]),
        Value::Array(Vec::new()),
    ] {
        assert!(!valid(Plist::write(&refused)), "{refused:?}");
    }
    assert!(!valid(vec![1, 2, 3].into()));
}

/// Check that a request is these recorded words after its header, both ways.
#[track_caller]
fn assert_recorded<R: RequestMessage + PartialEq + std::fmt::Debug>(request: &R, recorded: &[u32]) {
    let bytes = request.encode();
    assert_eq!(words(&bytes), recorded);
    assert_eq!(
        R::decode(&Message::parse(&bytes).unwrap()).as_ref(),
        Ok(request)
    );
}

#[test]
fn docks_connection_requests_are_as_recorded() {
    let psn = ProcessSerialNumber {
        high: 0,
        low: 0x3_8038,
    };
    let aux = SetAuxConn {
        psn,
        cid: ConnectionId(0x1_eb1b),
    };
    assert_recorded(&aux, &[0, 0x3_8038, 0x1_eb1b]);
    let register = RegisterForKey {
        psn,
        key: SpecialKey(2),
        register: true,
    };
    assert_recorded(&register, &[0, 0x3_8038, 2, 1]);
    let mode = SetGlobalHotKeyOperatingMode {
        mode: HotKeyMode(2),
    };
    assert_recorded(&mode, &[2]);
    let exit = ExitSpecialKeyMode {
        key: SpecialKey::ANY,
    };
    assert_recorded(&exit, &[0x3e7]);
    let capture = SetEventCapture {
        wid: WindowId::NONE,
        mask: EventMask::from_bits_retain(0x3fc0_10fe),
        options: EventCaptureOptions::from_bits_retain(1),
    };
    assert_recorded(&capture, &[0, 0x3fc0_10fe, 1]);
    let scale = ReplyMessage::encode(&GetCursorScaleReply { scale: 1.0 });
    assert_eq!((scale.len(), words(&scale)), (40, vec![0, 0x3f80_0000]));
}

#[test]
fn a_background_mask_is_set_alone_or_with_a_shape_as_recorded() {
    // The connections of `goal27-mig-paired-3`: a mask alone, a strip along the top edge, and a shape that is dropped.
    let alone = SetBackgroundEventMaskAndShape {
        mask: EventMask::from_bits_retain(0x400_0014),
        shape: Region::default(),
        sets_shape: false,
    };
    assert_recorded(&alone, &[0x400_0014, 0, 0]);
    let strip = euclid::Box2D::new(point2(0x14, 0), point2(0x4ec, 1));
    let shaped = SetBackgroundEventMaskAndShape {
        mask: EventMask::from_bits_retain(0x340),
        shape: Region::from_box(strip),
        sets_shape: true,
    };
    assert_recorded(&shaped, &[0x340, 0x24, 1]);
    let dropped = SetBackgroundEventMaskAndShape {
        mask: EventMask::empty(),
        shape: Region::default(),
        sets_shape: true,
    };
    assert_recorded(&dropped, &[0, 0, 1]);
    let is_null = |request: SetBackgroundEventMaskAndShape| {
        let bytes = request.encode();
        let message = Message::parse(&bytes).unwrap();
        let read = SetBackgroundEventMaskAndShape::decode(&message).unwrap();
        read.shape.is_null()
    };
    assert_eq!([alone, shaped, dropped].map(is_null), [true, false, true]);
}

#[test]
fn taking_and_releasing_the_keys_is_as_recorded() {
    let options = KeyFocusOptions::PERSISTS | KeyFocusOptions::RESUMES;
    let steal = StealKeyFocusReturningID { options };
    assert_recorded(&steal, &[0x880]);
    let options = options | KeyFocusOptions::NOT_TYPING;
    assert_recorded(&StealKeyFocusReturningID { options }, &[0xc80]);
    // A bit without a name is kept. This one is in no recording.
    let options = options | KeyFocusOptions::from_bits_retain(0x1);
    assert_recorded(&StealKeyFocusReturningID { options }, &[0xc81]);
    let id = KeyFocusId(101);
    let taken = ReplyMessage::encode(&StealKeyFocusReturningIDReply { id });
    assert_eq!((taken.len(), words(&taken)), (40, vec![0, 0x65]));
    assert_recorded(&ReleaseKeyFocusWithID { id }, &[0x65]);
}

#[test]
fn control_centers_display_requests_are_as_recorded() {
    let display = DisplayId(0x5b81_c5c0);
    assert_recorded(&DisplayGetPresetCount { display }, &[display.0]);
    assert_recorded(&DisplayIsThermallyLimited { display }, &[display.0]);
    assert_recorded(&CopyDisplayInfoDictionary { display }, &[display.0]);
    let unit = DisplayUnit(0);
    assert_recorded(&ServiceForDisplayNumber { display, unit }, &[display.0, 0]);

    let presets = ReplyMessage::encode(&WordsReply::<DisplayGetPresetCount, 1>::new([0]));
    assert_eq!((presets.len(), words(&presets)), (40, vec![0, 0]));
    let limited = Reply::<DisplayIsThermallyLimited>::payload(&false).unwrap();
    assert_eq!((limited.len(), words(&limited)), (40, vec![0, 0]));
    // The recorded reply but for the names of its ports, here null and its reply port's.
    let service = ReplyMessage::encode(&ServiceForDisplayNumberReply {});
    let service: Vec<_> = service
        .as_chunks()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect();
    assert_eq!(service[1..], [40, 0, 0, 0, 32104, 1, 0, 0, 0x13_0000]);
}

#[test]
fn a_displays_info_has_the_recorded_keys_and_types() {
    let info = display_info_dictionary(
        DisplayId(0x5b81_c5c0),
        DisplayUuid::MAIN,
        PixelSize::new(1280, 800),
        VendorNumber(0x756e_6b6e),
        ModelNumber(0x717),
    );
    let value = info.read().unwrap();
    // The recorded values.
    let recorded: Dictionary = [
        ("DisplayProductID", Value::from(1815)),
        ("DisplayVendorID", Value::from(1_970_170_734)),
        ("kCGDisplayID", Value::from(1_535_231_424)),
        ("kCGDisplayPixelWidth", Value::from(1280)),
        ("kCGDisplayPixelHeight", Value::from(800)),
        (
            "kCGDisplayUUID",
            Value::from("FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF"),
        ),
        ("kCGDisplayIsAirPlay", Value::from(false)),
        ("kCGDisplayIsVirtualDevice", Value::from(false)),
    ]
    .into_iter()
    .collect();
    assert_eq!(value, Value::from(recorded));
    let reply = ArrayReply::<CopyDisplayInfoDictionary>::new(info.clone()).encode();
    assert_eq!(words(&reply)[..1], [info.len() as u32]);
}

/// Dock's cursor for the app switcher, as recorded in `goal27-mig-dock`, without its pixels.
fn docks_cursor() -> RegisterCursorImages {
    let image = |size: u32, first| CursorImage {
        width: size,
        height: size,
        first,
        count: size * size,
    };
    RegisterCursorImages {
        name: "com.apple.cursor.13".into(),
        for_session: true,
        make_current: true,
        size: size2(32.0, 32.0),
        hot_spot: point2(13.0, 8.0),
        frames: 1,
        frame_duration: 0.0,
        images: vec![image(32, 0), image(64, 32 * 32)],
        pixels: vec![0; 0x5000],
    }
}

#[test]
fn a_cursor_is_registered_as_recorded() {
    let cursor = docks_cursor();
    let size = Message::parse(&cursor.encode()).unwrap().header.size;
    assert_eq!(size, 152);
    let name = b"com.apple.cursor.13\0".as_chunks().0.iter();
    let recorded: Vec<_> = [0, 0x14]
        .into_iter()
        .chain(name.map(|&word| u32::from_le_bytes(word)))
        .chain([1, 1, 0x4200_0000, 0x4200_0000, 0x4150_0000, 0x4100_0000])
        .chain([1, 0, 8, 0x20, 0x20, 0, 0x400, 0x40, 0x40, 0x400, 0x1000])
        .chain([0x1400])
        .collect();
    assert_recorded(&cursor, &recorded);
    let reply = ReplyMessage::encode(&RegisterCursorImagesReply {
        seed: CursorSeed(14),
    });
    assert_eq!((reply.len(), words(&reply)), (40, vec![0, 14]));
}

#[test]
fn a_cursors_images_lie_inside_its_pixels() {
    let decode = |image: CursorImage| {
        let cursor = RegisterCursorImages {
            images: vec![image],
            ..docks_cursor()
        };
        let bytes = cursor.encode();
        RegisterCursorImages::decode(&Message::parse(&bytes).unwrap()).map(|_| ())
    };
    let image = |width, height, first| CursorImage {
        width,
        height,
        first,
        count: 0,
    };
    assert_eq!(decode(image(0x1400, 1, 0)), Ok(()), "all of the pixels");
    for outside in [
        image(0x1400, 1, 1),
        image(1, 1, u32::MAX),
        image(u32::MAX, u32::MAX, u32::MAX),
    ] {
        let refused = Err(MigError::CgIllegalArgument);
        assert_eq!(decode(outside), refused, "{outside:?}");
    }
}

#[test]
fn the_recorded_color_spaces_and_devices_read() {
    for id in RECORDED_COLOR_SPACES {
        let color_space = recorded_color_space(id).unwrap();
        assert!(color_space.is_readable(), "color space {:#x}", id.0);
    }
    assert!(RECORDED_DEVICES.read().is_some());
}

#[test]
fn bytes_that_do_not_read_are_carried_unchanged() {
    for bytes in [&b""[..], b"nope", b"bplist00 nothing"] {
        let plist = Plist::from(bytes.to_vec());
        assert_eq!(plist.read(), None);
        let request = RegisterColorSpace {
            color_space: plist.into(),
        };
        let payload = request.encode();
        let message = Message::parse(&payload).unwrap();
        assert_eq!(message.region(0), Some(bytes));
        let decoded = RegisterColorSpace::decode(&message).unwrap();
        assert_eq!(decoded, request);
        assert_eq!(decoded.color_space.as_ref(), bytes);
    }
}

#[test]
fn the_whole_replies_that_are_ids_or_a_show_or_hide_request() {
    fn whole(reply: &impl ReplyMessage, id: u32, words: &[u32]) {
        let size = 36 + 4 * words.len() as u32;
        let expected = [&[0, size, 0, 0, 0, id, 0, 1, 0], words].concat();
        let expected: Vec<u8> = expected.into_iter().flat_map(u32::to_le_bytes).collect();
        assert_eq!(reply.encode(), expected, "{id}");
    }
    let id = ColorSpaceId(0x7ba0_6ee3);
    whole(&RegisterColorSpaceReply { id }, 29953, &[0x7ba0_6ee3]);
    let request = DequeueHideOrShowServiceReqReply {
        op: 3,
        id: ServiceRequestId(0xc),
        psn: ProcessSerialNumber {
            high: 1,
            low: 0x2f02f,
        },
    };
    whole(&request, 29548, &[3, 0xc, 1, 0x2f02f]);
    let first = StructuralRegionId(0x1_0000_0fb3);
    whole(
        &ReserveStructuralRegionIDRangeReply { first },
        29745,
        &[0xfb3, 1],
    );
}
