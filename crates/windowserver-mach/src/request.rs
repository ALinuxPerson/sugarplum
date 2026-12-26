//! The Mach requests the relay forwards, each decoded and handed to its handler.
//!
//! `sugarplum-skylight-protocol` validates each request the way the server's stubs do and decodes the routines that
//! are written; this crate decides what to answer from the session state. A routine that is valid but
//! not written yet is answered `MIG_BAD_ID`, which makes the client's stub fail cleanly, and is logged by
//! name at `info` the first time each routine reaches each connection, after that at `debug`.

use sugarplum_ipc::ServerMessage;
use sugarplum_models::{ConnectionId, MessageId, Pid, PortKind, Seq};
use sugarplum_skylight_protocol::handshake::NewConnectionPort;
use sugarplum_skylight_protocol::message::{MigError, error_reply};
use sugarplum_skylight_protocol::request::{self, Call, Rejection};
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage, routine_by_id};
use sugarplum_skylight_protocol::session::{InitialEnableOfDisplayUpdates, StatusReply};
use sugarplum_skylight_protocol::window::{WordsReply, WordsRoutine};
use sugarplum_windowserver_base::Backings;

use crate::{
    MachWindowServer, Outgoing, backing, connection, handshake, session, spaces, status_bar, window,
};

/// A handler's answer: a reply payload, nothing for a routine that has no reply, or the error the error reply
/// carries.
pub(crate) type Answer = Result<Option<Vec<u8>>, MigError>;

/// How a routine was answered, for the log line the exploratory run reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display)]
#[display(rename_all = "lowercase")]
pub(crate) enum Outcome {
    /// From the server's own state, or by an action on it.
    Answered,
    /// Kept on the connection, to drive events later.
    Stored,
    /// A stand-in: the content is not known yet.
    Provisional,
    /// Not written yet.
    Unhandled,
}

impl Outcome {
    const fn of(call: &Call) -> Self {
        match call {
            Call::GetSessionPort(_)
            | Call::GetCoreGraphicsServerVersion(_)
            | Call::NewConnectionPort(_)
            | Call::ConnectionGetPidAndVersion(_)
            | Call::SetFrontProcess(_)
            | Call::GetAppearanceTheme(_)
            | Call::GetSystemUIHasRTLDirection(_)
            | Call::ServerMightHaveAcceleration(_)
            | Call::GetSpaceManagementMode(_)
            | Call::GetDockRectWithReason(_)
            | Call::GetWindowServerTimebase(_)
            | Call::GetDebugOptions(_)
            | Call::GetDisplaySystemState(_)
            | Call::GetMenuBarAutohideEnabled(_)
            | Call::EventAppUnresponsiveStatus(_)
            | Call::InitialEnableOfDisplayUpdates(_) => Self::Answered,
            Call::SetProcessNotifyInterests(_)
            | Call::SetConnectionNotifyInterests(_)
            | Call::SetNotifications(_)
            | Call::SetGestureEventSubmask(_)
            | Call::EnableWindowModificationNotifications(_)
            | Call::EnableOcclusionNotifications(_)
            | Call::CreateApplication(_)
            | Call::SetUniversalOwner(_)
            | Call::SetDockRectWithReason(_)
            | Call::Surface(_) => Self::Stored,
            Call::GetEventShmem(_)
            | Call::GetDisplayShmem(_)
            | Call::GetRealtimeDisplayInfoShmem(_)
            | Call::SessionDeathWatchPort(_)
            | Call::GetDevices(_) => Self::Provisional,
            Call::Window(call) => window::outcome(call),
            Call::Connection(call) => connection::outcome(call),
            Call::Spaces(call) => spaces::outcome(call),
            Call::Backing(call) => backing::outcome(call),
            Call::PostBroadcastNotification(_) => Self::Answered,
            Call::StatusBar(call) => status_bar::outcome(call),
            Call::Unhandled(_) => Self::Unhandled,
        }
    }
}

/// The answer that carries a reply.
pub(crate) const fn reply(bytes: Vec<u8>) -> Answer {
    Ok(Some(bytes))
}

/// The answer of a routine whose reply is a success status and `N` words.
pub(crate) fn words<R: WordsRoutine, const N: usize>(words: [u32; N]) -> Answer {
    reply(ReplyMessage::encode(&WordsReply::<R, N>::new(words)))
}

/// The reply of a routine that returns only a status, success.
pub(crate) fn done<R: RequestMessage>() -> Answer {
    Ok(Some(ReplyMessage::encode(&StatusReply::<R>::success())))
}

