use std::collections::BTreeMap;

use sugarplum_models::{ConnectionId, Pid};

use crate::WindowKey;

/// The first connection ID handed out.
const FIRST_CONNECTION: ConnectionId = ConnectionId(0x10001);

/// The connected clients.
pub(crate) struct Sessions {
    /// The process of each, once it is registered, in connection order, which is ID order.
    clients: BTreeMap<ConnectionId, Option<Pid>>,
    next: ConnectionId,
    /// The front app: it has the menu bar and, unless [`Sessions::key_focus`] or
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

impl Default for Sessions {
    fn default() -> Self {
        Self {
            clients: BTreeMap::new(),
            next: FIRST_CONNECTION,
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
        self.clients.insert(id, None);
        Some(id)
    }

    /// Remove a client and return its process, if it has one.
    pub fn disconnect(&mut self, id: ConnectionId) -> Option<Pid> {
        self.clients.remove(&id)?
    }

    /// Give a client its process. `false` if that is none, or if the client has one or does not exist.
    pub fn register(&mut self, id: ConnectionId, pid: Pid) -> bool {
        match self.clients.get_mut(&id) {
            Some(client @ None) if pid != Pid::default() => {
                *client = Some(pid);
                true
            }
            _ => false,
        }
    }

    /// The oldest connection of a process, which gets its events.
    pub fn client_for(&self, pid: Pid) -> Option<ConnectionId> {
        self.clients
            .iter()
            .find(|&(_, &client)| client == Some(pid))
            .map(|(&id, _)| id)
    }

    pub fn pid_of(&self, id: ConnectionId) -> Option<Pid> {
        *self.clients.get(&id)?
    }

    pub fn is_connected(&self, pid: Pid) -> bool {
        self.client_for(pid).is_some()
    }
}
