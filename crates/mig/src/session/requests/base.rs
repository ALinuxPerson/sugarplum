//! The limits of the interest lists and of a broadcast.

/// The most kinds one interest list has: `cmp rdx, 0x400; ja` in `__XSetProcessNotifyInterests`, and the same in
/// `__XSetConnectionNotifyInterests`.
pub(super) const MAX_KINDS: usize = 0x400;

/// The most bytes a broadcast carries: `cmp ecx, 0x4000; ja` in `__XPostBroadcastNotification`.
pub(super) const MAX_BROADCAST: usize = 0x4000;
