//! The requests about the realtime display data.

use sugarplum_models::DisplayId;
use sugarplum_skylight_protocol_base::request;

use super::GetRealtimeDisplayDataShmemPortReply;

request! {
    /// `GetRealtimeDisplayDataShmemPort` (29703): a memory entry with the realtime display data.
    ///
    /// - **Request:** connection port. One word: the display id, which `SetMenuBars` carries too.
    /// - **Reply:** [`GetRealtimeDisplayDataShmemPortReply`](super::GetRealtimeDisplayDataShmemPortReply).
    /// - **Samples:** 1235, all of display `0x5b81c5c0`.
    ///
    /// The client maps 0x40 bytes of the page read-only (`shmem::Page::access`); their contents are not known.
    #[derive(Copy)]
    GetRealtimeDisplayDataShmemPort = 29703 -> GetRealtimeDisplayDataShmemPortReply {
        /// The display.
        display: DisplayId,
    }
}
