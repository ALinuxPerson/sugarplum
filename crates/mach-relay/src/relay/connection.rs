//! Sockets and connections: opening them, reading what the compositor sends, and tearing them down whole.

use std::io::{self, Read};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::Instant;

use rustc_hash::FxHashSet;
use sugarplum_models::{MessageId, Pid, PortHandle};
use sugarplum_protocol::{FrameDecoder, MAGIC, Packet, ServerMessage};
use sugarplum_sys::mach::{self as kernel, ReceiveRight};

use super::pending::Completion;
use super::{
    Arc, Connection, ConnectionNumber, Control, HeldRight, Inner, MAX_CONNECTIONS,
    MAX_CONNECTIONS_PER_PID, Mutex, Origin, Owner, Socket, Stage, State, lock,
};

/// The id of the wakeup message: 0, with no body, as WindowServer sends it (1,159 of them in a recording).
const WAKE_ID: MessageId = MessageId(0);

/// Why a connection could not be opened for a `NewConnectionPort`.
pub(super) enum OpenError {
    /// Over a limit: the request is refused.
    Limit(&'static str),
    /// The compositor cannot be reached.
    Unreachable(io::Error),
}

impl Inner {
    /// The control socket, connecting it if it is down and a connect did not fail within [`RECONNECT_DELAY`]. A socket
    /// that connected and was lost since is retried at once.
    pub(super) fn control_socket(self: &Arc<Self>) -> io::Result<Arc<Socket>> {
        let mut control = lock(&self.control);
        let Control {
            socket,
            last_attempt,
        } = &mut *control;
        if let Some(socket) = socket {
            return Ok(socket.clone());
        }
        if last_attempt.is_some_and(|at| at.elapsed() < self.config.reconnect_delay) {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "the compositor was unreachable a moment ago",
            ));
        }
        let stream = match UnixStream::connect(&self.config.socket) {
            Ok(stream) => stream,
            Err(error) => {
                *last_attempt = Some(Instant::now());
                return Err(error);
            }
        };
        *last_attempt = None;
        let opened = Arc::new(Socket {
            writer: Mutex::new(stream),
        });
        tracing::info!(path = %AsRef::<Path>::as_ref(&self.config.socket).display(), "opened the control socket");
        *socket = Some(opened.clone());
        drop(control);
        self.start_reader(Origin::Control, &opened);
        Ok(opened)
    }

    /// Open a socket for a new connection and file it under a new number, `Opening` until its port exists.
    pub(super) fn open_connection(
        &self,
        state: &mut State,
        pid: Pid,
    ) -> Result<(Origin, Arc<Socket>), OpenError> {
        if state.connections.len() >= MAX_CONNECTIONS {
            return Err(OpenError::Limit("too many connections"));
        }
        let of_pid = state
            .connections
            .values()
            .filter(|conn| conn.pid == pid)
            .count();
        if of_pid >= MAX_CONNECTIONS_PER_PID {
            return Err(OpenError::Limit("too many connections for one process"));
        }
        let stream = UnixStream::connect(&self.config.socket).map_err(OpenError::Unreachable)?;
        let socket = Arc::new(Socket {
            writer: Mutex::new(stream),
        });
        state.next_connection += 1;
        let number = ConnectionNumber(state.next_connection);
        state.connections.insert(
            number,
            Connection {
                socket: socket.clone(),
                pid,
                stage: Stage::Opening,
                port: None,
                notify: None,
                handles: FxHashSet::default(),
                memory: super::memory::Objects::default(),
            },
        );
        tracing::info!(connection = %number, %pid, "opened a socket for a connection");
        Ok((Origin::Connection(number), socket))
    }

    /// Start the thread that reads the compositor's frames from `socket`. A thread that cannot be started leaves the
    /// socket with nobody to read it, which the relay cannot go on with: the socket is closed and the relay stops.
    pub(super) fn start_reader(self: &Arc<Self>, origin: Origin, socket: &Arc<Socket>) {
        let stream = lock(&socket.writer).try_clone();
        let name = match origin {
            Origin::Control => "sugarplum-relay-control".to_owned(),
            Origin::Connection(id) => format!("sugarplum-relay-conn-{id}"),
        };
        let inner = self.clone();
        let reading = socket.clone();
        let started = stream.and_then(|stream| {
            thread::Builder::new()
                .name(name)
                .spawn(move || inner.read_loop(origin, &reading, stream))
                .map(|_| ())
        });
        if let Err(error) = started {
            self.socket_lost(origin, socket, "its reader could not be started");
            self.fatal(format!("could not start a socket reader: {error}"));
        }
    }

    fn read_loop(self: &Arc<Self>, origin: Origin, socket: &Arc<Socket>, mut stream: UnixStream) {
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
                            Ok(Some(packet)) => {
                                // A frame that is not one of ours, or does not decode, means the stream cannot be
                                // trusted past it: the socket is closed.
                                if packet.frame.magic.get() != MAGIC || packet.message.is_err() {
                                    tracing::warn!(
                                        ?origin,
                                        "closing a socket after a frame that does not decode"
                                    );
                                    break 'read;
                                }
                                self.on_packet(origin, socket, packet);
                            }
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
        self.socket_lost(origin, socket, "the compositor closed it or it broke");
    }

    fn on_packet(
        self: &Arc<Self>,
        origin: Origin,
        socket: &Arc<Socket>,
        packet: Packet<ServerMessage>,
    ) {
        match packet.message {
            Ok(ServerMessage::MachReply { token, .. }) => match self.take_pending(origin, token) {
                Some(pending) => self.complete(pending, Completion::Reply(&packet.payload)),
                None => self.warn_once(origin, "reply to no request", &token),
            },
            Ok(ServerMessage::MachMemoryCreate {
                handle,
                size,
                access,
            }) => self.memory_create(origin, handle, size, access),
            Ok(ServerMessage::MachMemoryWrite { handle, offset, .. }) => {
                self.memory_write(origin, handle, offset, &packet.payload);
            }
            Ok(ServerMessage::MachMemoryRead {
                handle,
                offset,
                len,
                token,
            }) => self.memory_read(origin, socket, handle, offset, len, token),
            Ok(ServerMessage::MachMemoryDestroy { handle }) => self.memory_destroy(origin, handle),
            Ok(ServerMessage::MachWake { port }) => self.wake(origin, port),
            Ok(ServerMessage::MachSignal { port }) => self.signal(origin, port),
            Ok(ServerMessage::MachFrontApp { psn, token }) => {
                self.report_front_app(origin, socket, psn, token);
            }
            Ok(other) => tracing::debug!(?origin, "ignoring {other:?}"),
            Err(error) => tracing::debug!(?origin, %error, "ignoring a frame"),
        }
    }

    /// The compositor asks to wake a client: send the bare id-0 message to the send right held under `port`. Only
    /// a send right this connection holds can be woken (the event port its `NewConnectionPort` carried); any other
    /// handle, and every handle named on the control socket, is refused and changes nothing. The send never waits: a full
    /// queue means a wakeup is already pending, and a dead port means the client is gone, so neither is an error.
    fn wake(self: &Arc<Self>, origin: Origin, port: PortHandle) {
        let Origin::Connection(number) = origin else {
            self.warn_once(origin, "a wake on the control socket", &port);
            return;
        };
        // The right is used under the lock: a connection that closes meanwhile cannot free it and let its name be
        // reused by another port before the send. The send itself does not block.
        let sent = {
            let state = lock(&self.state);
            let owned = state
                .connections
                .get(&number)
                .is_some_and(|conn| conn.handles.contains(&port));
            match state.handles.get(port) {
                Some(HeldRight::Send(right)) if owned => {
                    Ok(kernel::try_wake(right.name(), WAKE_ID))
                }
                _ => Err(()),
            }
        };
        match sent {
            Ok(Ok(())) => tracing::debug!(connection = %number, %port, "woke a client"),
            Ok(Err(error)) if error.is_send_timeout() => {
                tracing::debug!(connection = %number, %port, "a wakeup is already pending");
            }
            Ok(Err(error)) if error.is_dead_destination() => {
                tracing::debug!(connection = %number, %port, "the client's event port is gone");
            }
            Ok(Err(error)) => {
                tracing::warn!(%error, connection = %number, %port, "a wakeup could not be sent");
            }
            Err(()) => self.warn_once(
                origin,
                "a wake of a handle that is not a send right of this connection",
                &port,
            ),
        }
    }

    /// The compositor asks to signal the semaphore a client sent, whose right is held under `port`: signal it and release
    /// the right. Only a send right this connection holds can be named; any other handle, and every handle named on the
    /// control socket, is refused and changes nothing. A semaphore that is gone means the client is, which is no error.
    fn signal(&self, origin: Origin, port: PortHandle) {
        let Origin::Connection(number) = origin else {
            self.warn_once(origin, "a signal on the control socket", &port);
            return;
        };
        // The right leaves both tables under one lock, so the handle is freed once: a second signal, or the
        // connection closing meanwhile, no longer finds it.
        let taken = {
            let mut state = lock(&self.state);
            let State {
                handles,
                connections,
                ..
            } = &mut *state;
            connections.get_mut(&number).and_then(|conn| {
                let held = matches!(handles.get(port), Some(HeldRight::Send(_)));
                if held && conn.handles.remove(&port) {
                    handles.remove(port)
                } else {
                    None
                }
            })
        };
        let Some(HeldRight::Send(right)) = taken else {
            self.warn_once(
                origin,
                "a signal of a handle that is not a send right of this connection",
                &port,
            );
            return;
        };
        // `right` is owned here, so its name stays valid through the call, and it is released when this returns.
        match kernel::signal_semaphore(&right) {
            Ok(()) => {
                tracing::debug!(connection = %number, %port, "signalled a client's semaphore");
            }
            Err(error) if error.is_dead_semaphore() => {
                tracing::debug!(connection = %number, %port, "the client's semaphore is gone");
            }
            Err(error) => {
                tracing::warn!(%error, connection = %number, %port, "a semaphore could not be signalled");
            }
        }
    }

    /// A socket is gone, from either side: close it and everything that hung on it. Safe to call more than once.
    pub(super) fn socket_lost(self: &Arc<Self>, origin: Origin, socket: &Arc<Socket>, why: &str) {
        match origin {
            Origin::Connection(number) => self.close_connection(number, why),
            Origin::Control => {
                {
                    let mut control = lock(&self.control);
                    if !control
                        .socket
                        .as_ref()
                        .is_some_and(|up| Arc::ptr_eq(up, socket))
                    {
                        return;
                    }
                    control.socket = None;
                }
                let _ = lock(&socket.writer).shutdown(std::net::Shutdown::Both);
                let pending = {
                    let mut state = lock(&self.state);
                    // The session-wide memory objects go with the socket that made them.
                    state.control_memory.clear();
                    Self::drain_pending(&mut state, Origin::Control)
                };
                tracing::info!(why, answered = pending.len(), "the control socket closed");
                for request in pending {
                    self.complete(request, Completion::ServerDied);
                }
            }
        }
    }

    /// Close a connection whole: its socket, its ports, the rights kept for it and its memory objects, and answer
    /// every request still pending on it. Safe to call more than once.
    pub(super) fn close_connection(self: &Arc<Self>, number: ConnectionNumber, why: &str) {
        let (conn, pending) = {
            let mut state = lock(&self.state);
            let Some(mut conn) = state.connections.remove(&number) else {
                return;
            };
            for port in conn.port.iter().chain(&conn.notify) {
                state.ports.remove(&port.name());
            }
            state.refusals.retain(|(scope, _)| *scope != Some(number));
            for handle in conn.handles.drain() {
                state.handles.remove(handle);
            }
            let pending = Self::drain_pending(&mut state, Origin::Connection(number));
            (conn, pending)
        };
        let _ = lock(&conn.socket.writer).shutdown(std::net::Shutdown::Both);
        for port in conn.port.iter().chain(&conn.notify) {
            tracing::info!(connection = %number, port = %port.name(), "destroying a port");
        }
        tracing::info!(connection = %number, why, answered = pending.len(), "closed a connection");
        // The ports, the memory objects and the socket are released as `conn` goes out of scope, after the pending
        // requests are answered.
        for request in pending {
            self.complete(request, Completion::ServerDied);
        }
        drop(conn);
    }

    /// The connection port of a connection, made the first time it is needed with the port that gets its no-senders
    /// notification.
    pub(super) fn connection_port<'a>(
        &self,
        state: &'a mut State,
        number: ConnectionNumber,
    ) -> Option<&'a ReceiveRight> {
        let State {
            connections, ports, ..
        } = state;
        let conn = connections.get_mut(&number)?;
        if conn.port.is_none() {
            let made =
                (|| -> Result<(ReceiveRight, ReceiveRight), sugarplum_sys::mach::MachError> {
                    let port = ReceiveRight::allocate()?;
                    let notify = ReceiveRight::allocate()?;
                    self.set.add(&port)?;
                    self.set.add(&notify)?;
                    Ok((port, notify))
                })();
            let (port, notify) = match made {
                Ok(pair) => pair,
                Err(error) => {
                    tracing::error!(%error, connection = %number, "could not create a connection port");
                    return None;
                }
            };
            if let Err(error) = port.request_no_senders(&notify) {
                tracing::warn!(%error, connection = %number, "no-senders notification is unavailable; the connection ends with its socket");
            }
            ports.insert(port.name(), Owner::Connection(number));
            ports.insert(notify.name(), Owner::Notify(number));
            tracing::info!(connection = %number, port = %port.name(), notify = %notify.name(), "created a connection port");
            conn.port = Some(port);
            conn.notify = Some(notify);
        }
        conn.port.as_ref()
    }
}
