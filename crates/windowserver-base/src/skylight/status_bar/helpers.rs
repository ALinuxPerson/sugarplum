//! What the app of a status item is told of the menu bar.

use sugarplum_models::ConnectionId;
use sugarplum_skylight_protocol::connection::event_stream::NotificationRecord;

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
