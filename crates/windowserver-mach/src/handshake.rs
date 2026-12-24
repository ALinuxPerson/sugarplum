//! Apple's routines that connect a client: the session's port, a connection of its own, and who a connection is.

use sugarplum_mig::handshake::{
    ConnectionGetPidAndVersion, ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersionReply,
    GetSessionPortReply, NewConnectionPort, NewConnectionPortReply, UnknownWord,
};
use sugarplum_mig::message::MigError;
use sugarplum_mig::routine::ReplyMessage;
use sugarplum_models::{ConnectionId, Pid};
use sugarplum_windowserver_base::{Backings, BufferOwner};

use crate::MachWindowServer;
use crate::request::{Answer, reply};

impl<B: Backings> MachWindowServer<B> {
    /// Register the sender as a client with the steps `Connect` takes ([`WindowServer::register`](sugarplum_windowserver_base::WindowServer::register)),
    /// keeping what it named besides its process. The connection id is the socket's [`ConnectionId`], nonzero
    /// and never repeated between sockets of either protocol.
    pub(super) fn new_connection_port(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        new: NewConnectionPort,
    ) -> Result<Vec<u8>, MigError> {
        let NewConnectionPort {
            event_port,
            bundle,
            flags,
        } = new;
        if pid == Pid::default() {
            peer_warn!(self, client, "NewConnectionPort without a pid", %bundle, "NewConnectionPort without a sender pid");
            return Err(MigError::BadArguments);
        }
        // A socket is one connection: a second `NewConnectionPort` on it is refused.
        // Its readback library draws the windows into buffer files and learns only from `WindowGone` that one is gone, so
        // the server removes them.
        if self.server.is_registered(client)
            || !self.server.register(client, pid, BufferOwner::Server)
        {
            peer_warn!(self, client, "NewConnectionPort on a bound socket", %bundle, pid = pid.0, "NewConnectionPort on a bound socket");
            return Err(MigError::BadArguments);
        }
        self.clients
            .set_mach(client, pid, bundle.clone(), event_port);
        self.front_reports.note_connection(client);
        tracing::info!(pid = pid.0, cid = client.0, %bundle, ?flags, "Mach connection");
        Ok(ReplyMessage::encode(&NewConnectionPortReply {
            cid: client,
        }))
    }

    /// The process of a connection, for any connection that is bound. An unknown one gets
    /// [`MigError::BadArguments`], as the stub gives.
    pub(super) fn connection_get_pid_and_version(
        &self,
        ask: ConnectionGetPidAndVersion,
    ) -> Result<Vec<u8>, MigError> {
        let pid = self
            .server
            .pid_of(ask.cid)
            .filter(|_| self.server.is_registered(ask.cid))
            .ok_or(MigError::BadArguments)?;
        Ok(ReplyMessage::encode(&ConnectionGetPidAndVersionReply {
            pid,
            version: UnknownWord(0),
        }))
    }
}

/// `GetSessionPort`: the relay's session port, which every process shares.
pub(super) fn session_port() -> Answer {
    reply(ReplyMessage::encode(&GetSessionPortReply))
}

/// `GetCoreGraphicsServerVersion`.
pub(super) fn server_version() -> Answer {
    reply(ReplyMessage::encode(
        &GetCoreGraphicsServerVersionReply::default(),
    ))
}

#[cfg(test)]
mod tests {
    use rustc_hash::FxHashMap;
    use sugarplum_mig::handshake::{GetCoreGraphicsServerVersion, GetSessionPort};
    use sugarplum_mig::message::{Descriptor, Disposition, Message};
    use sugarplum_mig::routine::RequestMessage;
    use sugarplum_models::{PortHandle, PortKind};
    use sugarplum_protocol::ClientMessage;

    use super::*;
    use crate::request::tests::{call, code, header, new_connection, retcode, server};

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
        assert_eq!(server.server().pid_of(socket), Some(Pid(0x39c)));
        assert!(server.server().is_registered(socket));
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
        assert!(!server.server().is_registered(socket));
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
        let registered: FxHashMap<_, _> = server.server().registered().collect();
        assert_eq!(
            registered,
            FxHashMap::from_iter([(socket, Pid(20)), (mach, Pid(30))])
        );
        assert!(server.server().is_connected(Pid(30)));

        // The relay closes the per-connection socket: the server forgets the client.
        let _ = server.disconnect(mach);
        assert!(!server.clients.contains(mach));
        assert!(!server.server().is_connected(Pid(30)));
        let registered: Vec<_> = server.server().registered().collect();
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
        assert_eq!(server.server().pid_of(control), None);
        assert!(!server.server().is_registered(control));
        assert_eq!(server.server().registered().count(), 0);
    }
}
