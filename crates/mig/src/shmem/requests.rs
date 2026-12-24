//! The requests for shared pages.

use crate::macros::request;

request! {
    /// `GetEventShmem` (29806): the event pages, session-wide. A bare 24-byte request. The reply has two
    /// descriptors (52 bytes, 21 of 21): the client maps the first read-only for 0x400 bytes as its scoreboard
    /// (`_CGSScoreboard`) and builds the event source from the second.
    GetEventShmem = 29806
}

request! {
    /// `GetDisplayShmem` (32006): the display pages. A bare 24-byte request. The reply has three descriptors
    /// (64 bytes, 20 of 20): see [`Page`](super::Page) for what each is.
    GetDisplayShmem = 32006
}

request! {
    /// `GetRealtimeDisplayInfoShmem` (29807): the realtime display info page. A bare 24-byte request. The reply
    /// has one descriptor (40 bytes, 17 of 17).
    GetRealtimeDisplayInfoShmem = 29807
}
