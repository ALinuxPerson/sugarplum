//! The frames and messages on the wire.

use std::time::Duration;

use color::Rgba8;
use sugarplum_models::{
    BackingType, ConnectionId, DesktopLength, DesktopPoint, DesktopRect, DesktopSize,
    DisplayConfig, DisplayScale, DockOrientation, DockReason, EventMask, FrontOptions,
    GroupOrdering, HostTime, InputSnapshot, MenuBarRecord, MenuBarRect, Modifiers, MouseButton,
    MouseButtons, OrderPlace, Pid, PixelScale, PixelSize, RefreshRate, ScreenshotFlags, Seq,
    Stride, WindowId, WindowLevel, WindowPoint, WindowTags, XkbKeycode,
};
use sugarplum_protocol::{
    AppPolicy, BackgroundMask, ClientMessage, Connected, Decode, DecodeError, DockBounds, Encode,
    FRAME_LEN, FadeProperty, Frame, FrameDecoder, Geometry, Header, Hit, InputAction, InputEvent,
    MAGIC, Message, Metadata, Opcode, PayloadTooLarge, PointerState, Reply, ReplyBody,
    ServerMessage, spaces,
};

/// The fields after the magic number and pid, as the wire has always had them.
type Wire = (u32, u32, i32, i32, u32, u32, i32, u32);

const fn wire(frame: Frame) -> Wire {
    (
        frame.op.get(),
        frame.wid.get(),
        frame.x.get(),
        frame.y.get(),
        frame.w.get(),
        frame.h.get(),
        frame.arg0.get(),
        frame.seq.get(),
    )
}

fn bytes(frame: Frame) -> [u8; FRAME_LEN] {
    frame.into()
}

fn text(bytes: &[u8]) -> [u8; 24] {
    let mut text = [0; 24];
    text[..bytes.len()].copy_from_slice(bytes);
    text
}

const HEADER: Header = Header {
    pid: Pid(258),
    seq: Seq(9),
};

const RECT: DesktopRect = DesktopRect::new(-1, 2, 3, 4);

#[test]
fn legacy_frame() {
    let golden = *b"AUQA\x07\0\0\0\x64\0\0\0\x02\x01\0\0\xfe\xff\xff\xff\x01\0\0\0\x10\0\0\0\x20\0\0\0\xff\xff\xff\xff\x03\0\0\0abcdefghijklmnopqrstuvwx";
    let frame = Frame::from(golden);
    assert_eq!(frame.magic.get(), MAGIC);
    assert_eq!(
        ClientMessage::decode(&frame),
        Ok(ClientMessage::Release { wid: WindowId(100) })
    );
    assert_eq!(
        wire(frame),
        (7, 100, -2, 1, 16, 32, -1, 3),
        "fields keep their offsets"
    );
    assert_eq!(frame.pid.get(), 258);
    assert_eq!(frame.text_str(), "abcdefghijklmnopqrstuvwx");
    assert_eq!(bytes(frame), golden);
}

/// A menu bar with a menu open, as Calculator's File menu was on real macOS.
const fn open_menu_bar() -> MenuBarRecord {
    MenuBarRecord {
        image_window: WindowId(120),
        inactive_image_window: WindowId(121),
        available_space: Some(DesktopLength::new(758)),
        flags: 2,
        revealed: true,
        highlight: Some(MenuBarRect {
            x: 130.0,
            y: 0.0,
            width: 50.5,
            height: 24.0,
        }),
        tint: Some(Rgba8::from_u8_array([0, 112, 245, 255])),
        reduce_transparency: true,
        increased_contrast: false,
        rtl: false,
    }
}

fn open_menu_bar_text() -> [u8; 24] {
    let mut bytes = Vec::new();
    for value in [130.0f32, 0.0, 50.5, 24.0] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 112, 245, 255]);
    text(&bytes)
}

#[test]
fn a_menu_bar_message_fits_a_frame_and_keeps_zero_apart_from_missing() {
    let space = |available_space| MenuBarRecord {
        available_space,
        ..MenuBarRecord::default()
    };
    for record in [
        space(None),
        space(Some(DesktopLength::new(0))),
        space(Some(DesktopLength::new(-5))),
        open_menu_bar(),
    ] {
        let frame = ClientMessage::MenuBars(record).encode(HEADER);
        assert_eq!(
            ClientMessage::decode(&frame),
            Ok(ClientMessage::MenuBars(record))
        );
        // Bits no field has are ignored.
        let mut frame = frame;
        frame.arg0.set(frame.arg0.get() | !0x7f);
        assert_eq!(
            ClientMessage::decode(&frame),
            Ok(ClientMessage::MenuBars(record))
        );
    }
}

