//! Which window an event is for, and which events a window gets. The routines that find a window end in the function that the
//! pointer uses too, so there is one answer to which window is at a point.

use sugarplum_models::{OrderMode, OrderPlace, ReturnCode, WindowId};
use sugarplum_skylight_protocol::replies::ArrayReply;
use sugarplum_skylight_protocol::window::{
    FindWindow, FindWindowReply, PackagesEnableWindowOcclusionNotifications, SetMouseFocusWindow,
    SetWindowEventMask, WindowRoutingRecordsForScreenLocation, WindowSetTrustedForObscuring,
    routing_records,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::skylight::window::handler::{WindowHandler, on_window, stored};
use crate::{Backings, HitStart, WindowKey};

/// The front window at a point, or the menu bar. The two flags are not understood and not acted on.
impl Handler for FindWindow {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let start = match (self.start, self.relation) {
            (WindowId::NONE, _) => HitStart::Front,
            (wid, OrderMode::Place(OrderPlace::Below)) => HitStart::Below(wid),
            (wid, _) => HitStart::At(wid),
        };
        Ok(FindWindowReply(cx.server.found_window(self.point, start)))
    }
}

/// Who gets an event at a point. Every window here is drawn by its owner alone, so there is one record.
impl Handler for WindowRoutingRecordsForScreenLocation {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let found = cx.server.found_window(self.point, HitStart::Front);
        let found = found.ok_or(Reason::NoWindowAt(self.point).with(ReturnCode::CG_FAILURE))?;
        Ok(ArrayReply::new(routing_records(&found)))
    }
}

impl Handler for SetMouseFocusWindow {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(
            pid = cx.pid.0,
            wid = self.wid.0,
            "SetMouseFocusWindow: not acted on"
        );
        Ok(())
    }
}

impl WindowHandler for PackagesEnableWindowOcclusionNotifications {
    on_window!(Change, Stored);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_on_window(key, |attributes| {
            attributes.occlusion_notifications = self.enable;
        });
        // False in 8 of 8: nothing says the window is occluded, and nothing is notified yet.
        Ok(false)
    }
}

stored! {
    SetWindowEventMask => |held, sent| held.event_mask = sent.mask;
    WindowSetTrustedForObscuring => |held, sent| held.trusted_for_obscuring = sent.trusted;
}
