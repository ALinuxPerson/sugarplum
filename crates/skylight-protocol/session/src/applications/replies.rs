//! The replies to the requests about applications.

mod impls;

use std::time::Duration;

use sugarplum_models::ProcessSerialNumber;
use sugarplum_skylight_protocol_base::reply;

use super::{GetNextToFrontProcess, UnresponsiveFlags};

reply! {
    /// The reply to [`GetNextToFrontProcess`](super::GetNextToFrontProcess): the next app after the front one.
    ///
    /// - **Layout:** 44 bytes: a status of 0 and the process serial number (high, low).
    GetNextToFrontProcessReply for GetNextToFrontProcess, 44 bytes
    status body {
        /// The process, or 0:0 if there is none.
        psn: ProcessSerialNumber,
    }
}

/// The reply to [`EventAppUnresponsiveStatus`](super::EventAppUnresponsiveStatus): for how long the app has not taken
/// its events, and how it is doing.
///
/// - **Layout:** 44 bytes: a status of 0, a number of seconds as an `f32` and a flags word.
/// - **Samples:** 4 in `goal27-mig-dock`, and both are 0 in all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventAppUnresponsiveStatusReply {
    /// For how long the app has not taken its events, or 0 if it does.
    pub unresponsive_for: Duration,
    /// How it is doing.
    pub flags: UnresponsiveFlags,
}
