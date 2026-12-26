//! Which background events an app wants, and where.

use sugarplum_models::{ConnectionId, EventMask};

use crate::background::{BackgroundRegion, Shape, event_type};
use crate::{Backings, InputAction, Outgoing, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Set the background events an app wants, which are none for an empty `mask`, and where it wants them. With no `region`
    /// the one it has stays, whatever its mask was: the whole screen until it sets another.
    ///
    /// A shape set under the pointer sends [`InputAction::Entered`] at once, as
    /// if the pointer had just arrived, if the mask asks for it.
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
        let old = self.background.shapes.remove(&client);
        // An app that wanted nothing was told of no crossing.
        let was = old
            .as_ref()
            .is_some_and(|shape| shape.inside && !shape.mask.is_empty());
        let mut shape = Shape {
            mask,
            region: region
                .or_else(|| old.map(|old| old.region))
                .unwrap_or_default(),
            inside: false,
        };
        shape.inside = shape.contains(self.pointer.position);
        let action = if shape.inside {
            InputAction::Entered
        } else {
            InputAction::Exited
        };
        let transition = (shape.inside != was).then_some(action);
        let wanted = transition
            .is_some_and(|action| event_type(action, None).is_some_and(|event| shape.wants(event)));
        self.background.shapes.insert(client, shape);
        if let (true, Some(action)) = (wanted, transition) {
            let under = self.target_at(self.pointer.position);
            self.send_background(client, action, under, fx);
        }
    }
}
