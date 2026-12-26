//! The open connections: which process each is of, and what is kept for it.

mod app;

use std::collections::BTreeMap;

use rustc_hash::FxHashSet;
use sugarplum_models::{ConnectionId, MessageId, Pid, ProcessSerialNumber};
use sugarplum_skylight_protocol::connection::{EventCaptureOptions, ServiceRequestId};
use sugarplum_skylight_protocol::session::NotifyKind;
use sugarplum_skylight_protocol::transaction::Opcode;

use crate::limits::MAX_SERVICE_REQUESTS_PER_TARGET;

pub use app::{AppConnection, Application, ServiceRequest};

/// The first connection ID handed out.
const FIRST_CONNECTION: ConnectionId = ConnectionId(0x10001);

/// One open connection: an app's, the relay's control socket, a presenter's or a tool's.
#[derive(Default)]
pub(crate) struct Connection {
    /// The process that opened the socket, if the transport knows it. The relay opens those of the apps.
    peer: Option<Pid>,
    /// Written only by [`Connections::register`].
    pid: Option<Pid>,
    /// What an app has said about itself, from its `NewConnectionPort` on.
    pub app: Option<AppConnection>,
    /// The process whose windows it presents buffers for (`ClientMessage::Present`).
    pub presents_for: Option<Pid>,
    /// Message ids of unhandled Mach routines already logged for it.
    unhandled: FxHashSet<MessageId>,
    /// Opcodes of transaction operations that are not read, already logged for it.
    unread: FxHashSet<Opcode>,
    /// The kinds of peer-triggered warning already logged for it.
    warned: FxHashSet<&'static str>,
}

/// The open connections.
pub(crate) struct Connections {
    /// In connection order, which is ID order.
    by_id: BTreeMap<ConnectionId, Connection>,
    next: ConnectionId,
    /// The next number for a show or hide request: they are counted across the session.
    next_service_request: ServiceRequestId,
}

impl Default for Connections {
    fn default() -> Self {
        Self {
            by_id: BTreeMap::new(),
            next: FIRST_CONNECTION,
            next_service_request: ServiceRequestId(1),
        }
    }
}

impl Connections {
    pub fn connect(&mut self, peer: Option<Pid>) -> Option<ConnectionId> {
        let id = self.next;
        self.next = ConnectionId(id.0.checked_add(1)?);
        let connection = Connection {
            peer,
            ..Connection::default()
        };
        self.by_id.insert(id, connection);
        Some(id)
    }

    /// Remove a client and return its process, if it has one.
    pub fn disconnect(&mut self, id: ConnectionId) -> Option<Pid> {
        self.by_id.remove(&id)?.pid
    }

    /// Whether a connection is open.
    pub fn contains(&self, id: ConnectionId) -> bool {
        self.by_id.contains_key(&id)
    }

    pub fn get_mut(&mut self, id: ConnectionId) -> Option<&mut Connection> {
        self.by_id.get_mut(&id)
    }

    /// Give a client its process. `false` if that is none, or if the client has one or does not exist.
    pub fn register(&mut self, id: ConnectionId, pid: Pid) -> bool {
        match self.by_id.get_mut(&id) {
            Some(connection) if connection.pid.is_none() && pid != Pid::default() => {
                connection.pid = Some(pid);
                true
            }
            _ => false,
        }
    }

    /// The oldest connection of a process, which gets its events.
    pub fn client_for(&self, pid: Pid) -> Option<ConnectionId> {
        self.by_id
            .iter()
            .find(|(_, connection)| connection.pid == Some(pid))
            .map(|(&id, _)| id)
    }

    /// The process that opened a connection's socket, if the transport knows it.
    pub fn peer_of(&self, id: ConnectionId) -> Option<Pid> {
        self.by_id.get(&id)?.peer
    }

    pub fn pid_of(&self, id: ConnectionId) -> Option<Pid> {
        self.by_id.get(&id)?.pid
    }

    pub fn is_connected(&self, pid: Pid) -> bool {
        self.client_for(pid).is_some()
    }

    /// What an app has said about itself on a connection.
    pub fn app(&self, id: ConnectionId) -> Option<&AppConnection> {
        self.by_id.get(&id)?.app.as_ref()
    }

    /// What an app has said about itself on a connection, to change.
    pub fn app_mut(&mut self, id: ConnectionId) -> Option<&mut AppConnection> {
        self.by_id.get_mut(&id)?.app.as_mut()
    }

    /// Every connection of an app with its process and what the app has said, in connection order.
    pub fn apps(&self) -> impl Iterator<Item = (ConnectionId, Pid, &AppConnection)> {
        self.by_id
            .iter()
            .filter_map(|(&id, connection)| Some((id, connection.pid?, connection.app.as_ref()?)))
    }

    /// The process serial number of the application a process registered.
    pub fn psn_of(&self, pid: Pid) -> Option<ProcessSerialNumber> {
        self.apps()
            .filter(|&(_, of, _)| of == pid)
            .find_map(|(_, _, app)| Some(app.application.as_ref()?.psn))
    }

