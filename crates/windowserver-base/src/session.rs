//! The session itself: its user, and what its special clients, such as Dock, have told the server about it.

use sugarplum_models::ConnectionId;
use sugarplum_skylight_protocol::connection::SessionUser;

use crate::DockPlace;

/// What is kept for the session.
#[derive(Debug)]
pub(crate) struct SessionState {
    /// The user the compositor runs as, which the session dictionary names (`CopySessionClientDictionary`). This crate does
    /// no I/O: the compositor looks it up.
    user: SessionUser,
    /// The number of the last notification that was posted: they are counted across the session.
    last_notification: u32,
    /// The connection that speaks for the whole session, which is Dock's, until it closes.
    universal_owner: Option<ConnectionId>,
    /// Where the Dock is, as this connection said last, until it closes.
    dock_place: Option<(ConnectionId, DockPlace)>,
}

impl SessionState {
    /// A session of this user, which no client has said anything about.
    pub const fn new(user: SessionUser) -> Self {
        Self {
            user,
            last_notification: 0,
            universal_owner: None,
            dock_place: None,
        }
    }

    /// The user the compositor runs as.
    pub const fn user(&self) -> &SessionUser {
        &self.user
    }

    /// The number of a notification that is about to be posted.
    pub const fn next_notification(&mut self) -> u32 {
        self.last_notification = self.last_notification.wrapping_add(1);
        self.last_notification
    }

    /// Make a connection the universal owner if there is none. Returns whether it is the owner now.
    pub fn claim_universal_owner(&mut self, client: ConnectionId) -> bool {
        *self.universal_owner.get_or_insert(client) == client
    }

    /// Whether a connection is the universal owner.
    pub fn is_universal_owner(&self, client: ConnectionId) -> bool {
        self.universal_owner == Some(client)
    }

    /// Keep where the Dock is, as a connection says it, in place of what any said before.
    pub const fn set_dock_place(&mut self, client: ConnectionId, place: DockPlace) {
        self.dock_place = Some((client, place));
    }

    /// Where the Dock is, if a connection that is still open said so last.
    pub fn dock_place(&self) -> Option<DockPlace> {
        self.dock_place.map(|(_, place)| place)
    }

    /// Forget what a connection that closed was or said: the universal owner, and where the Dock is.
    pub fn forget(&mut self, client: ConnectionId) {
        self.universal_owner.take_if(|owner| *owner == client);
        self.dock_place.take_if(|(owner, _)| *owner == client);
    }
}
