//! Apple's routines that order and find windows. They end in the functions that the socket protocol and the pointer use, so
//! there is one order and one answer to which window is at a point.

use sugarplum_mig::connection::array_reply;
use sugarplum_mig::message::status_reply;
use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
use sugarplum_mig::window::{
    AddWindowToWindowOrderingGroup, FindWindow, FindWindowReply, FoundWindow, OrderWindow,
    WindowRoutingRecordsForScreenLocation, done, routing_records,
};
use sugarplum_models::{
    ConnectionId, DesktopPoint, OrderMode, OrderPlace, Pid, ReturnCode, WindowId,
};
use sugarplum_protocol::ClientMessage;
use sugarplum_windowserver_base::{Backings, Effects, HitStart};

use crate::MachWindowServer;
use crate::request::{Answer, reply};

impl<B: Backings> MachWindowServer<B> {
    /// `OrderWindow`, as the socket path's `Order`. Only the owner of a window may order it: Apple's server asks for a right
    /// on the window, which here only its owner has.
    pub(super) fn order_window(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: OrderWindow,
        fx: &mut Effects,
    ) -> Answer {
        let OrderWindow {
            wid,
            mode,
            relative,
        } = request;
        let status = if !self.server.may_change_window(client, pid, wid) {
            ReturnCode::CG_FAILURE
        } else if let OrderMode::Place(place) = mode {
            let message = ClientMessage::Order {
                wid,
                place,
                relative_to: relative,
            };
            self.apply_request(pid, message, fx);
            ReturnCode::SUCCESS
        } else {
            ReturnCode::CG_ILLEGAL_ARGUMENT
        };
        tracing::debug!(
            pid = pid.0,
            wid = wid.0,
            mode = i32::from(mode),
            relative = relative.0,
            status = status.0,
            "OrderWindow"
        );
        reply(status_reply(OrderWindow::ID, status))
    }

    /// `AddWindowToWindowOrderingGroup`, as the socket path's `AddToOrderingGroup`, which refuses a parent of another connection
    /// and one that is attached to the window itself. The client hears nothing of it: the message has no reply.
    pub(super) fn add_to_ordering_group(
        &mut self,
        pid: Pid,
        request: AddWindowToWindowOrderingGroup,
        fx: &mut Effects,
    ) -> Answer {
        let message = ClientMessage::AddToOrderingGroup {
            parent: request.parent,
            child: request.wid,
            ordering: request.ordering,
        };
        self.apply_request(pid, message, fx);
        reply(done::<AddWindowToWindowOrderingGroup>())
    }

    /// `FindWindow`: the front window at a point, or the menu bar. The two flags are not understood and not acted on.
    pub(super) fn find_window_at(&self, request: FindWindow) -> Answer {
        let start = match (request.start, request.relation) {
            (WindowId::NONE, _) => HitStart::Front,
            (wid, OrderMode::Place(OrderPlace::Below)) => HitStart::Below(wid),
            (wid, _) => HitStart::At(wid),
        };
        reply(ReplyMessage::encode(&FindWindowReply(
            self.found_window(request.point, start),
        )))
    }

    /// `WindowRoutingRecordsForScreenLocation`: who gets an event at a point. Every window here is drawn by its owner alone,
    /// so there is one record.
    pub(super) fn routing_records_at(
        &self,
        request: WindowRoutingRecordsForScreenLocation,
    ) -> Answer {
        reply(
            self.found_window(request.point, HitStart::Front)
                .map_or_else(
                    || {
                        let id = WindowRoutingRecordsForScreenLocation::ID;
                        status_reply(id, ReturnCode::CG_FAILURE)
                    },
                    |found| {
                        array_reply::<WindowRoutingRecordsForScreenLocation>(routing_records(
                            &found,
                        ))
                    },
                ),
        )
    }

    /// The window at a point that input finds, as the two routines answer it.
    fn found_window(&self, point: DesktopPoint, start: HitStart) -> Option<FoundWindow> {
        let hit = self.server.hit_test(point, start)?;
        Some(FoundWindow {
            wid: hit.wid,
            // Nobody owns the menu bar until an app is in front.
            owner: hit.owner.unwrap_or(ConnectionId(0)),
            point: hit.point,
        })
    }
}
