//! Apple's transactions: several operations on windows applied as one.

use sugarplum_models::OrderMode;
use sugarplum_skylight_protocol::transaction::{Operation, OperationList, TransactionCommitAsync};

use crate::Backings;
use crate::limits::MAX_OPERATIONS;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

/// Apply the operations in order, as one step: nothing is drawn in between. An operation on a window the sender may not change
/// is skipped, as is one with an order mode that does not exist.
impl Handler for TransactionCommitAsync {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let list = OperationList::read(&self.list);
        if let Some(opcode) = list.unread_opcode
            && cx.server.connections.first_unread(cx.client, opcode)
        {
            tracing::warn!(
                pid = cx.pid.0,
                opcode = opcode.0,
                applied = list.operations.len(),
                "transaction operation not read: it and what follows it are dropped"
            );
        }
        for operation in list.operations.into_iter().take(MAX_OPERATIONS) {
            let wid = operation.wid();
            let key = (cx.pid, wid);
            if !cx.server.may_change_window(cx.client, cx.pid, wid) {
                tracing::debug!(
                    pid = cx.pid.0,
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
                } => cx.server.order_window(key, place, relative, cx.fx),
                Operation::OrderGroup {
                    mode: OrderMode::Place(place),
                    relative,
                    ..
                } => cx.server.order_group(key, place, relative, cx.fx),
                Operation::SetLevel { level, .. } => {
                    cx.server.set_window_level(key, level, cx.fx);
                }
                Operation::SetSystemLevel { level, .. } => {
                    cx.server.set_system_level(key, level, cx.fx);
                }
                // Big Sur's effect is unknown: this takes the window out of its group.
                Operation::Reset { .. } => cx.server.scene.leave_group(key),
                // There is one display, so the one that the item is for does not matter.
                Operation::RegisterStatusItem { registration, .. } => {
                    cx.server
                        .register_status_item(cx.client, key, registration, cx.fx);
                }
                Operation::UnregisterStatusItem { .. } => {
                    cx.server.unregister_status_item(cx.client, key, cx.fx);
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
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}
