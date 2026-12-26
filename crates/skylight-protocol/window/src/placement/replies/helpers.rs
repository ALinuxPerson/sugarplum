//! The limit of the snapping rectangles.

/// The most rectangles, and the most displays, one reply to [`GetWindowSnappingRects2`](crate::GetWindowSnappingRects2) has:
/// the stub's arrays end there.
pub const MAX_SNAPPING_RECTS: usize = 0x400;