#[test]
fn client_messages_keep_their_frames() {
    use ClientMessage as C;
    let mut tags = [0; 16];
    tags[15] = 0xff;
    let title = "abcdefghijklmnopqrstuvw";
    let wid = WindowId(5);
    #[rustfmt::skip]
    let cases: Vec<(C, Wire, [u8; 24])> = vec![
        (C::Connect, (12, 0, 0, 0, 0, 0, 0, 9), text(b"")),
        (C::AppPolicy(AppPolicy::Regular), (10, 0, 0, 0, 0, 0, 0, 9), text(b"")),
        (C::AppPolicy(AppPolicy::UiElement), (10, 0, 0, 0, 0, 0, 1, 9), text(b"")),
        (C::Create { wid: WindowId::NONE, rect: RECT, backing_type: BackingType::Buffered }, (1, 0, -1, 2, 3, 4, 2, 9), text(b"")),
        (C::Shape { wid, rect: RECT, keep_origin: true }, (2, 5, -1, 2, 3, 4, 1, 9), text(b"")),
        (C::Move { wid, origin: DesktopPoint::new(-1, 2) }, (3, 5, -1, 2, 0, 0, 0, 9), text(b"")),
        (C::Order { wid, place: OrderPlace::Below, relative_to: WindowId(6) }, (4, 5, 0, 0, 6, 0, -1, 9), text(b"")),
        (C::Title { wid, title: title.into() }, (5, 5, 0, 0, 0, 0, 0, 9), text(title.as_bytes())),
        (C::Flush { wid, size: PixelSize::new(3, 4), stride: Stride(12), generation: 27, frame: 7 }, (6, 5, 27, 0, 3, 4, 12, 7), text(b"")),
        (C::Release { wid }, (7, 5, 0, 0, 0, 0, 0, 9), text(b"")),
        (C::Level { wid, level: WindowLevel::Dock }, (8, 5, 0, 0, 0, 0, 20, 9), text(b"")),
        (C::ActivatePid { target: Pid(42), options: FrontOptions::empty() }, (9, 0, 0, 0, 0, 0, 42, 9), text(b"")),
        (C::ActivatePid { target: Pid(42), options: FrontOptions::ALL_WINDOWS }, (9, 0, 0x100, 0, 0, 0, 42, 9), text(b"")),
        (C::DeferredOrdering { wid }, (26, 5, 0, 0, 0, 0, 0, 9), text(b"")),
        (C::Transaction { len: 48 }, (27, 0, 0, 0, 48, 0, 0, 9), text(b"")),
        (C::AddToOrderingGroup { parent: WindowId(6), child: wid, ordering: GroupOrdering::Above }, (28, 5, 0, 0, 6, 0, 1, 9), text(b"")),
        (C::AddToOrderingGroup { parent: WindowId(6), child: wid, ordering: GroupOrdering::Below }, (28, 5, 0, 0, 6, 0, -1, 9), text(b"")),
        (C::RemoveFromOrderingGroup { wid }, (29, 5, 0, 0, 0, 0, 0, 9), text(b"")),
        (C::CopyOrderingGroup { wid }, (30, 5, 0, 0, 0, 0, 0, 9), text(b"")),
        (C::StatusItem { wid, registered: true }, (11, 5, 0, 0, 0, 0, 1, 9), text(b"")),
        (C::WindowBounds { wid }, (13, 5, 0, 0, 0, 0, 0, 9), text(b"")),
        (C::WindowAt { point: DesktopPoint::new(-1, 2) }, (14, 0, -1, 2, 0, 0, 0, 9), text(b"")),
        (C::WindowMetadata { wid }, (15, 5, 0, 0, 0, 0, 0, 9), text(b"")),
        (C::WindowFade { wid, property: FadeProperty::OnOrderOut(true) }, (24, 5, 0, 0, 0, 0, 1, 9), text(b"")),
        (C::WindowFade { wid, property: FadeProperty::Duration(Duration::from_millis(236)) }, (24, 5, 0, 0, 236, 0, 2, 9), text(b"")),
        (C::WindowOpacity { wid, opaque: true }, (16, 5, 0, 0, 0, 0, 1, 9), text(b"")),
        (C::WindowResolution { wid, resolution: PixelScale::new(1.5) }, (17, 5, 0, 0, 0, 0, 0, 9), text(&1.5f64.to_le_bytes())),
        (C::WindowTags { wid, mask: WindowTags(tags), clear: true }, (18, 5, 0, 0, 0, 0, 1, 9), text(&tags)),
        (C::Spaces { len: 80 }, (19, 0, 0, 0, 80, 0, 0, 9), text(b"")),
        (C::PointerState, (20, 0, 0, 0, 0, 0, 0, 9), text(b"")),
        (C::DockBounds, (21, 0, 0, 0, 0, 0, 0, 9), text(b"")),
        (C::BackgroundEvents { cid: ConnectionId(5), mask: EventMask::from_bits_retain(0x302), keep_shape: false, len: 32 }, (22, 0, 5, 0, 32, 0, 0x302, 9), text(b"")),
        (C::BackgroundEvents { cid: ConnectionId(5), mask: EventMask::from_bits_retain(0x302), keep_shape: true, len: 0 }, (22, 0, 5, 1, 0, 0, 0x302, 9), text(b"")),
        (C::BackgroundMask { cid: ConnectionId(5) }, (23, 0, 5, 0, 0, 0, 0, 9), text(b"")),
        (C::MenuBars(MenuBarRecord::default()), (25, 0, 0, 0, 0, 0, 0, 9), text(b"")),
        (C::MenuBars(open_menu_bar()), (25, 120, 121, 758, 2, 0, 1 | 2 | 4 | 8 | 64, 9), open_menu_bar_text()),
        (C::MenuBars(MenuBarRecord { rtl: true, increased_contrast: true, ..MenuBarRecord::default() }), (25, 0, 0, 0, 0, 0, 16 | 32, 9), text(b"")),
        (C::Screenshot { name: "a.png".into(), flags: ScreenshotFlags::all() }, (105, 0, 0, 0, 0, 0, 3, 9), text(b"a.png")),
        (C::WindowList { name: "w.json".into() }, (113, 0, 0, 0, 0, 0, 0, 9), text(b"w.json")),
    ];
    for (message, expected, expected_text) in cases {
        let frame = message.encode(HEADER);
        assert_eq!(
            (frame.magic.get(), frame.pid.get()),
            (MAGIC, 258),
            "{message:?}"
        );
        assert_eq!(wire(frame), expected, "{message:?}");
        assert_eq!(frame.text, expected_text, "{message:?}");
        assert_eq!(ClientMessage::decode(&frame), Ok(message));
    }
}

