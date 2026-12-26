//! Messages as bytes: round trips, how a stream is cut into messages, and the input that ends a connection.

use std::fmt::Debug;

use serde::Serialize;
use serde::de::DeserializeOwned;
use sugarplum_ipc::mach::{FrontAppOutcome, MAX_PAYLOAD_LEN};
use sugarplum_ipc::{
    ClientMessage, DecodeError, MAX_MESSAGE_LEN, MessageDecoder, ServerMessage, encode,
};
use sugarplum_models::{
    BufferGeneration, DesktopSize, DisplayConfig, DisplayScale, FrameNumber, MemoryAccess,
    MessageId, Pid, PixelSize, PortHandle, PortKind, ProcessSerialNumber, RefreshRate, ReturnCode,
    ScreenshotError, ScreenshotFlags, Seq, Stride, WindowId,
};

const LARGEST: u32 = u32::MAX;

fn encoded(message: &impl Serialize) -> Vec<u8> {
    let mut bytes = Vec::new();
    encode(message, &mut bytes);
    bytes
}

fn decode<M: DeserializeOwned>(bytes: &[u8]) -> Result<Option<M>, DecodeError> {
    let mut decoder = MessageDecoder::default();
    decoder.push(bytes);
    decoder.next_message()
}

/// `body` with its length before it.
fn framed(body: &[u8]) -> Vec<u8> {
    [&(body.len() as u32).to_le_bytes(), body].concat()
}

/// Encode the messages one after the other, as a connection carries them, and read them back.
fn round_trip<M: Serialize + DeserializeOwned + PartialEq + Debug>(messages: &[M]) {
    let mut stream = Vec::new();
    for message in messages {
        encode(message, &mut stream);
    }
    let mut decoder = MessageDecoder::default();
    decoder.push(&stream);
    for message in messages {
        assert_eq!(decoder.next_message::<M>().unwrap().as_ref(), Some(message));
    }
    assert_eq!(decoder.next_message::<M>(), Ok(None));
}

const fn request(token: Option<Seq>, payload: Vec<u8>) -> ClientMessage {
    ClientMessage::MachRequest {
        pid: Pid(LARGEST),
        token,
        port: PortKind::Connection,
        msgh_id: MessageId(i32::MIN),
        payload,
    }
}

#[test]
fn client_messages_round_trip() {
    let bytes: Vec<u8> = (0..=255).collect();
    round_trip(&[
        ClientMessage::Present { pid: Pid(258) },
        ClientMessage::Flush {
            wid: WindowId(100),
            size: PixelSize::new(16, 32),
            stride: Stride(0),
            generation: BufferGeneration(LARGEST),
            frame: FrameNumber(3),
        },
        request(None, Vec::new()),
        request(Some(Seq(LARGEST)), bytes.clone()),
        ClientMessage::MachMemoryData {
            token: Seq(1),
            bytes: None,
        },
        ClientMessage::MachMemoryData {
            token: Seq(1),
            bytes: Some(bytes),
        },
        ClientMessage::MachFrontAppReported {
            token: Seq(2),
            outcome: FrontAppOutcome::Told(ReturnCode(-10810)),
        },
        ClientMessage::MachFrontAppReported {
            token: Seq(2),
            outcome: FrontAppOutcome::Superseded,
        },
        ClientMessage::MachFrontAppReported {
            token: Seq(2),
            outcome: FrontAppOutcome::Unavailable,
        },
        ClientMessage::Screenshot {
            name: "a-window-with-a-long-name.png".into(),
            flags: ScreenshotFlags::CURSOR | ScreenshotFlags::from_bits_retain(1 << 31),
        },
        ClientMessage::WindowList {
            name: "ünï.json".into(),
        },
    ]);
}

#[test]
fn server_messages_round_trip() {
    let handle = PortHandle(0x8000_0001);
    round_trip(&[
        ServerMessage::PresenterAttached {
            display: DisplayConfig {
                size: DesktopSize::new(1440, 900),
                refresh: RefreshRate(60),
                scale: DisplayScale::new(2),
            },
        },
        ServerMessage::PresenterRefused,
        ServerMessage::MachReply {
            token: Seq(9),
            payload: vec![0xff; 300],
        },
        ServerMessage::MachMemoryCreate {
            handle,
            size: 4096,
            access: MemoryAccess::ReadOnly,
        },
        ServerMessage::MachMemoryCreate {
            handle,
            size: 4096,
            access: MemoryAccess::ReadWrite,
        },
        ServerMessage::MachMemoryWrite {
            handle,
            offset: LARGEST,
            bytes: vec![1, 2, 3],
        },
        ServerMessage::MachMemoryRead {
            handle,
            offset: 4,
            len: 8,
            token: Seq(3),
        },
        ServerMessage::MachMemoryDestroy { handle },
        ServerMessage::MachWake { port: handle },
        ServerMessage::MachSignal { port: handle },
        ServerMessage::MachFrontApp {
            psn: ProcessSerialNumber {
                high: 1,
                low: 0x2002,
            },
            token: Seq(4),
        },
        ServerMessage::FrameAccepted {
            wid: WindowId(100),
            generation: BufferGeneration(2),
            frame: FrameNumber(LARGEST),
        },
        ServerMessage::WindowGone { wid: WindowId(100) },
        ServerMessage::Screenshot(Ok(PixelSize::new(2560, 1600))),
        ServerMessage::Screenshot(Err(ScreenshotError::Inactive)),
        ServerMessage::WindowList(Ok(12)),
        ServerMessage::WindowList(Err(ScreenshotError::Name)),
    ]);
}

