//! Apple's routines that order and find windows. They end in the functions that the pointer uses too, so there is one order
//! and one answer to which window is at a point.

use sugarplum_models::{OrderMode, OrderPlace, ReturnCode, WindowId};
use sugarplum_skylight_protocol::replies::ArrayReply;
use sugarplum_skylight_protocol::window::{
    AddWindowToWindowOrderingGroup, FindWindow, FindWindowReply, OrderWindow,
    WindowRoutingRecordsForScreenLocation, routing_records,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::{Reason, status};
use crate::skylight::window::handler::{WindowHandler, on_window};
use crate::{Backings, HitStart, WindowKey};

/// Only the owner of a window may order it: Apple's server asks for a right on the window, which here only its owner has.
impl Handler for OrderWindow {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Self {
            wid,
            mode,
            relative,
        } = self;
        let ordered = if !cx.server.may_change_window(cx.client, cx.pid, wid) {
            Err(Reason::OtherWindow(wid).with(ReturnCode::CG_FAILURE))
        } else if let OrderMode::Place(place) = mode {
            cx.server
                .order_window((cx.pid, wid), place, relative, cx.fx);
            cx.server.tell_clients(cx.fx);
            Ok(())
        } else {
            Err(Reason::NoOrderMode(mode).with(ReturnCode::CG_ILLEGAL_ARGUMENT))
        };
        tracing::debug!(
            pid = cx.pid.0,
            wid = wid.0,
            mode = i32::from(mode),
            relative = relative.0,
            status = status(&ordered).0,
            "OrderWindow"
        );
        ordered
    }
}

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

/// A parent of another connection and one that is attached to the window itself are refused. The client hears nothing of it:
/// the message has no reply.
impl WindowHandler for AddWindowToWindowOrderingGroup {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .add_to_ordering_group(key, self.parent, self.ordering);
        Ok(())
    }
}
