//! Apple's routines that order and find windows. They end in the functions that the socket protocol and the pointer use, so
//! there is one order and one answer to which window is at a point.

use sugarplum_mig::connection::array_reply;
use sugarplum_mig::message::status_reply;
use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
use sugarplum_mig::transaction::{Operation, OperationList, TransactionCommitAsync};
use sugarplum_mig::window::{
    FindWindow, FindWindowReply, FoundWindow, OrderWindow, WindowRoutingRecordsForScreenLocation,
    done, routing_records,
};
use sugarplum_models::{
    ConnectionId, DesktopPoint, OrderMode, OrderPlace, Pid, ReturnCode, WindowId,
};
use sugarplum_protocol::ClientMessage;
use sugarplum_protocol::transaction::{self, MAX_OPERATIONS};
use sugarplum_windowserver_base::{Backings, Effects, HitStart};

use super::{Answer, MachWindowServer, reply};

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
        let status = if !self.server.owns_window(client, pid, wid) {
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

    /// `TransactionCommitAsync`: apply the operations as one step, as the socket path's `Transaction` does. An operation
    /// with an order mode that does not exist is skipped, as one on a window the sender does not own is.
    pub(super) fn commit_transaction(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: &TransactionCommitAsync,
        fx: &mut Effects,
    ) -> Answer {
        const fn shared(operation: Operation) -> Option<transaction::Operation> {
            Some(match operation {
                Operation::Order {
                    wid,
                    mode: OrderMode::Place(place),
                    relative,
                } => transaction::Operation::Order {
                    wid,
                    place,
                    relative,
                },
                Operation::OrderGroup {
                    wid,
                    mode: OrderMode::Place(place),
                    relative,
                } => transaction::Operation::OrderGroup {
                    wid,
                    place,
                    relative,
                },
                Operation::Order {
                    mode: OrderMode::Other(_),
                    ..
                }
                | Operation::OrderGroup {
                    mode: OrderMode::Other(_),
                    ..
                } => return None,
                Operation::SetLevel { wid, level } => {
                    transaction::Operation::SetLevel { wid, level }
                }
                Operation::Reset { wid } => transaction::Operation::Reset { wid },
            })
        }

        let list = OperationList::read(&request.list);
        if let Some(opcode) = list.unread_opcode
            && self.unread_opcodes.insert(opcode)
        {
            tracing::warn!(
                pid = pid.0,
                opcode = opcode.0,
                applied = list.operations.len(),
                "transaction operation not read: it and what follows it are dropped"
            );
        }
        let operations: Vec<_> = list
            .operations
            .into_iter()
            .filter_map(shared)
            .take(MAX_OPERATIONS)
            .collect();
        let changed = self.server.transaction(client, pid, &operations, fx);
        self.settle(fx);
        fx.redraw |= changed;
        reply(done::<TransactionCommitAsync>())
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
