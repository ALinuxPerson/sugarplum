//! Where a window is on the desktop, and what it is placed by and with.

mod replies;
mod requests;

use bitflags::bitflags;

pub use replies::*;
pub use requests::*;

bitflags! {
    /// The edges of a snapping rectangle that a dragged window can stop at.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct SnappingEdges: u64 {
        /// The left one.
        const LEFT = 0x1;
        /// The top one.
        const TOP = 0x2;
        /// The right one.
        const RIGHT = 0x4;
        /// The bottom one.
        const BOTTOM = 0x8;
    }
}

#[cfg(test)]
mod tests;
