//! The IPC connection to WindowServer.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rustc_hash::FxHashMap;
use sugarplum_models::paths;
use sugarplum_models::{ConnectionId, DisplayConfig, Pid, Seq};
use sugarplum_protocol::{
    AppPolicy, ClientMessage, Connected, Encode, FRAME_LEN, Frame, FrameDecoder, Header,
    ServerMessage,
};

use crate::lock;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

/// A reply and the payload that followed it.
pub(crate) type Delivery = (ServerMessage, Vec<u8>);

/// What the client needs from the process it connects for.
pub(crate) trait Host: Copy + Send + 'static {
    /// Handle a message from the reader thread. It must not take the client lock.
    fn receive(self, message: ServerMessage);
    /// Send the app its open-application event.
    fn open_application(self);
    /// Whether this app is a regular one that can own the menu bar.
    fn app_policy(self) -> AppPolicy;
}

/// Where each awaited reply goes, by the request's sequence number.
type Waiters = FxHashMap<Seq, SyncSender<Delivery>>;

/// The requests waiting for a reply, shared by a connection and its reader
/// thread. `None` once the reader has stopped.
#[derive(Clone)]
struct Replies(Arc<Mutex<Option<Waiters>>>);

impl Replies {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Some(FxHashMap::default()))))
    }

    /// Where `seq`'s reply will arrive. `None` if nothing more will be read.
    fn expect(&self, seq: Seq) -> Option<Receiver<Delivery>> {
        let (sender, receiver) = mpsc::sync_channel(1);
        lock(&self.0).as_mut()?.insert(seq, sender);
        Some(receiver)
    }

    /// Hand a reply to its waiter. A reply nobody waits for is dropped.
    fn deliver(&self, message: ServerMessage, payload: Vec<u8>) {
        let waiter = message
            .reply_seq()
            .and_then(|seq| lock(&self.0).as_mut()?.remove(&seq));
        if let Some(waiter) = waiter {
            // The waiter may have given up already.
            let _ = waiter.send((message, payload));
        }
    }

    /// Wake every waiter and refuse new ones.
    fn close(&self) {
        let waiters = lock(&self.0).take();
        drop(waiters);
    }
}

struct Connection {
    stream: UnixStream,
    replies: Replies,
}

impl Connection {
    /// Start the reader thread on a connected socket.
    fn open(stream: UnixStream, pid: Pid, host: impl Host) -> io::Result<Self> {
        stream.set_write_timeout(Some(REQUEST_TIMEOUT))?;
        let reader = stream.try_clone()?;
        let replies = Replies::new();
        let waiters = replies.clone();
        let dispatch = tracing::dispatcher::get_default(Clone::clone);
        thread::Builder::new()
            .name("sugarplum-sky-ipc".into())
            .spawn(move || {
                tracing::dispatcher::with_default(&dispatch, || {
                    read_input(reader, pid, |message, payload| match message {
                        ServerMessage::Reply(_)
                        | ServerMessage::SpacesReply { .. }
                        | ServerMessage::OrderingGroup { .. } => {
                            waiters.deliver(message, payload);
                        }
                        // The new geometry is applied before the caller continues.
                        ServerMessage::FrameReply(_) => {
                            host.receive(message.clone());
                            waiters.deliver(message, payload);
                        }
                        _ => host.receive(message),
                    });
                });
                waiters.close();
            })?;
        Ok(Self { stream, replies })
    }
}

/// A request that has been sent and not yet answered.
pub(crate) struct Call {
    message: ClientMessage,
    seq: Seq,
    /// The connection it was sent on.
    generation: u64,
    reply: Receiver<Delivery>,
}

impl Call {
    /// Block until the reply arrives. `None` if it timed out or the connection
    /// closed, and the caller must then report it with [`Client::lose`].
    fn wait(&self) -> Option<Delivery> {
        self.reply.recv_timeout(REQUEST_TIMEOUT).ok()
    }
}

/// Begin a request under the client lock and wait for its reply without it, so
/// that other threads can keep sending.
pub(crate) fn exchange(
    client: &Mutex<Client>,
    start: impl FnOnce(&mut Client) -> Option<Call>,
) -> Option<Delivery> {
    let call = start(&mut lock(client))?;
    let delivery = call.wait();
    if delivery.is_none() {
        lock(client).lose(&call);
    }
    delivery
}

