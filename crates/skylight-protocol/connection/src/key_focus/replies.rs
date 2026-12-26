//! The replies to the requests about the key focus.

use sugarplum_models::{KeyFocusId, ProcessSerialNumber};
use sugarplum_skylight_protocol_base::reply;

use super::{GetKeyFocusProcess, StealKeyFocusReturningID};

reply! {
    /// The reply to [`StealKeyFocusReturningID`](super::StealKeyFocusReturningID): what to release the keys with.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the id.
    StealKeyFocusReturningIDReply for StealKeyFocusReturningID, 40 bytes
    status body {
        /// The id: 101 for a session's first, and one more for each after that.
        id: KeyFocusId,
    }
}

reply! {
    /// The reply to [`GetKeyFocusProcess`](super::GetKeyFocusProcess): the process that has the keyboard.
    ///
    /// - **Layout:** 48 bytes: a status of 0, the process serial number (high, low) and a one-byte boolean flag.
    /// - **Samples:** 45. The flag is 1 in 41 and 0 in 4.
    GetKeyFocusProcessReply for GetKeyFocusProcess, 48 bytes
    status body {
        /// The process, or 0 for none.
        psn: ProcessSerialNumber,
        /// The flag: whether there is such a process.
        has_focus: bool,
    }
}
