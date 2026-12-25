//! What `SetNotifications` does to a connection's notification bits.

use super::SetNotifications;
use crate::session::ProcessNotificationMask;

impl SetNotifications {
    /// The word every connection starts with.
    pub const INITIAL: ProcessNotificationMask = ProcessNotificationMask::from_bits_retain(0x10);

    /// The connection's word after this request, as the stub computes it.
    #[must_use]
    pub const fn apply(&self, old: ProcessNotificationMask) -> ProcessNotificationMask {
        let (set, clear) = (self.set.bits(), self.clear.bits());
        ProcessNotificationMask::from_bits_retain(
            (set & 0x24_d01e) | ((!clear | 0xffdb_2fe1) & old.bits()),
        )
    }
}
