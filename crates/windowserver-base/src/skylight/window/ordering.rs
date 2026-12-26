//! Apple's routines that order windows. They end in the function that the pointer uses too, so there is one order.

use sugarplum_models::{OrderMode, OrderPlace, ReturnCode, WindowId, WindowLevel};
use sugarplum_skylight_protocol::replies::WordsReply;
use sugarplum_skylight_protocol::window::{
    AddWindowToWindowOrderingGroup, BlockWindowOrdering, DoDeferredOrdering, GetWindowLevel,
    GetWindowLevelReply, GetWindowOrderingGroup, OrderFrontConditionally, OrderWindow,
    OrderingGroupReply, RemoveWindowFromWindowOrderingGroup, ReorderWindows, SetWindowLevel,
    WindowIsOrderedIn,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::{Reason, status};
use crate::skylight::window::handler::{WindowHandler, on_window};
use crate::{Backings, Window, WindowKey};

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

/// Apple's server compares the number with a counter of the orderings it did. There is none here, so nothing is ever held
/// back.
impl Handler for BlockWindowOrdering {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if self.number != 0 {
            tracing::debug!(
                pid = cx.pid.0,
                number = self.number,
                "BlockWindowOrdering: not acted on"
            );
        }
        Ok(WordsReply::new([0]))
    }
}

impl WindowHandler for SetWindowLevel {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_window_level(key, self.level, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

impl WindowHandler for GetWindowLevel {
    on_window!(Read, Answered);

    fn for_menu_bar<B: Backings>(&self, _: &Cx<'_, B>) -> Option<Answer<Self>> {
        let level = WindowLevel::MainMenu;
        Some(Ok(GetWindowLevelReply { level }))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let level = win.map_or(WindowLevel::Normal, Window::own_level);
        Ok(GetWindowLevelReply { level })
    }
}

/// The window's ordered state, not whether it is drawn: a window fading out is still drawn and not ordered in.
impl WindowHandler for WindowIsOrderedIn {
    on_window!(Read, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(cx.server.window(key).is_some_and(Window::is_ordered_in))
    }
}

impl WindowHandler for GetWindowOrderingGroup {
    on_window!(Read, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(OrderingGroupReply {
            windows: cx.server.ordering_group(key),
        })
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

impl WindowHandler for RemoveWindowFromWindowOrderingGroup {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.remove_from_ordering_group(key);
        Ok(())
    }
}

/// The window is ordered in front whatever the event time, which is 0 at launch (docs/internals/events-and-menus.md); whether
/// WindowServer skips a stale one is not established.
impl WindowHandler for OrderFrontConditionally {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .order_window(key, OrderPlace::Above, WindowId::NONE, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

/// Apple's server brings the window to the front if `force` is set or the event number is newer than the last one it handled,
/// then activates the process if `activate` is set (docs/internals/windowserver-mig.md, "Smaller routines"). Ours completes
/// the pending click only and does not act on the two flags.
impl WindowHandler for DoDeferredOrdering {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(
            pid = cx.pid.0,
            wid = self.wid.0,
            psn = %self.psn,
            force = self.force,
            activate = self.activate,
            event_time_ns = self.event_time.as_nanos(),
            event_number = self.event_number,
            activation_number = self.activation_number,
            "deferred ordering"
        );
        cx.server.complete_pending_click(key, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

/// Provisional: nothing says what it reorders.
impl Handler for ReorderWindows {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(())
    }
}
