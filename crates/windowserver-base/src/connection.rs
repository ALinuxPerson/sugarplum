//! The open connections: which process each is of, and what is kept for it.

mod app;

use std::collections::BTreeMap;

use rustc_hash::FxHashSet;
use sugarplum_models::{ConnectionId, MessageId, Pid, ProcessSerialNumber};
use sugarplum_skylight_protocol::connection::EventCaptureOptions;
use sugarplum_skylight_protocol::session::NotifyKind;

use crate::WindowKey;

pub use app::{AppConnection, Application, ServiceRequest};

/// The first connection ID handed out.
const FIRST_CONNECTION: ConnectionId = ConnectionId(0x10001);

/// One open connection: an app's, the relay's control socket, a presenter's or a tool's.
#[derive(Default)]
pub(crate) struct Connection {
    /// Written only by [`Connections::register`].
    pid: Option<Pid>,
    /// What an app has said about itself, from its `NewConnectionPort` on.
    pub app: Option<AppConnection>,
    /// The process whose windows it presents buffers for (`ClientMessage::Present`).
    pub presents_for: Option<Pid>,
    /// Message ids of unhandled Mach routines already logged for it.
    unhandled: FxHashSet<MessageId>,
    /// The kinds of peer-triggered warning already logged for it.
    warned: FxHashSet<&'static str>,
}

/// The open connections.
pub(crate) struct Connections {
    /// In connection order, which is ID order.
    by_id: BTreeMap<ConnectionId, Connection>,
    next: ConnectionId,
    /// The front app: it has the menu bar and, unless [`Connections::key_focus`] or
    /// [`KeyFocusStack`](crate::key_focus::KeyFocusStack) says otherwise, the keyboard.
    pub active: Option<Pid>,
    /// A window whose app gets the keys although the app is not the front one, such as a
    /// nonactivating panel that was clicked. Cleared when the front app changes. A connection that took the keys goes before
    /// it.
    pub key_focus: Option<WindowKey>,
    /// The window of a left press whose click activation has not happened yet: it waits for the
    /// owner's deferred-ordering request or for the release.
    pub pending_click: Option<WindowKey>,
}

impl Default for Connections {
    fn default() -> Self {
        Self {
            by_id: BTreeMap::new(),
            next: FIRST_CONNECTION,
            active: None,
            key_focus: None,
            pending_click: None,
        }
    }
}

impl Connections {
    pub fn connect(&mut self) -> Option<ConnectionId> {
        let id = self.next;
        self.next = ConnectionId(id.0.checked_add(1)?);
        self.by_id.insert(id, Connection::default());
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

    /// `true` the first time a connection triggers a warning of this kind, so a peer cannot fill the log by repeating it.
    pub fn first_warning(&mut self, id: ConnectionId, kind: &'static str) -> bool {
        self.by_id
            .get_mut(&id)
            .is_none_or(|connection| connection.warned.insert(kind))
    }
}
