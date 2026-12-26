//! Taking the keys from the front app without becoming it, and giving them back.

use sugarplum_models::{ConnectionId, KeyFocusId, KeyFocusOptions};

use crate::key_focus::report;
use crate::{Backings, Outgoing, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Send the keys to `client` until it releases them, whatever app is in front. `None` if its process is the front one and
    /// nobody took the keys from it.
    pub(crate) fn take_key_focus(
        &mut self,
        client: ConnectionId,
        options: KeyFocusOptions,
        fx: &mut Outgoing,
    ) -> Option<KeyFocusId> {
        let pid = self.connections.pid_of(client)?;
        let front = self.connections.active;
        if self.key_focus.head().is_none() && front == Some(pid) {
            return None;
        }
        let (id, notices) = self.key_focus.take(client, options, front);
        tracing::info!(
            pid = pid.0,
            cid = client.0,
            id = id.0,
            options = format_args!("{:#x}", options.bits()),
            "key focus taken"
        );
        report(notices, fx);
        Some(id)
    }

    /// Release what one [`Self::take_key_focus`] of `client`'s took. Returns whether there was such a one.
    ///
    /// Apple's server takes any connection's id from anyone. Here only its own connection releases it, so that no client can take
    /// the keys away from another.
    pub(crate) fn release_key_focus(
        &mut self,
        client: ConnectionId,
        id: KeyFocusId,
        fx: &mut Outgoing,
    ) -> bool {
        let released = self.key_focus.release(client, id, self.connections.active);
        tracing::info!(
            cid = client.0,
            id = id.0,
            released = released.is_some(),
            "key focus released"
        );
        let known = released.is_some();
        report(released.unwrap_or_default(), fx);
        known
    }
}
