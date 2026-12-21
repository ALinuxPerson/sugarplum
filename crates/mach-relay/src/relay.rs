//! The relay's ports and sockets.
//!
//! - One **service port** per name in [`SERVICE_NAMES`], from `bootstrap_check_in`. Requests for sessions
//!   arrive here.
//! - One **session port**, allocated at start. Everything else a client needs before it has a connection
//!   arrives here.
//! - One **connection port** per client connection, made when the compositor's reply to
//!   `NewConnectionPort` first names [`PortHandle::CONNECTION`], with a second port that receives its no-senders
//!   notification.
//! - A **control socket** to the compositor, opened on first use, carries what arrives on the service and
//!   session ports.
//! - One **socket per connection**. A `NewConnectionPort` request
//!   ([`NewConnectionPort`]) on the session port is
//!   forwarded on a socket opened for it, so the compositor sees the client as an ordinary client with its
//!   own connection, and what arrives on that connection's port follows on the same socket. The socket
//!   stays only if the reply created the connection port; it closes when the compositor closes it, or
//!   when the port has no senders left.
//!
//! Receiving is one thread on a port set; each socket has a thread that reads replies. The relay holds
//! no lock while it waits on the kernel or a socket, except to write one frame.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use sugarplum_mig::handshake::NewConnectionPort;
use sugarplum_mig::message::{self, Delivery, Disposition, Message, MessageError, MigError};
use sugarplum_mig::routine::RequestMessage;
use sugarplum_models::paths::DarlingPath;
use sugarplum_models::{MessageId, PortHandle, PortKind, Seq};
use sugarplum_protocol::{
    ClientMessage, Encode, FRAME_LEN, FrameDecoder, Header, Packet, ServerMessage,
};
use sugarplum_sys::mach::{self as kernel, NOTIFY_NO_SENDERS, PortName, Received};

use crate::handles::HandleTable;

mod memory;

/// The bootstrap names the relay serves. Big Sur's SkyLight looks up `com.apple.windowserver.active`;
/// add `com.apple.windowserver` here (and to the launchd job's `MachServices`) if a run shows a client
/// looking it up.
pub const SERVICE_NAMES: &[&str] = &["com.apple.windowserver.active"];

// The payload format is the x86_64 and arm64 layout of a Mach message, little-endian.
const _: () = assert!(cfg!(target_endian = "little"));

/// How long a Mach send may wait for room in the client's queue.
const SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// How often the receive loop looks at the stop flag.
const POLL: Duration = Duration::from_millis(100);

/// Why the relay could not start or stopped.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A Mach call failed.
    #[error(transparent)]
    Mach(#[from] kernel::MachError),
    /// A socket call failed.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// What the relay is told at start.
#[derive(Clone, Debug)]
pub struct Config {
    /// The compositor's socket.
    pub socket: DarlingPath,
}

/// The relay's own number for a client connection, counted from one. It is not the connection id the
/// compositor gives the same client.
#[derive(Clone, Copy, PartialEq, Eq, Hash, derive_more::Debug, derive_more::Display)]
#[debug("{_0}")]
struct ConnectionNumber(u64);

/// Which port of the relay a name is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Service,
    Session,
    Connection(ConnectionNumber),
    /// The port that receives the no-senders notification of a connection port.
    Notify(ConnectionNumber),
}

/// The socket a request travelled on, and so where its reply comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Origin {
    Control,
    Connection(ConnectionNumber),
}

struct Socket {
    writer: Mutex<UnixStream>,
}

struct Connection {
    socket: Arc<Socket>,
    port: Option<PortName>,
    notify: Option<PortName>,
    /// Handles of rights received on this connection's behalf, released when it closes.
    handles: Vec<PortHandle>,
    /// Set until the first reply has been sent: a socket whose reply made no port is closed.
    awaiting_port: bool,
    /// The memory objects made on this connection's socket.
    memory: memory::Objects,
}

struct Pending {
    reply: PortName,
    disposition: Disposition,
    origin: Origin,
    id: MessageId,
}