#[test]
fn a_message_is_its_length_and_its_bytes_after_what_was_there() {
    let mut out = vec![7];
    encode(&ClientMessage::Present { pid: Pid(300) }, &mut out);
    assert_eq!(out, [7, 3, 0, 0, 0, 0, 0xac, 2]);
}

#[test]
fn a_frame_and_its_acknowledgement_have_these_bytes() {
    let frame = ClientMessage::Flush {
        wid: WindowId(300),
        size: PixelSize::new(16, 32),
        stride: Stride(64),
        generation: BufferGeneration(LARGEST),
        frame: FrameNumber(3),
    };
    let body = [1, 0xac, 2, 16, 32, 64, 0xff, 0xff, 0xff, 0xff, 0x0f, 3];
    assert_eq!(encoded(&frame), framed(&body));

    let accepted = ServerMessage::FrameAccepted {
        wid: WindowId(300),
        generation: BufferGeneration(2),
        frame: FrameNumber(LARGEST),
    };
    let body = [10, 0xac, 2, 2, 0xff, 0xff, 0xff, 0xff, 0x0f];
    assert_eq!(encoded(&accepted), framed(&body));
}

#[test]
fn messages_may_be_split_anywhere() {
    let messages = [
        request(Some(Seq(5)), b"hello".to_vec()),
        ClientMessage::Present { pid: Pid(300) },
        request(None, vec![9; 1000]),
    ];
    let stream = messages.each_ref().map(encoded).concat();
    for size in [1, 3, 7, stream.len()] {
        let mut decoder = MessageDecoder::default();
        let mut received = Vec::new();
        for chunk in stream.chunks(size) {
            decoder.push(chunk);
            while let Some(message) = decoder.next_message::<ClientMessage>().unwrap() {
                received.push(message);
            }
        }
        assert_eq!(received, messages, "{size} bytes at a time");
    }
}

#[test]
fn the_longest_payload_fits_and_a_length_over_the_limit_is_refused_before_its_bytes_come() {
    let longest = request(Some(Seq(LARGEST)), vec![1; MAX_PAYLOAD_LEN]);
    assert_eq!(decode(&encoded(&longest)), Ok(Some(longest)));

    let length = |length: usize| decode::<ClientMessage>(&(length as u32).to_le_bytes());
    assert_eq!(length(MAX_MESSAGE_LEN), Ok(None));
    for over in [MAX_MESSAGE_LEN + 1, LARGEST as usize] {
        assert_eq!(length(over), Err(DecodeError::TooLong(over)));
    }
}

#[test]
fn bytes_that_are_no_message_are_refused() {
    let refused = |body: &[u8]| {
        assert!(
            matches!(
                decode::<ClientMessage>(&framed(body)),
                Err(DecodeError::Invalid(_))
            ),
            "{body:?}"
        );
    };
    // Every way to cut a message short, down to one of no bytes.
    let whole = encoded(&request(Some(Seq(5)), b"hello".to_vec()));
    let body = &whole[4..];
    for end in 0..body.len() {
        refused(&body[..end]);
    }
    // A variant that does not exist, and a port kind that does not.
    refused(&[200]);
    refused(&[2, 1, 0, 9, 0, 0]);
    // A payload whose length says more than there is, and a name that is not text.
    refused(&[2, 1, 0, 1, 0, 200, 1, 1]);
    refused(&[6, 1, 0xff]);

    let longer = framed(&[body, &[0, 0]].concat());
    assert_eq!(
        decode::<ClientMessage>(&longer),
        Err(DecodeError::Trailing(2))
    );
}

#[test]
fn a_display_scale_of_zero_is_read_as_one() {
    // The variant, then a size of 1 by 1, a refresh rate of 60 and the scale.
    let Ok(Some(ServerMessage::PresenterAttached { display })) = decode(&framed(&[0, 1, 1, 60, 0]))
    else {
        panic!("expected a display");
    };
    assert_eq!(display.scale, DisplayScale::new(1));
}
