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
use sugarplum_protocol::{ClientMessage, Encode, FRAME_LEN, FrameDecoder, MAGIC, ServerMessage};
use sugarplum_windowserver_base::Backings;
use sugarplum_windowserver_mach::{Delivery, MachWindowServer, Outgoing};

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

/// The part of a memory object that a message writes. While the message is the last unsent one, a newer write to the same
/// part replaces it: the pointer's position is written for each motion.
#[derive(Clone, Copy, PartialEq, Eq)]
struct MemoryPart {
    handle: PortHandle,
    offset: u32,
    len: u32,
}

impl MemoryPart {
    const fn written_by(message: &ServerMessage) -> Option<Self> {
        match *message {
            ServerMessage::MachMemoryWrite {
                handle,
                offset,
                len,
            } => Some(Self {
                handle,
                offset,
                len,
            }),
            _ => None,
        }
    }
}

struct Unsent {
    frame: [u8; FRAME_LEN],
    payload: Vec<u8>,
    writes: Option<MemoryPart>,
}

struct Client<T> {
    stream: T,
    decoder: FrameDecoder,
    outgoing: VecDeque<Unsent>,
    written: usize,
    /// Whether the event loop also waits for the stream to take more bytes.
    watching_write: bool,
}

impl<T: Transport> Client<T> {
    fn queue(&mut self, delivery: Delivery) {
        let writes = MemoryPart::written_by(&delivery.message);
        let frame = delivery.message.encode(delivery.pid.into()).into();
        if writes.is_some()
            && self.outgoing.len() > usize::from(self.written != 0)
            && let Some(last) = self.outgoing.back_mut()
            && last.writes == writes
        {
            last.frame = frame;
            last.payload = delivery.payload;
            return;
        }
        if self.outgoing.len() >= QUEUE_LIMIT {
            self.stream.close();
            return;
        }
        self.outgoing.push_back(Unsent {
            frame,
            payload: delivery.payload,
            writes,
        });
    }