#[derive(Default)]
struct State {
    handles: HandleTable<PortName>,
    control_handles: Vec<PortHandle>,
    control_memory: memory::Objects,
    connections: HashMap<ConnectionNumber, Connection>,
    ports: HashMap<PortName, Owner>,
    pending: HashMap<Seq, Pending>,
    next_token: u32,
    next_connection: u64,
}

struct Inner {
    config: Config,
    set: PortName,
    session: PortName,
    state: Mutex<State>,
    control: Mutex<Option<Arc<Socket>>>,
    stop: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The relay.
pub struct Relay {
    inner: Arc<Inner>,
}

impl Relay {
    /// A relay serving `services`, which are receive rights it owns (from `bootstrap_check_in`), and a
    /// session port of its own.
    ///
    /// # Errors
    ///
    /// Returns an error if the ports cannot be allocated.
    pub fn new(config: Config, services: &[PortName]) -> Result<Self, Error> {
        let set = kernel::allocate_set()?;
        let session = kernel::allocate_receive()?;
        kernel::add_to_set(session, set)?;
        let mut state = State {
            next_token: 0,
            ..State::default()
        };
        state.ports.insert(session, Owner::Session);
        tracing::info!(%session, %set, "created the session port and the port set");
        for &service in services {
            kernel::add_to_set(service, set)?;
            state.ports.insert(service, Owner::Service);
            tracing::info!(port = %service, "serving a service port");
        }
        Ok(Self {
            inner: Arc::new(Inner {
                config,
                set,
                session,
                state: Mutex::new(state),
                control: Mutex::new(None),
                stop: AtomicBool::new(false),
            }),
        })
    }

    /// The session port, which clients get from `GetSessionPort`.
    #[must_use]
    pub fn session_port(&self) -> PortName {
        self.inner.session
    }

    /// Ask [`Relay::run`] to return, within a tenth of a second.
    pub fn stop(&self) {
        self.inner.stop.store(true, Ordering::SeqCst);
    }

    /// Receive and forward messages until [`Relay::stop`].
    ///
    /// # Errors
    ///
    /// Never fails at present: receive errors are logged and retried.
    pub fn run(&self) -> Result<(), Error> {
        let inner = &self.inner;
        // Connect the control socket now so a missing compositor shows in the log at start; a request
        // retries when it is down.
        if let Err(error) = inner.control() {
            tracing::warn!(%error, path = %AsRef::<Path>::as_ref(&inner.config.socket).display(), "the compositor is not reachable yet");
        }
        while !inner.stop.load(Ordering::SeqCst) {
            match kernel::receive(inner.set, Some(POLL)) {
                Ok(received) => inner.handle_received(&received),
                Err(kernel::MachError::TimedOut) => {}
                Err(error) => {
                    tracing::error!(%error, "receive failed");
                    thread::sleep(POLL);
                }
            }
        }
        inner.shutdown();
        Ok(())
    }
}

impl State {
    /// The memory objects of the socket a message travelled on.
    fn objects(&mut self, origin: Origin) -> Option<&mut memory::Objects> {
        match origin {
            Origin::Control => Some(&mut self.control_memory),
            Origin::Connection(id) => self.connections.get_mut(&id).map(|conn| &mut conn.memory),
        }
    }
}

impl Inner {
    /// Route one received message by the port it arrived on.
    fn handle_received(self: &Arc<Self>, received: &Received) {
        let delivery = match Delivery::parse(&received.bytes) {
            Ok(delivery) => delivery,
            Err(error) => {
                tracing::warn!(%error, len = received.bytes.len(), "received a malformed message");
                return;
            }
        };
        let (local, id) = (delivery.destination, delivery.id);
        let owner = lock(&self.state).ports.get(&local).copied();
        match owner {
            None => tracing::debug!(port = %local, id = id.0, "message for a port that is gone"),
            Some(Owner::Notify(connection)) if id == NOTIFY_NO_SENDERS => {
                self.close_connection(connection, "its port has no senders");
            }
            Some(Owner::Notify(connection)) => {
                tracing::debug!(%connection, id = id.0, "ignoring a notification");
            }
            Some(Owner::Service) => self.forward(PortKind::Service, None, received),
            Some(Owner::Session) => self.forward(PortKind::Session, None, received),
            Some(Owner::Connection(connection)) => {
                self.forward(PortKind::Connection, Some(connection), received);
            }
        }
    }

