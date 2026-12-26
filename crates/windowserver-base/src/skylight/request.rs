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
use sugarplum_skylight_protocol::routine::RequestMessage;

use crate::skylight::handler::{Cx, Outcome, log_request, run};
use crate::skylight::{backing, connection, spaces, status_bar, surface, window};
use crate::{Backings, Outgoing, WindowServer};

impl<B: Backings> WindowServer<B> {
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

    /// The payload of the reply to a request, or `None` if its routine has none. The error is for a request that reaches no
    /// handler.
    fn mach_answer(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        port: PortKind,
        msgh_id: MessageId,
        payload: &[u8],
        fx: &mut Outgoing,
    ) -> Result<Option<Vec<u8>>, MigError> {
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
        if port == PortKind::Connection && self.pid_of(client) != Some(pid) {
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
        let cx = &mut Cx {
            server: self,
            client,
            pid,
            port,
            fx,
        };
        Ok(match call {
            Call::GetSessionPort(request) => run(request, cx),
            Call::GetCoreGraphicsServerVersion(request) => run(request, cx),
            Call::NewConnectionPort(request) => run(request, cx),
            Call::ConnectionGetPidAndVersion(request) => run(request, cx),
            Call::GetEventShmem(request) => run(request, cx),
            Call::GetDisplayShmem(request) => run(request, cx),
            Call::GetRealtimeDisplayInfoShmem(request) => run(request, cx),
            Call::SetProcessNotifyInterests(request) => run(request, cx),
            Call::SetConnectionNotifyInterests(request) => run(request, cx),
            Call::SetGestureEventSubmask(request) => run(request, cx),
            Call::EnableWindowModificationNotifications(request) => run(request, cx),
            Call::EnableOcclusionNotifications(request) => run(request, cx),
            Call::SetNotifications(request) => run(request, cx),
            Call::CreateApplication(request) => run(request, cx),
            Call::SetFrontProcess(request) => run(request, cx),
            Call::GetDockRectWithReason(request) => run(request, cx),
            Call::GetSpaceManagementMode(request) => run(request, cx),
            Call::ServerMightHaveAcceleration(request) => run(request, cx),
            Call::GetAppearanceTheme(request) => run(request, cx),
            Call::GetSystemUIHasRTLDirection(request) => run(request, cx),
            Call::GetWindowServerTimebase(request) => run(request, cx),
            Call::GetDebugOptions(request) => run(request, cx),
            Call::SessionDeathWatchPort(request) => run(request, cx),
            Call::GetDevices(request) => run(request, cx),
            Call::GetDisplaySystemState(request) => run(request, cx),
            Call::Window(call) => window::window_call(call, cx),
            Call::Connection(call) => connection::connection_call(call, cx),
            Call::Spaces(call) => spaces::space_call(call, cx),
            Call::Backing(call) => backing::backing_call(call, cx),
            Call::SetUniversalOwner(request) => run(request, cx),
            Call::GetMenuBarAutohideEnabled(request) => run(request, cx),
            Call::EventAppUnresponsiveStatus(request) => run(request, cx),
            Call::InitialEnableOfDisplayUpdates(request) => run(request, cx),
            Call::Surface(call) => surface::surface_call(call, cx),
            Call::SetDockRectWithReason(request) => run(request, cx),
            Call::PostBroadcastNotification(request) => run(request, cx),
            Call::StatusBar(call) => status_bar::status_bar_call(call, cx),
            Call::Unhandled(routine) => {
                log_request(msgh_id, cx, Outcome::Unhandled);
                let name = routine.name;
                if cx.server.connections.first_unhandled(client, msgh_id) {
                    tracing::info!("unhandled routine={name} id={msgh_id} port={port:?} pid={pid}");
                } else {
                    tracing::debug!(
                        "unhandled routine={name} id={msgh_id} port={port:?} pid={pid}"
                    );
                }
                return Err(MigError::BadId);
            }
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use sugarplum_ipc::ClientMessage;
    use sugarplum_models::{DesktopSize, PortHandle};
    use sugarplum_skylight_protocol::connection::SessionUser;
    use sugarplum_skylight_protocol::handshake::{ClientFlags, GetSessionPort};
    use sugarplum_skylight_protocol::message::{Message, MessageBuilder};
    use sugarplum_skylight_protocol::routine::served_on;

    use super::*;
    use crate::{Config, Delivery, WindowKey};

    pub(crate) struct NoPixels;

    impl Backings for NoPixels {
        fn map(&mut self, _: WindowKey) {}
        fn unmap(&mut self, _: WindowKey) {}
        fn store(&mut self, _: WindowKey, _: sugarplum_models::PixelSize, _: u32, _: &[u8]) {}
        fn pixels(&self, _: WindowKey) -> Option<&[u8]> {
            None
        }
    }

    pub(crate) fn server() -> WindowServer<NoPixels> {
        let config = Config {
            desktop: DesktopSize::new(1280, 800),
            scale: sugarplum_models::DisplayScale::default(),
            hotkeys: false,
        };
        WindowServer::new(config, SessionUser::default(), NoPixels)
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

    pub(crate) fn new_connection(bundle: &str) -> NewConnectionPort {
        NewConnectionPort {
            event_port: PortHandle(3),
            bundle: bundle.into(),
            flags: ClientFlags([0, 0, 1]),
        }
    }

    /// Send a request on the port that clients send it on, and return the one reply payload. [`call`] sends any bytes on any
    /// port.
    pub(crate) fn ask<R: RequestMessage>(
        server: &mut WindowServer<NoPixels>,
        client: ConnectionId,
        who: Sender,
        request: &R,
    ) -> Vec<u8> {
        call(server, client, who, port_of::<R>(), &request.encode())
    }

    /// Send a request as [`ask`] does, and return all the deliveries it leads to, in order.
    pub(crate) fn send<R: RequestMessage>(
        server: &mut WindowServer<NoPixels>,
        client: ConnectionId,
        who: Sender,
        request: &R,
    ) -> Outgoing {
        effects(server, client, who, port_of::<R>(), &request.encode())
    }

    /// The connection port if it serves the routine, or else the session port.
    fn port_of<R: RequestMessage>() -> PortKind {
        if served_on(PortKind::Connection, R::routine().unwrap().subsystem) {
            PortKind::Connection
        } else {
            PortKind::Session
        }
    }

    /// Send a message and return the one reply payload, as the relay would receive it.
    pub(crate) fn call(
        server: &mut WindowServer<NoPixels>,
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

    /// Send a message and return all the deliveries it leads to, in order.
    pub(crate) fn effects(
        server: &mut WindowServer<NoPixels>,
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
    pub(crate) fn new_client(server: &mut WindowServer<NoPixels>, pid: u32) -> ConnectionId {
        let socket = server.connect().unwrap();
        let _ = ask(
            server,
            socket,
            sender(pid, 1),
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
        let _ = ask(&mut server, socket, sender(9, 2), &new_connection("a"));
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
            !server.connections.first_unhandled(socket, MessageId(29830)),
            "already seen"
        );
        assert!(server.connections.first_unhandled(socket, MessageId(29807)));
    }
}
