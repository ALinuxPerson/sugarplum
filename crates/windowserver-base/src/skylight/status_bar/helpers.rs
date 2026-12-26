//! How the routines about the menu bar are answered, for the log, and what the app of a status item is told of it.

use sugarplum_models::ConnectionId;
use sugarplum_skylight_protocol::connection::event_stream::NotificationRecord;
use sugarplum_skylight_protocol::status_bar::StatusBarCall;

use crate::skylight::helpers::Outcome;
use crate::{Backings, Outgoing, WindowKey, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// The menu bar has room for a status item now, or no more: tell the connection that owns it, if it is one of Apple's
    /// SkyLight.
    pub(crate) fn status_item_shown(
        &mut self,
        (pid, wid): WindowKey,
        owner: ConnectionId,
        shown: bool,
        fx: &mut Outgoing,
    ) {
        let sequence = self.session.next_notification();
        let notification = NotificationRecord::status_item(wid, shown, sequence);
        self.queue_notification_for(owner, pid, notification, &mut fx.deliveries);
    }
}

pub(in crate::skylight) const fn outcome(call: &StatusBarCall) -> Outcome {
    match call {
        StatusBarCall::PreferredPosition(_) | StatusBarCall::UsesRtlLayout(_) => Outcome::Answered,
        StatusBarCall::MenuBarExists(_) | StatusBarCall::Metrics(_) => Outcome::Provisional,
    }
}
