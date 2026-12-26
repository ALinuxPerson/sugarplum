//! Apple's routines that connect a client: the session's port, a connection of its own, and who a connection is.

use sugarplum_models::{ConnectionId, Pid};
use sugarplum_skylight_protocol::handshake::{
    ConnectionGetPidAndVersion, ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersionReply,
    GetSessionPortReply, NewConnectionPort, NewConnectionPortReply, UnknownWord,
};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::routine::ReplyMessage;
use sugarplum_windowserver_base::Backings;

use crate::MachWindowServer;
use crate::request::{Answer, reply};

impl<B: Backings> MachWindowServer<B> {
    /// Register the sender as a client ([`WindowServer::register`](sugarplum_windowserver_base::WindowServer::register)),
    /// keeping what it named besides its process. The connection id is the socket's [`ConnectionId`], which is never 0 and
    /// never used twice.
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
        if !self.server.register(client, pid) {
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
        let pid = self.server.pid_of(ask.cid).ok_or(MigError::BadArguments)?;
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
    use sugarplum_models::{PortHandle, PortKind};
    use sugarplum_skylight_protocol::handshake::{GetCoreGraphicsServerVersion, GetSessionPort};
    use sugarplum_skylight_protocol::message::{Descriptor, Disposition, Message};
    use sugarplum_skylight_protocol::routine::RequestMessage;

    use super::*;
    use crate::request::tests::{call, code, new_connection, retcode, sender, server};

    #[test]
    fn the_session_routines_answer_with_the_reserved_session_handle() {
        let mut server = server();
        let control = server.connect().unwrap();
        let who = sender(300, 1);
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
            sender(0x39c, 1),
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
        assert_eq!(server.bundle_of(socket), Some("com.apple.calculator"));
        assert_eq!(server.event_port_of(socket), Some(PortHandle(3)));

        // The control socket asks about it on the session port, as SLSConnectionGetPID does.
        let ask = RequestMessage::encode(&ConnectionGetPidAndVersion { cid: socket });
        let reply = call(
            &mut server,
            control,
            sender(0x1234, 2),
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
            sender(1, 3),
            PortKind::Session,
            &unknown,
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments));
        let reply = call(
            &mut server,
            socket,
            sender(0x39c, 4),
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
        let reply = call(&mut server, socket, sender(9, 1), PortKind::Session, &new);
        assert_eq!(retcode(&reply), code(MigError::TypeError));
        assert_eq!(server.server().pid_of(socket), None);
    }

    #[test]
    fn a_connection_leaves_the_session_with_its_socket() {
        let mut server = server();
        let sockets = [20, 30].map(|pid| {
            let socket = server.connect().unwrap();
            let hello = new_connection("com.apple.calculator");
            let _ = call(
                &mut server,
                socket,
                sender(pid, 1),
                PortKind::Session,
                &hello,
            );
            socket
        });
        let _ = server.disconnect(sockets[1]);
        assert!(!server.clients.contains(sockets[1]));
        let pids = sockets.map(|socket| server.server().pid_of(socket));
        assert_eq!(pids, [Some(Pid(20)), None]);
        assert!(!server.server().is_connected(Pid(30)));
    }

    #[test]
    fn a_control_socket_never_becomes_an_app() {
        let mut server = server();
        let control = server.connect().unwrap();
        for (pid, token) in [(11, 1), (12, 2), (13, 3)] {
            let _ = call(
                &mut server,
                control,
                sender(pid, token),
                PortKind::Service,
                &RequestMessage::encode(&GetSessionPort),
            );
        }
        assert_eq!(server.server().pid_of(control), None);
    }
}
