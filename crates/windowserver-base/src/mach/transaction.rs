//! Apple's transactions: several operations on windows applied as one.

use sugarplum_models::{ConnectionId, OrderMode, Pid};
use sugarplum_skylight_protocol::transaction::{Operation, OperationList, TransactionCommitAsync};
use sugarplum_skylight_protocol::window::done;

use crate::mach::Outgoing;
use crate::mach::limits::MAX_OPERATIONS;
use crate::mach::request::{Answer, reply};
use crate::{Backings, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// `TransactionCommitAsync`: apply the operations in order, as one step: nothing is drawn in between. An operation on a
    /// window the sender may not change is skipped, as is one with an order mode that does not exist.
    pub(crate) fn commit_transaction(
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
        for operation in list.operations.into_iter().take(MAX_OPERATIONS) {
            let wid = operation.wid();
            let key = (pid, wid);
            if !self.may_change_window(client, pid, wid) {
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
                } => self.order_window(key, place, relative, fx),
                Operation::OrderGroup {
                    mode: OrderMode::Place(place),
                    relative,
                    ..
                } => self.order_group(key, place, relative, fx),
                Operation::SetLevel { level, .. } => {
                    self.set_window_level(key, level, fx);
                }
                Operation::SetSystemLevel { level, .. } => {
                    self.set_system_level(key, level, fx);
                }
                // Big Sur's effect is unknown: this takes the window out of its group.
                Operation::Reset { .. } => self.leave_ordering_group(key),
                // There is one display, so the one that the item is for does not matter.
                Operation::RegisterStatusItem { registration, .. } => {
                    self.register_status_item(client, key, registration, fx);
                }
                Operation::UnregisterStatusItem { .. } => {
                    self.unregister_status_item(client, key, fx);
                }
                // An order mode that does not exist, and the part of a status item that is highlighted while its menu is
                // open: this server draws no highlight there.
                Operation::Order {
                    mode: OrderMode::Other(_),
                    ..
                }
                | Operation::OrderGroup {
                    mode: OrderMode::Other(_),
                    ..
                }
                | Operation::SetSelectedContentFrame { .. } => {}
            }
        }
        self.tell_clients(fx);
        reply(done::<TransactionCommitAsync>())
    }
}