    /// Turn a request into a payload and send it to the compositor on the right socket.
    fn forward(
        self: &Arc<Self>,
        kind: PortKind,
        connection: Option<ConnectionNumber>,
        received: &Received,
    ) {
        let raw = &received.bytes;
        let Ok(delivery) = Delivery::parse(raw) else {
            return;
        };
        let id = delivery.id;
        let reply = delivery.reply_port;
        // A reply port the kernel left null or dead, or whose right has an unknown disposition, gets no reply.
        let reply_to = (reply != PortName::NULL && reply != PortName::DEAD)
            .then_some(delivery.reply_disposition)
            .flatten()
            .map(|how| (reply, how));
        let pid = received.pid.unwrap_or_default();
        let fail = |error: MigError| {
            if let Some((reply, how)) = reply_to {
                self.send_error(reply, how, id, error);
            }
        };

        // Rights and regions become handles and blob bytes.
        let mut acquired = Vec::new();
        let encoded = {
            let mut state = lock(&self.state);
            message::encode_request(
                raw,
                |name, _| {
                    if name == PortName::NULL || name == PortName::DEAD {
                        return PortHandle::NULL;
                    }
                    let handle = state.handles.insert(name).unwrap_or(PortHandle::NULL);
                    acquired.push(handle);
                    handle
                },
                |address, size| {
                    kernel::take_region(address, size as usize).unwrap_or_else(|error| {
                        tracing::warn!(%error, address, size, "could not take a region");
                        Vec::new()
                    })
                },
            )
        };
        let payload = match encoded {
            Ok(payload) => payload,
            Err(error) => {
                tracing::warn!(%error, %id, port = ?kind, %pid, "request cannot be forwarded");
                self.release_handles(&acquired);
                fail(MigError::ServerDied);
                return;
            }
        };

        let socket = match (kind, connection) {
            (PortKind::Connection, Some(connection)) => lock(&self.state)
                .connections
                .get(&connection)
                .map(|conn| (Origin::Connection(connection), conn.socket.clone())),
            (PortKind::Session, _) if id == NewConnectionPort::ID => self.open_connection().ok(),
            _ => self.control().ok().map(|socket| (Origin::Control, socket)),
        };
        let Some((origin, socket)) = socket else {
            tracing::warn!(%id, port = ?kind, %pid, "no socket to the compositor");
            self.release_handles(&acquired);
            fail(MigError::ServerDied);
            return;
        };

        let token = {
            let mut state = lock(&self.state);
            match origin {
                Origin::Control => state.control_handles.extend(&acquired),
                Origin::Connection(connection) => {
                    if let Some(conn) = state.connections.get_mut(&connection) {
                        conn.handles.extend(&acquired);
                    }
                }
            }
            if let Some((reply, disposition)) = reply_to {
                let mut token = state.next_token;
                loop {
                    token = token.wrapping_add(1).max(1);
                    if !state.pending.contains_key(&Seq(token)) {
                        break;
                    }
                }
                state.next_token = token;
                state.pending.insert(
                    Seq(token),
                    Pending {
                        reply,
                        disposition,
                        origin,
                        id,
                    },
                );
                Seq(token)
            } else {
                Seq::default()
            }
        };
        tracing::debug!(
            direction = "request", port = ?kind, %id, size = raw.len(), token = %token, %pid,
            descriptors = Message::parse(&payload).map_or(0, |message| message.descriptors.len()),
            ?origin, "forwarding"
        );
        let header = Header { pid, seq: token };
        let frame: [u8; FRAME_LEN] = ClientMessage::MachRequest {
            port: kind,
            msgh_id: id,
            len: payload.len() as u32,
        }
        .encode(header)
        .into();
        let written = {
            let mut writer = lock(&socket.writer);
            writer
                .write_all(&frame)
                .and_then(|()| writer.write_all(&payload))
        };
        if let Err(error) = written {
            tracing::warn!(%error, ?origin, %id, "write to the compositor failed");
            lock(&self.state).pending.remove(&token);
            if let Origin::Connection(connection) = origin {
                self.close_connection(connection, "a write failed");
            }
            fail(MigError::ServerDied);
        }
    }

