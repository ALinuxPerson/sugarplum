//! What the session's special clients, such as Dock, have told the server about the session.

use sugarplum_models::ConnectionId;

/// What is kept for the session, each until the connection it came from closes unless it says otherwise.
#[derive(Debug, Default)]
pub(crate) struct SessionState {
    /// The number of the last notification that was posted: they are counted across the session.
    last_notification: u32,
    /// `SetNotificationConnectionForWorkspaces`: the connection that wants to hear of changes to Spaces. What it is to be
    /// sent is not known, so it is sent nothing.
    pub spaces_listener: Option<ConnectionId>,
    /// `SetPreferencesForWorkspaces`: whether activating an app is to switch to a Space with its windows, if a client said.
    /// Nothing switches Spaces yet.
    pub switch_space_on_activation: Option<bool>,
}

impl SessionState {
    /// The number of a notification that is about to be posted.
    pub const fn next_notification(&mut self) -> u32 {
        self.last_notification = self.last_notification.wrapping_add(1);
        self.last_notification
    }

    /// Forget the connection that wants to hear of changes to Spaces, if it is the one that closed. The preference for
    /// Spaces is the user's, and stays.
    pub fn forget(&mut self, client: ConnectionId) {
        self.spaces_listener
            .take_if(|connection| *connection == client);
    }
}
