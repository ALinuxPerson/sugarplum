use std::collections::BTreeMap;

use rustc_hash::FxHashSet;
use sugarplum_models::{ConnectionId, MessageId, Pid, PortHandle, ProcessSerialNumber};

use crate::mach::MachConnection;

use crate::WindowKey;

/// The first connection ID handed out.
const FIRST_CONNECTION: ConnectionId = ConnectionId(0x10001);

/// One client socket.
#[derive(Default)]
struct Client {
    registered: bool,
    pid: Option<Pid>,
    /// What a Mach client said about itself, once it has connected.
    mach: Option<MachConnection>,
    /// Message ids of unhandled Mach routines already logged for this client.
    unhandled: FxHashSet<MessageId>,
    /// The kinds of peer-triggered warning already logged for this client.
    warned: FxHashSet<&'static str>,
}

/// The connected clients and what is remembered about their processes.
pub(crate) struct Sessions {
    /// In connection order, which is ID order.
    clients: BTreeMap<ConnectionId, Client>,
    next: ConnectionId,
    /// Apps that never own the menu bar.
    ui_elements: FxHashSet<Pid>,
    /// Apps already told the keyboard layout.
    layout_sent: FxHashSet<Pid>,
    /// The front app: it has the menu bar and, unless [`Sessions::key_focus`] says otherwise, the keyboard.
    pub active: Option<Pid>,
    /// A window whose app gets the keys although the app is not the front one, such as a
    /// nonactivating panel that was clicked. Cleared when the front app changes.
    pub key_focus: Option<WindowKey>,
    /// The window of a left press whose click activation has not happened yet: it waits for the
    /// owner's deferred-ordering request or for the release.
    pub pending_click: Option<WindowKey>,
}

impl Default for Sessions {
    fn default() -> Self {
        Self {
            clients: BTreeMap::new(),
            next: FIRST_CONNECTION,
            ui_elements: FxHashSet::default(),
            layout_sent: FxHashSet::default(),
            active: None,
            key_focus: None,
            pending_click: None,
        }
    }
}

impl Sessions {
    pub fn connect(&mut self) -> Option<ConnectionId> {
        let id = self.next;
        self.next = ConnectionId(id.0.checked_add(1)?);
        self.clients.insert(id, Client::default());
        Some(id)
    }

    /// Remove a client and return its process, if it named one.
    pub fn disconnect(&mut self, id: ConnectionId) -> Option<Pid> {
        self.clients.remove(&id)?.pid
    }

    pub fn identify(&mut self, id: ConnectionId, pid: Pid) -> bool {
        pid != Pid::default()
            && self
                .clients
                .get_mut(&id)
                .is_some_and(|client| *client.pid.get_or_insert(pid) == pid)
    }

    /// Keep what a Mach client named when it connected.
    pub fn set_mach(&mut self, id: ConnectionId, bundle: String, event_port: PortHandle) {
        if let Some(client) = self.clients.get_mut(&id) {
            client.mach = Some(MachConnection::new(bundle, event_port));
        }
    }

    /// A Mach client's connection record.
    pub fn mach(&self, id: ConnectionId) -> Option<&MachConnection> {
        self.clients.get(&id)?.mach.as_ref()
    }

    /// The process serial number of the application a process registered over Mach.
    pub fn psn_of(&self, pid: Pid) -> Option<ProcessSerialNumber> {
        self.clients.values().find_map(|client| {
            let app = client.mach.as_ref()?.application.as_ref()?;
            (client.pid == Some(pid)).then_some(app.psn)
        })
    }

    /// A Mach client's connection record, to change.
    pub fn mach_mut(&mut self, id: ConnectionId) -> Option<&mut MachConnection> {
        self.clients.get_mut(&id)?.mach.as_mut()
    }

    /// The connection and application registered under a process serial number.
    pub fn application(&self, psn: ProcessSerialNumber) -> Option<(ConnectionId, Pid)> {
        self.clients.iter().find_map(|(&id, client)| {
            let app = client.mach.as_ref()?.application.as_ref()?;
            (app.psn == psn).then_some((id, client.pid?))
        })
    }

    /// The bundle identifier a Mach client named.
    pub fn bundle_of(&self, id: ConnectionId) -> Option<&str> {
        self.clients
            .get(&id)?
            .mach
            .as_ref()
            .map(|mach| mach.bundle.as_str())
    }

    /// The relay handle of the port a Mach client wants event wakeups on.
    pub fn event_port_of(&self, id: ConnectionId) -> Option<PortHandle> {
        self.clients
            .get(&id)?
            .mach
            .as_ref()
            .map(|mach| mach.event_port)
    }

    /// `true` the first time a connection calls an unhandled Mach routine.
    pub fn first_unhandled(&mut self, id: ConnectionId, msgh_id: MessageId) -> bool {
        self.clients
            .get_mut(&id)
            .is_none_or(|client| client.unhandled.insert(msgh_id))
    }

    /// `true` the first time a connection triggers a warning of this kind, so a peer cannot fill the log by repeating it.
    pub fn first_warning(&mut self, id: ConnectionId, kind: &'static str) -> bool {
        self.clients
            .get_mut(&id)
            .is_none_or(|client| client.warned.insert(kind))
    }

    pub fn contains(&self, id: ConnectionId) -> bool {
        self.clients.contains_key(&id)
    }

    pub fn register(&mut self, id: ConnectionId) {
        if let Some(client) = self.clients.get_mut(&id) {
            client.registered = true;
        }
    }

    pub fn is_registered(&self, id: ConnectionId) -> bool {
        self.clients
            .get(&id)
            .is_some_and(|client| client.registered)
    }

    /// Every registered client with the process it named, in connection order.
    pub fn registered(&self) -> impl Iterator<Item = (ConnectionId, Pid)> {
        self.clients
            .iter()
            .filter(|(_, client)| client.registered)
            .filter_map(|(&id, client)| Some((id, client.pid?)))
    }

    /// The oldest connection of a process, which gets its events.
    pub fn client_for(&self, pid: Pid) -> Option<ConnectionId> {
        self.clients
            .iter()
            .find(|(_, client)| client.pid == Some(pid))
            .map(|(&id, _)| id)
    }

    /// The process a connection named.
    pub fn pid_of(&self, id: ConnectionId) -> Option<Pid> {
        self.clients.get(&id)?.pid
    }

    /// Whether a process has a connection that connected over Mach (`NewConnectionPort`).
    pub fn has_mach_connection(&self, pid: Pid) -> bool {
        self.clients
            .values()
            .any(|client| client.pid == Some(pid) && client.mach.is_some())
    }

    /// Whether `id` is a connection that connected over Mach.
    pub fn is_mach(&self, id: ConnectionId) -> bool {
        self.clients
            .get(&id)
            .is_some_and(|client| client.mach.is_some())
    }

    pub fn is_connected(&self, pid: Pid) -> bool {
        self.client_for(pid).is_some()
    }

    pub fn set_ui_element(&mut self, pid: Pid, ui_element: bool) {
        if ui_element {
            self.ui_elements.insert(pid);
        } else {
            self.ui_elements.remove(&pid);
        }
    }

    pub fn is_ui_element(&self, pid: Pid) -> bool {
        self.ui_elements.contains(&pid)
    }

    /// `true` the first time, when the layout still has to be sent.
    pub fn needs_layout(&mut self, pid: Pid) -> bool {
        self.layout_sent.insert(pid)
    }

    /// Forget a process whose last socket closed.
    pub fn forget(&mut self, pid: Pid) {
        self.ui_elements.remove(&pid);
        self.layout_sent.remove(&pid);
    }
}
