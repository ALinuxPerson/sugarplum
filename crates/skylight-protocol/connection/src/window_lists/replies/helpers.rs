//! The limit of a window list.

/// The most windows the server lists in a [`GetWindowListWithTagsReply`](crate::GetWindowListWithTagsReply), whatever the
/// request's maximum.
pub const MAX_LISTED_WINDOWS: u32 = 1024;
