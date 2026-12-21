//! The operations added to each SkyLight transaction, until `SLSTransactionCommit` sends them.

use std::collections::HashMap;

use sugarplum_protocol::transaction::{MAX_OPERATIONS, Operation};

/// One buffer of operations per transaction object, keyed by the object's address.
///
/// A transaction that is released without a commit leaves its small buffer here until the
/// allocator hands out the same address for a new transaction, which then starts empty.
#[derive(Default)]
pub struct Transactions {
    buffers: HashMap<usize, Vec<Operation>>,
}

impl Transactions {
    /// Start an empty buffer for the transaction at `address`, replacing a stale one.
    pub fn create(&mut self, address: usize) {
        self.buffers.insert(address, Vec::new());
    }

    /// Append an operation. An unknown transaction, or one with [`MAX_OPERATIONS`], takes nothing, and
    /// the answer is `false`.
    pub fn add(&mut self, address: usize, operation: Operation) -> bool {
        match self.buffers.get_mut(&address) {
            Some(buffer) if buffer.len() < MAX_OPERATIONS => {
                buffer.push(operation);
                true
            }
            _ => false,
        }
    }

    /// Take the operations of the transaction at `address`, leaving it empty. `None` for an unknown
    /// transaction.
    pub fn take(&mut self, address: usize) -> Option<Vec<Operation>> {
        self.buffers.get_mut(&address).map(std::mem::take)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::WindowId;

    const fn reset(wid: u32) -> Operation {
        Operation::Reset { wid: WindowId(wid) }
    }

    #[test]
    fn commit_drains_the_buffer_in_order() {
        let mut transactions = Transactions::default();
        transactions.create(0x10);
        transactions.add(0x10, reset(1));
        transactions.add(0x10, reset(2));
        assert_eq!(transactions.take(0x10), Some(vec![reset(1), reset(2)]));
        assert_eq!(transactions.take(0x10), Some(vec![]));
    }

    #[test]
    fn a_new_transaction_at_a_reused_address_starts_empty() {
        let mut transactions = Transactions::default();
        transactions.create(0x10);
        transactions.add(0x10, reset(1));
        // Released without a commit, and the address comes back.
        transactions.create(0x10);
        assert_eq!(transactions.take(0x10), Some(vec![]));
    }

    #[test]
    fn unknown_transactions_are_ignored_and_buffers_are_separate() {
        let mut transactions = Transactions::default();
        transactions.add(0, reset(1));
        assert_eq!(transactions.take(0), None);
        transactions.create(1);
        transactions.create(2);
        transactions.add(1, reset(1));
        assert_eq!(transactions.take(2), Some(vec![]));
        assert_eq!(transactions.take(1), Some(vec![reset(1)]));
    }

    #[test]
    fn a_buffer_stops_at_the_wire_limit() {
        let mut transactions = Transactions::default();
        transactions.create(1);
        for _ in 0..MAX_OPERATIONS + 3 {
            transactions.add(1, reset(1));
        }
        assert_eq!(
            transactions.take(1).map(|ops| ops.len()),
            Some(MAX_OPERATIONS)
        );
    }
}