    /// The connection and application registered under a process serial number.
    pub fn application(&self, psn: ProcessSerialNumber) -> Option<(ConnectionId, Pid)> {
        self.apps()
            .find(|(_, _, app)| {
                app.application
                    .as_ref()
                    .is_some_and(|registered| registered.psn == psn)
            })
            .map(|(id, pid, _)| (id, pid))
    }

    /// Whether a connection of process `pid` is to be woken for a notification of a kind: it named the kind itself, a
    /// connection of the process did so for all of them, or neither ever named any.
    pub fn wakes_for(&self, id: ConnectionId, pid: Pid, kind: NotifyKind) -> bool {
        let own = self.app(id).map(|app| &app.connection_interests);
        let of_process = self
            .apps()
            .filter(|&(_, of, _)| of == pid)
            .map(|(_, _, app)| &app.process_interests.1);
        let mut named = false;
        for interests in own.into_iter().chain(of_process) {
            if interests.contains(&kind) {
                return true;
            }
            named |= !interests.is_empty();
        }
        !named
    }

    /// Whether a connection other than `client` captures events and lets nobody else do so.
    pub fn events_are_captured_from(&self, client: ConnectionId) -> bool {
        self.apps()
            .filter(|&(id, _, _)| id != client)
            .filter_map(|(_, _, app)| app.event_capture)
            .any(|capture| capture.options.contains(EventCaptureOptions::EXCLUSIVE))
    }

    /// Queue a show or hide request about the application `psn` on its connection `target`, with the next number. `false`,
    /// which takes no number, if the queue is full or the connection is no app's.
    pub fn queue_service_request(
        &mut self,
        target: ConnectionId,
        op: u32,
        psn: ProcessSerialNumber,
    ) -> bool {
        let id = self.next_service_request;
        let Some(app) = self.app_mut(target) else {
            return false;
        };
        if app.service_requests.len() >= MAX_SERVICE_REQUESTS_PER_TARGET {
            return false;
        }
        app.service_requests
            .push_back(ServiceRequest { id, op, psn });
        self.next_service_request = ServiceRequestId(id.0.wrapping_add(1));
        true
    }

    /// The process that a connection presents for, if it is a presenter.
    pub fn presents_for(&self, id: ConnectionId) -> Option<Pid> {
        self.by_id.get(&id)?.presents_for
    }

    /// The connection that presents for process `pid`, if any.
    pub fn presenter_of(&self, pid: Pid) -> Option<ConnectionId> {
        self.by_id
            .iter()
            .find(|(_, connection)| connection.presents_for == Some(pid))
            .map(|(&id, _)| id)
    }

    /// `true` the first time a connection calls an unhandled Mach routine.
    pub fn first_unhandled(&mut self, id: ConnectionId, msgh_id: MessageId) -> bool {
        self.by_id
            .get_mut(&id)
            .is_none_or(|connection| connection.unhandled.insert(msgh_id))
    }

    /// `true` the first time a connection sends a transaction operation with this opcode, which is not read.
    pub fn first_unread(&mut self, id: ConnectionId, opcode: Opcode) -> bool {
        self.by_id
            .get_mut(&id)
            .is_none_or(|connection| connection.unread.insert(opcode))
    }

    /// `true` the first time a connection triggers a warning of this kind, so a peer cannot fill the log by repeating it.
    pub fn first_warning(&mut self, id: ConnectionId, kind: &'static str) -> bool {
        self.by_id
            .get_mut(&id)
            .is_none_or(|connection| connection.warned.insert(kind))
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::PortHandle;

    use super::*;

    #[test]
    fn an_operation_that_is_not_read_is_new_once_for_each_connection() {
        let mut connections = Connections::default();
        let [a, b] = [(); 2].map(|()| connections.connect(None).unwrap());
        let mut first = |id, opcode| connections.first_unread(id, Opcode(opcode));
        assert!(first(a, 0x50));
        assert!(!first(a, 0x50));
        assert!(first(a, 0x51));
        assert!(first(b, 0x50));
        assert!(!first(b, 0x50));
    }

    #[test]
    fn show_and_hide_requests_are_counted_across_the_session() {
        let mut connections = Connections::default();
        let psn = ProcessSerialNumber { high: 0, low: 1 };
        let apps = [(); 2].map(|()| {
            let id = connections.connect(None).unwrap();
            let app = AppConnection::new("com.apple.finder".into(), PortHandle::NULL);
            connections.get_mut(id).unwrap().app = Some(app);
            id
        });
        for app in apps {
            assert!(connections.queue_service_request(app, 2, psn));
        }
        connections.next_service_request = ServiceRequestId(u32::MAX);
        for app in apps {
            assert!(connections.queue_service_request(app, 2, psn));
        }
        // One that is no app's takes no number.
        let socket = connections.connect(None).unwrap();
        assert!(!connections.queue_service_request(socket, 2, psn));
        assert_eq!(connections.next_service_request, ServiceRequestId(1));
        let numbers = apps.map(|app| {
            let requests = &connections.app(app).unwrap().service_requests;
            requests
                .iter()
                .map(|request| request.id.0)
                .collect::<Vec<_>>()
        });
        assert_eq!(numbers, [vec![1, u32::MAX], vec![2, 0]]);
    }
}