impl<B: Backings> MachWindowServer<B> {
    /// Handle a Mach request the relay forwarded on `client`'s socket. `payload` holds the message and its
    /// out-of-line blob. The reply, if the request has a `token`, is in the returned effects.
    pub(crate) fn mach_request(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        token: Option<Seq>,
        port: PortKind,
        msgh_id: MessageId,
        payload: &[u8],
    ) -> Outgoing {
        let mut fx = Outgoing::default();
        // An id whose reply id overflows is no routine and gets no reply (none can be built).
        if msgh_id.checked_reply().is_none() {
            tracing::debug!(
                id = msgh_id.0,
                pid = pid.0,
                "Mach request with an impossible message id dropped"
            );
            return fx;
        }
        // Only `NewConnectionPort` comes on the session port on an app's own socket.
        if port == PortKind::Service
            || (port == PortKind::Session && msgh_id != NewConnectionPort::ID)
        {
            self.front_reports.note_relay(client);
        }
        let answer = self.mach_answer(client, pid, port, msgh_id, payload, &mut fx);
        let reply = match answer {
            Ok(Some(reply)) => reply,
            Ok(None) => return fx,
            Err(error) => error_reply(msgh_id, error),
        };
        if let Some(token) = token {
            fx.send(
                client,
                ServerMessage::MachReply {
                    token,
                    payload: reply,
                },
            );
        }
        fx
    }

