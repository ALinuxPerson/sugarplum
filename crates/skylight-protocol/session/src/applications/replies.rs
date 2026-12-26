//! The replies to the requests about applications.

mod impls;

use std::time::Duration;

use super::UnresponsiveFlags;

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
