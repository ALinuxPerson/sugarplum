//! The relay's ports and sockets, and the one rule that keeps them from leaking: **every port right and every
//! out-of-line region the relay holds is owned by exactly one Rust value whose `Drop` releases it.** Nothing is
//! released by hand and no code path can forget one. A reply right that is dropped unanswered wakes its client (the
//! kernel sends the send-once notification, which Apple's MIG stubs take as an error reply), so a request that is
//! refused, abandoned or lost never leaves a client waiting.
//!
//! - One **service port** per name in [`SERVICE_NAMES`], from `bootstrap_check_in`. Requests for sessions arrive here.
//! - One **session port**, allocated at start. Everything else a client needs before it has a connection arrives here.
//! - One **connection port** per client connection, made when the compositor's reply to `NewConnectionPort` first
//!   names [`PortHandle::CONNECTION`], with a second port that receives its no-senders notification.
//! - A **control socket** to the compositor, opened on first use and again after it is lost (a failed
//!   connect is not retried within [`RECONNECT_DELAY`]), carries what arrives on the service and session ports.
//! - One **socket per connection**. A `NewConnectionPort` request on the session port is forwarded on a socket opened
//!   for it, so the compositor sees the client as an ordinary client with its own connection, and what arrives on that
//!   connection's port follows on the same socket. A connection is `Opening` until the reply that creates its port
//!   has been sent and `Open` after; if the compositor refuses, or the reply cannot be sent, the connection is torn
//!   down whole (socket, ports, handles, pending requests).
//!
//! The compositor can also wake a client: [`MachWake`](sugarplum_protocol::ServerMessage::MachWake) on a connection's socket makes
//! the relay send the bare id-0 wakeup message to the event port that connection's `NewConnectionPort` carried. A connection can
//! name only a send right it holds; anything else, and any wake on the control socket, is refused.
//!
//! Under the same rule, [`MachSignal`](sugarplum_protocol::ServerMessage::MachSignal) signals a semaphore a client sent and waits
//! on. That right is used once: the relay takes it out of the handle table first, and releases it whatever the signal's result.
//!
//! The compositor has the relay tell LaunchServices which app is in front
//! ([`MachFrontApp`](sugarplum_protocol::ServerMessage::MachFrontApp) on the control socket). That call can block, so it has a
//! thread of its own.
//!
//! Receiving is one thread on a port set; each socket has a thread that reads replies. A reply is sent without
//! waiting (a client that does not read its reply port never delays another), and a socket that closes answers every
//! request still pending on it with `MIG_SERVER_DIED`.
//!
//! The compositor trusts the pid in a forwarded frame from any peer of its socket, as it always has for the socket
//! protocol; the relay stamps the sender's audit-token pid, and that is the only check there is.

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rustc_hash::{FxHashMap, FxHashSet};
use sugarplum_mig::handshake::NewConnectionPort;
use sugarplum_mig::message::{self, EncodeError, MigError};
use sugarplum_mig::routine::RequestMessage;
use sugarplum_models::paths::DarlingPath;
use sugarplum_models::{MessageId, Pid, PortHandle, PortKind, Seq};
use sugarplum_protocol::mach::MAX_PAYLOAD_LEN;
use sugarplum_protocol::{ClientMessage, Encode, FRAME_LEN, Header};
use sugarplum_sys::mach::{
    self as kernel, Descriptor, DescriptorKind, MachError, NOTIFY_NO_SENDERS, PortName, PortSet,
    ReceiveRight, ReceivedMessage, ReplyRight, RightKind, SendOnceRight, SendRight,
};

use crate::handles::HandleTable;

mod connection;
mod front_app;
mod memory;
mod pending;

use connection::OpenError;
use front_app::FrontAppReport;
pub use front_app::TellFrontApp;

/// The bootstrap names the relay serves. Big Sur's SkyLight looks up `com.apple.windowserver.active`;
/// add `com.apple.windowserver` here (and to the launchd job's `MachServices`) if a run shows a client
/// looking it up.
pub const SERVICE_NAMES: &[&str] = &["com.apple.windowserver.active"];

// The payload format is the x86_64 and arm64 layout of a Mach message, little-endian.
const _: () = assert!(cfg!(target_endian = "little"));

