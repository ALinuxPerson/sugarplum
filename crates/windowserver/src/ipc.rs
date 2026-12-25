//! Client sockets: framing, send queues and the listener. What the messages mean
//! is [`sugarplum_windowserver_mach`]'s and [`sugarplum_windowserver_base`]'s business.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use rustix::event::epoll::{self, CreateFlags, EventData, EventFlags};
use sugarplum_models::{ConnectionId, PortHandle};
use sugarplum_protocol::{
    ClientMessage, Encode, FRAME_LEN, FrameDecoder, InputAction, InputEvent, MAGIC, ServerMessage,
};
use sugarplum_windowserver_base::{Backings, Delivery, Effects};
use sugarplum_windowserver_mach::MachWindowServer;

/// The most messages a client may leave unread before it is disconnected.
const QUEUE_LIMIT: usize = 256;

/// A client's byte stream. Reads and writes must not block.
pub trait Transport: Read + Write {
    /// Stop the stream, so that the next read reports its end.
    fn close(&mut self);
}

impl Transport for UnixStream {
    fn close(&mut self) {
        let _ = self.shutdown(Shutdown::Both);
    }
}

/// A message that a newer one of the same kind replaces while it is the last unsent one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Replaceable {
    /// Pointer motion.
    Motion,
    /// A write to this part of a memory object. The pointer's position in the scoreboard is one for each motion.
    MemoryWrite {
        handle: PortHandle,
        offset: u32,
        len: u32,
    },
}

impl Replaceable {
    const fn of(message: &ServerMessage) -> Option<Self> {
        match *message {
            ServerMessage::Input(InputEvent {
                action: InputAction::Motion,
                ..
            }) => Some(Self::Motion),
            ServerMessage::MachMemoryWrite {
                handle,
                offset,
                len,
            } => Some(Self::MemoryWrite {
                handle,
                offset,
                len,
            }),
            _ => None,
        }
    }
}

struct Outgoing {
    frame: [u8; FRAME_LEN],
    payload: Vec<u8>,
    replaceable: Option<Replaceable>,
}

struct Client<T> {
    stream: T,
    decoder: FrameDecoder,
    outgoing: VecDeque<Outgoing>,
    written: usize,
    /// Whether the event loop also waits for the stream to take more bytes.
    watching_write: bool,
}

impl<T: Transport> Client<T> {
    fn queue(&mut self, delivery: Delivery) {
        let replaceable = Replaceable::of(&delivery.message);
        let frame = delivery.message.encode(delivery.pid.into()).into();
        if replaceable.is_some()
            && self.outgoing.len() > usize::from(self.written != 0)
            && let Some(last) = self.outgoing.back_mut()
            && last.replaceable == replaceable
        {
            last.frame = frame;
            last.payload = delivery.payload;
            return;
        }
        if self.outgoing.len() >= QUEUE_LIMIT {
            self.stream.close();
            return;
        }
        self.outgoing.push_back(Outgoing {
            frame,
            payload: delivery.payload,
            replaceable,
        });
    }