    /// Write as much of the queue as the stream takes.
    fn flush(&mut self) -> io::Result<()> {
        while let Some(Unsent { frame, payload, .. }) = self.outgoing.front() {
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

    /// Queue a message. Answers are written at once and the rest on the next flush, so
    /// that a newer pointer position can still replace an older one.
    pub fn deliver(&mut self, delivery: Delivery) {
        let Some(client) = self.map.get_mut(&delivery.to) else {
            return;
        };
        let reply = matches!(
            delivery.message,
            ServerMessage::Reply(_)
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
    pub fn poll<B: Backings>(&mut self, server: &mut MachWindowServer<B>) -> Outgoing {
        let mut messages = Vec::new();
        let mut closed = Vec::new();
        let mut buffer = [0u8; 4096];
        for (&id, client) in &mut self.map {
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
                            if packet.frame.magic.get() != MAGIC {
                                continue;
                            }
                            match packet.message {
                                Ok(message) => {
                                    let header = packet.frame.header();
                                    messages.push((id, header, message, packet.payload));
                                }
                                Err(error) => {
                                    tracing::debug!(client = id.0, %error, "message dropped");
                                }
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
        let mut result = Outgoing::default();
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
    fn apply(&mut self, effects: Outgoing, result: &mut Outgoing) {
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
    pub fn poll<B: Backings>(&mut self, server: &mut MachWindowServer<B>) -> Outgoing {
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
    use sugarplum_mig::formats::region::Region;
    use sugarplum_mig::handshake::{
        ClientFlags, GetSessionPort, GetSessionPortReply, NewConnectionPort,
    };
    use sugarplum_mig::message::Message;
    use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
    use sugarplum_mig::shmem::GetEventShmem;
    use sugarplum_mig::window::{CreateWindow, OrderWindow};
    use sugarplum_models::{
        BackingType, DesktopPoint, DesktopSize, DisplayScale, HostTime, OrderMode, OrderPlace, Pid,
        PixelSize, PortKind, ScreenshotError, ScreenshotFlags, Seq, Stride, WindowBox, WindowId,
        WindowTags,
    };
    use sugarplum_protocol::Header;
    use sugarplum_windowserver_base::{Config, Input, WindowKey};

    use super::*;
    use crate::compositor::Mappings;

    /// A message as a client writes it, with the bytes that follow it.
    fn encoded(pid: u32, seq: u32, message: &ClientMessage, payload: &[u8]) -> Vec<u8> {
        let header = Header {
            pid: Pid(pid),
            seq: Seq(seq),
        };
        let frame: [u8; FRAME_LEN] = message.encode(header).into();
        [&frame, payload].concat()
    }

    /// The messages in what the server wrote, with the bytes that follow each.
    fn decoded(bytes: &[u8]) -> Vec<(ServerMessage, Vec<u8>)> {
        let mut decoder = FrameDecoder::default();
        decoder.push(bytes);
        std::iter::from_fn(|| decoder.next_packet::<ServerMessage>().unwrap())
            .map(|packet| (packet.message.unwrap(), packet.payload))
            .collect()
    }

    /// A Mach request as the relay forwards it.
    fn mach_request(pid: u32, token: u32, port: PortKind, request: &[u8]) -> Vec<u8> {
        let message = ClientMessage::MachRequest {
            port,
            msgh_id: Message::parse(request).unwrap().header.id,
            len: request.len() as u32,
        };
        encoded(pid, token, &message, request)
    }

    /// A request that is answered on any connection.
    fn get_session_port(pid: u32, token: u32) -> Vec<u8> {
        let request = RequestMessage::encode(&GetSessionPort);
        mach_request(pid, token, PortKind::Service, &request)
    }

    fn new_connection_port(pid: u32, token: u32) -> Vec<u8> {
        let request = NewConnectionPort {
            event_port: PortHandle(7),
            bundle: "com.apple.calculator".into(),
            flags: ClientFlags([0, 0, 1]),
        };
        mach_request(pid, token, PortKind::Session, &request.encode())
    }

    /// A request that is refused at once, on any connection.
    fn bad_screenshot(seq: u32) -> Vec<u8> {
        let message = ClientMessage::Screenshot {
            name: "../a.png".into(),
            flags: ScreenshotFlags::empty(),
        };
        encoded(10, seq, &message, &[])
    }

    #[derive(Default)]
    struct Buffers {
        incoming: VecDeque<u8>,
        outgoing: Vec<u8>,
        /// How many more bytes writes accept.
        room: usize,
        closed: bool,
    }

    /// One end of a connection, shared with the test playing the client.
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
        fn write_in(&self, bytes: &[u8]) {
            self.0.borrow_mut().incoming.extend(bytes);
        }

        fn set_room(&self, room: usize) {
            self.0.borrow_mut().room = room;
        }

        fn hang_up(&self) {
            self.0.borrow_mut().closed = true;
        }

        /// What has been written so far, taking it off the pipe.
        fn received(&self) -> Vec<(ServerMessage, Vec<u8>)> {
            decoded(&std::mem::take(&mut self.0.borrow_mut().outgoing))
        }

        /// The Mach replies among what has been written, by token.
        fn mach_replies(&self) -> Vec<(Seq, Vec<u8>)> {
            self.received()
                .into_iter()
                .filter_map(|(message, payload)| match message {
                    ServerMessage::MachReply { token, .. } => Some((token, payload)),
                    _ => None,
                })
                .collect()
        }

        /// The pointer positions among what has been written.
        fn positions(&self) -> Vec<[f32; 2]> {
            self.received()
                .into_iter()
                .filter_map(|(message, payload)| match message {
                    ServerMessage::MachMemoryWrite { offset: 0, .. } => {
                        let (x, y) = payload.split_first_chunk().unwrap();
                        Some([*x, y.try_into().unwrap()].map(f32::from_le_bytes))
                    }
                    _ => None,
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
                scale: DisplayScale::default(),
                hotkeys: false,
            };
            Self {
                server: MachWindowServer::new(config, SessionUser::default(), Mappings::default()),
                clients: Clients::default(),
            }
        }

        /// A connection that reads everything it is sent.
        fn connect(&mut self) -> (ConnectionId, Pipe) {
            let id = self.server.connect().unwrap();
            let pipe = Pipe::default();
            pipe.set_room(usize::MAX);
            self.clients.add(id, pipe.clone());
            (id, pipe)
        }

        /// The connection of an app.
        fn app(&mut self, pid: u32) -> (ConnectionId, Pipe) {
            let (id, pipe) = self.connect();
            pipe.write_in(&new_connection_port(pid, 1));
            self.poll();
            let replies = pipe.mach_replies();
            assert_eq!(replies.len(), 1);
            let reply = Message::parse(&replies[0].1).unwrap();
            assert_eq!(reply.body[8..12], id.0.to_le_bytes());
            (id, pipe)
        }

        /// The connection the pointer's position is written to.
        fn pointer_watcher(&mut self) -> Pipe {
            let (_, pipe) = self.connect();
            let request = RequestMessage::encode(&GetEventShmem);
            pipe.write_in(&mach_request(40, 1, PortKind::Session, &request));
            self.poll();
            // What a new memory object starts with goes out on the next poll.
            self.poll();
            pipe.received();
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

        fn motion(&mut self, x: i32) {
            self.input(Input::Motion(DesktopPoint::new(x, 50)));
        }

        /// Give an app a window that is on screen and has a frame.
        fn window(&mut self, app: &Pipe, pid: u32) -> WindowKey {
            let bounds = WindowBox::new(euclid::point2(0, 0), euclid::point2(100, 100));
            let create = CreateWindow {
                backing: BackingType::Buffered,
                shape: Region::from_box(bounds).cast_unit(),
                flags: 0,
                tags: WindowTags::default(),
                extra: 0,
            };
            app.write_in(&mach_request(
                pid,
                2,
                PortKind::Connection,
                &create.encode(),
            ));
            self.poll();
            let created = app.mach_replies().remove(0).1;
            let body = Message::parse(&created).unwrap().body;
            let wid = WindowId(u32::from_le_bytes(body[8..12].try_into().unwrap()));
            let order = OrderWindow {
                wid,
                mode: OrderMode::Place(OrderPlace::Above),
                relative: WindowId::NONE,
            };
            app.write_in(&mach_request(pid, 0, PortKind::Connection, &order.encode()));
            self.poll();
            let (_, presenter) = self.connect();
            presenter.write_in(&encoded(pid, 1, &ClientMessage::Present, &[]));
            presenter.write_in(&encoded(pid, 0, &frame(wid), &[]));
            self.poll();
            let key = (Pid(pid), wid);
            self.server.mark_presented(key);
            // Whatever that queued goes out on the next poll.
            self.poll();
            app.received();
            key
        }
    }

    /// A presenter's frame.
    const fn frame(wid: WindowId) -> ClientMessage {
        ClientMessage::Flush {
            wid,
            size: PixelSize::new(100, 100),
            stride: Stride(0),
            generation: 1,
            frame: 1,
        }
    }

    #[test]
    fn a_payload_may_arrive_in_pieces() {
        let mut harness = Harness::new();
        let (_, pipe) = harness.connect();
        let request = get_session_port(10, 43);
        let (start, rest) = request.split_at(request.len() - 5);
        pipe.write_in(start);
        harness.poll();
        assert!(pipe.received().is_empty());
        pipe.write_in(rest);
        harness.poll();
        let want = ReplyMessage::encode(&GetSessionPortReply);
        assert_eq!(pipe.mach_replies(), [(Seq(43), want)]);
    }

    #[test]
    fn an_unsent_pointer_position_is_replaced_by_a_newer_one() {
        let mut harness = Harness::new();
        let pipe = harness.pointer_watcher();
        for x in [10, 20, 30] {
            harness.motion(x);
        }
        // Only answers are written before the next poll.
        assert!(pipe.received().is_empty());
        harness.poll();
        assert_eq!(pipe.positions(), [[30.0, 50.0]]);
    }

    #[test]
    fn a_partial_write_resumes_and_its_message_is_not_replaced() {
        let mut harness = Harness::new();
        let pipe = harness.pointer_watcher();
        harness.motion(10);
        pipe.set_room(7);
        harness.poll();
        harness.motion(20);
        pipe.set_room(usize::MAX);
        harness.poll();
        assert_eq!(pipe.positions(), [[10.0, 50.0], [20.0, 50.0]]);
    }

    #[test]
    fn a_client_that_stops_reading_is_disconnected_with_its_windows() {
        let mut harness = Harness::new();
        let (id, pipe) = harness.app(10);
        let key = harness.window(&pipe, 10);
        assert!(harness.server.server().window(key).is_some());
        pipe.set_room(0);
        for token in 0..=QUEUE_LIMIT as u32 {
            pipe.write_in(&get_session_port(10, token + 1));
        }
        harness.poll();
        assert!(harness.poll());
        assert!(harness.server.server().window(key).is_none());
        assert!(!harness.clients.map.contains_key(&id));
    }

    #[test]
    fn a_blocked_client_is_watched_for_room_until_its_queue_drains() {
        let mut harness = Harness::new();
        let pipe = harness.pointer_watcher();
        let mut changes = Vec::new();
        pipe.set_room(7);
        harness.motion(10);
        for _ in 0..2 {
            harness.clients.flush(|_, blocked| changes.push(blocked));
        }
        assert_eq!(changes, [true]);
        pipe.set_room(usize::MAX);
        harness.clients.flush(|_, blocked| changes.push(blocked));
        assert_eq!(changes, [true, false]);
    }

    #[test]
    fn mach_requests_are_answered_on_the_socket_that_sent_them() {
        let mut harness = Harness::new();
        let (_, pipe) = harness.connect();
        // A control socket carries requests from several processes and never names one.
        for (pid, token) in [(40, 1), (41, 2), (41, 0)] {
            pipe.write_in(&get_session_port(pid, token));
        }
        harness.poll();
        let want = ReplyMessage::encode(&GetSessionPortReply);
        assert_eq!(
            pipe.mach_replies(),
            [(Seq(1), want.clone()), (Seq(2), want)]
        );
        assert_eq!(harness.server.server().visible_windows().count(), 0);
    }

    #[test]
    fn a_relay_that_stops_reading_keeps_its_socket_and_gets_the_last_pointer_position() {
        let mut harness = Harness::new();
        let pipe = harness.pointer_watcher();
        pipe.set_room(0);
        for x in 1..=2 * QUEUE_LIMIT as i32 {
            harness.motion(x);
            harness.poll();
        }
        pipe.set_room(usize::MAX);
        harness.poll();
        assert_eq!(pipe.positions()[0], [512.0, 50.0]);
    }

    #[test]
    fn a_front_app_report_goes_to_the_control_socket_and_its_answer_comes_back() {
        use sugarplum_mig::session::{CreateApplication, SetFrontProcess, Word};
        use sugarplum_models::{ProcessSerialNumber, ReturnCode};
        use sugarplum_protocol::mach::FrontAppOutcome;
        let mut harness = Harness::new();
        let (_, control) = harness.connect();
        control.write_in(&get_session_port(50, 1));
        let (_, app) = harness.app(50);
        assert_eq!(control.mach_replies().len(), 1);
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
        for request in [
            RequestMessage::encode(&create),
            RequestMessage::encode(&front),
        ] {
            app.write_in(&mach_request(50, 2, PortKind::Connection, &request));
        }
        harness.poll();
        assert!(harness.server.awaits_front_report());
        harness.clients.flush(|_, _| {});
        let token = match control.received()[..] {
            [(ServerMessage::MachFrontApp { psn: sent, token }, _)] if sent == psn => token,
            ref other => panic!("{other:?}"),
        };
        // The two requests are answered meanwhile.
        assert_eq!(app.mach_replies().len(), 2);
        // The relay names no process in its answer, and that is no reason to drop it.
        let outcome = FrontAppOutcome::Told(ReturnCode::SUCCESS);
        let report = ClientMessage::MachFrontAppReported { outcome };
        control.write_in(&encoded(0, token.0, &report, &[]));
        harness.poll();
        assert!(!harness.server.awaits_front_report());
        harness.clients.flush(|_, _| {});
        let got = app.received();
        assert!(
            got.iter()
                .any(|(message, _)| matches!(message, ServerMessage::MachWake { .. })),
            "{got:?}"
        );
    }

    #[test]
    fn a_mach_client_socket_leaves_with_its_windows_when_it_closes() {
        let mut harness = Harness::new();
        let (id, pipe) = harness.app(50);
        harness.window(&pipe, 50);
        assert_eq!(harness.server.server().window_list().1, 1);
        assert!(harness.server.server().is_connected(Pid(50)));
        // The relay closes the socket when the client's connection port loses its senders.
        pipe.hang_up();
        harness.poll();
        assert!(!harness.clients.map.contains_key(&id));
        assert!(!harness.server.server().is_connected(Pid(50)));
        assert_eq!(harness.server.server().window_list().1, 0);
    }

    #[test]
    fn a_presenter_and_its_frame_in_one_write_do_not_outlive_the_app() {
        let mut harness = Harness::new();
        let (_, app) = harness.app(60);
        let (id, presenter) = harness.connect();
        let both = [
            encoded(60, 1, &ClientMessage::Present, &[]),
            encoded(60, 0, &frame(WindowId(100)), &[]),
        ];
        presenter.write_in(&both.concat());
        harness.poll();
        assert!(harness.server.is_presenter(id));
        app.hang_up();
        harness.poll();
        assert!(!harness.server.server().is_connected(Pid(60)));
    }

    #[test]
    fn a_message_with_bad_magic_is_ignored() {
        let mut harness = Harness::new();
        let (_, pipe) = harness.connect();
        let mut bad = bad_screenshot(5);
        bad[0] ^= 0xff;
        pipe.write_in(&bad);
        pipe.write_in(&bad_screenshot(6));
        harness.poll();
        let got = pipe.received();
        assert!(
            matches!(
                got[..],
                [(
                    ServerMessage::Screenshot {
                        seq: Seq(6),
                        result: Err(ScreenshotError::Name),
                        ..
                    },
                    _
                )]
            ),
            "{got:?}"
        );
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
        let mut client = UnixStream::connect(&path).unwrap();
        assert!(ready());
        client.write_all(&get_session_port(10, 9)).unwrap();
        let _ = ipc.poll(&mut harness.server);
        assert!(!ready());
        let mut answer = [0; 4096];
        let len = client.read(&mut answer).unwrap();
        assert!(matches!(
            decoded(&answer[..len])[..],
            [(ServerMessage::MachReply { token: Seq(9), .. }, _)]
        ));
        drop(ipc);
        assert!(!path.exists());
    }
}
