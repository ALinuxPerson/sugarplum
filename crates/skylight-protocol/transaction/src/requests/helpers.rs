//! The limit of the list that a transaction's request has in its message.

/// The most bytes of a list that go in the message itself: `cmp edx, 0x4000` in `__XTransactionCommitAsync`.
pub const MAX_INLINE_LIST: usize = 0x4000;
