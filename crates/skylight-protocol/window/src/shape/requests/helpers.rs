//! The limits of the requests about the shape of a window.

/// The most bytes of region `SetWindowRegionInline` takes: `cmp ecx, 0x4000; ja` in `__XSetWindowRegionInline`.
pub(super) const MAX_INLINE_REGION: usize = 0x4000;
