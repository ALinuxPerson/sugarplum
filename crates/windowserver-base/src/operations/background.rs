//! Which background events an app wants, and where.

use sugarplum_models::{ConnectionId, EventMask};

use crate::background::BackgroundRegion;
use crate::{Backings, Outgoing, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Set the background events an app wants, which are none for an empty `mask`, and where it wants them, and tell it of the
    /// crossing that follows, if any (`Background::set_shape`).
    pub(crate) fn set_background(
        &mut self,
        client: ConnectionId,
        mask: EventMask,
        region: Option<BackgroundRegion>,
        fx: &mut Outgoing,
    ) {
        tracing::debug!(
            cid = client.0,
            mask = mask.bits(),
            ?region,
            "background events"
        );
        let position = self.pointer.position();
        let crossing = self.background.set_shape(client, mask, region, position);
        if let Some(action) = crossing {
            let under = self.target_at(position);
            self.send_background(client, action, under, fx);
        }
    }
}
