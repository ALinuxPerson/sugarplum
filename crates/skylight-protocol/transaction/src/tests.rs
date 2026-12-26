use euclid::{Length, Rect};
use sugarplum_models::{
    AppearanceTheme, DisplayUuid, OrderMode, OrderPlace, StatusItemFlags, StatusItemPriority,
    StatusItemRegistration, WindowId, WindowLevel,
};
use sugarplum_skylight_protocol_base::fields::DisplayIdentifier;
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::operation_list::helpers::{PackedReader, pack, pack_double, pack_float};
use super::*;

fn group(wid: u32, mode: i32, relative: u32) -> Operation {
    Operation::OrderGroup {
        wid: WindowId(wid),
        mode: mode.into(),
        relative: WindowId(relative),
    }
}

fn level(wid: u32, level: i32) -> Operation {
    Operation::SetLevel {
        wid: WindowId(wid),
        level: WindowLevel::from(level),
    }
}

#[test]
fn recorded_lists_are_read_and_written_back() {
    // Lists of the recordings: a sheet that opens, one that closes, a menu that gets its level, and the app switcher
    // that opens.
    let sheet = [
        0x02, 0x10, 0x47, 0x01, 0x10, 0x3f, 0x06, 0x10, 0x48, 0x00, 0x06, 0x10, 0x48, 0x00, 0xff,
    ];
    let closing = [
        0x02, 0x10, 0x49, 0x00, 0x00, 0x06, 0x10, 0x49, 0x00, 0x02, 0x10, 0x3f, 0x00, 0x00, 0x16,
        0x10, 0x3f, 0x02, 0x10, 0x49, 0x00, 0x00, 0xff,
    ];
    let menu = [
        0x06, 0x10, 0x4b, 0x10, 0x65, 0x06, 0x10, 0x4b, 0x10, 0x65, 0xff,
    ];
    let switcher = [
        0x13, 0x10, 0x58, 0x20, 0x01, 0xf2, 0x02, 0x10, 0x58, 0x01, 0x00, 0xff,
    ];
    let system_level = Operation::SetSystemLevel {
        wid: WindowId(0x58),
        level: WindowLevel::from(498),
    };
    let reset = Operation::Reset {
        wid: WindowId(0x3f),
    };
    for (bytes, operations) in [
        (
            &sheet[..],
            &[group(0x47, 1, 0x3f), level(0x48, 0), level(0x48, 0)][..],
        ),
        (
            &closing,
            &[
                group(0x49, 0, 0),
                level(0x49, 0),
                group(0x3f, 0, 0),
                reset,
                group(0x49, 0, 0),
            ],
        ),
        (&menu, &[level(0x4b, 0x65), level(0x4b, 0x65)]),
        (&switcher, &[system_level, group(0x58, 1, 0)]),
    ] {
        let list = OperationList::read(bytes);
        assert_eq!(list.operations, operations);
        assert_eq!(list.unread_opcode, None);
        assert_eq!(OperationList::write(operations), bytes);
    }
}

/// What an item of the recording asks for.
fn item(priority: i32, flags: u32, index: u32, position: Option<f32>) -> StatusItemRegistration {
    StatusItemRegistration {
        priority: StatusItemPriority(priority),
        flags: StatusItemFlags::from_bits_retain(flags),
        index: Some(index),
        preferred_position: position.map(Length::new),
        appearance: AppearanceTheme::LIGHT,
    }
}

fn register(wid: u32, registration: StatusItemRegistration) -> Operation {
    Operation::RegisterStatusItem {
        wid: WindowId(wid),
        display: Some(DisplayIdentifier::Uuid(DisplayUuid::MAIN)),
        registration,
    }
}

#[test]
fn recorded_status_items_are_read_and_written_back() {
    // `goal27-mig-status-items`: the bytes before and after the display's identifier.
    for (wid, before, after, registration) in [
        // SystemUIServer: Eject and Time Machine.
        (
            0x42,
            &[0x20, 0x03, 0xe8][..],
            &[0x10, 0x51, 0x10, 0x05, 0x48, 0xff, 0xff, 0x7f, 0x7f][..],
            item(1000, 0x51, 5, None),
        ),
        (
            0x45,
            &[0x20, 0x03, 0xe8],
            &[0x10, 0x51, 0x10, 0x14, 0x48, 0xff, 0xff, 0x7f, 0x7f],
            item(1000, 0x51, 20, None),
        ),
        // ControlCenter: the clock, Control Center and Wi-Fi, which was moved by hand once.
        (
            0x48,
            &[0x40, 0x7f, 0xff, 0xff, 0xf5],
            &[0x10, 0x11, 0x00, 0x48, 0xff, 0xff, 0x7f, 0x7f],
            item(i32::MAX - 10, 0x11, 0, None),
        ),
        (
            0x4a,
            &[0x40, 0x7f, 0xff, 0xff, 0xe1],
            &[0x10, 0x11, 0x10, 0x01, 0x48, 0xff, 0xff, 0x7f, 0x7f],
            item(i32::MAX - 30, 0x11, 1, None),
        ),
        (
            0x4c,
            &[0x20, 0x03, 0xe8],
            &[0x10, 0x51, 0x10, 0x03, 0x20, 0x01, 0x1b],
            item(1000, 0x51, 3, Some(283.0)),
        ),
    ] {
        let bytes = [
            &[0x3a, 0x10, wid as u8],
            before,
            &[0x02, 0x24, 0x00, 0x00, 0x00],
            b"FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF",
            after,
            &[0x00, 0xff],
        ]
        .concat();
        let operations = [register(wid, registration)];
        assert_eq!(OperationList::read(&bytes).operations, operations);
        assert_eq!(OperationList::write(&operations), bytes);
    }
}