    /// The control socket, connecting it if needed.
    fn control(self: &Arc<Self>) -> io::Result<Arc<Socket>> {
        let mut control = lock(&self.control);
        if let Some(socket) = control.as_ref() {
            return Ok(socket.clone());
        }
        let stream = UnixStream::connect(&self.config.socket)?;
        let reader = stream.try_clone()?;
        let socket = Arc::new(Socket {
            writer: Mutex::new(stream),
        });
        tracing::info!(path = %AsRef::<Path>::as_ref(&self.config.socket).display(), "opened the control socket");
        self.spawn_reader(Origin::Control, reader);
        *control = Some(socket.clone());
        Ok(socket)
    }

    /// Open a socket for a new connection.
    fn open_connection(self: &Arc<Self>) -> io::Result<(Origin, Arc<Socket>)> {
        let stream = UnixStream::connect(&self.config.socket)?;
        let reader = stream.try_clone()?;
        let socket = Arc::new(Socket {
            writer: Mutex::new(stream),
        });
        let id = {
            let mut state = lock(&self.state);
            state.next_connection += 1;
            let id = ConnectionNumber(state.next_connection);
            state.connections.insert(
                id,
                Connection {
                    socket: socket.clone(),
                    port: None,
                    notify: None,
                    handles: Vec::new(),
                    awaiting_port: true,
                    memory: memory::Objects::new(),
                },
            );
            id
        };
        tracing::info!(connection = %id, "opened a socket for a connection");
        self.spawn_reader(Origin::Connection(id), reader);
        Ok((Origin::Connection(id), socket))
    }

    fn spawn_reader(self: &Arc<Self>, origin: Origin, stream: UnixStream) {
        let inner = self.clone();
        let name = match origin {
            Origin::Control => "sugarplum-relay-control".to_owned(),
            Origin::Connection(id) => format!("sugarplum-relay-conn-{id}"),
        };
        let spawned = thread::Builder::new()
            .name(name)
            .spawn(move || inner.read_loop(origin, stream));
        if let Err(error) = spawned {
            tracing::error!(%error, ?origin, "could not start a socket reader");
        }
    }

    fn read_loop(self: &Arc<Self>, origin: Origin, mut stream: UnixStream) {
        let mut decoder = FrameDecoder::default();
        let mut buffer = vec![0u8; 64 * 1024];
        'read: loop {
            match stream.read(&mut buffer) {
                Ok(0) => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => {
                    tracing::info!(%error, ?origin, "socket read failed");
                    break;
                }
                Ok(n) => {
                    decoder.push(&buffer[..n]);
                    loop {
                        match decoder.next_packet::<ServerMessage>() {
                            Ok(Some(packet)) => self.on_packet(origin, packet),
                            Ok(None) => break,
                            Err(error) => {
                                tracing::warn!(%error, ?origin, "closing a socket with a bad payload length");
                                break 'read;
                            }
                        }
                    }
                }
            }
        }
        match origin {
            Origin::Control => {
                tracing::info!("the control socket closed");
                *lock(&self.control) = None;
            }
            Origin::Connection(id) => self.close_connection(id, "the compositor closed its socket"),
        }
    }

    /// The socket for an origin, if it is still open.
    fn socket_of(&self, origin: Origin) -> Option<Arc<Socket>> {
        match origin {
            Origin::Control => lock(&self.control).clone(),
            Origin::Connection(id) => lock(&self.state)
                .connections
                .get(&id)
                .map(|conn| conn.socket.clone()),
        }
    }

    fn on_packet(self: &Arc<Self>, origin: Origin, packet: Packet<ServerMessage>) {
        match packet.message {
            Ok(ServerMessage::MachReply { token, .. }) => {
                self.deliver_reply(origin, token, &packet.payload);
            }
            Ok(ServerMessage::MachMemoryCreate { handle, size }) => {
                self.memory_create(origin, handle, size);
            }
            Ok(ServerMessage::MachMemoryWrite { handle, offset, .. }) => {
                self.memory_write(origin, handle, offset, &packet.payload);
            }
            Ok(ServerMessage::MachMemoryRead {
                handle,
                offset,
                len,
                token,
            }) => {
                if let Some(socket) = self.socket_of(origin) {
                    self.memory_read(origin, &socket, handle, offset, len, token);
                }
            }
            Ok(ServerMessage::MachMemoryDestroy { handle }) => self.memory_destroy(origin, handle),
            Ok(other) => tracing::debug!(?origin, "ignoring {other:?}"),
            Err(error) => tracing::debug!(?origin, %error, "ignoring a frame"),
        }
    }