/// The connection state. It connects on first use and again after a failure.
#[derive(Default)]
pub(crate) struct Client {
    connection: Option<Connection>,
    /// Counts connections, so a late failure can't drop a newer one.
    generation: u64,
    connection_id: Option<ConnectionId>,
    display: Option<DisplayConfig>,
    sequence: Seq,
    warned: bool,
    sent_open_application: bool,
}

impl Client {
    /// The display mode from the handshake.
    pub(crate) const fn display(&self) -> Option<DisplayConfig> {
        self.display
    }

    /// Send a message that has no reply.
    pub(crate) fn send(&mut self, host: impl Host, message: ClientMessage) {
        self.send_with_payload(host, message, &[]);
    }

    /// Send a message that has no reply, followed by `payload`.
    pub(crate) fn send_with_payload(
        &mut self,
        host: impl Host,
        message: ClientMessage,
        payload: &[u8],
    ) {
        self.connect_if_needed(host);
        // A failed write is logged and disconnects; nothing waits for this message.
        let _ = self.write(message.encode(Pid::current().into()), payload);
    }

    /// The socket's connection ID. The handshake waits under the caller's lock,
    /// so only one thread performs it.
    pub(crate) fn register(&mut self, host: impl Host) -> Option<ConnectionId> {
        if self.connection_id.is_none() {
            let call = self.start(host, ClientMessage::Connect, &[])?;
            let Some((message, _)) = call.wait() else {
                self.lose(&call);
                return None;
            };
            let ServerMessage::Reply(reply) = message else {
                return None;
            };
            let Connected {
                connection,
                display: mode,
            } = reply.body()?;
            self.connection_id = Some(connection);
            if mode.size.width != 0 && mode.size.height != 0 {
                tracing::info!(
                    width = mode.size.width,
                    height = mode.size.height,
                    scale = mode.scale_factor(),
                    "received virtual display mode"
                );
                self.display = Some(mode);
            }
        }
        self.connection_id
    }

    /// Send a request, followed by `payload`. `None` if it couldn't be sent.
    pub(crate) fn start(
        &mut self,
        host: impl Host,
        message: ClientMessage,
        payload: &[u8],
    ) -> Option<Call> {
        self.sequence = Seq(self.sequence.0.wrapping_add(1).max(1));
        let seq = self.sequence;
        let frame = message.encode(Header {
            pid: Pid::current(),
            seq,
        });
        self.connect_if_needed(host);
        let Some(reply) = self.connection.as_ref()?.replies.expect(seq) else {
            tracing::warn!(?message, seq = seq.0, "WindowServer connection closed");
            self.disconnect();
            return None;
        };
        self.write(frame, payload).ok()?;
        Some(Call {
            message,
            seq,
            generation: self.generation,
            reply,
        })
    }

    /// A request was never answered. A create may have reached the server, so
    /// disconnect and let it clean up the socket's windows even though the
    /// caller never got the new ID.
    fn lose(&mut self, call: &Call) {
        tracing::warn!(message = ?call.message, seq = call.seq.0, "WindowServer request lost");
        if call.generation == self.generation {
            self.disconnect();
        }
    }

    fn connect_if_needed(&mut self, host: impl Host) {
        if self.connection.is_some() {
            return;
        }
        let pid = Pid::current();
        let path = socket_path();
        match connect(&path, pid, host) {
            Ok(mut connection) => {
                self.warned = false;
                // The policy goes first, before any window message can activate the app.
                let policy = host.app_policy();
                tracing::info!(?policy, "app activation policy");
                let hello = ClientMessage::AppPolicy(policy).encode(pid.into());
                if connection
                    .stream
                    .write_all(&<[u8; FRAME_LEN]>::from(hello))
                    .is_err()
                {
                    let _ = connection.stream.shutdown(Shutdown::Both);
                    return;
                }
                self.attach(connection);
                tracing::info!("connected to aqua-windowserver socket {}", path.display());
                if !self.sent_open_application {
                    self.sent_open_application = true;
                    host.open_application();
                }
            }
            Err(error) => {
                if !self.warned {
                    tracing::warn!(path = %path.display(), %error, "aqua-windowserver connect deferred");
                    self.warned = true;
                }
            }
        }
    }

