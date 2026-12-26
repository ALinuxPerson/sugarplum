//! Apple's transactions: several operations on windows applied as one.

use sugarplum_models::{ConnectionId, OrderMode, Pid};
use sugarplum_skylight_protocol::transaction::{Operation, OperationList, TransactionCommitAsync};
use sugarplum_skylight_protocol::window::done;
use sugarplum_windowserver_base::Backings;

use crate::limits::MAX_OPERATIONS;
use crate::request::{Answer, reply};
use crate::{MachWindowServer, Outgoing};

impl<B: Backings> MachWindowServer<B> {
    /// `TransactionCommitAsync`: apply the operations in order, as one step: nothing is drawn in between. An operation on a
    /// window the sender may not change is skipped, as is one with an order mode that does not exist.
    pub(super) fn commit_transaction(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: &TransactionCommitAsync,
        fx: &mut Outgoing,
    ) -> Answer {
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
        self.change(fx, |server, effects| {
            for operation in list.operations.into_iter().take(MAX_OPERATIONS) {
                let wid = operation.wid();
                let key = (pid, wid);
                if !server.may_change_window(client, pid, wid) {
                    tracing::debug!(
                        pid = pid.0,
                        wid = wid.0,
                        ?operation,
                        "transaction operation skipped"
                    );
                    continue;
                }
                match operation {
                    Operation::Order {
                        mode: OrderMode::Place(place),
                        relative,
                        ..
                    } => server.order_window(key, place, relative, effects),
                    Operation::OrderGroup {
                        mode: OrderMode::Place(place),
                        relative,
                        ..
                    } => server.order_group(key, place, relative, effects),
                    Operation::SetLevel { level, .. } => {
                        server.set_window_level(key, level, effects);
                    }
                    Operation::SetSystemLevel { level, .. } => {
                        server.set_system_level(key, level, effects);
                    }
                    // Big Sur's effect is unknown: this takes the window out of its group.
                    Operation::Reset { .. } => server.leave_ordering_group(key),
                    // There is one display, so the one that the item is for does not matter.
                    Operation::RegisterStatusItem { registration, .. } => {
                        server.register_status_item(client, key, registration, effects);
                    }
                    Operation::UnregisterStatusItem { .. } => {
                        server.unregister_status_item(client, key, effects);
                    }
                    Operation::Order {
                        mode: OrderMode::Other(_),
                        ..
                    }
                    | Operation::OrderGroup {
                        mode: OrderMode::Other(_),
                        ..
                    }
                    // Which part of a status item is highlighted while its menu is open. This server draws no highlight there.
                    | Operation::SetSelectedContentFrame { .. } => {}
                }
            }
        });
        reply(done::<TransactionCommitAsync>())
    }
}
