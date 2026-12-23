//! Presenters: a process's readback library, which publishes frames of its Mach connection's windows on a socket of its own
//! (`ClientMessage::Present`).

use sugarplum_models::{ConnectionId, Pid, Seq};
use sugarplum_protocol::{ClientMessage, Connected, Header, Reply, ServerMessage};
use sugarplum_windowserver_base::{Backings, Effects};

use super::MachWindowServer;

impl<B: Backings> MachWindowServer<B> {
    /// Make `client` the presenter of process `pid`'s windows. Refused (and the connection left as it is) unless the
    /// process has a Mach connection, `client` is neither registered as an app nor already a presenter (a presenter
    /// is bound once, to one pid), and no other connection presents for that process.
    pub(crate) fn attach_presenter(&mut self, client: ConnectionId, header: Header) -> Effects {
        let pid = header.pid;
        let mut fx = Effects::default();
        if pid != Pid::default()
            && self.clients.has_mach_connection(pid)
            && !self.server.is_registered(client)
            && !self.presenters.contains_key(&client)
            && !self
                .presenters
                .values()
                .any(|&presenting| presenting == pid)
        {
            tracing::info!(cid = client.0, pid = pid.0, "presenter attached");
            self.presenters.insert(client, pid);
            // The presenter is told the session's display as a connecting socket is, in answer to its hello: the display's
            // scale decides the backing size a frame must have. It is sent nothing else but frame acknowledgements.
            if header.seq != Seq::default() {
                let connected = Connected {
                    connection: client,
                    display: self.server.display(),
                };
                fx.send(
                    client,
                    pid,
                    ServerMessage::Reply(Reply::new(header.seq, &connected)),
                );
            }
        } else {
            peer_warn!(
                self,
                client,
                "presenter refused",
                cid = client.0,
                pid = pid.0,
                "presenter refused"
            );
            if header.seq != Seq::default() {
                fx.send(client, pid, ServerMessage::Reply(Reply::failed(header.seq)));
            }
        }
        fx
    }

    /// What a presenter may send: frames of its own process's windows, and nothing else.
    pub(crate) fn presenter_message(
        &mut self,
        client: ConnectionId,
        presenting: Pid,
        header: Header,
        message: ClientMessage,
    ) -> Effects {
        let mut fx = Effects::default();
        // A flush for a window this server does not have is answered, not ignored: the presenter cannot see a window go,
        // and without the answer it would send the same frame for ever.
        if let ClientMessage::Flush { wid, .. } = message
            && header.pid == presenting
            && self.server.window((presenting, wid)).is_none()
        {
            tracing::debug!(
                pid = presenting.0,
                wid = wid.0,
                "presenter flushed an unknown window"
            );
            fx.send(client, presenting, ServerMessage::WindowGone { wid });
            return fx;
        }
        if let ClientMessage::Flush { wid, .. } = message
            && header.pid == presenting
            && self.server.window((presenting, wid)).is_some_and(|win| {
                // The window belongs to a Mach connection of the same process, never to a socket-path connection.
                self.server.pid_of(win.owner()) == Some(presenting)
                    && self.clients.is_mach(win.owner())
            })
        {
            if let ClientMessage::Flush {
                size,
                stride,
                generation,
                frame,
                ..
            } = message
            {
                tracing::debug!(
                    pid = presenting.0,
                    wid = message.wid().0,
                    width = size.width,
                    height = size.height,
                    stride = %stride,
                    generation,
                    frame,
                    buffer = %sugarplum_models::paths::backing(presenting, message.wid()).into_path_buf().display(),
                    "presenter frame for a window of its process"
                );
            }
            let accepted = self.apply(presenting, header.seq, message.clone(), &mut fx);
            fx.redraw = accepted;
            if accepted {
                self.client_backing_presented((presenting, message.wid()));
            }
            if !accepted {
                tracing::debug!(pid = presenting.0, "presenter frame refused");
            }
            // `apply` takes a frame only if it is the backing size of the window; say so, so the presenter can stop sending it.
            if accepted
                && let ClientMessage::Flush {
                    wid,
                    generation,
                    frame,
                    ..
                } = message
            {
                fx.send(
                    client,
                    presenting,
                    ServerMessage::FrameAccepted {
                        wid,
                        generation,
                        frame,
                    },
                );
            }
        } else {
            peer_warn!(
                self,
                client,
                "presenter message refused",
                cid = client.0,
                pid = header.pid.0,
                presenting = presenting.0,
                "presenter message refused"
            );
        }
        fx
    }

    /// The connection that presents for process `pid`, if any.
    pub(crate) fn presenter_of(&self, pid: Pid) -> Option<ConnectionId> {
        self.presenters
            .iter()
            .find_map(|(&client, &presenting)| (presenting == pid).then_some(client))
    }
}