/// How often the receive loop looks at the stop flag.
const POLL: Duration = Duration::from_millis(100);

/// The least time between two attempts to reach a compositor that is not there. A request that arrives sooner is
/// answered with `MIG_SERVER_DIED` at once.
pub const RECONNECT_DELAY: Duration = Duration::from_millis(250);

/// How many connections one client process may have open at once. The recordings show one per process (`NewConnectionPort`
/// once for each of the nine processes of a session); this is more than ten times that.
pub const MAX_CONNECTIONS_PER_PID: usize = 32;

/// How many connections the relay has open at once, in all. More than ten times the nine processes of a recorded
/// session each have, with a few helpers.
pub const MAX_CONNECTIONS: usize = 512;

/// Why the relay could not start or stopped.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A Mach call failed.
    #[error(transparent)]
    Mach(#[from] MachError),
    /// A socket call failed.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// Something the relay cannot go on without failed: it stops, so that launchd starts it again.
    #[error("fatal: {0}")]
    Fatal(String),
}

/// What the relay is told at start.
#[derive(Clone, Debug)]
pub struct Config {
    /// The compositor's socket.
    pub socket: DarlingPath,
    /// The least time between two attempts to reach a compositor that is not there.
    pub reconnect_delay: Duration,
}

impl Config {
    /// The configuration for the compositor's `socket`, with the [`RECONNECT_DELAY`] of production.
    #[must_use]
    pub const fn new(socket: DarlingPath) -> Self {
        Self {
            socket,
            reconnect_delay: RECONNECT_DELAY,
        }
    }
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

/// A right the relay holds for the server to name in a reply.
#[derive(Debug)]
enum HeldRight {
    Send(SendRight),
    Once(SendOnceRight),
}

/// Where a connection is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The socket is open and `NewConnectionPort` is forwarded; the connection port does not exist yet.
    Opening,
    /// The port exists and the reply that names it has been sent.
    Open,
}

struct Connection {
    socket: Arc<Socket>,
    pid: Pid,
    stage: Stage,
    port: Option<ReceiveRight>,
    notify: Option<ReceiveRight>,
    /// Handles of rights received on this connection's behalf, released when it closes or the server moves them out.
    handles: FxHashSet<PortHandle>,
    /// The memory objects made on this connection's socket.
    memory: memory::Objects,
}

/// A request that has been forwarded and waits for its reply, which it owns the right to send.
struct Pending {
    reply: ReplyRight,
    origin: Origin,
    id: MessageId,
    /// The handles made for this request on the service or session port, released when it is answered.
    transient: Vec<PortHandle>,
}

#[derive(Default)]
struct State {
    handles: HandleTable<HeldRight>,
    control_memory: memory::Objects,
    connections: FxHashMap<ConnectionNumber, Connection>,
    ports: FxHashMap<PortName, Owner>,
    pending: FxHashMap<Seq, Pending>,
    next_token: u32,
    next_connection: u64,
    /// Refusals already logged at `warn`, by connection (`None` for the control side) and kind: the rest are `debug`.
    refusals: FxHashSet<(Option<ConnectionNumber>, &'static str)>,
}

/// The control socket, if it is up, and when the relay last tried to bring it up.
#[derive(Default)]
struct Control {
    socket: Option<Arc<Socket>>,
    last_attempt: Option<Instant>,
}

struct Inner {
    config: Config,
    set: PortSet,
    session: ReceiveRight,
    /// The service ports, kept so that they live as long as the relay.
    _services: Vec<ReceiveRight>,
    state: Mutex<State>,
    control: Mutex<Control>,
    /// The front app reports for the thread that tells LaunchServices.
    front_app: Sender<FrontAppReport>,
    stop: AtomicBool,
    fatal: Mutex<Option<String>>,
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
    /// session port of its own. `tell` is called, one call at a time, when another app comes to the front.
    ///
    /// # Errors
    ///
    /// Returns an error if the ports cannot be allocated or the thread that calls `tell` cannot be started.
    pub fn new(
        config: Config,
        services: Vec<ReceiveRight>,
        tell: TellFrontApp,
    ) -> Result<Self, Error> {
        let set = PortSet::allocate()?;
        let session = ReceiveRight::allocate()?;
        set.add(&session)?;
        let mut state = State::default();
        state.ports.insert(session.name(), Owner::Session);
        tracing::info!(session = %session.name(), set = %set.name(), "created the session port and the port set");
        for service in &services {
            set.add(service)?;
            state.ports.insert(service.name(), Owner::Service);
            tracing::info!(port = %service.name(), "serving a service port");
        }
        Ok(Self {
            inner: Arc::new(Inner {
                config,
                set,
                session,
                _services: services,
                state: Mutex::new(state),
                control: Mutex::new(Control::default()),
                front_app: front_app::start(tell)?,
                stop: AtomicBool::new(false),
                fatal: Mutex::new(None),
            }),
        })
    }