#[test]
fn recorded_highlights_are_read_and_written_back() {
    for (bytes, [x, y, width, height]) in [
        (
            &[
                0x3d, 0x10, 0x42, 0x11, 0xfe, 0x00, 0x10, 0x2a, 0x10, 0x18, 0xff,
            ][..],
            [-2.0, 0.0, 42.0, 24.0],
        ),
        (&[0x3d, 0x10, 0x42, 0x00, 0x00, 0x00, 0x00, 0xff], [0.0; 4]),
    ] {
        let operations = [Operation::SetSelectedContentFrame {
            wid: WindowId(0x42),
            frame: Rect::new(euclid::point2(x, y), euclid::size2(width, height)),
        }];
        let list = OperationList::read(bytes);
        assert_eq!(list.operations, operations);
        assert_eq!(list.unread_opcode, None);
        assert_eq!(OperationList::write(&operations), bytes);
    }
}

#[test]
fn an_unregistered_status_item_is_a_window() {
    // No recording has this one.
    let operations = [Operation::UnregisterStatusItem {
        wid: WindowId(0x42),
    }];
    let bytes = [0x3c, 0x10, 0x42, 0xff];
    assert_eq!(OperationList::read(&bytes).operations, operations);
    assert_eq!(OperationList::write(&operations), bytes);
}

#[test]
fn a_number_that_is_not_whole_is_its_own_bytes() {
    let mut bytes = Vec::new();
    pack_float(1.5, &mut bytes);
    pack_double(-0.25, &mut bytes);
    pack_float(-3.0, &mut bytes);
    pack_double(f64::INFINITY, &mut bytes);
    #[rustfmt::skip]
    assert_eq!(
        bytes,
        [
            0x48, 0, 0, 0xc0, 0x3f,
            0x88, 0, 0, 0, 0, 0, 0, 0xd0, 0xbf,
            0x11, 0xfd,
            0x88, 0, 0, 0, 0, 0, 0, 0xf0, 0x7f,
        ]
    );
    let mut reader = PackedReader { rest: &bytes };
    assert_eq!(reader.float(), Some(1.5));
    assert_eq!(reader.double(), Some(-0.25));
    assert_eq!(reader.float(), Some(-3.0));
    assert_eq!(reader.double(), Some(f64::INFINITY));
    assert!(reader.rest.is_empty());
    for cut in [&[0x48, 0, 0, 0][..], &[]] {
        assert_eq!(PackedReader { rest: cut }.float(), None);
    }
    for cut in [&[0x88, 0, 0, 0, 0, 0, 0, 0][..], &[0x20, 0]] {
        assert_eq!(PackedReader { rest: cut }.double(), None);
    }
}

#[test]
fn a_status_items_display_is_a_text_or_none() {
    let read = |text: &[u8]| {
        let bytes = [
            &[0x3a, 0x10, 0x07, 0x00],
            text,
            &[0x02, 0x01, 0x10, 0x05, 0x00],
        ]
        .concat();
        let list = OperationList::read(&bytes);
        assert_eq!(list.unread_opcode, None);
        match list.operations.into_iter().next() {
            Some(Operation::RegisterStatusItem { display, .. }) => Ok(display),
            None => Err(()),
            other => panic!("{other:?}"),
        }
    };
    let main = || Some(DisplayIdentifier::Other("Main".into()));
    assert_eq!(read(b"\x00"), Ok(None));
    assert_eq!(read(b"\x02\x04\0\0\0Main"), Ok(main()));
    assert_eq!(read(b"\x01\x04\0\0\0M\0a\0i\0n\0"), Ok(main()));
    // Texts that are not valid.
    assert_eq!(read(b"\x02\x01\0\0\0\xff"), Ok(None));
    assert_eq!(read(b"\x01\x01\0\0\0\x00\xd8"), Ok(None));
    // No units, more than there are, and another encoding.
    assert_eq!(read(b"\x02\0\0\0\0"), Err(()));
    assert_eq!(read(b"\x01\0\0\0\0"), Err(()));
    assert_eq!(read(b"\x02\xff\xff\xff\xffMain"), Err(()));
    assert_eq!(read(b"\x01\xff\xff\xff\xffMain"), Err(()));
    assert_eq!(read(b"\x03\x04\0\0\0Main"), Err(()));
}