    /// Turn the compositor's reply into a Mach message and send it to the waiting client.
    fn deliver_reply(self: &Arc<Self>, origin: Origin, token: Seq, payload: &[u8]) {
        let pending = {
            let mut state = lock(&self.state);
            match state.pending.get(&token) {
                Some(pending) if pending.origin == origin => state.pending.remove(&token),
                _ => None,
            }
        };
        let Some(pending) = pending else {
            tracing::warn!(token = %token, ?origin, "reply to no request");
            return;
        };
        tracing::debug!(
            direction = "reply",
            token = %token,
            id = %pending.id,
            size = payload.len(),
            ?origin,
            "forwarding"
        );
        let message = message::decode_reply(
            payload,
            |handle, how| self.resolve_port(origin, handle, how),
            |bytes| {
                kernel::make_region(bytes).map_err(|error| {
                    tracing::warn!(%error, "could not allocate a region");
                    MessageError::Memory
                })
            },
        );
        let mut message = match message {
            Ok(message) => message,
            Err(error) => {
                tracing::warn!(%error, token = %token, id = %pending.id, "reply cannot be sent; answering with an error");
                let error = message::error_reply(pending.id, MigError::ServerDied);
                message::decode_reply(
                    &error,
                    |_, _| Ok(PortName::NULL),
                    |_| Err(MessageError::Memory),
                )
                .unwrap_or_default()
            }
        };
        self.send(&mut message, &pending);
        if let Origin::Connection(id) = origin {
            let close = {
                let mut state = lock(&self.state);
                state.connections.get_mut(&id).is_some_and(|conn| {
                    let waiting = std::mem::take(&mut conn.awaiting_port);
                    waiting && conn.port.is_none()
                })
            };
            if close {
                self.close_connection(id, "the reply made no connection port");
            }
        }
    }

    /// Put the reply port into a built reply and send it.
    fn send(&self, message: &mut [u8], pending: &Pending) {
        message::address_reply(message, pending.reply, pending.disposition);
        let id = pending.id.reply();
        match kernel::send(message, SEND_TIMEOUT) {
            Ok(()) => tracing::debug!(
                direction = "reply",
                id = %id,
                size = message.len(),
                "sent to the client"
            ),
            Err(error) => tracing::warn!(%error, id = %id, "could not send a reply"),
        }
    }

    fn send_error(&self, reply: PortName, how: Disposition, request: MessageId, error: MigError) {
        let error = message::error_reply(request, error);
        if let Ok(mut message) = message::decode_reply(
            &error,
            |_, _| Ok(PortName::NULL),
            |_| Err(MessageError::Memory),
        ) {
            let pending = Pending {
                reply,
                disposition: how,
                origin: Origin::Control,
                id: request,
            };
            self.send(&mut message, &pending);
        }
    }

