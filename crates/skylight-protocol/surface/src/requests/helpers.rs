//! The limit of a surface's inline shape.

/// The most bytes of the region in the body: `cmp ecx, 0x4000; ja` in `__XShapeSurfaceInline`.
pub(super) const MAX_SHAPE: usize = 0x4000;
