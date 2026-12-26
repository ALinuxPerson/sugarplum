//! The requests about the displays.

use sugarplum_skylight_protocol_base::replies::ArrayReply;
use sugarplum_skylight_protocol_base::request;

use crate::display_state::DisplayStateSeed;

request! {
    /// `GetDisplaySystemState` (32003): the display system's state.
    ///
    /// - **Request:** session port, simple, 40 bytes: NDR and the 64-bit seed of the state the client has cached.
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a
    ///   [`DisplaySystemState`](super::display_state::DisplaySystemState), or an empty one that means "unchanged".
    /// - **Samples:** 2473. The 43 with seed 0 got 2534 bytes (the serialized state, identical in the 23 whose region
    ///   the dump kept). The other 2430, with seed 8, got address 0, size 0 and count 0.
    ///
    /// SkyLight's `get_current_display_system_state` sends `cached->seed`, which is 0 when it has none; it is the value
    /// at wire offset 4 of the state it decoded.
    ///
    /// The client's decode: a reply whose region is empty returns its cached state, which is NULL when it has none, so
    /// with an empty answer it asks again on every use.
    #[derive(Copy, Eq)]
    GetDisplaySystemState = 32003 -> ArrayReply<Self> {
        /// The client's cached seed: 0 in 43 requests and 8 in 2430.
        seed: DisplayStateSeed,
    }
}