    /// The session port's name, which clients get a send right to from `GetSessionPort`.
    #[must_use]
    pub fn session_port(&self) -> PortName {
        self.inner.session.name()
    }

    /// Ask [`Relay::run`] to return, within a tenth of a second.
    pub fn stop(&self) {
        self.inner.stop.store(true, Ordering::SeqCst);
    }

    /// Receive and forward messages until [`Relay::stop`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::Fatal`] if something the relay cannot go on without failed (a reader thread that cannot be
    /// started). Receive errors are logged and retried.
    pub fn run(&self) -> Result<(), Error> {
        let inner = &self.inner;
        // Connect the control socket now so a missing compositor shows in the log at start; a request retries when it
        // is down.
        if let Err(error) = inner.control_socket() {
            tracing::warn!(%error, path = %AsRef::<Path>::as_ref(&inner.config.socket).display(), "the compositor is not reachable yet");
        }
        while !inner.stop.load(Ordering::SeqCst) {
            match kernel::receive(&inner.set, Some(POLL)) {
                Ok(received) => inner.handle_received(received),
                Err(MachError::TimedOut) => {}
                Err(error) => {
                    tracing::error!(%error, "receive failed");
                    thread::sleep(POLL);
                }
            }
        }
        inner.shutdown();
        match lock(&inner.fatal).take() {
            Some(reason) => Err(Error::Fatal(reason)),
            None => Ok(()),
        }
    }
}

impl Inner {
    /// Stop the relay for a reason it cannot recover from: [`Relay::run`] returns the error and the process exits
    /// nonzero.
    fn fatal(&self, reason: String) {
        tracing::error!(%reason, "fatal relay error");
        lock(&self.fatal).get_or_insert(reason);
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Log a refusal at `warn` the first time for this connection and kind, and at `debug` after.
    fn refusal(
        &self,
        scope: Option<ConnectionNumber>,
        kind: &'static str,
        id: MessageId,
        pid: Pid,
    ) {
        let first = lock(&self.state).refusals.insert((scope, kind));
        if first {
            tracing::warn!(%id, %pid, ?scope, kind, "refused a request");
        } else {
            tracing::debug!(%id, %pid, ?scope, kind, "refused a request");
        }
    }

    /// Log something the compositor or a peer can make happen over and over: the first time for this socket and kind at
    /// `warn`, the rest at `debug`.
    fn warn_once(&self, origin: Origin, kind: &'static str, detail: &dyn std::fmt::Display) {
        let scope = match origin {
            Origin::Control => None,
            Origin::Connection(number) => Some(number),
        };
        if lock(&self.state).refusals.insert((scope, kind)) {
            tracing::warn!(?origin, kind, %detail, "relay refused or failed something");
        } else {
            tracing::debug!(?origin, kind, %detail, "relay refused or failed something");
        }
    }

    /// Route one received message by the port it arrived on. Whatever is not forwarded is dropped, which releases
    /// its rights and regions and, for a reply right, wakes the client.
    fn handle_received(self: &Arc<Self>, message: ReceivedMessage) {
        let local = message.destination();
        let id = message.id();
        let owner = lock(&self.state).ports.get(&local).copied();
        match owner {
            None => tracing::debug!(port = %local, id = id.0, "message for a port that is gone"),
            Some(Owner::Notify(connection)) if id == NOTIFY_NO_SENDERS => {
                self.close_connection(connection, "its port has no senders");
            }
            Some(Owner::Notify(connection)) => {
                tracing::debug!(%connection, id = id.0, "ignoring a notification");
            }
            Some(Owner::Service) => self.forward(PortKind::Service, local, message),
            Some(Owner::Session) => self.forward(PortKind::Session, local, message),
            Some(Owner::Connection(_)) => self.forward(PortKind::Connection, local, message),
        }
    }

    /// What is wrong with a request before anything is taken out of it, if anything: too big, or carrying something
    /// the relay does not carry.
    fn precheck(message: &ReceivedMessage) -> Option<&'static str> {
        let mut total = message.size();
        for index in 0..message.descriptor_count() {
            match message.descriptor_kind(index) {
                Ok(DescriptorKind::Port {
                    right: RightKind::Receive,
                }) => return Some("a receive right"),
                Ok(DescriptorKind::Port { .. } | DescriptorKind::NoPort) => {}
                Ok(DescriptorKind::Region { size }) => total = total.saturating_add(size),
                Ok(DescriptorKind::Unsupported(_)) => return Some("an unsupported descriptor"),
                Err(_) => return Some("a malformed descriptor"),
            }
        }
        (total > MAX_PAYLOAD_LEN).then_some("a request over the payload limit")
    }

