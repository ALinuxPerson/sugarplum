//! The frames and messages on the wire.

use sugarplum_models::{
    ConnectionId, DesktopSize, DisplayConfig, DisplayScale, MessageId, Pid, PixelSize, PortKind,
    RefreshRate, ScreenshotFlags, Seq, Stride, WindowId,
};
use sugarplum_protocol::{
    ClientMessage, Connected, Decode, DecodeError, Encode, FRAME_LEN, Frame, FrameDecoder, Header,
    MAGIC, Message, Opcode, PayloadTooLarge, Reply, ServerMessage, mach,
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

#[test]
fn legacy_frame() {
    let golden = *b"AUQA\x06\0\0\0\x64\0\0\0\x02\x01\0\0\xfe\xff\xff\xff\x01\0\0\0\x10\0\0\0\x20\0\0\0\xff\xff\xff\xff\x03\0\0\0abcdefghijklmnopqrstuvwx";
    let frame = Frame::from(golden);
    assert_eq!(frame.magic.get(), MAGIC);
    assert_eq!(
        ClientMessage::decode(&frame),
        Ok(ClientMessage::Flush {
            wid: WindowId(100),
            size: PixelSize::new(16, 32),
            stride: Stride(0),
            generation: u32::MAX - 1,
            frame: 3,
        })
    );
    assert_eq!(
        wire(frame),
        (6, 100, -2, 1, 16, 32, -1, 3),
        "fields keep their offsets"
    );
    assert_eq!(frame.pid.get(), 258);
    assert_eq!(frame.text_str(), "abcdefghijklmnopqrstuvwx");
    assert_eq!(bytes(frame), golden);
}

#[test]
fn client_messages_keep_their_frames() {
    use ClientMessage as C;
    let wid = WindowId(5);
    #[rustfmt::skip]
    let cases: Vec<(C, Wire, [u8; 24])> = vec![
        (C::Flush { wid, size: PixelSize::new(3, 4), stride: Stride(12), generation: 27, frame: 7 }, (6, 5, 27, 0, 3, 4, 12, 7), text(b"")),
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
fn server_messages_keep_their_frames() {
    use ServerMessage as S;
    #[rustfmt::skip]
    let cases: Vec<(S, Wire, [u8; 24])> = vec![
        (S::Reply(Reply::failed(Seq(9))), (107, 0, 0, 0, 0, 0, 1000, 9), text(b"")),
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
fn a_reply_has_its_body_unless_the_request_failed() {
    let connected = |scale| Connected {
        connection: ConnectionId(0x10001),
        display: DisplayConfig {
            size: DesktopSize::new(1440, 900),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(scale),
        },
    };
    let reply = Reply::new(Seq(9), &connected(2));
    assert_eq!(reply.body(), Some(connected(2)));
    assert_eq!(Reply::failed(Seq(9)).body::<Connected>(), None);
    let mut frame = ServerMessage::Reply(reply).encode(Pid(258).into());
    assert_eq!(wire(frame), (107, 0, 0, 0, 0x10001, 0, 0, 9));
    assert_eq!(
        frame.text,
        text(&[0xa0, 5, 0, 0, 0x84, 3, 0, 0, 60, 0, 0, 0, 2])
    );
    // A scale of zero is read as 1.
    frame.text[12..16].fill(0);
    let Ok(ServerMessage::Reply(reply)) = ServerMessage::decode(&frame) else {
        panic!("expected reply");
    };
    assert_eq!(reply.body(), Some(connected(1)));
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
    let present = ClientMessage::Present.encode(HEADER);
    assert_eq!(
        ServerMessage::decode(&present).unwrap_err(),
        DecodeError::Direction(Opcode::Present)
    );
    // A presenter's `WindowGone` is the server's word: a client cannot send it.
    let gone = ServerMessage::WindowGone { wid: WindowId(5) }.encode(HEADER);
    assert_eq!(
        ClientMessage::decode(&gone),
        Err(DecodeError::Direction(Opcode::WindowGone))
    );
    let mut bad_magic = present;
    bad_magic.magic.set(0);
    assert_eq!(
        ClientMessage::decode(&bad_magic),
        Err(DecodeError::Magic(0))
    );
}

#[test]
fn the_decoder_waits_for_whole_frames_and_payloads() {
    let request = ClientMessage::MachRequest {
        port: PortKind::Session,
        msgh_id: MessageId(29800),
        len: 5,
    };
    let mut stream = bytes(request.encode(HEADER)).to_vec();
    stream.extend(b"hello");
    stream.extend(bytes(ClientMessage::Present.encode(HEADER)));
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
            (Ok(request), b"hello".to_vec()),
            (Ok(ClientMessage::Present), Vec::new()),
        ]
    );
}

#[test]
fn mach_messages_have_fixed_frames_and_a_payload_limit() {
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

    // 16 MiB is allowed and not a byte more.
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
