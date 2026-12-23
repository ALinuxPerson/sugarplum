//! Apple's routines that order windows. They end in the functions that the socket protocol uses, so there is one order.

use sugarplum_mig::message::status_reply;
use sugarplum_mig::routine::RequestMessage;
use sugarplum_mig::transaction::{Operation, OperationList, TransactionCommitAsync};
use sugarplum_mig::window::{OrderWindow, done};
use sugarplum_models::{ConnectionId, OrderMode, Pid, ReturnCode};
use sugarplum_protocol::ClientMessage;
use sugarplum_protocol::transaction::{self, MAX_OPERATIONS};
use sugarplum_windowserver_base::{Backings, Effects};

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
}