#[test]
fn fade_durations_are_whole_milliseconds_up_to_a_minute() {
    for (seconds, millis) in [
        (0.236, 236),
        (0.2364, 236),
        (0.2366, 237),
        (-1.0, 0),
        (f64::NAN, 0),
        (f64::NEG_INFINITY, 0),
        (60.001, 60_000),
        (f64::INFINITY, 60_000),
    ] {
        assert_eq!(
            FadeProperty::from_property("FadeDuration", None, Some(seconds)),
            Some(FadeProperty::Duration(Duration::from_millis(millis))),
            "{seconds}"
        );
    }
    // A duration from the wire is any word, and goes back unchanged.
    let longest = ClientMessage::WindowFade {
        wid: WindowId(1),
        property: FadeProperty::Duration(Duration::from_millis(u32::MAX.into())),
    };
    let frame = longest.encode(HEADER);
    assert_eq!(frame.w.get(), u32::MAX);
    assert_eq!(ClientMessage::decode(&frame), Ok(longest));
}

#[test]
fn server_messages_keep_their_frames() {
    use ServerMessage as S;
    let snapshot = InputSnapshot {
        timestamp: HostTime::from_nanos(1),
        buttons: MouseButtons::RIGHT,
        event_number: 3,
        click_count: 4,
    };
    let input = |action| {
        S::Input(InputEvent {
            wid: WindowId(5),
            owner: ConnectionId(0x10001),
            position: DesktopPoint::new(-1, 2),
            window_position: WindowPoint::new(-3, -70_000),
            modifiers: Modifiers::LEFT_CONTROL,
            action,
            snapshot,
        })
    };
    // The snapshot, then the window's owner in the last four bytes.
    let input_text = text(&[
        1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0, 1, 0, 1, 0,
    ]);
    let geometry = Geometry {
        wid: WindowId(5),
        rect: RECT,
    };
    let button = InputAction::Button {
        button: MouseButton::Left,
        down: true,
    };
    let key = InputAction::Key {
        code: XkbKeycode(38),
        down: false,
    };
    #[rustfmt::skip]
    let cases: Vec<(S, Wire, [u8; 24])> = vec![
        (S::Reply(Reply::new(Seq(9), &geometry)), (107, 5, -1, 2, 3, 4, 0, 9), text(b"")),
        (S::Reply(Reply::failed(Seq(9))), (107, 0, 0, 0, 0, 0, 1000, 9), text(b"")),
        (S::FrameReply(Reply::new(Seq(9), &geometry)), (108, 5, -1, 2, 3, 4, 0, 9), text(b"")),
        (S::OrderingGroup { seq: Seq(9), len: 12 }, (114, 0, 0, 0, 12, 0, 0, 9), text(b"")),
        (S::SpacesReply { seq: Seq(9), status: Err(spaces::Error::UnknownDisplay), len: 80 }, (109, 0, 0, 0, 80, 0, 2, 9), text(b"")),
        (S::StatusFrame(geometry), (106, 5, -1, 2, 3, 4, 0, 0), text(b"")),
        (input(InputAction::Motion), (100, 5, -1, 2, 0xEE90_0000, 0xFFFE_0008, -3, 0), input_text),
        (input(InputAction::Entered), (110, 5, -1, 2, 0xEE90_0000, 0xFFFE_0008, -3, 0), input_text),
        (input(InputAction::Exited), (111, 5, -1, 2, 0xEE90_0000, 0xFFFE_0008, -3, 0), input_text),
        (input(button), (101, 5, -1, 2, 0xEE90_0110, 0xFFFE_8008, -3, 0), input_text),
        (input(key), (102, 5, -1, 2, 0xEE90_0026, 0xFFFE_0008, -3, 0), input_text),
        (S::InputState { buttons: MouseButtons::LEFT | MouseButtons::CENTER, modifiers: Modifiers::LEFT_SHIFT | Modifiers::CAPS_LOCK }, (112, 0, 0, 0, 3, 5, 0, 0), text(b"")),
        (S::AppActivate { active: true }, (103, 0, 0, 0, 0, 0, 1, 0), text(b"")),
        (S::KeyboardLayout { name: "de".into() }, (104, 0, 0, 0, 0, 0, 0, 0), text(b"de")),
        (S::Screenshot { seq: Seq(9), result: Ok(()), width: 1280, height: 800 }, (105, 0, 0, 0, 1280, 800, 0, 9), text(b"")),
        (S::WindowList { seq: Seq(9), result: Ok(()), count: 7 }, (113, 0, 0, 0, 7, 0, 0, 9), text(b"")),
        (S::FrameAccepted { wid: WindowId(5), generation: 2, frame: 7 }, (120, 5, 0, 0, 2, 7, 0, 0), text(b"")),
        (S::WindowGone { wid: WindowId(5) }, (121, 5, 0, 0, 0, 0, 0, 0), text(b"")),
    ];
    for (message, expected, expected_text) in cases {
        let frame = message.encode(Pid(258).into());
        assert_eq!(
            (frame.magic.get(), frame.pid.get()),
            (MAGIC, 258),
            "{message:?}"
        );
        assert_eq!(wire(frame), expected, "{message:?}");
        assert_eq!(frame.text, expected_text, "{message:?}");
        let decoded = ServerMessage::decode(&frame).expect("decodes");
        assert_eq!(bytes(decoded.encode(Pid(258).into())), bytes(frame));
    }
}

