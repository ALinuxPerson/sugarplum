//! The limit of the interest lists.

/// The most kinds one interest list has: `cmp rdx, 0x400; ja` in `__XSetProcessNotifyInterests`, and the same in
/// `__XSetConnectionNotifyInterests`.
pub(super) const MAX_KINDS: usize = 0x400;
