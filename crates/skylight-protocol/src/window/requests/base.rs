//! The limits of the window requests.

/// The most windows one `SetWindowListTags` names: the stub takes a count up to `0x400`.
pub const MAX_LIST_WINDOWS: usize = 0x400;

/// The most bytes of region `SetWindowRegionInline` takes: `cmp ecx, 0x4000; ja` in `__XSetWindowRegionInline`.
pub(super) const MAX_INLINE_REGION: usize = 0x4000;
