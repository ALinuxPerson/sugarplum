//! The handlers for Mach requests the relay forwards: Big Sur's SkyLight asking WindowServer for a
//! session, a connection, and who a connection is.
//!
//! `sugarplum-mig` validates each request the way the server's stubs do and decodes the routines that
//! are written; this module decides what to answer from the session state. A routine that is valid but
//! not written yet is answered `MIG_BAD_ID`, which makes the client's stub fail cleanly, and is logged by
//! name, once per connection at `info`, after that at `debug`.

use sugarplum_mig::handshake::{
    ConnectionGetPidAndVersion, ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersionReply,
    GetSessionPortReply, NewConnectionPort, NewConnectionPortReply, UnknownWord,
};
use sugarplum_mig::message::{MigError, error_reply};
use sugarplum_mig::request::{self, Call, Rejection};
use sugarplum_mig::routine::ReplyMessage;
use sugarplum_models::{ConnectionId, MessageId, Pid, PortKind, Seq};
use sugarplum_protocol::{Header, ServerMessage};

use crate::{Backings, Delivery, Effects, MachClient, WindowServer};

/// A handler's answer: a reply payload, or the error the error reply carries.
type Answer = Result<Vec<u8>, MigError>;

impl<B: Backings> WindowServer<B> {
    /// Handle a Mach request the relay forwarded on `client`'s socket. `payload` holds the message and its
    /// out-of-line blob. The reply, if the request has a token, is in the returned effects.
    pub(crate) fn mach_request(
        &mut self,
        client: ConnectionId,
        header: Header,
        port: PortKind,
        msgh_id: MessageId,
        payload: &[u8],
    ) -> Effects {
        let mut fx = Effects::default();
        let answer = self.mach_answer(client, header.pid, port, msgh_id, payload);
        if header.seq == Seq::default() {
            return fx;
        }
        let reply = answer.unwrap_or_else(|error| error_reply(msgh_id, error));
        fx.deliveries.push(Delivery {
            to: client,
            pid: header.pid,
            message: ServerMessage::MachReply {
                token: header.seq,
                len: reply.len() as u32,
            },
            payload: reply,
        });
        fx
    }

    fn mach_answer(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        port: PortKind,
        msgh_id: MessageId,
        payload: &[u8],
    ) -> Answer {
        let call = request::decode(port, msgh_id, payload).map_err(|rejection| {
            match rejection {
                Rejection::UnknownId(id) => {
                    tracing::warn!(id = id.0, port = ?port, pid = pid.0, "unknown Mach message id");
                }
                other => {
                    tracing::warn!(%other, id = msgh_id.0, pid = pid.0, "refused a Mach request")
                }
            }
            rejection.error()
        })?;
        // The connection port is the client's own: only the process that bound it may use it.
        if port == PortKind::Connection
            && !(self.sessions.is_registered(client) && self.sessions.identify(client, pid))
        {
            tracing::warn!(
                id = msgh_id.0,
                pid = pid.0,
                "request on a connection port not bound to this pid"
            );
            return Err(MigError::BadArguments);
        }
        match call {
            Call::GetSessionPort(_) => Ok(ReplyMessage::encode(&GetSessionPortReply)),
            Call::GetCoreGraphicsServerVersion(_) => Ok(ReplyMessage::encode(
                &GetCoreGraphicsServerVersionReply::default(),
            )),
            Call::NewConnectionPort(new) => self.new_connection_port(client, pid, new),
            Call::ConnectionGetPidAndVersion(ask) => self.connection_get_pid_and_version(ask),
            Call::Unhandled(routine) => {
                let (name, id, pid) = (routine.name, routine.id, pid.0);
                if self.sessions.first_unhandled(client, id) {
                    tracing::info!("unhandled routine={name} id={id} port={port:?} pid={pid}");
                } else {
                    tracing::debug!("unhandled routine={name} id={id} port={port:?} pid={pid}");
                }
                Err(MigError::BadId)
            }
        }
    }

    /// Register the sender as a client with the steps `Connect` takes ([`WindowServer::register_client`]),
    /// keeping what it named besides its process. The connection id is the socket's [`ConnectionId`], nonzero
    /// and never repeated between sockets of either protocol.
    fn new_connection_port(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        new: NewConnectionPort,
    ) -> Answer {
        let NewConnectionPort {
            event_port,
            bundle,
            flags,
        } = new;
        if pid == Pid::default() {
            tracing::warn!(%bundle, "NewConnectionPort without a sender pid");
            return Err(MigError::BadArguments);
        }
        // A socket is one connection: a second `NewConnectionPort` on it is refused.
        let mach = MachClient {
            bundle: bundle.clone(),
            event_port,
        };
        if self.sessions.is_registered(client) || !self.register_client(client, pid, Some(mach)) {
            tracing::warn!(%bundle, pid = pid.0, "NewConnectionPort on a bound socket");
            return Err(MigError::BadArguments);
        }
        tracing::info!(pid = pid.0, cid = client.0, %bundle, ?flags, "Mach connection");
        Ok(ReplyMessage::encode(&NewConnectionPortReply {
            cid: client,
        }))
    }

