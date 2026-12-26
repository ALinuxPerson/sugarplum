//! The replies to the requests about the realtime display data.

use sugarplum_skylight_protocol_base::reply;

use super::GetRealtimeDisplayDataShmemPort;

reply! {
    /// The reply to [`GetRealtimeDisplayDataShmemPort`](super::GetRealtimeDisplayDataShmemPort): a port to the page.
    ///
    /// - **Layout:** 40 bytes, complex: one port (`COPY_SEND`) and no body.
    GetRealtimeDisplayDataShmemPortReply for GetRealtimeDisplayDataShmemPort, 40 bytes
    ports {
        /// The memory object of the page.
        page: CopySend,
    }
}