#[test]
fn bits_without_a_name_survive_the_wire() {
    let mask = EventMask::from_bits_retain(0xee5c_ffde);
    let message = ClientMessage::BackgroundEvents {
        cid: ConnectionId(5),
        mask,
        keep_shape: true,
        len: 0,
    };
    let frame = message.encode(Pid(258).into());
    assert_eq!(frame.arg0.get().cast_unsigned(), 0xee5c_ffde);
    assert_eq!(ClientMessage::decode(&frame), Ok(message));
    let reply = BackgroundMask { mask };
    assert_eq!(Reply::new(Seq(1), &reply).body(), Some(reply));

    let buttons = MouseButtons::from_bits_retain(0x8000_0101);
    let message = ServerMessage::InputState {
        buttons,
        modifiers: Modifiers::empty(),
    };
    let decoded = ServerMessage::decode(&message.encode(Pid(258).into()));
    assert!(matches!(
        decoded,
        Ok(ServerMessage::InputState { buttons: read, .. }) if read == buttons
    ));
    let state = PointerState {
        position: DesktopPoint::default(),
        input: InputSnapshot {
            buttons,
            ..InputSnapshot::default()
        },
        modifiers: Modifiers::empty(),
    };
    assert_eq!(Reply::new(Seq(1), &state).body(), Some(state));
}

