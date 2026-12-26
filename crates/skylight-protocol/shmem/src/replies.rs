//! The replies that hand out shared pages: one port descriptor per page, each `MOVE_SEND` as in every recorded reply, and
//! nothing else (no NDR record and no status).

use sugarplum_skylight_protocol_base::reply;

use super::requests::{GetDisplayShmem, GetEventShmem, GetRealtimeDisplayInfoShmem};

reply! {
    /// The reply to [`GetEventShmem`]: the handles of the event pages.
    ///
    /// - **Layout:** 52 bytes, complex: two port descriptors.
    GetEventShmemReply for GetEventShmem, 52 bytes
    ports {
        /// The memory object of [`Page::EventScoreboard`](super::Page::EventScoreboard).
        scoreboard: MoveSend,
        /// The memory object of [`Page::EventSource`](super::Page::EventSource).
        event_source: MoveSend,
    }
}

reply! {
    /// The reply to [`GetDisplayShmem`]: the handles of the display pages.
    ///
    /// - **Layout:** 64 bytes, complex: three port descriptors.
    GetDisplayShmemReply for GetDisplayShmem, 64 bytes
    ports {
        /// The memory object of [`Page::DisplayState`](super::Page::DisplayState).
        state: MoveSend,
        /// The memory object of [`Page::DisplayReadOnlyInfo`](super::Page::DisplayReadOnlyInfo).
        read_only_info: MoveSend,
        /// The memory object of [`Page::DisplayCallbacks`](super::Page::DisplayCallbacks).
        callbacks: MoveSend,
    }
}

reply! {
    /// The reply to [`GetRealtimeDisplayInfoShmem`]: the handle of the realtime display info page.
    ///
    /// - **Layout:** 40 bytes, complex: one port descriptor.
    GetRealtimeDisplayInfoShmemReply for GetRealtimeDisplayInfoShmem, 40 bytes
    ports {
        /// The memory object of [`Page::RealtimeDisplayInfo`](super::Page::RealtimeDisplayInfo).
        info: MoveSend,
    }
}
