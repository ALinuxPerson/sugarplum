//! The requests for shared pages.

use sugarplum_skylight_protocol_base::request;

use crate::replies::{GetDisplayShmemReply, GetEventShmemReply, GetRealtimeDisplayInfoShmemReply};

request! {
    /// `GetEventShmem` (29806): the event pages, session-wide.
    ///
    /// - **Request:** session port, a bare 24-byte header.
    /// - **Reply:** [`GetEventShmemReply`](super::GetEventShmemReply).
    /// - **Samples:** 46.
    ///
    /// The client maps the first page read-only for 0x400 bytes as its scoreboard (`_CGSScoreboard`) and builds the
    /// event source from the second.
    GetEventShmem = 29806 -> GetEventShmemReply
}

request! {
    /// `GetDisplayShmem` (32006): the display pages.
    ///
    /// - **Request:** session port, a bare 24-byte header.
    /// - **Reply:** [`GetDisplayShmemReply`](super::GetDisplayShmemReply).
    /// - **Samples:** 43.
    ///
    /// See [`Page`](super::Page) for what each page is.
    GetDisplayShmem = 32006 -> GetDisplayShmemReply
}

request! {
    /// `GetRealtimeDisplayInfoShmem` (29807): the realtime display info page.
    ///
    /// - **Request:** session port, a bare 24-byte header.
    /// - **Reply:** [`GetRealtimeDisplayInfoShmemReply`](super::GetRealtimeDisplayInfoShmemReply).
    /// - **Samples:** 34.
    GetRealtimeDisplayInfoShmem = 29807 -> GetRealtimeDisplayInfoShmemReply
}