#[test]
fn reply_bodies_round_trip() {
    fn check<R: ReplyBody + PartialEq + std::fmt::Debug>(body: R) {
        assert_eq!(Reply::new(Seq(1), &body).body(), Some(body));
        assert_eq!(Reply::failed(Seq(1)).body::<R>(), None);
    }
    check(Connected {
        connection: ConnectionId(0x10001),
        display: DisplayConfig {
            size: DesktopSize::new(1440, 900),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(2),
        },
    });
    // Zero scale bytes from an older peer decode safely as 1.
    let legacy_connected = Reply::new(
        Seq(1),
        &Connected {
            connection: ConnectionId(0x10001),
            display: DisplayConfig {
                size: DesktopSize::new(1440, 900),
                refresh: RefreshRate(60),
                scale: DisplayScale::new(1),
            },
        },
    );
    let mut legacy_frame = Frame::from(<[u8; FRAME_LEN]>::from(
        ServerMessage::Reply(legacy_connected).encode(Pid(1).into()),
    ));
    legacy_frame.text[12..16].fill(0);
    let Ok(ServerMessage::Reply(reply)) = ServerMessage::decode(&legacy_frame) else {
        panic!("expected reply");
    };
    let decoded: Connected = reply.body().expect("connected");
    assert_eq!(decoded.display.scale, DisplayScale::new(1));
    check(Geometry {
        wid: WindowId(5),
        rect: RECT,
    });
    check(Hit {
        wid: WindowId(5),
        owner: ConnectionId(6),
        origin: DesktopPoint::new(-1, 2),
    });
    check(Metadata {
        wid: WindowId(5),
        level: WindowLevel::Status,
        backing_type: BackingType::Buffered,
        ordered: true,
        opaque: false,
        owner: ConnectionId(6),
        tags: WindowTags([7; 16]),
        resolution: PixelScale::new(1.5),
    });
    check(PointerState {
        position: DesktopPoint::new(1, 2),
        input: InputSnapshot {
            buttons: MouseButtons::LEFT,
            ..InputSnapshot::default()
        },
        modifiers: Modifiers::LEFT_SHIFT | Modifiers::CAPS_LOCK,
    });
    check(BackgroundMask {
        mask: EventMask::from_bits_retain(0x302),
    });
    check(DockBounds {
        rect: RECT,
        orientation: DockOrientation::Bottom,
        reason: DockReason::NONE,
    });
    check(DockBounds {
        rect: RECT,
        orientation: DockOrientation::Other(-1),
        reason: DockReason::NONE,
    });
}

