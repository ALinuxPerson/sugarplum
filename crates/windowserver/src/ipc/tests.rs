//! The transport, over in-memory streams.

use std::cell::RefCell;
use std::rc::Rc;

use sugarplum_models::{
    BackingType, DesktopPoint, DesktopRect, DesktopSize, Pid, Seq, SpaceId, SpaceMask, WindowId,
};
use sugarplum_protocol::{Decode, Frame, Header, spaces};
use sugarplum_windowserver_base::{Config, Input, WindowKey};

use super::*;
use crate::compositor::Mappings;

#[derive(Default)]
struct Buffers {
    incoming: VecDeque<u8>,
    outgoing: Vec<u8>,
    /// How many more bytes writes accept.
    room: usize,
    closed: bool,
}

/// One end of a connection, shared with the test playing the app.
#[derive(Clone, Default)]
struct Pipe(Rc<RefCell<Buffers>>);

impl Read for Pipe {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut pipe = self.0.borrow_mut();
        if pipe.closed {
            return Ok(0);
        }
        if pipe.incoming.is_empty() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        pipe.incoming.read(buffer)
    }
}

impl Write for Pipe {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let mut pipe = self.0.borrow_mut();
        let n = buffer.len().min(pipe.room);
        if n == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        pipe.room -= n;
        pipe.outgoing.extend_from_slice(&buffer[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Transport for Pipe {
    fn close(&mut self) {
        self.0.borrow_mut().closed = true;
    }
}

impl Pipe {
    fn send(&self, pid: u32, seq: u32, message: &ClientMessage) {
        let header = Header {
            pid: Pid(pid),
            seq: Seq(seq),
        };
        let frame: [u8; FRAME_LEN] = message.encode(header).into();
        self.0.borrow_mut().incoming.extend(frame);
    }

    /// The frames written so far, taking them off the pipe.
    fn received(&self) -> Vec<ServerMessage> {
        let bytes = std::mem::take(&mut self.0.borrow_mut().outgoing);
        bytes
            .as_chunks::<FRAME_LEN>()
            .0
            .iter()
            .map(|&chunk| {
                let frame = Frame::from(chunk);
                ServerMessage::decode(&frame).unwrap()
            })
            .collect()
    }
}

struct Harness {
    server: WindowServer<Mappings>,
    clients: Clients<Pipe>,
}

impl Harness {
    fn new() -> Self {
        let config = Config {
            desktop: DesktopSize::new(1280, 800),
            keyboard_layout: "us".to_string(),
            hotkeys: false,
        };
        Self {
            server: WindowServer::new(config, Mappings::default()),
            clients: Clients::default(),
        }
    }

    /// A registered client that reads everything it is sent.
    fn connect(&mut self, pid: u32) -> Pipe {
        let pipe = Pipe::default();
        pipe.0.borrow_mut().room = usize::MAX;
        self.clients
            .add(self.server.connect().unwrap(), pipe.clone());
        pipe.send(pid, 1, &ClientMessage::Connect);
        self.poll();
        assert!(matches!(pipe.received()[..], [ServerMessage::Reply(_)]));
        pipe
    }

    /// Serve the pipes, and report whether the screen changed.
    fn poll(&mut self) -> bool {
        self.clients.poll(&mut self.server).redraw
    }

    fn input(&mut self, input: Input) {
        for delivery in self.server.input(input, 1).deliveries {
            self.clients.deliver(delivery);
        }
    }

    /// Give `pid` a visible window covering the top left of the desktop.
    fn window(&mut self, pipe: &Pipe, pid: u32) -> WindowKey {
        let wid = WindowId(100);
        let create = ClientMessage::Create {
            wid: WindowId::NONE,
            rect: DesktopRect::new(0, 0, 100, 100),
            backing_type: BackingType::BUFFERED,
        };
        pipe.send(pid, 2, &create);
        let flush = ClientMessage::Flush {
            wid,
            size: DesktopSize::new(100, 100),
            stride: 0,
            frame: 1,
        };
        pipe.send(pid, 0, &flush);
        // Ownership is checked as each message is handled, so one poll does both.
        self.poll();
        let key = (Pid(pid), wid);
        self.server.mark_presented(key);
        // Setting up queued events, which the next poll writes out.
        self.poll();
        pipe.received();
        key
    }
}

#[test]
fn a_spaces_payload_may_arrive_in_pieces() {
    let mut harness = Harness::new();
    let pipe = harness.connect(10);
    let payload = spaces::encode(&spaces::Request::List(SpaceMask(7))).unwrap();
    let header = ClientMessage::Spaces {
        len: payload.len() as u32,
    };
    pipe.send(10, 43, &header);
    let split = payload.len() / 2;
    pipe.0.borrow_mut().incoming.extend(&payload[..split]);
    harness.poll();
    assert!(pipe.0.borrow().outgoing.is_empty());

    pipe.0.borrow_mut().incoming.extend(&payload[split..]);
    harness.poll();
    let bytes = std::mem::take(&mut pipe.0.borrow_mut().outgoing);
    let (frame, payload) = bytes.split_first_chunk::<FRAME_LEN>().unwrap();
    let ServerMessage::SpacesReply { status, len, .. } =
        ServerMessage::decode(&Frame::from(*frame)).unwrap()
    else {
        panic!("expected a Spaces reply");
    };
    assert_eq!((status, len as usize), (Ok(()), payload.len()));
    let ids: Vec<SpaceId> = spaces::decode(payload).unwrap();
    assert_eq!(ids, [SpaceId::USER]);
}

#[test]
fn unsent_pointer_motion_is_replaced_by_newer_motion() {
    let mut harness = Harness::new();
    let pipe = harness.connect(10);
    harness.window(&pipe, 10);
    for x in [10, 20, 30] {
        harness.input(Input::Motion(DesktopPoint::new(x, 5)));
    }
    // Events wait for the next poll.
    assert!(pipe.received().is_empty());
    harness.poll();
    let sent = pipe.received();
    let [ServerMessage::Input(event)] = &sent[..] else {
        panic!("expected one motion event, got {sent:?}");
    };
    assert_eq!(event.position, DesktopPoint::new(30, 5));
}

#[test]
fn a_partial_write_resumes_and_its_event_is_not_replaced() {
    let mut harness = Harness::new();
    let pipe = harness.connect(10);
    harness.window(&pipe, 10);
    harness.input(Input::Motion(DesktopPoint::new(10, 5)));
    pipe.0.borrow_mut().room = 7;
    harness.poll();
    harness.input(Input::Motion(DesktopPoint::new(20, 5)));
    pipe.0.borrow_mut().room = usize::MAX;
    harness.poll();
    let positions: Vec<i32> = pipe
        .received()
        .iter()
        .map(|message| match message {
            ServerMessage::Input(event) => event.position.x,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(positions, [10, 20]);
}

#[test]
fn a_client_that_stops_reading_is_disconnected_with_its_windows() {
    let mut harness = Harness::new();
    let pipe = harness.connect(10);
    let key = harness.window(&pipe, 10);
    pipe.0.borrow_mut().room = 0;
    for _ in 0..=QUEUE_LIMIT / 2 {
        for down in [true, false] {
            let code = sugarplum_models::XkbKeycode(38);
            harness.input(Input::Key { code, down });
        }
    }
    assert!(harness.poll());
    assert!(harness.server.window(key).is_none());
    assert!(harness.clients.map.is_empty());
}

#[test]
fn frames_with_bad_magic_or_another_pid_are_ignored() {
    let mut harness = Harness::new();
    let pipe = harness.connect(10);
    pipe.send(11, 5, &ClientMessage::PointerState);
    let mut bad: [u8; FRAME_LEN] = ClientMessage::PointerState
        .encode(Header {
            pid: Pid(10),
            seq: Seq(6),
        })
        .into();
    bad[0] ^= 0xff;
    pipe.0.borrow_mut().incoming.extend(bad);
    harness.poll();
    assert!(pipe.received().is_empty());
}

#[test]
fn the_socket_accepts_and_answers() {
    let path = std::env::temp_dir().join(format!("sugarplum-ipc-test-{}.sock", std::process::id()));
    let mut ipc = IpcServer::bind(&path).expect("bind");
    let mut harness = Harness::new();
    let mut app = UnixStream::connect(&path).unwrap();
    let header = Header {
        pid: Pid(10),
        seq: Seq(9),
    };
    let request: [u8; FRAME_LEN] = ClientMessage::Connect.encode(header).into();
    app.write_all(&request).unwrap();
    let _ = ipc.poll(&mut harness.server);
    let mut reply = [0; FRAME_LEN];
    app.read_exact(&mut reply).unwrap();
    assert!(matches!(
        ServerMessage::decode(&Frame::from(reply)),
        Ok(ServerMessage::Reply(_))
    ));
    drop(ipc);
    assert!(!path.exists());
}
