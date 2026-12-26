//! What the session's special clients, such as Dock, have told the server about the session.

use std::collections::{BTreeMap, BTreeSet};

use sugarplum_models::{ConnectionId, ProcessSerialNumber};
use sugarplum_skylight_protocol::connection::{CursorSeed, SpecialKey};

/// What is kept for the session, each until the connection it came from closes unless it says otherwise.
#[derive(Debug, Default)]
pub(crate) struct SessionState {
    /// The number of the last notification that was posted: they are counted across the session.
    last_notification: u32,
    /// `RegisterForKey`: the process that a special key is for, and the connection that said so. Nothing here presses one
    /// yet.
    pub special_keys: BTreeMap<SpecialKey, (ProcessSerialNumber, ConnectionId)>,
    /// `SetNotificationConnectionForWorkspaces`: the connection that wants to hear of changes to Spaces. What it is to be
    /// sent is not known, so it is sent nothing.
    pub spaces_listener: Option<ConnectionId>,
    /// `SetPreferencesForWorkspaces`: whether activating an app is to switch to a Space with its windows, if a client said.
    /// Nothing switches Spaces yet.
    pub switch_space_on_activation: Option<bool>,
    /// `RegisterCursorImages`: the names of the cursors that are for every connection. They outlive the one that registered
    /// them.
    pub cursors: BTreeSet<String>,
    /// How many times a cursor was taken as it was registered.
    pub cursor_seed: CursorSeed,
}

impl SessionState {
    /// The number of a notification that is about to be posted.
    pub const fn next_notification(&mut self) -> u32 {
        self.last_notification = self.last_notification.wrapping_add(1);
        self.last_notification
    }

    /// Forget what a connection that closed had said. The preferences are the user's and the cursors the
    /// session's, and stay.
    pub fn forget(&mut self, client: ConnectionId) {
        self.spaces_listener
            .take_if(|connection| *connection == client);
        self.special_keys
            .retain(|_, (_, connection)| *connection != client);
    }
}