    /// Turn a request into a payload and send it to the compositor on the right socket.
    fn forward(self: &Arc<Self>, kind: PortKind, local: PortName, mut message: ReceivedMessage) {
        let id = message.id();
        let pid = message.pid();
        // A request whose id has no reply id is no routine: it gets no answer and is dropped with what it carries.
        if id.checked_reply().is_none() {
            self.refusal(None, "an impossible message id", id, pid);
            return;
        }
        let reply = message.take_reply();
        if let Some(reason) = Self::precheck(&message) {
            self.refusal(None, reason, id, pid);
            self.answer_error(reply, id, MigError::BadArguments);
            return;
        }
        let creates = kind == PortKind::Session && id == NewConnectionPort::ID;
        if creates && reply.is_none() {
            self.refusal(None, "NewConnectionPort without a reply port", id, pid);
            return;
        }
        let raw = message.bytes().to_vec();
        // Both callbacks take descriptors out of the message, one after the other.
        let message = std::cell::RefCell::new(message);
        let mut acquired = Vec::new();
        // The control socket is found before the state is locked: bringing it up starts a reader thread, which may need
        // the state to give up if it cannot be started.
        let control = (kind == PortKind::Service || (kind == PortKind::Session && !creates))
            .then(|| self.control_socket());
        let mut state = lock(&self.state);
        // Where the request goes, decided under the lock that registers it, so that a connection that closes
        // meanwhile cannot strand its reply right.
        let target = match kind {
            PortKind::Connection => match state.ports.get(&local) {
                Some(&Owner::Connection(number)) => state
                    .connections
                    .get(&number)
                    .map(|conn| (Origin::Connection(number), conn.socket.clone())),
                _ => None,
            },
            PortKind::Session if creates => match self.open_connection(&mut state, pid) {
                Ok(target) => Some(target),
                Err(OpenError::Limit(why)) => {
                    drop(state);
                    self.refusal(None, why, id, pid);
                    self.answer_error(reply, id, MigError::BadArguments);
                    return;
                }
                Err(OpenError::Unreachable(error)) => {
                    drop(state);
                    tracing::warn!(%error, %pid, "no socket for a new connection");
                    self.answer_error(reply, id, MigError::ServerDied);
                    return;
                }
            },
            _ => control
                .and_then(Result::ok)
                .map(|socket| (Origin::Control, socket)),
        };
        let Some((origin, socket)) = target else {
            drop(state);
            tracing::debug!(%id, port = ?kind, %pid, "no socket to the compositor");
            self.answer_error(reply, id, MigError::ServerDied);
            return;
        };

        // Rights and regions become handles and blob bytes. A refusal fails the whole message.
        let encoded = message::encode_request(
            &raw,
            |index, _, _| match message.borrow_mut().take_descriptor(index) {
                Ok(Descriptor::Send(right)) => state
                    .handles
                    .insert(HeldRight::Send(right))
                    .ok_or("the handle table is full")
                    .inspect(|&handle| acquired.push(handle)),
                Ok(Descriptor::SendOnce(right)) => state
                    .handles
                    .insert(HeldRight::Once(right))
                    .ok_or("the handle table is full")
                    .inspect(|&handle| acquired.push(handle)),
                Ok(Descriptor::NoPort) => Ok(PortHandle::NULL),
                Ok(Descriptor::Receive(_) | Descriptor::Region(_)) | Err(_) => {
                    Err("a descriptor that cannot be carried")
                }
            },
            |index, _, _| match message.borrow_mut().take_descriptor(index) {
                Ok(Descriptor::Region(region)) => Ok(region.to_vec()),
                Ok(Descriptor::NoPort) => Ok(Vec::new()),
                _ => Err("a descriptor that cannot be carried"),
            },
        );
        let payload = match encoded {
            Ok(payload) if payload.len() <= MAX_PAYLOAD_LEN => payload,
            other => {
                let why = match other {
                    Ok(_) => "a payload over the limit",
                    Err(EncodeError::Refused(why)) => why,
                    Err(EncodeError::Message(_)) => "a message that does not decode",
                };
                for handle in &acquired {
                    state.handles.remove(*handle);
                }
                if let Origin::Connection(number) = origin
                    && creates
                {
                    drop(state);
                    self.close_connection(number, "its first request could not be forwarded");
                } else {
                    drop(state);
                }
                self.refusal(None, why, id, pid);
                self.answer_error(reply, id, MigError::BadArguments);
                return;
            }
        };
        // The handles belong to the connection when the request was made on one (or created it), and to the request
        // when it was made on the service or session port.
        let mut transient = Vec::new();
        match origin {
            Origin::Connection(number) => {
                if let Some(conn) = state.connections.get_mut(&number) {
                    conn.handles.extend(acquired.iter().copied());
                }
            }
            Origin::Control => transient = acquired,
        }
        let token = match reply {
            Some(reply) => {
                let token = Self::next_token(&mut state);
                // The control socket may have been lost since it was found: its loss drains the pending requests, and
                // one registered after that would wait for ever.
                if origin == Origin::Control
                    && !lock(&self.control)
                        .socket
                        .as_ref()
                        .is_some_and(|up| Arc::ptr_eq(up, &socket))
                {
                    drop(state);
                    for handle in transient {
                        lock(&self.state).handles.remove(handle);
                    }
                    self.answer_error(Some(reply), id, MigError::ServerDied);
                    return;
                }
                state.pending.insert(
                    token,
                    Pending {
                        reply,
                        origin,
                        id,
                        transient,
                    },
                );
                token
            }
            None => {
                // Nothing will be answered: the handles live as long as the request did, which is over.
                for handle in transient {
                    state.handles.remove(handle);
                }
                Seq::default()
            }
        };
        drop(state);
        let Ok(len) = u32::try_from(payload.len()) else {
            return;
        };
        tracing::debug!(
            direction = "request", port = ?kind, %id, size = raw.len(), token = %token, %pid, ?origin, "forwarding"
        );
        let frame: [u8; FRAME_LEN] = ClientMessage::MachRequest {
            port: kind,
            msgh_id: id,
            len,
        }
        .encode(Header { pid, seq: token })
        .into();
        let written = {
            let mut writer = lock(&socket.writer);
            writer
                .write_all(&frame)
                .and_then(|()| writer.write_all(&payload))
        };
        match written {
            Ok(()) => {
                if creates && matches!(origin, Origin::Connection(_)) {
                    self.start_reader(origin, &socket);
                }
            }
            Err(error) => {
                tracing::warn!(%error, ?origin, %id, "write to the compositor failed");
                self.socket_lost(origin, &socket, "a write failed");
            }
        }
    }

    fn next_token(state: &mut State) -> Seq {
        let mut token = state.next_token;
        loop {
            token = token.wrapping_add(1).max(1);
            if !state.pending.contains_key(&Seq(token)) {
                break;
            }
        }
        state.next_token = token;
        Seq(token)
    }

    /// Stop the relay's work and give back everything it holds.
    fn shutdown(self: &Arc<Self>) {
        let ids: Vec<ConnectionNumber> = lock(&self.state).connections.keys().copied().collect();
        for id in ids {
            self.close_connection(id, "the relay stopped");
        }
        // Bound first: the lock must not be held while the socket's loss takes it.
        let control = lock(&self.control).socket.clone();
        if let Some(socket) = control {
            self.socket_lost(Origin::Control, &socket, "the relay stopped");
        }
        tracing::info!("relay stopped");
    }
}
