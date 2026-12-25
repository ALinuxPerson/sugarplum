//! Apple's transactions: several operations on windows applied as one.

use std::mem::take;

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
                // Which part of a status item is highlighted while its menu is open. This server draws no highlight there.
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
            // The socket protocol has none of the first three, so what came before one of them is applied first.
            match operation {
                Operation::SetSystemLevel { wid, level } => {
                    changed |= self.server.transaction(client, pid, &take(&mut batch), fx);
                    changed |= self.server.may_change_window(client, pid, wid)
                        && self.server.set_system_level((pid, wid), level);
                }
                // There is one display, so the one that the item is for does not matter.
                Operation::RegisterStatusItem {
                    wid, registration, ..
                } => {
                    changed |= self.server.transaction(client, pid, &take(&mut batch), fx);
                    changed |=
                        self.server
                            .register_status_item(client, (pid, wid), registration, fx);
                }
                Operation::UnregisterStatusItem { wid } => {
                    changed |= self.server.transaction(client, pid, &take(&mut batch), fx);
                    changed |= self.server.unregister_status_item(client, (pid, wid), fx);
                }
                other => batch.extend(shared(other)),
            }
        }
        changed |= self.server.transaction(client, pid, &batch, fx);
        self.settle(fx);
        fx.redraw |= changed;
        reply(done::<TransactionCommitAsync>())
    }
}
