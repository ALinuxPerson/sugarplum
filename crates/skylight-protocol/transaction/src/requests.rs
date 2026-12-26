//! The request that applies a transaction.

mod helpers;
mod impls;

pub use helpers::*;

/// `TransactionCommitAsync` (29629): apply a transaction.
///
/// - **Client:** `SLSTransactionCommit`.
/// - **Request:** complex: one out-of-line descriptor, then the byte count of the list and the list itself, padded to
///   four, then the byte count of the out-of-line region. The list is in one of the two places and the other is empty.
/// - **Reply:** none.
/// - **Samples:** 84, 6 in `goal27-mig-dock` and 29 in `goal27-mig-status-items`. The list is in the message in all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionCommitAsync {
    /// The packed operations, which [`OperationList::read`](super::OperationList::read) reads.
    pub list: Vec<u8>,
}
