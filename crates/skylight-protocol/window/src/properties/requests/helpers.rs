//! The limits of the requests about a window's tags and properties.

/// The most windows one `SetWindowListTags` names: the stub takes a count up to `0x400`.
pub const MAX_LIST_WINDOWS: usize = 0x400;