    fn attach(&mut self, connection: Connection) {
        self.generation += 1;
        self.connection = Some(connection);
    }

    /// Write a frame and its payload, disconnecting on failure.
    fn write(&mut self, frame: Frame, payload: &[u8]) -> io::Result<()> {
        let connection = self
            .connection
            .as_mut()
            .ok_or(io::ErrorKind::NotConnected)?;
        connection
            .stream
            .write_all(&<[u8; FRAME_LEN]>::from(frame))
            .and_then(|()| connection.stream.write_all(payload))
            .inspect_err(|error| {
                tracing::warn!(%error, "writing to WindowServer failed");
                self.disconnect();
            })
    }

    fn disconnect(&mut self) {
        if let Some(connection) = self.connection.take() {
            let _ = connection.stream.shutdown(Shutdown::Both);
        }
        self.connection_id = None;
        self.display = None;
    }
}

fn socket_path() -> PathBuf {
    paths::skylight_socket().into_path_buf()
}

fn connect(path: &Path, pid: Pid, host: impl Host) -> io::Result<Connection> {
    Connection::open(UnixStream::connect(path)?, pid, host)
}

fn read_input(mut reader: impl Read, pid: Pid, mut on_input: impl FnMut(ServerMessage, Vec<u8>)) {
    let mut decoder = FrameDecoder::default();
    let mut chunk = [0; 4096];
    loop {
        let length = match reader.read(&mut chunk) {
            Ok(0) => return,
            Ok(length) => length,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        decoder.push(&chunk[..length]);
        loop {
            let packet = match decoder.next_packet::<ServerMessage>() {
                Ok(Some(packet)) => packet,
                Ok(None) => break,
                Err(error) => {
                    tracing::warn!(%error, "closing WindowServer connection");
                    return;
                }
            };
            let Ok(message) = packet.message else {
                continue;
            };
            // Screenshot replies are for the screenshot tool, never for an app.
            if packet.frame.header().pid == pid
                && !matches!(message, ServerMessage::Screenshot { .. })
            {
                on_input(message, packet.payload);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use sugarplum_models::{
        ConnectionId, DesktopPoint, DesktopRect, InputSnapshot, Modifiers, WindowId,
    };
    use sugarplum_protocol::{Geometry, InputAction, InputEvent, Reply};

    #[derive(Clone, Copy)]
    struct Ignore;

    impl Host for Ignore {
        fn receive(self, _: ServerMessage) {}
        fn open_application(self) {}
        fn app_policy(self) -> AppPolicy {
            AppPolicy::Regular
        }
    }

    /// A client connected to a socket whose other end the test plays.
    fn connected() -> (Arc<Mutex<Client>>, UnixStream) {
        let (ours, server) = UnixStream::pair().expect("socket pair");
        server
            .set_read_timeout(Some(REQUEST_TIMEOUT * 2))
            .expect("read timeout");
        let mut client = Client::default();
        client.attach(Connection::open(ours, Pid::current(), Ignore).expect("connection"));
        (Arc::new(Mutex::new(client)), server)
    }

    fn bounds_request(client: &mut Client, wid: u32) -> Option<Call> {
        let wid = WindowId(wid);
        client.start(Ignore, ClientMessage::WindowBounds { wid }, &[])
    }

    fn motion(x: i32) -> ServerMessage {
        ServerMessage::Input(InputEvent {
            wid: WindowId(100),
            owner: ConnectionId(1),
            position: DesktopPoint::new(x, 18),
            window_position: DesktopPoint::new(x, 18),
            modifiers: Modifiers::empty(),
            action: InputAction::Motion,
            snapshot: InputSnapshot::default(),
        })
    }

    fn bytes(message: &ServerMessage, pid: u32) -> [u8; FRAME_LEN] {
        message.encode(Pid(pid).into()).into()
    }

    #[test]
    fn concurrent_requests_get_their_own_replies() {
        let (client, mut server) = connected();
        let callers = [10, 20].map(|wid| {
            let client = client.clone();
            thread::spawn(move || {
                let delivery = exchange(&client, |client| bounds_request(client, wid));
                match delivery {
                    Some((ServerMessage::Reply(reply), _)) => reply.body::<Geometry>(),
                    _ => None,
                }
            })
        });

        // Both requests reach the server before either is answered, so neither
        // caller holds the lock while it waits.
        let mut decoder = FrameDecoder::default();
        let mut requests = Vec::new();
        while requests.len() < 2 {
            let mut frame = [0; FRAME_LEN];
            server.read_exact(&mut frame).expect("request");
            decoder.push(&frame);
            let packet = decoder
                .next_packet::<ClientMessage>()
                .expect("frame")
                .expect("complete frame");
            let Ok(ClientMessage::WindowBounds { wid }) = packet.message else {
                panic!("unexpected request");
            };
            requests.push((packet.frame.header(), wid));
        }
        for &(header, wid) in requests.iter().rev() {
            let body = Geometry {
                wid,
                rect: DesktopRect::new(0, 0, 1, 1),
            };
            let reply = ServerMessage::Reply(Reply::new(header.seq, &body));
            server
                .write_all(&bytes(&reply, header.pid.0))
                .expect("reply");
        }

        let answered = callers.map(|caller| caller.join().expect("caller").map(|g| g.wid));
        assert_eq!(answered, [Some(WindowId(10)), Some(WindowId(20))]);
    }

    #[test]
    fn closing_the_socket_wakes_a_waiting_request() {
        let (client, mut server) = connected();
        let caller = {
            let client = client.clone();
            thread::spawn(move || {
                let started = Instant::now();
                let delivery = exchange(&client, |client| bounds_request(client, 1));
                (delivery.is_none(), started.elapsed())
            })
        };
        server.read_exact(&mut [0; FRAME_LEN]).expect("request");
        drop(server);
        let (lost, waited) = caller.join().expect("caller");
        assert!(lost);
        assert!(waited < REQUEST_TIMEOUT, "{waited:?}");
        assert!(lock(&client).connection.is_none());
    }

    #[test]
    fn a_late_failure_keeps_the_newer_connection() {
        let (client, _server) = connected();
        let mut client = lock(&client);
        let call = bounds_request(&mut client, 1).expect("sent");
        let (ours, _other) = UnixStream::pair().expect("socket pair");
        client.disconnect();
        client.attach(Connection::open(ours, Pid::current(), Ignore).expect("connection"));
        client.lose(&call);
        assert!(client.connection.is_some());
    }

    #[test]
    fn spaces_payload_does_not_consume_the_following_event() {
        let reply = |len| ServerMessage::SpacesReply {
            seq: Seq(0),
            status: Ok(()),
            len,
        };
        let mut frames = bytes(&reply(80), 1).to_vec();
        frames.extend([0x7f; 80]);
        frames.extend(bytes(&reply(3), 2));
        frames.extend(b"[1]");
        frames.extend(bytes(&motion(0), 2));

        let mut received = Vec::new();
        read_input(frames.as_slice(), Pid(2), |message, payload| {
            received.push((bytes(&message, 2), payload));
        });
        assert_eq!(
            received,
            [
                (bytes(&reply(3), 2), b"[1]".to_vec()),
                (bytes(&motion(0), 2), Vec::new())
            ]
        );
    }

    #[test]
    fn fragmented_input_and_wrong_pid() {
        let mut frames = bytes(&motion(-5), 1).to_vec();
        frames.extend(bytes(&motion(-5), 2));
        let mut received = Vec::new();
        struct Fragmented<'a>(&'a [u8]);
        impl Read for Fragmented<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let count = buffer.len().min(3);
                self.0.read(&mut buffer[..count])
            }
        }
        read_input(Fragmented(&frames), Pid(2), |message, _| {
            received.push(message);
        });
        assert!(matches!(
            received[..],
            [ServerMessage::Input(InputEvent {
                position: DesktopPoint { x: -5, .. },
                ..
            })]
        ));
    }
}