    /// The process of a connection, for any connection that is bound. An unknown one gets
    /// [`MigError::BadArguments`], as the stub gives.
    fn connection_get_pid_and_version(&self, ask: ConnectionGetPidAndVersion) -> Answer {
        let pid = self
            .sessions
            .pid_of(ask.cid)
            .filter(|_| self.sessions.is_registered(ask.cid))
            .ok_or(MigError::BadArguments)?;
        Ok(ReplyMessage::encode(&ConnectionGetPidAndVersionReply {
            pid,
            version: UnknownWord(0),
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use sugarplum_mig::handshake::{ClientFlags, GetCoreGraphicsServerVersion, GetSessionPort};
    use sugarplum_mig::message::{Descriptor, Disposition, Message, MessageBuilder};
    use sugarplum_mig::routine::RequestMessage;
    use sugarplum_models::{DesktopSize, PortHandle};
    use sugarplum_protocol::ClientMessage;

    use super::*;
    use crate::{Config, WindowKey};

    struct NoPixels;

    impl Backings for NoPixels {
        fn map(&mut self, _: WindowKey) {}
        fn unmap(&mut self, _: WindowKey) {}
        fn pixels(&self, _: WindowKey) -> Option<&[u8]> {
            None
        }
    }

    fn server() -> WindowServer<NoPixels> {
        let config = Config {
            desktop: DesktopSize::new(1280, 800),
            scale: 1,
            keyboard_layout: "us".to_string(),
            hotkeys: false,
        };
        WindowServer::new(config, NoPixels)
    }

    fn header(pid: u32, token: u32) -> Header {
        Header {
            pid: Pid(pid),
            seq: Seq(token),
        }
    }

    fn new_connection(bundle: &str) -> Vec<u8> {
        RequestMessage::encode(&NewConnectionPort {
            event_port: PortHandle(3),
            bundle: bundle.into(),
            flags: ClientFlags([0, 0, 1]),
        })
    }

    /// Send a request and return the one reply payload, as the relay would receive it.
    fn call(
        server: &mut WindowServer<NoPixels>,
        client: ConnectionId,
        who: Header,
        port: PortKind,
        payload: &[u8],
    ) -> Vec<u8> {
        let id = Message::parse(payload).unwrap().header.id;
        let message = ClientMessage::MachRequest {
            port,
            msgh_id: id,
            len: payload.len() as u32,
        };
        let mut fx = server.handle(client, who, message, payload);
        let [delivery] = &mut fx.deliveries[..] else {
            panic!("expected one reply, got {:?}", fx.deliveries);
        };
        assert!(matches!(
            delivery.message,
            ServerMessage::MachReply { token, len }
                if token == who.seq && len as usize == delivery.payload.len()
        ));
        std::mem::take(&mut delivery.payload)
    }

    fn retcode(reply: &[u8]) -> i32 {
        i32::from_le_bytes(reply[32..36].try_into().unwrap())
    }

    fn code(error: MigError) -> i32 {
        error.into()
    }

    #[test]
    fn the_session_routines_answer_with_the_reserved_session_handle() {
        let mut server = server();
        let control = server.connect().unwrap();
        let who = header(300, 1);
        let reply = call(
            &mut server,
            control,
            who,
            PortKind::Service,
            &RequestMessage::encode(&GetSessionPort),
        );
        assert_eq!(reply, ReplyMessage::encode(&GetSessionPortReply));
        let reply = call(
            &mut server,
            control,
            who,
            PortKind::Session,
            &RequestMessage::encode(&GetCoreGraphicsServerVersion),
        );
        assert_eq!(
            reply,
            ReplyMessage::encode(&GetCoreGraphicsServerVersionReply::default())
        );
    }

    #[test]
    fn refused_requests_get_the_error_reply_with_the_right_id() {
        let mut server = server();
        let control = server.connect().unwrap();
        let reply = call(
            &mut server,
            control,
            header(300, 5),
            PortKind::Session,
            &MessageBuilder::request(MessageId(40000)).build(),
        );
        assert_eq!((reply.len(), retcode(&reply)), (36, code(MigError::BadId)));
        assert_eq!(&reply[20..24], &40100i32.to_le_bytes());
        let reply = call(
            &mut server,
            control,
            header(300, 6),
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
        let message = ClientMessage::MachRequest {
            port: PortKind::Service,
            msgh_id: GetSessionPort::ID,
            len: payload.len() as u32,
        };
        let fx = server.handle(control, header(300, 0), message, &payload);
        assert!(fx.deliveries.is_empty());
    }

    #[test]
    fn a_connection_is_bound_and_answers_for_its_pid() {
        let mut server = server();
        let control = server.connect().unwrap();
        let socket = server.connect().unwrap();
        let reply = call(
            &mut server,
            socket,
            header(0x39c, 1),
            PortKind::Session,
            &new_connection("com.apple.calculator"),
        );
        assert_eq!(
            reply,
            ReplyMessage::encode(&NewConnectionPortReply { cid: socket })
        );
        let message = Message::parse(&reply).unwrap();
        assert_eq!(
            message.descriptors,
            [Descriptor::Port {
                handle: PortHandle::CONNECTION,
                disposition: Disposition::MakeSend
            }]
        );
        assert_eq!(server.sessions.pid_of(socket), Some(Pid(0x39c)));
        assert!(server.sessions.is_registered(socket));
        assert_eq!(server.bundle_of(socket), Some("com.apple.calculator"));
        assert_eq!(server.event_port_of(socket), Some(PortHandle(3)));

        // The control socket asks about it on the session port, as SLSConnectionGetPID does.
        let ask = RequestMessage::encode(&ConnectionGetPidAndVersion { cid: socket });
        let reply = call(
            &mut server,
            control,
            header(0x1234, 2),
            PortKind::Session,
            &ask,
        );
        assert_eq!(
            reply,
            ConnectionGetPidAndVersionReply {
                pid: Pid(0x39c),
                version: UnknownWord(0)
            }
            .encode()
        );

        // An unknown connection is a MIG error, and so is binding a socket twice.
        let unknown = RequestMessage::encode(&ConnectionGetPidAndVersion {
            cid: ConnectionId(0xdead),
        });
        let reply = call(
            &mut server,
            control,
            header(1, 3),
            PortKind::Session,
            &unknown,
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments));
        let reply = call(
            &mut server,
            socket,
            header(0x39c, 4),
            PortKind::Session,
            &new_connection("x"),
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments));
        // A different pid on a socket that already named one is refused too.
        let other = server.connect().unwrap();
        assert!(server.identify(other, Pid(5)));
        let reply = call(
            &mut server,
            other,
            header(6, 5),
            PortKind::Session,
            &new_connection("x"),
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments));
    }

    #[test]
    fn a_connection_port_descriptor_must_be_a_moved_send_right() {
        let mut server = server();
        let socket = server.connect().unwrap();
        let mut new = new_connection("com.apple.calculator");
        new[38] = Disposition::CopySend.into();
        let reply = call(&mut server, socket, header(9, 1), PortKind::Session, &new);
        assert_eq!(retcode(&reply), code(MigError::TypeError));
        assert!(!server.sessions.is_registered(socket));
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
            header(9, 1),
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
            header(9, 2),
            PortKind::Session,
            &new_connection("a"),
        );
        let reply = call(
            &mut server,
            socket,
            header(10, 3),
            PortKind::Connection,
            &request,
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments), "another pid");
        let reply = call(
            &mut server,
            socket,
            header(9, 4),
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
        // `GetEventShmem` (29806), a valid 24-byte simple request on the session port.
        let request = MessageBuilder::request(MessageId(29806)).build();
        for token in 1..=2 {
            let reply = call(
                &mut server,
                socket,
                header(7, token),
                PortKind::Session,
                &request,
            );
            assert_eq!(retcode(&reply), code(MigError::BadId));
            assert_eq!(&reply[20..24], &29906i32.to_le_bytes());
        }
        assert!(
            !server.sessions.first_unhandled(socket, MessageId(29806)),
            "already seen"
        );
        assert!(server.sessions.first_unhandled(socket, MessageId(29807)));
    }

    #[test]
    fn mach_and_socket_clients_share_the_session_and_leave_with_their_socket() {
        let mut server = server();
        let mach = server.connect().unwrap();
        let socket = server.connect().unwrap();
        let fx = server.handle(socket, header(20, 1), ClientMessage::Connect, &[]);
        assert!(!fx.deliveries.is_empty());
        let _ = call(
            &mut server,
            mach,
            header(30, 1),
            PortKind::Session,
            &new_connection("com.apple.calculator"),
        );
        let registered: HashMap<_, _> = server.sessions.registered().collect();
        assert_eq!(
            registered,
            HashMap::from([(socket, Pid(20)), (mach, Pid(30))])
        );
        assert!(server.sessions.is_connected(Pid(30)));

        // The relay closes the per-connection socket: the server forgets the client.
        let _ = server.disconnect(mach);
        assert!(!server.sessions.contains(mach));
        assert!(!server.sessions.is_connected(Pid(30)));
        let registered: Vec<_> = server.sessions.registered().collect();
        assert_eq!(registered, [(socket, Pid(20))]);
    }

    #[test]
    fn a_control_socket_never_becomes_an_app() {
        let mut server = server();
        let control = server.connect().unwrap();
        for (pid, token) in [(11, 1), (12, 2), (13, 3)] {
            let _ = call(
                &mut server,
                control,
                header(pid, token),
                PortKind::Service,
                &RequestMessage::encode(&GetSessionPort),
            );
        }
        assert_eq!(server.sessions.pid_of(control), None);
        assert!(!server.sessions.is_registered(control));
        assert_eq!(server.sessions.registered().count(), 0);
    }
}
