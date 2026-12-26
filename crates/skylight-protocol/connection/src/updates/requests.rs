//! The requests about holding back updates.

mod impls;

use sugarplum_models::{PortHandle, UpdateSeed};
use sugarplum_skylight_protocol_base::request;

request! {
    /// `DisableUpdateForConnection` (29236): stop the connection's window updates from reaching the screen until
    /// [`ReenableUpdateForConnectionSync`].
    ///
    /// - **Reply:** none.
    /// - **Samples:** 279. The word is 1 in all.
    ///
    /// The server counts them and does not batch anything yet.
    #[derive(Copy)]
    DisableUpdateForConnection = 29236 -> () {
        /// Probably a count of the connection's updates to disable.
        count: u32,
    }
}

/// `ReenableUpdateForConnectionSync` (29238): the counterpart of [`DisableUpdateForConnection`].
///
/// - **Request:** complex: two port descriptors, both `MOVE_SEND`, which the relay turns into handles, then one word.
/// - **Reply:** none. It is synchronous all the same, because the thread that sent it waits on the semaphore it
///   carries, for at most a second, so the server must have that signalled.
/// - **Samples:** 279.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReenableUpdateForConnectionSync {
    /// The first descriptor: the port `SLSReenableUpdateTokenCoalescing` was given, which Apple's server coalesces the
    /// connection's visual updates on. Null in all 72 decoded samples, and not acted on.
    pub coalescing_port: PortHandle,
    /// The second descriptor: a send right to a semaphore the client made, to signal once the update has been shown. Null
    /// if the client has none to wait on.
    pub semaphore: PortHandle,
    /// The highest seed given to `SLSReenableUpdateTokenWithSeed` since the last call, 0 if none was.
    pub seed: UpdateSeed,
}