#[test]
fn reply_bodies_keep_their_frames() {
    fn check(body: &impl ReplyBody, expected: Wire, expected_text: &[u8]) {
        let frame = ServerMessage::Reply(Reply::new(Seq(9), body)).encode(Pid(258).into());
        assert_eq!(wire(frame), expected);
        assert_eq!(frame.text, text(expected_text));
    }
    check(
        &Connected {
            connection: ConnectionId(0x10001),
            display: DisplayConfig {
                size: DesktopSize::new(1440, 900),
                refresh: RefreshRate(60),
                scale: DisplayScale::new(2),
            },
        },
        (107, 0, 0, 0, 0x10001, 0, 0, 9),
        &[0xa0, 5, 0, 0, 0x84, 3, 0, 0, 60, 0, 0, 0, 2],
    );
    let tags: [u8; 16] = std::array::from_fn(|at| at as u8 + 1);
    check(
        &Metadata {
            wid: WindowId(5),
            level: WindowLevel::Dock,
            backing_type: BackingType::Buffered,
            ordered: true,
            opaque: false,
            owner: ConnectionId(6),
            tags: WindowTags(tags),
            resolution: PixelScale::new(1.5),
        },
        (107, 5, 20, 2, 1, 6, 0, 9),
        &[&tags[..], &1.5f64.to_le_bytes()].concat(),
    );
    check(
        &PointerState {
            position: DesktopPoint::new(-1, 2),
            input: InputSnapshot {
                timestamp: HostTime::from_nanos(1),
                buttons: MouseButtons::RIGHT,
                event_number: 3,
                click_count: 4,
            },
            modifiers: Modifiers::LEFT_CONTROL,
        },
        (107, 0, -1, 2, 8, 0, 0, 9),
        &[1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4],
    );
    check(
        &DockBounds {
            rect: RECT,
            orientation: DockOrientation::Bottom,
            reason: DockReason(5),
        },
        (107, 0, -1, 2, 3, 4, 0, 9),
        &[2, 0, 0, 0, 5],
    );
}

#[test]
fn unknown_frames_are_not_messages() {
    let mut unknown = Frame::new(HEADER);
    unknown.op.set(99);
    assert_eq!(
        ClientMessage::decode(&unknown),
        Err(DecodeError::Opcode(99))
    );
    assert!(ServerMessage::decode(&unknown).is_err());
    let connect = ClientMessage::Connect.encode(HEADER);
    assert_eq!(
        ServerMessage::decode(&connect).unwrap_err(),
        DecodeError::Direction(Opcode::Connect)
    );
    // A presenter's `WindowGone` is the server's word: a client cannot send it.
    let gone = ServerMessage::WindowGone { wid: WindowId(5) }.encode(HEADER);
    assert_eq!(
        ClientMessage::decode(&gone),
        Err(DecodeError::Direction(Opcode::WindowGone))
    );
    let mut bad_magic = connect;
    bad_magic.magic.set(0);
    assert_eq!(
        ClientMessage::decode(&bad_magic),
        Err(DecodeError::Magic(0))
    );
}

#[test]
fn the_decoder_waits_for_whole_frames_and_payloads() {
    let mut stream = bytes(ClientMessage::Spaces { len: 5 }.encode(HEADER)).to_vec();
    stream.extend(b"hello");
    stream.extend(bytes(ClientMessage::Connect.encode(HEADER)));
    let mut decoder = FrameDecoder::default();
    let mut received = Vec::new();
    for chunk in stream.chunks(3) {
        decoder.push(chunk);
        while let Some(packet) = decoder.next_packet::<ClientMessage>().unwrap() {
            received.push((packet.message, packet.payload));
        }
    }
    assert_eq!(
        received,
        [
            (Ok(ClientMessage::Spaces { len: 5 }), b"hello".to_vec()),
            (Ok(ClientMessage::Connect), Vec::new()),
        ]
    );
}

#[test]
fn the_decoder_rejects_impossible_payloads() {
    let len = spaces::MAX_PAYLOAD_LEN + 1;
    let message = ClientMessage::Spaces { len: len as u32 };
    let mut decoder = FrameDecoder::default();
    decoder.push(&bytes(message.encode(HEADER)));
    assert_eq!(
        decoder.next_packet::<ClientMessage>().unwrap_err(),
        PayloadTooLarge(len)
    );
}

#[test]
fn an_order_with_a_refused_mode_is_not_a_message() {
    let order = ClientMessage::Order {
        wid: WindowId(5),
        place: OrderPlace::Above,
        relative_to: WindowId::NONE,
    };
    let mut frame = order.encode(HEADER);
    for mode in [3, -2, 100] {
        frame.arg0.set(mode);
        assert!(matches!(
            ClientMessage::decode(&frame),
            Err(DecodeError::Value { .. })
        ));
    }
    frame.arg0.set(2);
    assert!(matches!(
        ClientMessage::decode(&frame),
        Ok(ClientMessage::Order {
            place: OrderPlace::Front,
            ..
        })
    ));
}