    /// Write as much of the queue as the stream takes.
    fn flush(&mut self) -> io::Result<()> {
        while let Some(Outgoing { frame, payload, .. }) = self.outgoing.front() {
            let remaining = if self.written < FRAME_LEN {
                &frame[self.written..]
            } else {
                &payload[self.written - FRAME_LEN..]
            };
            match self.stream.write(remaining) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.written += n;
                    if self.written == FRAME_LEN + payload.len() {
                        self.outgoing.pop_front();
                        self.written = 0;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// The connected clients' streams.
pub struct Clients<T> {
    map: BTreeMap<ConnectionId, Client<T>>,
}

impl<T> Default for Clients<T> {
    fn default() -> Self {
        Self {
            map: BTreeMap::new(),
        }
    }
}

impl<T: Transport> Clients<T> {
    pub fn add(&mut self, id: ConnectionId, stream: T) {
        self.map.insert(
            id,
            Client {
                stream,
                decoder: FrameDecoder::default(),
                outgoing: VecDeque::new(),
                written: 0,
                watching_write: false,
            },
        );
        tracing::info!("client connected (total={})", self.map.len());
    }

    /// Queue a message. Replies are written at once, events on the next flush, so
    /// that newer pointer motion can still replace older.
    pub fn deliver(&mut self, delivery: Delivery) {
        let Some(client) = self.map.get_mut(&delivery.to) else {
            return;
        };
        let reply = matches!(
            delivery.message,
            ServerMessage::Reply(_)
                | ServerMessage::FrameReply(_)
                | ServerMessage::SpacesReply { .. }
                | ServerMessage::MachReply { .. }
                | ServerMessage::Screenshot { .. }
                | ServerMessage::WindowList { .. }
        );
        client.queue(delivery);
        if reply {
            // A failed write shows up again on the next poll, which disconnects.
            let _ = client.flush();
        }
    }

    /// Write what is queued. `watch` is called for each client whose need to
    /// hear that its stream takes more bytes has changed.
    pub fn flush(&mut self, mut watch: impl FnMut(&T, bool)) {
        for client in self.map.values_mut() {
            // A broken stream is also reported to the event loop, and the next
            // poll disconnects it.
            let _ = client.flush();
            let blocked = !client.outgoing.is_empty();
            if blocked != client.watching_write {
                client.watching_write = blocked;
                watch(&client.stream, blocked);
            }
        }
    }

    /// Write what is queued, read what has arrived and let `server` handle it.
    /// The returned effects have no deliveries left in them.
    pub fn poll<B: Backings>(&mut self, server: &mut MachWindowServer<B>) -> Effects {
        let mut messages = Vec::new();
        let mut closed = Vec::new();
        let mut buffer = [0u8; 4096];
        for (&id, client) in &mut self.map {
            // A socket that has sent `Present` is a presenter from that packet on, whether or not the server has handled it yet
            // (its packets of the same read batch are only handled after this loop): no pid is bound to it.
            let mut presenting = server.is_presenter(id);
            let mut disconnected = client.flush().is_err();
            while !disconnected {
                match client.stream.read(&mut buffer) {
                    Ok(0) => disconnected = true,
                    Ok(n) => {
                        client.decoder.push(&buffer[..n]);
                        loop {
                            let packet = match client.decoder.next_packet::<ClientMessage>() {
                                Ok(Some(packet)) => packet,
                                Ok(None) => break,
                                Err(error) => {
                                    tracing::warn!(%error, "closing client");
                                    disconnected = true;
                                    break;
                                }
                            };
                            let header = packet.frame.header();
                            // A relay forwards other processes' Mach requests on its sockets, so their
                            // pids are checked per request (in `MachWindowServer::handle`), not bound here.
                            let forwarded = matches!(
                                packet.message,
                                Ok(ClientMessage::MachRequest { .. }
                                    | ClientMessage::MachMemoryData { .. }
                                    | ClientMessage::MachFrontAppReported { .. }
                                    | ClientMessage::Present)
                            ) || presenting;
                            presenting |= matches!(packet.message, Ok(ClientMessage::Present));
                            if packet.frame.magic.get() == MAGIC
                                && (forwarded || server.identify(id, header.pid))
                                && let Ok(message) = packet.message
                            {
                                messages.push((id, header, message, packet.payload));
                            }
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) => {
                        tracing::debug!("client read closed: {e}");
                        disconnected = true;
                    }
                }
            }
            if disconnected {
                closed.push(id);
            }
        }

        for id in &closed {
            self.map.remove(id);
            tracing::info!("client disconnected (remaining={})", self.map.len());
        }
        let mut result = Effects::default();
        for id in closed {
            let effects = server.disconnect(id);
            self.apply(effects, &mut result);
        }
        for (id, header, message, payload) in messages {
            if self.map.contains_key(&id) {
                let effects = server.handle(id, header, message, &payload);
                self.apply(effects, &mut result);
            }
        }
        result
    }

    /// Deliver an event's messages and add the rest of its effects to `result`.
    fn apply(&mut self, effects: Effects, result: &mut Effects) {
        for delivery in effects.deliveries {
            self.deliver(delivery);
        }
        result.screenshots.extend(effects.screenshots);
        result.window_lists.extend(effects.window_lists);
        result.redraw |= effects.redraw;
    }
}

/// The listening socket and the clients on it, watched by one epoll instance
/// so that the event loop has a single descriptor to wait on.
pub struct IpcServer {
    listener: UnixListener,
    socket_path: PathBuf,
    poller: OwnedFd,
    /// False after a failed accept, until [`IpcServer::resume_accepting`].
    accepting: bool,
    pub clients: Clients<UnixStream>,
}

/// Start watching `source` for input.
fn watch_input(poller: &OwnedFd, source: impl AsFd) -> io::Result<()> {
    epoll::add(poller, source, EventData::new_u64(0), EventFlags::IN)?;
    Ok(())
}

impl IpcServer {
    pub fn bind(socket_path: &Path) -> io::Result<Self> {
        if socket_path.exists() {
            let _ = fs::remove_file(socket_path);
        }
        if let Some(parent) = socket_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let listener = UnixListener::bind(socket_path)?;
        listener.set_nonblocking(true)?;
        fs::set_permissions(socket_path, fs::Permissions::from_mode(0o666))?;
        let poller = epoll::create(CreateFlags::CLOEXEC)?;
        watch_input(&poller, &listener)?;
        tracing::info!("listening on unix socket {}", socket_path.display());
        Ok(Self {
            listener,
            socket_path: socket_path.to_path_buf(),
            poller,
            accepting: true,
            clients: Clients::default(),
        })
    }

    /// A descriptor that is readable while [`IpcServer::poll`] has work to do.
    pub fn readiness_fd(&self) -> io::Result<OwnedFd> {
        self.poller.try_clone()
    }

    /// Accept new clients, then [`Clients::poll`].
    pub fn poll<B: Backings>(&mut self, server: &mut MachWindowServer<B>) -> Effects {
        while self.accepting {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    // Closing a client's stream also ends the watch on it.
                    let ready = stream
                        .set_nonblocking(true)
                        .and_then(|()| watch_input(&self.poller, &stream));
                    match ready {
                        Ok(()) => {
                            if let Some(id) = server.connect() {
                                self.clients.add(id, stream);
                            }
                        }
                        Err(e) => tracing::warn!("could not watch a client: {e}"),
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    tracing::warn!("accept error: {e}");
                    // The connection stays pending, which would wake the loop again at once.
                    self.accepting = epoll::delete(&self.poller, &self.listener).is_err();
                    break;
                }
            }
        }
        self.clients.poll(server)
    }

    /// Watch the listener again after a failed accept.
    pub fn resume_accepting(&mut self) {
        if !self.accepting {
            self.accepting = watch_input(&self.poller, &self.listener).is_ok();
        }
    }

    /// Write the queued events, and wait for room where a client has none.
    pub fn flush(&mut self) {
        let poller = &self.poller;
        self.clients.flush(|stream, blocked| {
            let mut flags = EventFlags::IN;
            flags.set(EventFlags::OUT, blocked);
            if let Err(e) = epoll::modify(poller, stream, EventData::new_u64(0), flags) {
                tracing::warn!("could not watch a client: {e}");
            }
        });
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
    }
}

/// The transport, over in-memory streams.
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use sugarplum_mig::connection::SessionUser;
    use sugarplum_mig::routine::RequestMessage;
    use sugarplum_models::PortKind;
    use sugarplum_models::{
        BackingType, DesktopPoint, DesktopRect, DesktopSize, HostTime, Pid, PixelSize, Seq,
        SpaceId, SpaceMask, WindowId, WindowTags,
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
        server: MachWindowServer<Mappings>,
        clients: Clients<Pipe>,
    }

    impl Harness {
        fn new() -> Self {
            let config = Config {
                desktop: DesktopSize::new(1280, 800),
                scale: sugarplum_models::DisplayScale::default(),
                keyboard_layout: "us".to_string(),
                hotkeys: false,
            };
            Self {
                server: MachWindowServer::new(config, SessionUser::default(), Mappings::default()),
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
            // The input state a client starts with follows the reply on the next poll.
            self.poll();
            assert!(matches!(
                pipe.received()[..],
                [ServerMessage::InputState { .. }]
            ));
            pipe
        }

        /// Serve the pipes, and report whether the screen changed.
        fn poll(&mut self) -> bool {
            self.clients.poll(&mut self.server).redraw
        }

        fn input(&mut self, input: Input) {
            for delivery in self.server.input(input, HostTime::from_nanos(1)).deliveries {
                self.clients.deliver(delivery);
            }
        }

        /// Give `pid` a visible window covering the top left of the desktop.
        fn window(&mut self, pipe: &Pipe, pid: u32) -> WindowKey {
            let wid = WindowId(100);
            let create = ClientMessage::Create {
                wid: WindowId::NONE,
                rect: DesktopRect::new(0, 0, 100, 100),
                backing_type: BackingType::Buffered,
            };
            pipe.send(pid, 2, &create);
            let flush = ClientMessage::Flush {
                wid,
                size: PixelSize::new(100, 100),
                stride: sugarplum_models::Stride(0),
                generation: 1,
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
        let payload =
            spaces::encode(&spaces::Request::List(SpaceMask::from_bits_retain(7))).unwrap();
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
            harness.input(Input::Motion(DesktopPoint::new(x, 50)));
        }
        // Events wait for the next poll.
        assert!(pipe.received().is_empty());
        harness.poll();
        let sent = pipe.received();
        let [ServerMessage::Input(event)] = &sent[..] else {
            panic!("expected one motion event, got {sent:?}");
        };
        assert_eq!(event.position, DesktopPoint::new(30, 50));
    }

    #[test]
    fn a_partial_write_resumes_and_its_event_is_not_replaced() {
        let mut harness = Harness::new();
        let pipe = harness.connect(10);
        harness.window(&pipe, 10);
        harness.input(Input::Motion(DesktopPoint::new(10, 50)));
        pipe.0.borrow_mut().room = 7;
        harness.poll();
        harness.input(Input::Motion(DesktopPoint::new(20, 50)));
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
        assert!(harness.server.server().window(key).is_none());
        assert!(harness.clients.map.is_empty());
    }

    #[test]
    fn a_blocked_client_is_watched_for_room_until_its_queue_drains() {
        let mut harness = Harness::new();
        let pipe = harness.connect(10);
        harness.window(&pipe, 10);
        let mut changes = Vec::new();
        pipe.0.borrow_mut().room = 7;
        harness.input(Input::Motion(DesktopPoint::new(10, 50)));
        for _ in 0..2 {
            harness.clients.flush(|_, blocked| changes.push(blocked));
        }
        assert_eq!(changes, [true]);
        pipe.0.borrow_mut().room = usize::MAX;
        harness.clients.flush(|_, blocked| changes.push(blocked));
        assert_eq!(changes, [true, false]);
    }

    /// A `MachRequest` frame and its payload, as the relay writes them.
    fn mach_request(pipe: &Pipe, pid: u32, token: u32, port: PortKind, payload: &[u8]) {
        use sugarplum_mig::message::Message;
        let message = ClientMessage::MachRequest {
            port,
            msgh_id: Message::parse(payload).unwrap().header.id,
            len: payload.len() as u32,
        };
        pipe.send(pid, token, &message);
        pipe.0.borrow_mut().incoming.extend(payload);
    }

    /// The `MachReply` frames written so far, with their payloads.
    fn mach_replies(pipe: &Pipe) -> Vec<(Seq, Vec<u8>)> {
        let mut bytes = std::mem::take(&mut pipe.0.borrow_mut().outgoing).into_iter();
        let mut replies = Vec::new();
        while let Some(first) = bytes.next() {
            let mut frame = [first; FRAME_LEN];
            frame[1..].fill_with(|| bytes.next().unwrap());
            // The relay's other commands (a memory object for a new window, say) go out beside the replies.
            match ServerMessage::decode(&Frame::from(frame)).unwrap() {
                ServerMessage::MachReply { token, len } => {
                    replies.push((token, bytes.by_ref().take(len as usize).collect()));
                }
                ServerMessage::MachMemoryWrite { len, .. } => {
                    bytes.by_ref().take(len as usize).for_each(drop);
                }
                _ => {}
            }
        }
        replies
    }

    fn get_session_port() -> Vec<u8> {
        RequestMessage::encode(&sugarplum_mig::handshake::GetSessionPort)
    }

    fn new_connection_port(bundle: &str) -> Vec<u8> {
        RequestMessage::encode(&sugarplum_mig::handshake::NewConnectionPort {
            event_port: sugarplum_models::PortHandle(7),
            bundle: bundle.into(),
            flags: sugarplum_mig::handshake::ClientFlags([0, 0, 1]),
        })
    }

    #[test]
    fn mach_requests_are_answered_on_the_socket_that_sent_them() {
        let mut harness = Harness::new();
        let pipe = Pipe::default();
        pipe.0.borrow_mut().room = usize::MAX;
        harness
            .clients
            .add(harness.server.connect().unwrap(), pipe.clone());
        // A control socket carries requests from several processes and never names one.
        mach_request(&pipe, 40, 1, PortKind::Service, &get_session_port());
        mach_request(&pipe, 41, 2, PortKind::Service, &get_session_port());
        mach_request(&pipe, 41, 0, PortKind::Service, &get_session_port());
        harness.poll();
        let replies = mach_replies(&pipe);
        assert_eq!(
            replies.iter().map(|r| r.0).collect::<Vec<_>>(),
            [Seq(1), Seq(2)]
        );
        // Each reply is `GetSessionPort`'s reply, byte for byte.
        let want = sugarplum_mig::routine::ReplyMessage::encode(
            &sugarplum_mig::handshake::GetSessionPortReply,
        );
        assert!(replies.iter().all(|(_, payload)| *payload == want));
        assert_eq!(harness.server.server().visible_windows().count(), 0);
    }

    #[test]
    fn a_relay_that_stops_reading_keeps_its_socket_and_gets_the_last_pointer_position() {
        let mut harness = Harness::new();
        let pipe = Pipe::default();
        pipe.0.borrow_mut().room = usize::MAX;
        harness
            .clients
            .add(harness.server.connect().unwrap(), pipe.clone());
        let request = RequestMessage::encode(&sugarplum_mig::shmem::GetEventShmem);
        mach_request(&pipe, 40, 1, PortKind::Session, &request);
        harness.poll();
        pipe.0.borrow_mut().outgoing.clear();
        pipe.0.borrow_mut().room = 0;
        for x in 1..=2 * QUEUE_LIMIT as i32 {
            harness.input(Input::Motion(DesktopPoint::new(x, 50)));
            harness.poll();
        }
        pipe.0.borrow_mut().room = usize::MAX;
        harness.poll();
        let sent = std::mem::take(&mut pipe.0.borrow_mut().outgoing);
        let (frame, position) = sent.split_first_chunk::<FRAME_LEN>().unwrap();
        assert!(matches!(
            ServerMessage::decode(&Frame::from(*frame)),
            Ok(ServerMessage::MachMemoryWrite {
                offset: 0,
                len: 8,
                ..
            })
        ));
        assert_eq!(
            position,
            [512.0_f32, 50.0].map(f32::to_le_bytes).as_flattened()
        );
    }

    #[test]
    fn a_front_app_report_goes_to_the_control_socket_and_its_answer_comes_back() {
        use sugarplum_mig::session::{CreateApplication, SetFrontProcess, Word};
        use sugarplum_models::{ProcessSerialNumber, ReturnCode};
        use sugarplum_protocol::mach::FrontAppOutcome;
        let mut harness = Harness::new();
        let [control, app] = [(); 2].map(|()| {
            let pipe = Pipe::default();
            pipe.0.borrow_mut().room = usize::MAX;
            harness
                .clients
                .add(harness.server.connect().unwrap(), pipe.clone());
            pipe
        });
        let psn = ProcessSerialNumber {
            high: 0,
            low: 0x2002,
        };
        let create = CreateApplication {
            psn,
            pid: Pid(50),
            name: "Calculator".into(),
            constants: [Word(0x186a6), Word(0x2030), Word(3)],
            trailer: [Word(0), Word(0), Word(0x10)],
        };
        let front = SetFrontProcess {
            psn,
            options: Word(0),
            window: Word(0),
        };
        mach_request(&control, 50, 1, PortKind::Service, &get_session_port());
        let new = new_connection_port("com.apple.calculator");
        mach_request(&app, 50, 1, PortKind::Session, &new);
        harness.poll();
        assert_eq!(mach_replies(&control).len(), 1);
        for request in [
            RequestMessage::encode(&create),
            RequestMessage::encode(&front),
        ] {
            mach_request(&app, 50, 2, PortKind::Connection, &request);
        }
        harness.poll();
        assert!(harness.server.awaits_front_report());
        harness.clients.flush(|_, _| {});
        let token = match control.received()[..] {
            [ServerMessage::MachFrontApp { psn: sent, token }] if sent == psn => token,
            ref other => panic!("{other:?}"),
        };
        // The three requests are answered meanwhile.
        assert_eq!(mach_replies(&app).len(), 3);
        // The relay names no process in its answer, and that is no reason to drop it.
        let outcome = FrontAppOutcome::Told(ReturnCode::SUCCESS);
        control.send(0, token.0, &ClientMessage::MachFrontAppReported { outcome });
        harness.poll();
        assert!(!harness.server.awaits_front_report());
        harness.clients.flush(|_, _| {});
        let got = app.received();
        assert!(
            got.iter()
                .any(|message| matches!(message, ServerMessage::MachWake { .. })),
            "{got:?}"
        );
    }

    #[test]
    fn a_mach_client_socket_leaves_with_its_windows_when_it_closes() {
        let mut harness = Harness::new();
        let pipe = Pipe::default();
        pipe.0.borrow_mut().room = usize::MAX;
        let cid = harness.server.connect().unwrap();
        harness.clients.add(cid, pipe.clone());
        mach_request(
            &pipe,
            50,
            1,
            PortKind::Session,
            &new_connection_port("com.apple.calculator"),
        );
        harness.poll();
        let replies = mach_replies(&pipe);
        assert_eq!(replies.len(), 1);
        let reply = sugarplum_mig::message::Message::parse(&replies[0].1).unwrap();
        assert_eq!(
            u32::from_le_bytes(reply.body[8..12].try_into().unwrap()),
            cid.0
        );
        // The Mach client makes a window.
        let create = sugarplum_mig::window::CreateWindow {
            backing: BackingType::Buffered,
            // The 12-byte encoded empty region, as Calculator sends it.
            shape: sugarplum_mig::formats::region::Region::decode(&[
                0, 0, 0, 0x80, 2, 0, 0, 0, 0xff, 0xff, 0xff, 0x7f,
            ])
            .unwrap(),
            flags: 0,
            tags: WindowTags::default(),
            extra: 0,
        };
        mach_request(
            &pipe,
            50,
            5,
            PortKind::Connection,
            &RequestMessage::encode(&create),
        );
        harness.poll();
        assert_eq!(mach_replies(&pipe).len(), 1);
        assert_eq!(
            harness.server.server().window_list().1,
            1,
            "the window exists while the socket is open"
        );
        // The same socket then speaks the socket protocol as the same process: one session, one client.
        assert!(harness.server.server().is_connected(Pid(50)));
        pipe.send(50, 2, &ClientMessage::Connect);
        // The reply is written at once, the input state that follows it on the next poll.
        harness.poll();
        harness.poll();
        let got = pipe.received();
        assert!(
            matches!(
                got[..],
                [ServerMessage::Reply(_), ServerMessage::InputState { .. }]
            ),
            "{got:?}"
        );
        // The relay closes the socket when the client's connection port loses its senders.
        pipe.0.borrow_mut().closed = true;
        harness.poll();
        assert!(harness.clients.map.is_empty());
        assert!(!harness.server.server().is_connected(Pid(50)));
        assert_eq!(
            harness.server.server().window_list().1,
            0,
            "the window left with the socket"
        );
    }

    #[test]
    fn present_and_flush_in_one_write_bind_no_pid_to_the_presenter_socket() {
        // Before: the read loop asked `is_presenter` per packet while the server had not yet handled the `Present`, so the
        // `Flush` behind it in the same write bound pid 60 to the presenter socket, and the app's session outlived its
        // Mach socket.
        let mut harness = Harness::new();
        let app = Pipe::default();
        app.0.borrow_mut().room = usize::MAX;
        harness
            .clients
            .add(harness.server.connect().unwrap(), app.clone());
        mach_request(
            &app,
            60,
            1,
            PortKind::Session,
            &new_connection_port("com.apple.calculator"),
        );
        harness.poll();
        let presenter = Pipe::default();
        presenter.0.borrow_mut().room = usize::MAX;
        let presenter_id = harness.server.connect().unwrap();
        harness.clients.add(presenter_id, presenter.clone());
        presenter.send(60, 1, &ClientMessage::Present);
        presenter.send(
            60,
            0,
            &ClientMessage::Flush {
                wid: WindowId(100),
                size: PixelSize::new(10, 10),
                stride: sugarplum_models::Stride(40),
                generation: 1,
                frame: 1,
            },
        );
        harness.poll();
        assert!(harness.server.is_presenter(presenter_id));
        app.0.borrow_mut().closed = true;
        harness.poll();
        assert!(
            !harness.server.server().is_connected(Pid(60)),
            "the app's session ends with its Mach socket; the presenter holds no pid"
        );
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
        let path =
            std::env::temp_dir().join(format!("sugarplum-ipc-test-{}.sock", std::process::id()));
        let mut ipc = IpcServer::bind(&path).expect("bind");
        let mut harness = Harness::new();
        let poller = ipc.readiness_fd().unwrap();
        let ready = || {
            let mut fds = [PollFd::new(&poller, PollFlags::IN)];
            poll(&mut fds, Some(&Timespec::default())).unwrap() == 1
        };
        assert!(!ready());
        let mut app = UnixStream::connect(&path).unwrap();
        assert!(ready());
        let header = Header {
            pid: Pid(10),
            seq: Seq(9),
        };
        let request: [u8; FRAME_LEN] = ClientMessage::Connect.encode(header).into();
        app.write_all(&request).unwrap();
        let _ = ipc.poll(&mut harness.server);
        assert!(!ready());
        let mut reply = [0; FRAME_LEN];
        app.read_exact(&mut reply).unwrap();
        assert!(matches!(
            ServerMessage::decode(&Frame::from(reply)),
            Ok(ServerMessage::Reply(_))
        ));
        drop(ipc);
        assert!(!path.exists());
    }
}