    fn mach_answer(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        port: PortKind,
        msgh_id: MessageId,
        payload: &[u8],
        fx: &mut Outgoing,
    ) -> Answer {
        let call = request::decode(port, msgh_id, payload).map_err(|rejection| {
            match rejection {
                Rejection::UnknownId(id) => {
                    peer_warn!(self, client, "unknown Mach message id", id = id.0, port = ?port, pid = pid.0, "unknown Mach message id");
                }
                other => {
                    peer_warn!(self, client, "refused a Mach request", %other, id = msgh_id.0, pid = pid.0, "refused a Mach request")
                }
            }
            rejection.error()
        })?;
        // The connection port is the client's own: only the process that bound it may use it.
        if port == PortKind::Connection && self.server.pid_of(client) != Some(pid) {
            peer_warn!(
                self,
                client,
                "connection port of another pid",
                id = msgh_id.0,
                pid = pid.0,
                "request on a connection port not bound to this pid"
            );
            return Err(MigError::BadArguments);
        }
        let outcome = Outcome::of(&call);
        // One line per request for the exploratory run's summary: first use, counts, and how each was answered.
        tracing::debug!(
            "mach routine={} id={} port={port:?} pid={} outcome={}",
            routine_by_id(msgh_id).map_or("?", |routine| routine.name),
            msgh_id,
            pid.0,
            outcome
        );
        if outcome == Outcome::Unhandled {
            let name = routine_by_id(msgh_id).map_or("?", |routine| routine.name);
            if self.clients.first_unhandled(client, msgh_id) {
                tracing::info!("unhandled routine={name} id={msgh_id} port={port:?} pid={pid}");
            } else {
                tracing::debug!("unhandled routine={name} id={msgh_id} port={port:?} pid={pid}");
            }
        }
        match call {
            Call::GetSessionPort(_) => handshake::session_port(),
            Call::GetCoreGraphicsServerVersion(_) => handshake::server_version(),
            Call::NewConnectionPort(new) => self.new_connection_port(client, pid, new).map(Some),
            Call::ConnectionGetPidAndVersion(ask) => {
                self.connection_get_pid_and_version(ask).map(Some)
            }
            Call::GetEventShmem(_) => self.event_pages(client, pid, fx),
            Call::GetDisplayShmem(_) => self.display_pages(client, pid, fx),
            Call::GetRealtimeDisplayInfoShmem(_) => self.realtime_display_info(client, pid, fx),
            Call::SetProcessNotifyInterests(set) => {
                self.set_process_interests(client, pid, set, fx)
            }
            Call::SetConnectionNotifyInterests(set) => {
                self.set_connection_interests(client, pid, set, fx)
            }
            Call::SetGestureEventSubmask(set) => self.set_gesture_mask(client, set),
            Call::EnableWindowModificationNotifications(switch) => {
                self.enable_window_modification(client, switch)
            }
            Call::EnableOcclusionNotifications(switch) => self.enable_occlusion(client, switch),
            Call::SetNotifications(set) => self.set_notifications(client, &set),
            Call::CreateApplication(app) => self.create_application(client, pid, app),
            Call::SetFrontProcess(front) => self.set_front_process(client, pid, &front, fx),
            Call::GetDockRectWithReason(_) => self.dock_rect(),
            Call::GetSpaceManagementMode(_) => session::space_management_mode(),
            Call::ServerMightHaveAcceleration(_) => session::acceleration(),
            Call::GetAppearanceTheme(_) => session::appearance_theme(),
            Call::GetSystemUIHasRTLDirection(_) => session::rtl_direction(),
            Call::GetWindowServerTimebase(_) => session::timebase(),
            Call::GetDebugOptions(_) => session::debug_options(),
            Call::SessionDeathWatchPort(_) => session::death_watch_port(),
            Call::GetDevices(_) => session::devices(),
            Call::GetDisplaySystemState(ask) => self.display_state(pid, ask),
            Call::Window(call) => self.window_call(client, pid, call, fx),
            Call::Connection(call) => self.connection_call(client, pid, call, fx),
            Call::Spaces(call) => self.space_call(client, pid, &call),
            Call::Backing(call) => self.backing_call(client, pid, call, fx),
            Call::SetUniversalOwner(_) => self.set_universal_owner(client),
            Call::GetMenuBarAutohideEnabled(_) => session::menu_bar_autohide(),
            Call::EventAppUnresponsiveStatus(ask) => self.unresponsive_status(ask),
            // This server shows windows from the start.
            Call::InitialEnableOfDisplayUpdates(_) => done::<InitialEnableOfDisplayUpdates>(),
            Call::Surface(call) => reply(self.surface_call(client, pid, call)),
            Call::SetDockRectWithReason(set) => self.set_dock_rect(client, set),
            Call::PostBroadcastNotification(post) => self.broadcast(client, post, fx),
            Call::StatusBar(call) => self.status_bar_call(&call),
            Call::Unhandled(_) => Err(MigError::BadId),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use sugarplum_ipc::ClientMessage;
    use sugarplum_models::{DesktopSize, PortHandle};
    use sugarplum_skylight_protocol::connection::SessionUser;
    use sugarplum_skylight_protocol::handshake::{ClientFlags, GetSessionPort};
    use sugarplum_skylight_protocol::message::{Message, MessageBuilder};
    use sugarplum_windowserver_base::{Config, WindowKey};

    use super::*;
    use crate::Delivery;

    pub(crate) struct NoPixels;

    impl Backings for NoPixels {
        fn map(&mut self, _: WindowKey) {}
        fn unmap(&mut self, _: WindowKey) {}
        fn store(&mut self, _: WindowKey, _: sugarplum_models::PixelSize, _: u32, _: &[u8]) {}
        fn pixels(&self, _: WindowKey) -> Option<&[u8]> {
            None
        }
    }

    pub(crate) fn server() -> MachWindowServer<NoPixels> {
        let config = Config {
            desktop: DesktopSize::new(1280, 800),
            scale: sugarplum_models::DisplayScale::default(),
            hotkeys: false,
        };
        MachWindowServer::new(config, SessionUser::default(), NoPixels)
    }

    /// Who sends a request, and the token that names its reply. A token of 0 stands for none.
    #[derive(Clone, Copy)]
    pub(crate) struct Sender {
        pid: Pid,
        token: Option<Seq>,
    }

    pub(crate) fn sender(pid: u32, token: u32) -> Sender {
        Sender {
            pid: Pid(pid),
            token: (token != 0).then_some(Seq(token)),
        }
    }

    pub(crate) fn new_connection(bundle: &str) -> Vec<u8> {
        RequestMessage::encode(&NewConnectionPort {
            event_port: PortHandle(3),
            bundle: bundle.into(),
            flags: ClientFlags([0, 0, 1]),
        })
    }

    /// Send a request and return the one reply payload, as the relay would receive it.
    pub(crate) fn call(
        server: &mut MachWindowServer<NoPixels>,
        client: ConnectionId,
        who: Sender,
        port: PortKind,
        payload: &[u8],
    ) -> Vec<u8> {
        let mut fx = effects(server, client, who, port, payload);
        let [Delivery { message, .. }] = &mut fx.deliveries[..] else {
            panic!("expected one reply, got {:?}", fx.deliveries);
        };
        let ServerMessage::MachReply { token, payload } = message else {
            panic!("expected a reply, got {message:?}");
        };
        assert_eq!(Some(*token), who.token);
        std::mem::take(payload)
    }

    /// The Mach reply that a delivery carries.
    pub(crate) fn reply_payload(delivery: &Delivery) -> &[u8] {
        let ServerMessage::MachReply { payload, .. } = &delivery.message else {
            panic!("expected a reply, got {delivery:?}");
        };
        payload
    }

    pub(crate) fn retcode(reply: &[u8]) -> i32 {
        i32::from_le_bytes(reply[32..36].try_into().unwrap())
    }

    pub(crate) fn code(error: MigError) -> i32 {
        error.into()
    }

    /// All the deliveries a Mach request leads to, in order.
    pub(crate) fn effects(
        server: &mut MachWindowServer<NoPixels>,
        client: ConnectionId,
        who: Sender,
        port: PortKind,
        payload: &[u8],
    ) -> Outgoing {
        let message = ClientMessage::MachRequest {
            pid: who.pid,
            token: who.token,
            port,
            msgh_id: Message::parse(payload).unwrap().header.id,
            payload: payload.to_vec(),
        };
        server.handle(client, message)
    }

    /// A client of pid `pid` on a new socket, connected as `NewConnectionPort` connects it.
    pub(crate) fn mach_client(server: &mut MachWindowServer<NoPixels>, pid: u32) -> ConnectionId {
        let socket = server.connect().unwrap();
        let _ = call(
            server,
            socket,
            sender(pid, 1),
            PortKind::Session,
            &new_connection("com.apple.calculator"),
        );
        socket
    }

    #[test]
    fn refused_requests_get_the_error_reply_with_the_right_id() {
        let mut server = server();
        let control = server.connect().unwrap();
        let reply = call(
            &mut server,
            control,
            sender(300, 5),
            PortKind::Session,
            &MessageBuilder::request(MessageId(40000)).build(),
        );
        assert_eq!((reply.len(), retcode(&reply)), (36, code(MigError::BadId)));
        assert_eq!(&reply[20..24], &40100i32.to_le_bytes());
        let reply = call(
            &mut server,
            control,
            sender(300, 6),
            PortKind::Connection,
            &RequestMessage::encode(&GetSessionPort),
        );
        assert_eq!(
            retcode(&reply),
            code(MigError::BadId),
            "a routine on the wrong port"
        );
    }

    #[test]
    fn a_request_without_a_token_gets_no_reply() {
        let mut server = server();
        let control = server.connect().unwrap();
        let payload = RequestMessage::encode(&GetSessionPort);
        let fx = effects(
            &mut server,
            control,
            sender(300, 0),
            PortKind::Service,
            &payload,
        );
        assert!(fx.deliveries.is_empty());
    }

    #[test]
    fn connection_port_requests_need_the_bound_pid() {
        let mut server = server();
        let socket = server.connect().unwrap();
        // A per-connection routine that is a valid 24-byte simple request.
        let request = MessageBuilder::request(MessageId(29200)).build();
        let reply = call(
            &mut server,
            socket,
            sender(9, 1),
            PortKind::Connection,
            &request,
        );
        assert_eq!(
            retcode(&reply),
            code(MigError::BadArguments),
            "not bound yet"
        );
        let _ = call(
            &mut server,
            socket,
            sender(9, 2),
            PortKind::Session,
            &new_connection("a"),
        );
        let reply = call(
            &mut server,
            socket,
            sender(10, 3),
            PortKind::Connection,
            &request,
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments), "another pid");
        let reply = call(
            &mut server,
            socket,
            sender(9, 4),
            PortKind::Connection,
            &request,
        );
        assert_eq!(
            retcode(&reply),
            code(MigError::BadId),
            "bound, and the routine is not written yet"
        );
    }

    #[test]
    fn unhandled_routines_are_answered_with_bad_id_and_remembered_by_name() {
        let mut server = server();
        let socket = server.connect().unwrap();
        // `ReleaseEventTap` (29830), a valid 36-byte simple request on the session port that is not written yet.
        let request = MessageBuilder::request(MessageId(29830))
            .body(&[0; 12])
            .build();
        for token in 1..=2 {
            let reply = call(
                &mut server,
                socket,
                sender(7, token),
                PortKind::Session,
                &request,
            );
            assert_eq!(retcode(&reply), code(MigError::BadId));
            assert_eq!(&reply[20..24], &29930i32.to_le_bytes());
        }
        assert!(
            !server.clients.first_unhandled(socket, MessageId(29830)),
            "already seen"
        );
        assert!(server.clients.first_unhandled(socket, MessageId(29807)));
    }
}
