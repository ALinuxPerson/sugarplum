//! Where the Dock is.

use sugarplum_skylight_protocol::session::{
    GetDockRectWithReason, GetDockRectWithReasonReply, SetDockRectWithReason,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::{Backings, DockPlace};

impl Handler for GetDockRectWithReason {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let DockPlace {
            rect,
            reason,
            orientation,
        } = cx.server.dock_place();
        Ok(GetDockRectWithReasonReply {
            rect,
            reason,
            orientation,
        })
    }
}

/// Kept until the connection closes. As on Big Sur, any client may say where the Dock is.
impl Handler for SetDockRectWithReason {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Self {
            rect,
            reason,
            orientation,
        } = self;
        tracing::info!(
            cid = cx.client.0,
            ?rect,
            ?reason,
            ?orientation,
            "Dock place"
        );
        let place = DockPlace {
            rect,
            reason,
            orientation,
        };
        cx.server.set_dock_place(cx.client, place);
        Ok(())
    }
}
