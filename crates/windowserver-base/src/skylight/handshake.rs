//! Apple's routines that connect a client: the session's port, a connection of its own, and who a connection is.

use sugarplum_models::Pid;
use sugarplum_skylight_protocol::handshake::{
    ConnectionGetPidAndVersion, ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersion,
    GetCoreGraphicsServerVersionReply, GetSessionPort, GetSessionPortReply, NewConnectionPort,
    NewConnectionPortReply, UnknownWord,
};
use sugarplum_skylight_protocol::message::MigError;

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::{AppConnection, Backings};

/// The relay's session port, which every process shares.
impl Handler for GetSessionPort {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetSessionPortReply)
    }
}

impl Handler for GetCoreGraphicsServerVersion {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetCoreGraphicsServerVersionReply::default())
    }
}

/// Register the sender as a client ([`WindowServer::register`](crate::WindowServer::register)), keeping what it named
/// besides its process. The connection id is the socket's [`ConnectionId`](sugarplum_models::ConnectionId), which is never 0
/// and never used twice.
impl Handler for NewConnectionPort {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Self {
            event_port,
            bundle,
            flags,
        } = self;
        let (client, pid) = (cx.client, cx.pid);
        if pid == Pid::default() {
            peer_warn!(cx.server, client, "NewConnectionPort without a pid", %bundle, "NewConnectionPort without a sender pid");
            return Err(MigError::BadArguments.into());
        }
        // A socket is one connection: a second `NewConnectionPort` on it is refused.
        if !cx.server.register(client, pid) {
            peer_warn!(cx.server, client, "NewConnectionPort on a bound socket", %bundle, pid = pid.0, "NewConnectionPort on a bound socket");
            return Err(MigError::BadArguments.into());
        }
        if let Some(connection) = cx.server.connections.get_mut(client) {
            connection.app = Some(AppConnection::new(bundle.clone(), event_port));
        }
        cx.server.front_reports.note_connection(client);
        tracing::info!(pid = pid.0, cid = client.0, %bundle, ?flags, "Mach connection");
        Ok(NewConnectionPortReply { cid: client })
    }
}

/// The process of a connection, for any connection that is bound. An unknown one gets [`MigError::BadArguments`], as the
/// stub gives.
impl Handler for ConnectionGetPidAndVersion {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let pid = cx.server.pid_of(self.cid).ok_or(MigError::BadArguments)?;
        Ok(ConnectionGetPidAndVersionReply {
            pid,
            version: UnknownWord(0),
        })
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{ConnectionId, PortHandle, PortKind};
    use sugarplum_skylight_protocol::message::{Descriptor, Disposition, Message};
    use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};

    use super::*;
    use crate::skylight::request::tests::{call, code, new_connection, retcode, sender, server};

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
        assert_eq!(server.pid_of(socket), Some(Pid(0x39c)));
        let app = server.app_connection(socket).unwrap();
        assert_eq!(app.bundle, "com.apple.calculator");
        assert_eq!(app.event_port, PortHandle(3));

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
        assert_eq!(server.pid_of(socket), None);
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
        assert!(!server.connections.contains(sockets[1]));
        let pids = sockets.map(|socket| server.pid_of(socket));
        assert_eq!(pids, [Some(Pid(20)), None]);
        assert!(!server.is_connected(Pid(30)));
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
        assert_eq!(server.pid_of(control), None);
    }
}
