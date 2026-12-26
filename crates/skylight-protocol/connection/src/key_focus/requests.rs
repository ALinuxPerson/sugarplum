//! The requests about the key focus.

use sugarplum_models::{KeyFocusId, KeyFocusOptions};
use sugarplum_skylight_protocol_base::request;

use super::{GetKeyFocusProcessReply, StealKeyFocusReturningIDReply};

request! {
    /// `GetKeyFocusProcess` (29339): which process has the keyboard.
    ///
    /// - **Reply:** [`GetKeyFocusProcessReply`](super::GetKeyFocusProcessReply).
    /// - **Samples:** 45.
    GetKeyFocusProcess = 29339 -> GetKeyFocusProcessReply
}

request! {
    /// `StealKeyFocusReturningID` (29337): send the keys to this connection, though its app is not the front one.
    ///
    /// - **Reply:** [`StealKeyFocusReturningIDReply`](super::StealKeyFocusReturningIDReply), or status -600 for a connection
    ///   without an application and 1010 for the front app while nobody has taken the keys.
    /// - **Samples:** 4, and 4 in `goal27-mig-status-items`.
    #[derive(Copy, Eq)]
    StealKeyFocusReturningID = 29337 -> StealKeyFocusReturningIDReply {
        /// How to take them: `0x880` in the four, `0xc80` twice and `0x80` twice in the others.
        options: KeyFocusOptions,
    }
}

request! {
    /// `ReleaseKeyFocusWithID` (29338): give back the keys that one [`StealKeyFocusReturningID`] took.
    ///
    /// - **Reply:** a status: -600 for a connection without an application, -50 for the id 0 and 1010 for an unknown one.
    /// - **Samples:** 4, and 4 in `goal27-mig-status-items`.
    #[derive(Copy, Eq)]
    ReleaseKeyFocusWithID = 29338 -> () {
        /// The id the taking was answered.
        id: KeyFocusId,
    }
}