#[test]
fn transaction_and_ordering_group_payloads_are_counted() {
    use sugarplum_protocol::Message;
    assert_eq!(ClientMessage::Transaction { len: 48 }.payload_len(), 48);
    assert_eq!(
        ServerMessage::OrderingGroup {
            seq: Seq(1),
            len: 8
        }
        .payload_len(),
        8
    );
    assert_eq!(
        ClientMessage::CopyOrderingGroup { wid: WindowId(1) }.payload_len(),
        0
    );
}

#[test]
fn mach_messages_have_fixed_frames_and_their_own_payload_limit() {
    use sugarplum_models::{MessageId, PortKind};
    use sugarplum_protocol::mach;
    let request = ClientMessage::MachRequest {
        port: PortKind::Session,
        msgh_id: MessageId(29800),
        len: 96,
    };
    let frame = request.encode(HEADER);
    assert_eq!(wire(frame), (31, 0, 29800, 0, 96, 0, 1, 9));
    assert_eq!(ClientMessage::decode(&frame), Ok(request));
    let mut bad = frame;
    bad.arg0.set(3);
    assert!(matches!(
        ClientMessage::decode(&bad),
        Err(DecodeError::Value { .. })
    ));
    assert_eq!(
        ServerMessage::decode(&frame).unwrap_err(),
        DecodeError::Direction(Opcode::MachRequest)
    );

    // The token and the header's sequence number differ, so a frame that carried the wrong one is noticed: the token
    // is what the frame's sequence field holds.
    let reply = ServerMessage::MachReply {
        token: Seq(31),
        len: 40,
    };
    let other = Header {
        pid: HEADER.pid,
        seq: Seq(77),
    };
    let frame = reply.encode(other);
    assert_eq!(wire(frame), (115, 0, 0, 0, 40, 0, 0, 31));
    assert!(matches!(
        ServerMessage::decode(&frame),
        Ok(ServerMessage::MachReply {
            token: Seq(31),
            len: 40
        })
    ));

    // 16 MiB is allowed for these two and not a byte more; every other message keeps 1 MiB.
    for (len, ok) in [
        (mach::MAX_PAYLOAD_LEN, true),
        (mach::MAX_PAYLOAD_LEN + 1, false),
    ] {
        let message = ClientMessage::MachRequest {
            port: PortKind::Service,
            msgh_id: MessageId(1),
            len: len as u32,
        };
        let mut decoder = FrameDecoder::default();
        decoder.push(&bytes(message.encode(HEADER)));
        let result = decoder.next_packet::<ClientMessage>();
        assert_eq!(result.is_ok(), ok);
    }
    let len = mach::MAX_PAYLOAD_LEN;
    let mut decoder = FrameDecoder::default();
    decoder.push(&bytes(
        ServerMessage::MachReply {
            token: Seq(1),
            len: len as u32 + 1,
        }
        .encode(HEADER),
    ));
    assert_eq!(
        decoder.next_packet::<ServerMessage>().unwrap_err(),
        PayloadTooLarge(len + 1)
    );
}

#[test]
fn a_front_app_report_and_its_answers_have_fixed_frames() {
    use sugarplum_models::{ProcessSerialNumber, ReturnCode};
    use sugarplum_protocol::mach::FrontAppOutcome;
    // The token is what the sequence field holds, whatever the header says.
    let report = ServerMessage::MachFrontApp {
        psn: ProcessSerialNumber {
            high: 1,
            low: 0x2002,
        },
        token: Seq(31),
    };
    let frame = report.encode(HEADER);
    assert_eq!(wire(frame), (123, 0, 0, 0, 1, 0x2002, 0, 31));
    assert!(matches!(
        ServerMessage::decode(&frame),
        Ok(ServerMessage::MachFrontApp {
            psn: ProcessSerialNumber {
                high: 1,
                low: 0x2002
            },
            token: Seq(31)
        })
    ));
    assert_eq!(report.payload_len(), 0);
    assert_eq!(
        ClientMessage::decode(&frame).unwrap_err(),
        DecodeError::Direction(Opcode::MachFrontApp)
    );
    for (outcome, x, arg0) in [
        (FrontAppOutcome::Told(ReturnCode::SUCCESS), 0, 0),
        (FrontAppOutcome::Told(ReturnCode(-600)), -600, 0),
        (FrontAppOutcome::Superseded, 0, 1),
        (FrontAppOutcome::Unavailable, 0, 2),
    ] {
        let answer = ClientMessage::MachFrontAppReported { outcome };
        let frame = answer.encode(HEADER);
        assert_eq!(wire(frame), (34, 0, x, 0, 0, 0, arg0, 9));
        assert_eq!(ClientMessage::decode(&frame), Ok(answer));
        assert_eq!(
            ServerMessage::decode(&frame).unwrap_err(),
            DecodeError::Direction(Opcode::MachFrontAppReported)
        );
        let mut bad = frame;
        bad.arg0.set(3);
        assert!(matches!(
            ClientMessage::decode(&bad),
            Err(DecodeError::Value { .. })
        ));
    }
}