#[test]
fn a_status_item_without_an_index_or_a_position_is_written_with_the_servers_values() {
    let registration = StatusItemRegistration::default();
    let operations = [Operation::RegisterStatusItem {
        wid: WindowId(7),
        display: None,
        registration,
    }];
    let bytes = OperationList::write(&operations);
    #[rustfmt::skip]
    assert_eq!(
        bytes,
        [
            0x3a, 0x10, 0x07, 0x20, 0x03, 0xe8, 0x00, 0x00, 0x01,
            0x48, 0xff, 0xff, 0x7f, 0x7f, 0x00, 0xff,
        ]
    );
    assert_eq!(OperationList::read(&bytes).operations, operations);
}

#[test]
fn an_order_mode_is_a_signed_byte() {
    for (mode, byte) in [
        (OrderMode::Place(OrderPlace::Below), 0xff),
        (OrderMode::Other(-2), 0xfe),
        (OrderMode::Other(0x7f), 0x7f),
    ] {
        let operations = [Operation::Order {
            wid: WindowId(7),
            mode,
            relative: WindowId::NONE,
        }];
        let bytes = OperationList::write(&operations);
        assert_eq!(bytes, [0x01, 0x10, 0x07, byte, 0x00, 0xff]);
        assert_eq!(OperationList::read(&bytes).operations, operations);
    }
}

#[test]
fn integers_are_packed_in_the_fewest_bytes() {
    for (value, packed) in [
        (0, &[0x00][..]),
        (-1, &[0x01]),
        (0x47, &[0x10, 0x47]),
        (0xff, &[0x10, 0xff]),
        (-256, &[0x11, 0x00]),
        (0x0100, &[0x20, 0x01, 0x00]),
        (
            i64::from(i32::MIN) + 45,
            &[0x41, 0x80, 0x00, 0x00, 0x2d][..],
        ),
        (i64::MIN, &[0x81, 0x80, 0, 0, 0, 0, 0, 0, 0]),
        (
            i64::MAX,
            &[0x80, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
        ),
    ] {
        let mut bytes = Vec::new();
        pack(value, &mut bytes);
        assert_eq!(bytes, packed, "{value}");
        let mut reader = PackedReader { rest: &bytes };
        assert_eq!(reader.integer(), Some(value));
        assert!(reader.rest.is_empty());
    }
    // More bytes than an integer has, all of them there.
    let mut reader = PackedReader { rest: &[0x90; 10] };
    assert_eq!(reader.integer(), None);
}

#[test]
fn a_list_keeps_what_comes_before_its_end() {
    const ORDER: u8 = Opcode::ORDER.0;
    const SET_LEVEL: u8 = Opcode::SET_LEVEL.0;
    const RESET: u8 = Opcode::RESET.0;
    const END: u8 = Opcode::END.0;
    let first = [SET_LEVEL, 0x10, 0x07, 0x10, 0x65];
    let read = |rest: &[u8]| OperationList::read(&[&first, rest].concat());
    let kept = OperationList {
        operations: vec![level(7, 0x65)],
        unread_opcode: None,
    };
    // Nothing more, the end marker with something after it, opcodes the server has no operation for, and operands that
    // are cut short.
    for rest in [
        &[][..],
        &[END, RESET, 0x10, 0x07],
        &[0x00, RESET, 0x10, 0x07],
        &[0x3e, RESET, 0x10, 0x07],
        &[RESET],
        &[RESET, 0x20, 0x07],
        &[ORDER, 0x10, 0x07],
        &[ORDER, 0x10, 0x07, 0x01],
        &[RESET, 0x90, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ] {
        assert_eq!(read(rest), kept, "{rest:x?}");
    }
    // An operation this crate does not read.
    for opcode in [0x03, 0x15, 0x17, 0x3b] {
        let want = OperationList {
            unread_opcode: Some(Opcode(opcode)),
            ..kept.clone()
        };
        assert_eq!(read(&[opcode, RESET, 0x10, 0x07]), want);
    }
}

#[test]
fn a_list_too_long_for_the_message_goes_out_of_line() {
    for len in [1, MAX_INLINE_LIST, MAX_INLINE_LIST + 1] {
        let request = TransactionCommitAsync {
            list: vec![Opcode::END.0; len],
        };
        let payload = request.encode();
        let message = Message::parse(&payload).unwrap();
        let out_of_line = message.region(0).unwrap().len();
        assert_eq!(out_of_line, if len > MAX_INLINE_LIST { len } else { 0 });
        assert_eq!(TransactionCommitAsync::decode(&message), Ok(request));
    }
}