    /// The port name for a handle in a reply.
    fn resolve_port(
        self: &Arc<Self>,
        origin: Origin,
        handle: PortHandle,
        how: Disposition,
    ) -> Result<PortName, MessageError> {
        match handle {
            PortHandle::NULL => Ok(PortName::NULL),
            PortHandle::SESSION => Ok(self.session),
            PortHandle::CONNECTION => match origin {
                Origin::Connection(id) => self.connection_port(id),
                Origin::Control => Err(MessageError::Handle(handle)),
            },
            handle if handle.is_reserved() => Err(MessageError::Handle(handle)),
            handle if handle.is_memory() => {
                let mut state = lock(&self.state);
                let object = state
                    .objects(origin)
                    .and_then(|objects| objects.get(&handle))
                    .ok_or(MessageError::Handle(handle))?;
                match how {
                    // The object keeps its own right: the message moves a new reference.
                    Disposition::MoveSend => object.add_send_reference().map_err(|error| {
                        tracing::warn!(%error, %handle, "could not reference a memory entry");
                        MessageError::Handle(handle)
                    })?,
                    Disposition::CopySend => {}
                    _ => return Err(MessageError::Handle(handle)),
                }
                Ok(object.entry())
            }
            handle => {
                let mut state = lock(&self.state);
                let name = state
                    .handles
                    .get(handle)
                    .ok_or(MessageError::Handle(handle))?;
                if how == Disposition::MoveSend {
                    // The right goes to the client with the message.
                    state.handles.remove(handle);
                    for conn in state.connections.values_mut() {
                        conn.handles.retain(|&kept| kept != handle);
                    }
                    state.control_handles.retain(|&kept| kept != handle);
                }
                Ok(name)
            }
        }
    }

    /// The connection port of a connection, which is made the first time it is needed.
    fn connection_port(&self, id: ConnectionNumber) -> Result<PortName, MessageError> {
        let mut state = lock(&self.state);
        let State {
            connections, ports, ..
        } = &mut *state;
        let conn = connections
            .get_mut(&id)
            .ok_or(MessageError::Handle(PortHandle::CONNECTION))?;
        if let Some(port) = conn.port {
            return Ok(port);
        }
        let make = || -> Result<(PortName, PortName), kernel::MachError> {
            let port = kernel::allocate_receive()?;
            let notify = kernel::allocate_receive()?;
            kernel::add_to_set(port, self.set)?;
            kernel::add_to_set(notify, self.set)?;
            Ok((port, notify))
        };
        let (port, notify) = make().map_err(|error| {
            tracing::error!(%error, connection = %id, "could not create a connection port");
            MessageError::Handle(PortHandle::CONNECTION)
        })?;
        if let Err(error) = kernel::request_no_senders(port, notify) {
            tracing::warn!(%error, connection = %id, "no-senders notification is unavailable; the connection ends with its socket");
        }
        conn.port = Some(port);
        conn.notify = Some(notify);
        ports.insert(port, Owner::Connection(id));
        ports.insert(notify, Owner::Notify(id));
        tracing::info!(connection = %id, %port, %notify, "created a connection port");
        Ok(port)
    }

    fn release_handles(&self, handles: &[PortHandle]) {
        let names: Vec<PortName> = {
            let mut state = lock(&self.state);
            handles
                .iter()
                .filter_map(|&handle| state.handles.remove(handle))
                .collect()
        };
        for name in names {
            let _ = kernel::deallocate(name);
        }
    }

    /// Close a connection: its socket, its ports and the rights kept for it.
    fn close_connection(&self, id: ConnectionNumber, why: &str) {
        let (conn, handles) = {
            let mut state = lock(&self.state);
            let Some(conn) = state.connections.remove(&id) else {
                return;
            };
            for port in conn.port.iter().chain(&conn.notify) {
                state.ports.remove(port);
            }
            state
                .pending
                .retain(|_, pending| pending.origin != Origin::Connection(id));
            let handles: Vec<PortName> = conn
                .handles
                .iter()
                .filter_map(|&handle| state.handles.remove(handle))
                .collect();
            (conn, handles)
        };
        let _ = lock(&conn.socket.writer).shutdown(std::net::Shutdown::Both);
        for port in conn.port.iter().chain(&conn.notify) {
            let _ = kernel::destroy(*port);
            tracing::info!(connection = %id, %port, "destroyed a port");
        }
        for name in handles {
            let _ = kernel::deallocate(name);
        }
        tracing::info!(connection = %id, why, "closed a connection");
    }

    fn shutdown(&self) {
        let ids: Vec<ConnectionNumber> = lock(&self.state).connections.keys().copied().collect();
        for id in ids {
            self.close_connection(id, "the relay stopped");
        }
        if let Some(socket) = lock(&self.control).take() {
            let _ = lock(&socket.writer).shutdown(std::net::Shutdown::Both);
        }
        let _ = kernel::destroy(self.session);
        let _ = kernel::destroy(self.set);
        tracing::info!("relay stopped");
    }
}