#[test]
fn mach_memory_messages_have_fixed_frames() {
    use sugarplum_models::PortHandle;
    let handle = PortHandle::memory(2).unwrap();
    let cases = [
        (
            ServerMessage::MachMemoryCreate {
                handle,
                size: 4096,
                access: sugarplum_models::MemoryAccess::ReadWrite,
            },
            (116, handle.0, 0, 0, 4096, 0, 0, 9),
        ),
        (
            ServerMessage::MachMemoryCreate {
                handle,
                size: 4096,
                access: sugarplum_models::MemoryAccess::ReadOnly,
            },
            (116, handle.0, 0, 0, 4096, 0, 1, 9),
        ),
        (
            ServerMessage::MachMemoryWrite {
                handle,
                offset: 8,
                len: 3,
            },
            (117, handle.0, 8, 0, 3, 0, 0, 9),
        ),
        (
            ServerMessage::MachMemoryRead {
                handle,
                offset: 8,
                len: 3,
                token: Seq(5),
            },
            (118, handle.0, 8, 0, 3, 0, 0, 5),
        ),
        (
            ServerMessage::MachMemoryDestroy { handle },
            (119, handle.0, 0, 0, 0, 0, 0, 9),
        ),
        (
            ServerMessage::MachWake {
                port: PortHandle(7),
            },
            (122, 7, 0, 0, 0, 0, 0, 9),
        ),
        (
            ServerMessage::MachSignal {
                port: PortHandle(8),
            },
            (124, 8, 0, 0, 0, 0, 0, 9),
        ),
    ];
    for (message, golden) in cases {
        let frame = message.encode(HEADER);
        assert_eq!(wire(frame), golden);
        let decoded = ServerMessage::decode(&frame).unwrap();
        assert_eq!(format!("{decoded:?}"), format!("{message:?}"));
        assert_eq!(
            ClientMessage::decode(&frame).unwrap_err(),
            DecodeError::Direction(Opcode::try_from(golden.0).unwrap())
        );
    }
    // An access that is neither read-write nor read-only is not a message.
    let mut bad = ServerMessage::MachMemoryCreate {
        handle,
        size: 8,
        access: sugarplum_models::MemoryAccess::ReadOnly,
    }
    .encode(HEADER);
    bad.arg0.set(2);
    assert!(matches!(
        ServerMessage::decode(&bad),
        Err(DecodeError::Value { .. })
    ));
    let data = ClientMessage::MachMemoryData { ok: false, len: 0 };
    let frame = data.encode(Header {
        pid: Pid(1),
        seq: Seq(5),
    });
    assert_eq!(wire(frame), (32, 0, 0, 0, 0, 0, 1, 5));
    assert_eq!(ClientMessage::decode(&frame), Ok(data));
    let present = ClientMessage::Present;
    let frame = present.encode(Header {
        pid: Pid(77),
        seq: Seq(0),
    });
    assert_eq!(wire(frame), (33, 0, 0, 0, 0, 0, 0, 0));
    assert_eq!(frame.pid.get(), 77);
    assert_eq!(ClientMessage::decode(&frame), Ok(present));
    let ok = ClientMessage::MachMemoryData { ok: true, len: 7 };
    assert_eq!(ok.payload_len(), 7);
    assert_eq!(
        ServerMessage::MachMemoryWrite {
            handle,
            offset: 0,
            len: 4
        }
        .payload_len(),
        4
    );
}
