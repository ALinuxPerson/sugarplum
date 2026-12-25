//! Apple's transactions: several operations on windows applied as one.

use sugarplum_mig::transaction::{Operation, OperationList, TransactionCommitAsync};
use sugarplum_mig::window::done;
use sugarplum_models::{ConnectionId, OrderMode, Pid};
use sugarplum_protocol::transaction::{self, MAX_OPERATIONS};
use sugarplum_windowserver_base::{Backings, Effects};

use crate::MachWindowServer;
use crate::request::{Answer, reply};

impl<B: Backings> MachWindowServer<B> {
    /// `TransactionCommitAsync`: apply the operations as one step, as the socket path's `Transaction` does. An operation
    /// with an order mode that does not exist is skipped, as one on a window the sender does not own is.
    pub(super) fn commit_transaction(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: &TransactionCommitAsync,
        fx: &mut Effects,
    ) -> Answer {
        fn shared(operation: Operation) -> Option<transaction::Operation> {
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
                }
                | Operation::SetSystemLevel { .. }
                | Operation::RegisterStatusItem { .. }
                | Operation::UnregisterStatusItem { .. }
                | Operation::SetSelectedContentFrame { .. } => return None,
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
        let mut changed = false;
        let mut batch = Vec::new();
        for operation in list.operations.into_iter().take(MAX_OPERATIONS) {
            // The socket protocol has no system levels, so one is set between what comes before and after it.
            let Operation::SetSystemLevel { wid, level } = operation else {
                batch.extend(shared(operation));
                continue;
            };
            changed |= self.server.transaction(client, pid, &batch, fx);
            batch.clear();
            changed |= self.server.may_change_window(client, pid, wid)
                && self.server.set_system_level((pid, wid), level);
        }
        changed |= self.server.transaction(client, pid, &batch, fx);
        self.settle(fx);
        fx.redraw |= changed;
        reply(done::<TransactionCommitAsync>())
    }
}
